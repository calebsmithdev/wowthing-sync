// One local validation entry point for humans, agents and git hooks.
//
//   node scripts/validate.mjs            change-scoped quick checks (pre-push)
//   node scripts/validate.mjs --fix      apply eslint --fix + cargo fmt, then check
//   node scripts/validate.mjs --full     also browser e2e + native smoke/integration (before a PR)
//   node scripts/validate.mjs --all      ignore change detection, validate everything
//   node scripts/validate.mjs --staged   format/lint staged files only (pre-commit)
//   node scripts/validate.mjs --dry-run  print the plan without running it
//   --base <ref>                         compare against <ref> instead of the default branch
//
// --staged checks the working-tree copy of each staged file (partial staging is
// not isolated), and rustfmt also checks out-of-line `mod` files.
//
// Changed files (branch commits since the default-branch merge base, the working
// tree and untracked files) are classified into areas; each area maps to the
// same commands CI runs. Logs: test-results/validate/<step>.log.
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, unlinkSync, writeFileSync } from 'node:fs'
import { mkdir, writeFile } from 'node:fs/promises'
import { relative, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { npmInvocation } from './launchers.mjs'
import { runProcess } from './process-runner.mjs'

export const root = fileURLToPath(new URL('..', import.meta.url))
const desktop = 'apps/desktop'
const minutes = value => value * 60_000

export const AREAS = {
  rust: path => /\.rs$/.test(path) || /^(Cargo\.(toml|lock)|rust-toolchain\.toml|\.cargo\/)/.test(path) || path.startsWith(`${desktop}/src-tauri/`),
  frontend: path => path.startsWith(`${desktop}/`) && !path.startsWith(`${desktop}/src-tauri/`),
  scripts: path => path.startsWith('scripts/') || path === 'eslint.config.mjs',
  workflows: path => path.startsWith('.github/'),
  release: path => ['apps/desktop/src-tauri/Cargo.toml', 'apps/desktop/src-tauri/tauri.conf.json', 'apps/desktop/package.json', 'Cargo.lock', 'scripts/release-metadata.mjs'].includes(path),
}
// Scripts that drive the browser/native flows: changing them must exercise those flows under --full.
const HARNESS = ['scripts/smoke-server.mjs', 'scripts/native-smoke.mjs', 'scripts/native-integration.mjs', 'scripts/process-runner.mjs', 'scripts/launchers.mjs', 'scripts/tauri-dev.mjs']
// Builds and runs the signature-audit binary with cargo, so it runs in the cargo lane.
const CARGO_SCRIPT_TEST = 'scripts/signature-check.test.mjs'
const LINTABLE = /\.(?:[cm]?[jt]s|vue)$/
const lintable = path => LINTABLE.test(path) && (AREAS.frontend(path) || AREAS.scripts(path))

export function classify(files) {
  const areas = Object.fromEntries(Object.keys(AREAS).map(name => [name, false]))
  for (const file of files) for (const [name, matches] of Object.entries(AREAS)) if (matches(file)) areas[name] = true
  return areas
}

const node = (...args) => ({ command: process.execPath, args })
// `installs: true` marks steps that need apps/desktop/node_modules (see installProblem).
const npm = (...args) => ({ installs: true, ...npmInvocation('npm', ['run', '--prefix', desktop, ...args]) })
const eslint = (...args) => ({ installs: true, ...node(resolve(root, desktop, 'node_modules/eslint/bin/eslint.js'), ...args) })
const cargo = (...args) => ({ command: 'cargo', args })

/**
 * Pure planner: which steps run, in which lane, with which command.
 * Lanes: `pre` runs first and serially (formatters rewrite files, generate writes
 * the assets cargo embeds); `node` and `cargo` then run concurrently; `post`
 * (browser e2e, native webview paths) runs last and serially, because
 * `tauri build` regenerates the .nuxt/.output files other steps read.
 */
export function plan({ files = [], all = false, full = false, staged = false, fix = false, assetsExist = true, scriptTests = [] } = {}) {
  if (staged) {
    const lint = files.filter(lintable)
    const rust = files.filter(path => path.endsWith('.rs'))
    return [
      lint.length && { id: 'eslint', lane: 'pre', cwd: desktop, ...eslint(...lint.map(path => relative(resolve(root, desktop), resolve(root, path)))) },
      rust.length && { id: 'rustfmt', lane: 'pre', ...{ command: 'rustfmt', args: ['--edition', '2021', '--check', ...rust] } },
    ].filter(Boolean)
  }
  const area = all ? Object.fromEntries(Object.keys(AREAS).map(name => [name, true])) : classify(files)
  const harness = all || files.some(path => HARNESS.includes(path))
  const native = area.rust || area.frontend || harness
  const compiles = area.rust || area.scripts
  const steps = [
    (area.frontend || area.scripts) && { id: 'eslint', lane: 'pre', ...(fix ? npm('lint', '--', '--fix') : npm('lint')) },
    area.rust && { id: 'rustfmt', lane: 'pre', ...cargo('fmt', '--all', ...(fix ? [] : ['--', '--check'])) },
    (area.frontend || (compiles && !assetsExist) || (full && native)) && { id: 'generate', lane: 'pre', ...npm('generate') },
    area.frontend && { id: 'typecheck', lane: 'node', ...npm('typecheck') },
    area.frontend && { id: 'vitest', lane: 'node', ...npm('test:unit') },
    (area.scripts || area.workflows) && { id: 'script-tests', lane: 'node', ...node('--test', ...scriptTests.filter(path => path !== CARGO_SCRIPT_TEST)) },
    area.release && { id: 'release-metadata', lane: 'node', ...node('scripts/release-metadata.mjs', 'verify') },
    area.workflows && { id: 'actionlint', lane: 'node', optional: 'actionlint', command: 'actionlint', args: [] },
    area.rust && { id: 'clippy', lane: 'cargo', ...cargo('clippy', '--locked', '--all-targets', '--', '-D', 'warnings') },
    area.rust && { id: 'clippy-integration', lane: 'cargo', ...cargo('clippy', '--locked', '--all-targets', '--features', 'integration-test', '--', '-D', 'warnings') },
    area.rust && { id: 'check-os-probe', lane: 'cargo', ...cargo('check', '--locked', '--all-targets', '--features', 'os-integration-test') },
    area.rust && { id: 'cargo-test', lane: 'cargo', timeout: minutes(20), ...cargo('test', '--locked') },
    compiles && { id: 'signature-check', lane: 'cargo', timeout: minutes(10), ...node('--test', CARGO_SCRIPT_TEST) },
    full && (area.frontend || harness) && { id: 'browser-e2e', lane: 'post', ...npm('test:e2e') },
    full && native && { id: 'native-smoke', lane: 'post', timeout: minutes(25), ...node('scripts/native-smoke.mjs') },
    full && native && { id: 'native-integration', lane: 'post', timeout: minutes(25), ...node('scripts/native-integration.mjs') },
  ]
  return steps.filter(Boolean)
}

/**
 * Compares package-lock.json with the lockfile npm writes into node_modules on
 * install. Returns why the install is unusable, or null. `strict: false` only
 * requires an install to exist (the pre-commit hook should not demand a fresh one).
 */
export function installProblem(lock, installed, { strict = true } = {}) {
  if (!installed?.packages) return `${desktop}/node_modules is missing`
  if (!strict) return null
  const stale = Object.entries(lock?.packages ?? {}).filter(([path, entry]) => {
    if (!path || entry.link) return false
    const present = installed.packages[path]
    return present ? present.version !== entry.version : !entry.optional && !entry.devOptional
  })
  return stale.length ? `${desktop}/node_modules does not match package-lock.json (${stale.length} package(s), e.g. ${stale[0][0].replace(/^.*node_modules\//, '')})` : null
}

const readJson = (path) => { try { return JSON.parse(readFileSync(path, 'utf8')) } catch { return null } }
const isAlive = (pid) => { try { process.kill(pid, 0); return true } catch (error) { return error.code === 'EPERM' } }

/**
 * One validate run at a time per checkout: runs share test-results/validate and
 * the .nuxt/.output/target files that generate and the native steps rewrite.
 * A lock whose process is gone, or older than any run can last, is taken over.
 * Returns the release function.
 */
export function acquireLock(path, { pid = process.pid, alive = isAlive, now = Date.now, maxAge = minutes(180) } = {}) {
  const held = holder => `another validate run${holder ? ` (pid ${holder.pid}, started ${holder.startedAt}, args: ${holder.args?.join(' ') || 'none'})` : ''} is using this checkout; wait for it to finish rather than starting a second one. If no run is active, delete ${relative(root, path)}`
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      writeFileSync(path, JSON.stringify({ pid, startedAt: new Date(now()).toISOString(), args: process.argv.slice(2) }), { flag: 'wx' })
      return () => { if (readJson(path)?.pid === pid) { try { unlinkSync(path) } catch {} } }
    } catch (error) {
      if (error.code !== 'EEXIST') throw error
      const holder = readJson(path)
      // An unreadable lock may be mid-write by a run that just started.
      if (!holder && now() - statSync(path, { throwIfNoEntry: false })?.mtimeMs < 10_000) throw new Error(held(null), { cause: error })
      const expired = holder && now() - Date.parse(holder.startedAt) > maxAge
      if (holder && alive(holder.pid) && !expired) throw new Error(held(holder), { cause: error })
      // Claim the stale lock by rename, so two runs replacing it cannot both win.
      const claim = `${path}.${pid}.stale`
      try { renameSync(path, claim) } catch (renameError) { if (renameError.code === 'ENOENT') continue; throw renameError }
      if (readJson(claim)?.pid !== holder?.pid) { renameSync(claim, path); throw new Error(held(readJson(path)), { cause: error }) }
      rmSync(claim, { force: true })
    }
  }
  throw new Error(`could not take the validate lock ${relative(root, path)}`)
}

