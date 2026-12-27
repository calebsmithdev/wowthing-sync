import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile, readdir } from 'node:fs/promises'
import { createRequire } from 'node:module'
import { fileURLToPath } from 'node:url'
import { requireSuccess } from './ci-gate.mjs'
const require = createRequire(fileURLToPath(new URL('../apps/desktop/package.json', import.meta.url)))
const { parse } = require('yaml')
const directory = new URL('../.github/workflows/', import.meta.url)
async function workflow(name) { return parse(await readFile(new URL(name, directory), 'utf8')) }
test('Playwright caches isolate runner images, architectures and locked browser revisions', async () => {
  const native = (await workflow('desktop-checks.yml')).jobs.native
  const caches = native.steps.filter(step => step.uses?.split('@')[0] === 'actions/cache')
    .filter(step => step.with.path.split('\n').some(path => path.endsWith('/ms-playwright')))
  assert.equal(caches.length, 1)
  const inputs = caches[0].with
  assert.equal(inputs['restore-keys'], undefined, 'browser cache must not fall back across architectures')
  assert.ok([undefined, false, 'false'].includes(inputs.enableCrossOsArchive))
  const key = (image, os, arch, lock) => inputs.key.replace(/\$\{\{\s*(.*?)\s*\}\}/g, (_, expression) => {
    const values = {
      'matrix.os': image,
      'runner.os': os,
      'runner.arch': arch,
      'hashFiles(\'apps/desktop/package-lock.json\')': lock,
    }
    assert.ok(Object.hasOwn(values, expression), `unsupported cache expression: ${expression}`)
    return values[expression]
  })
  const images = native.strategy.matrix.os.map((image) => {
    const os = image.startsWith('macos-') ? 'macOS' : image.startsWith('windows-') ? 'Windows' : 'Linux'
    assert.notEqual(key(image, os, 'ARM64', 'lock-a'), key(image, os, 'X64', 'lock-a'))
    assert.notEqual(key(image, os, 'X64', 'lock-a'), key(image, os, 'X64', 'lock-b'))
    return key(image, os, 'X64', 'lock-a')
  })
  assert.equal(new Set(images).size, native.strategy.matrix.os.length, 'runner image caches must remain distinct even at the same architecture')
})
test('workflow DAG, real runner matrix and required-job topology are enforced', async () => {
  for (const name of await readdir(directory)) {
    if (!/\.ya?ml$/.test(name)) continue
    const document = await workflow(name)
    for (const [id, job] of Object.entries(document.jobs)) {
      const needs = typeof job.needs === 'string' ? [job.needs] : job.needs ?? []
      for (const dependency of needs) assert.ok(Object.hasOwn(document.jobs, dependency), `${name}/${id} has missing dependency ${dependency}`)
    }
  }
  const pr = await workflow('rust-tests.yml')
  assert.ok(Object.hasOwn(pr.on, 'pull_request')); assert.ok(Object.hasOwn(pr.on, 'merge_group'))
  assert.equal(pr.on.pull_request?.paths, undefined)
  assert.equal(pr.jobs.required.name, 'Required Desktop CI')
  assert.equal(pr.jobs.required.if, 'always()')
  assert.equal(pr.jobs.required.needs, 'checks')
  assert.equal(pr.jobs.checks.uses, './.github/workflows/desktop-checks.yml')
  const reusable = await workflow('desktop-checks.yml')
  assert.deepEqual(reusable.jobs.native.strategy.matrix.os, ['macos-15', 'macos-15-intel', 'windows-2022', 'ubuntu-22.04'])
  assert.deepEqual(reusable.jobs.complete.needs, ['frontend', 'quality', 'native', 'audit'])
  const { frontend, quality, native, audit, complete } = reusable.jobs
  for (const job of [frontend, quality, audit]) assert.equal(job.needs, undefined)
  assert.equal(native.needs, 'frontend')
  assert.ok(frontend.steps.some(step => step.run?.includes('frontend-assets 300')))
  assert.ok(frontend.steps.some(step => step.with?.name === 'frontend-assets-${{ inputs.tier }}'))
  for (const task of ['lint', 'typecheck', 'frontend-unit', 'rust-format', 'script-contracts']) {
    assert.ok(quality.steps.some(step => step.run?.includes(`ci-run.mjs ${task} `)), task)
  }
  assert.match(complete.steps.at(-1).run, /ci-gate.mjs frontend quality native .*inputs.tier != 'pr' && 'audit'/)
  assert.equal(reusable.jobs.complete.if, 'always()')
  const release = await workflow('release.yml')
  const linux = release.jobs.build.strategy.matrix.include.find(entry => entry.target === 'x86_64-unknown-linux-gnu')
  assert.equal(linux.os, 'ubuntu-22.04', 'shipping libraries must be built against glibc 2.35')
  assert.equal(linux.key, 'linux-x86_64', 'Tauri updater platform keys must stay stable')
  const setup = parse(await readFile(new URL('../.github/actions/setup-desktop/action.yml', import.meta.url), 'utf8'))
  const prerequisites = setup.runs.steps.find(step => step.name === 'Linux native and packaging prerequisites')
  assert.match(prerequisites.run, /\blibfuse2\b/)
  assert.doesNotMatch(prerequisites.run, /\blibfuse2t64\b/)
  const rustCache = setup.runs.steps.find(step => step.uses?.startsWith('swatinem/rust-cache@'))
  assert.equal(rustCache.with['prefix-key'], '${{ runner.os == \'Linux\' && \'desktop-ubuntu22-v1\' || \'v0-rust\' }}')
  const appimageAudit = release.jobs.build.steps.find(step => step.run?.includes('node scripts/appimage-check.mjs'))
  assert.equal(appimageAudit.if, 'runner.os == \'Linux\'')
  assert.equal(appimageAudit.env.ARTIFACT_PATHS, '${{ steps.tauri.outputs.artifactPaths }}')
  const steps = release.jobs.build.steps
  assert.ok(steps.indexOf(appimageAudit) > steps.findIndex(step => step.id === 'tauri'))
  assert.ok(steps.indexOf(appimageAudit) < steps.findIndex(step => step.run?.includes('release-metadata.mjs stage')))
  const buildAction = release.jobs.build.steps.find(step => step.id === 'tauri')
  assert.equal(buildAction.with.tauriScript, 'node ../../scripts/release-tauri.mjs')
  assert.equal(release.jobs.checks.uses, pr.jobs.checks.uses)
  assert.ok(release.jobs.build.needs.includes('checks'))
  assert.ok(release.jobs['draft-release'].needs.includes('checks'))
  const nightly = await workflow('nightly.yml')
  assert.equal(nightly.jobs.checks.uses, pr.jobs.checks.uses)
  // Every declared common dependency must be required by the executable gate.
  const needs = Object.fromEntries(reusable.jobs.complete.needs.map(id => [id, { result: 'success' }]))
  requireSuccess(needs, reusable.jobs.complete.needs)
  for (const id of reusable.jobs.complete.needs) assert.throws(() => requireSuccess({ ...needs, [id]: { result: 'skipped' } }, reusable.jobs.complete.needs), new RegExp(id))
})
test('release signing jobs use the release environment and require main validation', async () => {
  const { jobs } = await workflow('release.yml')
  assert.equal(jobs.validate.steps.find(step => step.id === 'metadata')?.run, 'node scripts/release-metadata.mjs verify --require-main')
  const signingJobs = Object.entries(jobs).filter(([, job]) => /\bsecrets\s*(?:\.\s*|\[\s*')(?:TAURI_PRIVATE_KEY|APPLE_|WINDOWS_CERTIFICATE)/i.test(JSON.stringify(job)))
  assert.ok(signingJobs.some(([id]) => id === 'build'))
  for (const [id, job] of signingJobs) {
    assert.equal(job.environment, 'release', `${id} must use the release environment`)
    assert.ok([job.needs].flat().includes('validate'), `${id} must require release validation`)
  }
})
test('release-triggered Pages deploys build the site from the default branch', async () => {
  const pages = await workflow('static-pages.yml')
  assert.ok(Object.hasOwn(pages.on, 'release'))
  const build = pages.jobs.build
  const checkout = build.steps.find(step => step.uses?.split('@')[0] === 'actions/checkout')
  const ref = checkout?.with?.ref?.replace(/\s+/g, ' ')
  assert.equal(ref, '${{ github.event_name == \'release\' && github.event.repository.default_branch || \'\' }}', 'a release event must not rebuild the site from the tag commit')
  assert.equal(build.env.WOWTHING_RELEASE_TAG, '${{ github.event.release.tag_name }}', 'download data must stay pinned to the published release')
  assert.deepEqual(pages.jobs.deploy.needs, 'build')
})
test('every script contract test runs in a CI tier', async () => {
  const reusable = await workflow('desktop-checks.yml')
  const commands = Object.values(reusable.jobs).flatMap(job => job.steps ?? []).map(step => step.run ?? '').join('\n')
  const tests = (await readdir(new URL('./', import.meta.url))).filter(name => name.endsWith('.test.mjs'))
  for (const name of tests) assert.match(commands, new RegExp(`scripts/${name.replaceAll('.', '\\.')}\\b`), `${name} is not run by desktop-checks.yml`)
})

test('native lanes retain PR packages and run each extended updater exactly once', async () => {
  const { native } = (await workflow('desktop-checks.yml')).jobs
  const { matrix } = native.strategy
  assert.equal(native.strategy['fail-fast'], false)
  assert.equal(matrix.lane, '${{ fromJSON(inputs.tier == \'pr\' && \'["checks","packages"]\' || \'["checks","packages","updater"]\') }}')
  assert.deepEqual(matrix.exclude, [{ os: 'macos-15', lane: 'updater' }])

  const commands = command => native.steps.filter(step => step.run?.includes(command))
  const conditions = command => commands(command).map(step => step.if)
  for (const command of ['native-clippy', 'native-unit-worker', 'signature-contract', 'browser-install', 'browser-smoke']) {
    assert.deepEqual(conditions(command), ['matrix.lane == \'checks\''])
  }
  for (const command of ['fast-native', 'worker-native-ui', 'unsigned-packages']) {
    const lane = command === 'unsigned-packages' ? 'packages' : 'checks'
    assert.deepEqual(conditions(command), ['!=', '=='].map(op => `matrix.lane == '${lane}' && runner.os ${op} 'Linux'`))
  }
  for (const step of commands('unsigned-packages')) assert.match(step.run, /inputs.tier != 'pr' && '--release'/)
  assert.deepEqual(conditions('updater-install.mjs'), [
    '(matrix.lane == \'updater\' || (matrix.os == \'macos-15\' && matrix.lane == \'packages\')) && inputs.tier != \'pr\' && runner.os != \'Linux\'',
    'matrix.lane == \'updater\' && inputs.tier != \'pr\' && runner.os == \'Linux\'',
  ])
  const upload = native.steps.find(step => step.uses?.startsWith('actions/upload-artifact@'))
  assert.equal(upload.if, 'always()')
  assert.equal(upload.with.name, 'diagnostics-${{ inputs.tier }}-${{ matrix.os }}-${{ matrix.lane }}')
  const setup = native.steps.find(step => step.uses === './.github/actions/setup-desktop')
  assert.match(setup.with['rust-cache-group'], /\(matrix.lane == 'checks' \|\| inputs.tier == 'pr'\) && 'native' \|\| 'native-release'/)
  assert.match(setup.with['save-rust-cache'], /matrix.lane == 'checks' \|\| \(matrix.lane == 'packages' && inputs.tier != 'pr'\)/)
})
