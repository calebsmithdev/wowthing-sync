import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { acquireLock, changedFiles, classify, installProblem, plan, skipReason } from './validate.mjs'

const scriptTests = ['scripts/a.test.mjs', 'scripts/signature-check.test.mjs']
const ids = options => plan({ scriptTests, ...options }).map(step => step.id)

test('Git path lists preserve non-ASCII characters and whitespace', async () => {
  // Hooks can export GIT_DIR and GIT_INDEX_FILE for the real worktree.
  const env = { ...process.env }
  const localGitVars = execFileSync('git', ['rev-parse', '--local-env-vars'], { encoding: 'utf8' }).trim().split(/\r?\n/)
  for (const name of localGitVars) delete env[name]

  const cwd = await mkdtemp(join(tmpdir(), 'validate-git-'))
  const git = (...args) => execFileSync('git', args, { cwd, env, encoding: 'utf8' })
  const commit = message => git('-c', 'user.name=Validate Test', '-c', 'user.email=validate@example.invalid', '-c', 'commit.gpgsign=false', 'commit', '-qm', message)
  const write = (path, content = '') => {
    const file = join(cwd, path)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, content)
  }
  try {
    git('init', '-q')
    git('config', 'core.quotePath', 'true')
    git('config', 'core.hooksPath', '.git/hooks-disabled')

    const workingTree = 'docs/page with spaces.md'
    write(workingTree, 'original\n')
    git('add', '--', workingTree)
    commit('Base')
    const base = git('rev-parse', 'HEAD').trim()

    const unicode = 'apps/desktop/src/café.vue'
    write(unicode)
    git('add', '--', unicode)
    write(workingTree, 'changed\n')
    git('add', '--', workingTree)
    commit('Branch changes')
    assert.ok(ids({ files: changedFiles({ base, cwd, env }).files }).includes('vitest'))

    // Restoring the base contents makes this path visible only in the HEAD diff.
    write(workingTree, 'original\n')
    const staged = process.platform === 'win32' ? 'scripts/line break.mjs' : 'scripts/line\nbreak.mjs'
    const untracked = process.platform === 'win32' ? ' untracked name' : ' untracked name '
    write(staged)
    git('add', '--', staged)
    write(untracked)

    assert.deepEqual(changedFiles({ base, cwd, env }).files, [staged, unicode, untracked, workingTree].sort())
    const index = changedFiles({ staged: true, cwd, env })
    assert.deepEqual(index, { files: [staged], base: 'index' })
    assert.equal(plan({ staged: true, files: index.files })[0].args.at(-1), join('..', '..', staged))
  } finally { await rm(cwd, { recursive: true, force: true }) }
})

test('files are classified into validation areas', () => {
  assert.deepEqual(classify(['apps/desktop/src-tauri/src/lib.rs']), { rust: true, frontend: false, scripts: false, workflows: false, release: false })
  assert.equal(classify(['apps/desktop/src/pages/index.vue']).frontend, true)
  assert.equal(classify(['apps/desktop/src-tauri/tauri.conf.json']).frontend, false)
  assert.equal(classify(['apps/desktop/src-tauri/tauri.conf.json']).release, true)
  assert.equal(classify(['.cargo/config.toml']).rust, true)
  assert.equal(classify(['eslint.config.mjs']).scripts, true)
  assert.deepEqual(Object.values(classify(['README.md', 'docs/ci-validation.md'])), [false, false, false, false, false])
})

test('quick plans run only the checks the changed areas need', () => {
  assert.deepEqual(ids({ files: ['README.md'] }), [])
  assert.deepEqual(ids({ files: ['apps/desktop/src/app.vue'] }), ['eslint', 'generate', 'typecheck', 'vitest'])
  assert.deepEqual(ids({ files: ['apps/desktop/src-tauri/src/lib.rs'] }), ['rustfmt', 'clippy', 'clippy-integration', 'check-os-probe', 'cargo-test', 'signature-check'])
  assert.deepEqual(ids({ files: ['scripts/ci-gate.mjs'] }), ['eslint', 'script-tests', 'signature-check'])
  assert.deepEqual(ids({ files: ['.github/workflows/rust-tests.yml'] }), ['script-tests', 'actionlint'])
})

test('cargo-compiling script tests run in the cargo lane, not beside it', () => {
  const steps = plan({ files: ['scripts/ci-gate.mjs', 'src/lib.rs'], scriptTests })
  assert.ok(!steps.find(step => step.id === 'script-tests').args.includes('scripts/signature-check.test.mjs'))
  assert.equal(steps.find(step => step.id === 'signature-check').lane, 'cargo')
  assert.ok(steps.findIndex(step => step.id === 'signature-check') > steps.findIndex(step => step.id === 'cargo-test'))
})

test('cargo steps get generated frontend assets when they are missing or stale', () => {
  assert.ok(ids({ files: ['src/main.rs'], assetsExist: false }).includes('generate'))
  assert.ok(ids({ files: ['scripts/ci-gate.mjs'], assetsExist: false }).includes('generate'), 'signature-check compiles the app')
  assert.ok(!ids({ files: ['src/main.rs'], assetsExist: true }).includes('generate'))
  assert.ok(ids({ files: ['src/main.rs', 'apps/desktop/src/app.vue'] }).includes('generate'))
  assert.ok(!ids({ files: ['.github/workflows/x.yml'], assetsExist: false }).includes('generate'))
})