/** Releases on exit and on Ctrl+C/termination (Node skips `exit` for default signal deaths), then re-raises the signal. */
function holdLock(path) {
  const release = acquireLock(path)
  process.once('exit', release)
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.once(signal, () => { release(); process.kill(process.pid, signal) })
  }
}

/** Cargo embeds the generated assets and the post steps serve them: neither can pass after generate fails. */
export function skipReason(step, results) {
  const generateFailed = results.some(result => result.id === 'generate' && result.status === 'failed')
  return generateFailed && ['cargo', 'post'].includes(step.lane) ? 'generate failed' : null
}

export function changedFiles({ base, staged, cwd = root, env = process.env }) {
  const git = (...args) => {
    const result = spawnSync('git', args, { cwd, env, encoding: 'utf8' })
    return result.status === 0 ? result.stdout : null
  }
  const paths = (...args) => (git(...args, '-z') ?? '').split('\0').filter(Boolean)
  if (staged) return { files: paths('diff', '--cached', '--name-only', '--diff-filter=ACMR'), base: 'index' }
  if (base && !git('rev-parse', '--verify', '--quiet', `${base}^{commit}`)) throw new Error(`--base ${base} is not a commit`)
  const reference = base ?? git('symbolic-ref', '--short', 'refs/remotes/origin/HEAD')?.trim() ?? 'main'
  const mergeBase = git('merge-base', 'HEAD', reference)?.trim()
  // Without a merge base the branch's commits are unknown: check everything rather than nothing.
  if (!mergeBase) return { files: [], base: `${reference} (no merge base)`, all: true }
  const files = new Set([
    ...paths('diff', '--name-only', mergeBase),
    ...paths('diff', '--name-only', 'HEAD'),
    ...paths('ls-files', '--others', '--exclude-standard'),
  ])
  return { files: [...files].sort(), base: `${reference}@${mergeBase.slice(0, 8)}` }
}