test('full plans add browser and native webview paths last; formatters and generate run first', () => {
  const steps = plan({ all: true, full: true, scriptTests: [] })
  const id = steps.map(step => step.id)
  for (const expected of ['browser-e2e', 'native-smoke', 'native-integration', 'generate', 'release-metadata', 'signature-check']) assert.ok(id.includes(expected), expected)
  assert.deepEqual(steps.filter(step => step.lane === 'pre').map(step => step.id), ['eslint', 'rustfmt', 'generate'])
  assert.deepEqual(steps.filter(step => step.lane === 'post').map(step => step.id), ['browser-e2e', 'native-smoke', 'native-integration'])
  assert.ok(steps.every(step => ['pre', 'node', 'cargo', 'post'].includes(step.lane)))
  assert.ok(!ids({ files: ['apps/desktop/src/app.vue'] }).includes('native-smoke'), 'native paths are --full only')
})

test('harness script changes exercise the flows they drive under --full', () => {
  for (const file of ['scripts/smoke-server.mjs', 'scripts/native-integration.mjs', 'scripts/process-runner.mjs']) {
    const id = ids({ files: [file], full: true })
    for (const expected of ['generate', 'browser-e2e', 'native-smoke', 'native-integration']) assert.ok(id.includes(expected), `${file} → ${expected}`)
  }
  assert.ok(!ids({ files: ['scripts/ci-gate.mjs'], full: true }).includes('native-smoke'))
})

test('fix mode rewrites with the same tools instead of checking', () => {
  const steps = plan({ files: ['src/lib.rs', 'scripts/x.mjs'], fix: true })
  assert.deepEqual(steps.find(step => step.id === 'rustfmt').args, ['fmt', '--all'])
  assert.ok(steps.find(step => step.id === 'eslint').args.includes('--fix'))
  assert.ok(plan({ files: ['src/lib.rs'] }).find(step => step.id === 'rustfmt').args.includes('--check'))
})

test('staged plans only lint/format the staged files', () => {
  const steps = plan({ staged: true, files: ['apps/desktop/src/app.vue', 'scripts/ci-run.mjs', 'apps/desktop/src-tauri/src/lib.rs', 'README.md', 'apps/desktop/src-tauri/build.rs'] })
  assert.deepEqual(steps.map(step => step.id), ['eslint', 'rustfmt'])
  assert.deepEqual(steps[0].args.slice(-2), ['src/app.vue', '../../scripts/ci-run.mjs'])
  assert.deepEqual(steps[1].args.slice(-2), ['apps/desktop/src-tauri/src/lib.rs', 'apps/desktop/src-tauri/build.rs'])
  assert.deepEqual(plan({ staged: true, files: ['docs/a.md'] }), [])
})

test('a missing or stale node_modules install is reported before any step runs', () => {
  const lock = { packages: { '': { name: 'desktop' }, 'node_modules/nuxt': { version: '4.7.0' }, 'node_modules/@esbuild/linux-x64': { version: '0.27.0', optional: true }, 'node_modules/local': { link: true } } }
  const installed = { packages: { 'node_modules/nuxt': { version: '4.7.0' } } }
  assert.equal(installProblem(lock, installed), null, 'uninstalled optional platform packages and links are fine')
  assert.match(installProblem(lock, null), /node_modules is missing/)
  assert.match(installProblem(lock, { packages: { 'node_modules/nuxt': { version: '4.6.4' } } }), /does not match package-lock\.json \(1 package\(s\), e\.g\. nuxt\)/)
  assert.match(installProblem(lock, { packages: {} }), /e\.g\. nuxt/, 'a required package that was never installed')
  assert.equal(installProblem(lock, { packages: {} }, { strict: false }), null, 'the pre-commit hook only needs an install')
  const steps = plan({ files: ['apps/desktop/src/app.vue', 'src/lib.rs'], scriptTests })
  assert.ok(steps.filter(step => step.installs).every(step => step.command !== 'cargo'))
  assert.deepEqual(steps.filter(step => step.installs).map(step => step.id), ['eslint', 'generate', 'typecheck', 'vitest'])
})

test('cargo and post steps are skipped once generate fails', () => {
  const failed = [{ id: 'generate', status: 'failed' }]
  assert.equal(skipReason({ id: 'clippy', lane: 'cargo' }, failed), 'generate failed')
  assert.equal(skipReason({ id: 'native-smoke', lane: 'post' }, failed), 'generate failed')
  assert.equal(skipReason({ id: 'typecheck', lane: 'node' }, failed), null)
  assert.equal(skipReason({ id: 'clippy', lane: 'cargo' }, [{ id: 'generate', status: 'passed' }]), null)
})

test('a second validate run is refused while the first is alive; a dead holder is replaced', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'validate-lock-'))
  const path = join(directory, '.lock')
  try {
    const release = acquireLock(path, { pid: 111 })
    assert.throws(() => acquireLock(path, { pid: 222, alive: pid => pid === 111 }), /another validate run \(pid 111/)
    const takeover = acquireLock(path, { pid: 333, alive: () => false })
    assert.equal(JSON.parse(readFileSync(path, 'utf8')).pid, 333)
    release()
    assert.ok(existsSync(path), 'a replaced holder cannot release the new lock')
    takeover()
    assert.ok(!existsSync(path))
    writeFileSync(path, '')
    assert.throws(() => acquireLock(path, { pid: 444, alive: () => false }), /another validate run is using/, 'an unreadable lock may be mid-write')
    assert.doesNotThrow(() => acquireLock(path, { pid: 444, alive: () => false, now: () => Date.now() + 60_000 }))
    assert.throws(() => acquireLock(path, { pid: 555, alive: () => true }), /delete test-results|delete .*\.lock/, 'the refusal says how to clear a leftover lock')
    assert.doesNotThrow(() => acquireLock(path, { pid: 555, alive: () => true, now: () => Date.now() + 4 * 3_600_000 }), 'a reused pid cannot hold an expired lock')
    assert.ok(!existsSync(`${path}.555.stale`), 'the claimed stale lock is removed')
  } finally { await rm(directory, { recursive: true, force: true }) }
})