function argument(name) {
  const index = process.argv.indexOf(name)
  return index > 0 ? process.argv[index + 1] : undefined
}

async function main() {
  const flag = name => process.argv.includes(name)
  const options = { all: flag('--all'), full: flag('--full'), staged: flag('--staged'), fix: flag('--fix') }
  if (options.staged && options.fix) throw new Error('--staged only checks; run --fix without --staged')
  const changes = options.all ? { files: [], base: 'all', all: true } : changedFiles({ base: argument('--base'), staged: options.staged })
  const { files, base } = changes
  if (changes.all && !options.all) console.log(`validate: warning: ${base}; checking all areas (pass --base <ref> to scope)`)
  options.all ||= Boolean(changes.all)
  const scriptTests = readdirSync(resolve(root, 'scripts')).filter(name => name.endsWith('.test.mjs')).sort().map(name => `scripts/${name}`)
  const steps = plan({ ...options, files, scriptTests, assetsExist: existsSync(resolve(root, desktop, '.output/public/index.html')) })
  const scope = options.all ? 'all areas' : Object.entries(classify(files)).filter(([, on]) => on).map(([name]) => name).join(', ') || 'no checked areas'
  console.log(`validate: ${options.staged ? 'staged' : options.full ? 'full' : 'quick'} · ${options.all ? 'all files' : `${files.length} changed file(s) vs ${base}`} → ${scope}`)
  if (!steps.length) { console.log('validate: nothing to check'); return }
  if (flag('--dry-run')) {
    for (const step of steps) console.log(`  [${step.lane}] ${step.id}: ${[step.command === process.execPath ? 'node' : step.command, ...step.args].join(' ')}`)
    return
  }
  if (steps.some(step => step.installs)) {
    const problem = installProblem(readJson(resolve(root, desktop, 'package-lock.json')), readJson(resolve(root, desktop, 'node_modules/.package-lock.json')), { strict: !options.staged })
    if (problem) throw new Error(`${problem}; run \`npm ci --prefix ${desktop}\` first`)
  }
  const logs = resolve(root, 'test-results/validate')
  await mkdir(logs, { recursive: true })
  if (!options.staged) holdLock(resolve(logs, '.lock'))
  const results = []
  const run = async (step) => {
    const started = Date.now()
    const skip = skipReason(step, results)
    if (skip) { results.push({ ...step, status: 'skipped', note: skip }); console.log(`  - ${step.id.padEnd(20)} skipped: ${skip}`); return }
    if (step.optional && spawnSync(step.optional, ['--version'], { stdio: 'ignore' }).error) {
      results.push({ ...step, status: 'skipped', note: `${step.optional} not installed` }); console.log(`  - ${step.id.padEnd(20)} skipped: ${step.optional} not installed`); return
    }
    let output = ''
    const append = (bytes) => { output += bytes.toString() }
    let status = 'passed'
    try { await runProcess(step.command, step.args, { cwd: resolve(root, step.cwd ?? '.'), label: step.id, capture: true, timeout: step.timeout ?? minutes(15), onStdout: append, onStderr: append }) } catch (error) { status = 'failed'; output += `\n${error.message}\n` }
    const log = resolve(logs, `${step.id}.log`)
    await writeFile(log, output)
    const seconds = ((Date.now() - started) / 1000).toFixed(1)
    results.push({ ...step, status, output, log })
    console.log(`  ${status === 'passed' ? '✓' : '✗'} ${step.id.padEnd(20)} ${seconds.padStart(6)}s${status === 'failed' ? `  → ${relative(root, log)}` : ''}`)
  }
  for (const step of steps.filter(step => step.lane === 'pre')) await run(step)
  await Promise.all(['node', 'cargo'].map(async (lane) => { for (const step of steps.filter(step => step.lane === lane)) await run(step) }))
  for (const step of steps.filter(step => step.lane === 'post')) await run(step)
  const failed = results.filter(result => result.status === 'failed')
  for (const result of failed) {
    const tail = result.output.trimEnd().split('\n').slice(-40).join('\n')
    console.log(`\n── ${result.id} (last 40 lines; full log ${relative(root, result.log)}) ──\n${tail}`)
  }
  if (failed.length) {
    const formatting = failed.some(result => ['eslint', 'rustfmt'].includes(result.id))
    console.log(`\nvalidate: ${failed.length} failed (${failed.map(result => result.id).join(', ')})${formatting ? '. Formatting/lint: run `node scripts/validate.mjs --fix`' : ''}`)
    process.exitCode = 1
  } else console.log(`validate: all ${results.filter(result => result.status === 'passed').length} checks passed`)
}

if (process.argv[1] && realpathSync(resolve(process.argv[1])) === realpathSync(fileURLToPath(import.meta.url))) {
  main().catch((error) => { console.error(`validate: ${error.message}`); process.exitCode = 1 })
}
