import test from 'node:test'
import assert from 'node:assert/strict'
import { link, rename, mkdtemp, writeFile, readFile, readdir, mkdir, rm, cp } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { clearBundleOutputs, bundleOutputs, verifyBinary, verifyPackageBinary, expectedPackageIdentity, extractPackage } from './package-check.mjs'
import { marker } from './native-integration.mjs'
function fixture(architecture = process.arch, text = '') {
  const bytes = Buffer.alloc(256)
  if (process.platform === 'darwin') { bytes.writeUInt32LE(0xfeedfacf); bytes.writeUInt32LE(architecture === 'arm64' ? 0x100000c : 0x1000007, 4) } else if (process.platform === 'win32') { bytes.writeUInt32LE(64, 0x3c); bytes.write('PE\0\0', 64); bytes.writeUInt16LE(architecture === 'x64' ? 0x8664 : 0x14c, 68) } else { bytes.write('\x7fELF'); bytes[4] = 2; bytes.writeUInt16LE(architecture === 'x64' ? 62 : 183, 18) }
  bytes.write(text, 128)
  return bytes
}
test('artifact audit rejects automation contamination, missing harness identity and wrong architecture', async () => {
  const temporary = await mkdtemp(join(tmpdir(), 'package-audit-'))
  const path = join(temporary, 'binary')
  try {
    await writeFile(path, fixture())
    assert.equal((await verifyBinary(path, false)).architecture, process.arch)
    await assert.rejects(verifyBinary(path, true), /harness identity/)
    for (const markerText of [marker, 'NATIVE_SMOKE', 'WOWTHING_OS_CI_V1', 'WOWTHING_UPDATER_CI_V1']) {
      await writeFile(path, fixture(process.arch, markerText))
      await assert.rejects(verifyBinary(path, false), /harness/)
    }
    await writeFile(path, fixture(process.arch, marker))
    await verifyBinary(path, true)
    await writeFile(path, fixture(process.arch === 'arm64' ? 'x64' : 'arm64'))
    await assert.rejects(verifyBinary(path, false), /architecture mismatch/)
  } finally { await rm(temporary, { recursive: true, force: true }) }
})
test('RPM extraction verifies package digests and rejects corrupt or truncated payloads', { skip: process.platform !== 'linux' }, async () => {
  const temporary = await mkdtemp(join(tmpdir(), 'rpm-extraction-'))
  try {
    const fixture = new URL('./fixtures/rpm-rs-0.16.rpm', import.meta.url)
    const artifact = join(temporary, 'RPM Unicode 雪 with spaces.rpm')
    const extracted = join(temporary, 'extracted'); await mkdir(extracted)
    await cp(fixture, artifact)
    await extractPackage(artifact, extracted)
    assert.equal(await readFile(join(extracted, 'usr/share/wowthing-ci-rpm-fixture/Unicode 雪 with spaces.txt'), 'utf8'), 'synthetic package fixture\n')
    const bytes = await readFile(fixture)
    // Alter only the gzip CRC: libarchive can extract this, but RPM's compressed
    // payload digest must reject it before any extraction takes place.
    const corrupt = Buffer.from(bytes); corrupt[bytes.length - 6] ^= 1
    const failures = [corrupt, bytes.subarray(0, bytes.length - 30)]
    for (const [index, invalid] of failures.entries()) {
      const target = join(temporary, `invalid-${index}`); await mkdir(target)
      await writeFile(artifact, invalid)
      await assert.rejects(extractPackage(artifact, target), error => error.report?.passed === false && /failed with exit/.test(error.message))
      assert.deepEqual(await readdir(target), [])
    }
  } finally { await rm(temporary, { recursive: true, force: true }) }
})
test('package audit requires the exact first bundle token patch and every remaining byte', async () => {
  const temporary = await mkdtemp(join(tmpdir(), 'package-patch-audit-'))
  const source = join(temporary, 'built')
  const extracted = join(temporary, 'extracted')
  try {
    const original = fixture()
    original.write('__TAURI_BUNDLE_TYPE_VAR_UNK', 200)
    await writeFile(source, original)
    for (const [target, variant] of [['deb', 'DEB'], ['rpm', 'RPM'], ['nsis', 'NSS']]) {
      const bundled = Buffer.from(original)
      bundled.write(`__TAURI_BUNDLE_TYPE_VAR_${variant}`, 200)
      await writeFile(extracted, bundled)
      const report = await verifyPackageBinary(extracted, source, false, target)
      assert.deepEqual(await expectedPackageIdentity(source, false, target), { sourceSha256: report.sourceSha256, expectedSha256: report.sha256, bundleTarget: target })
      assert.equal(report.sha256, report.expectedSha256)
      assert.notEqual(report.sha256, report.sourceSha256)
      await assert.rejects(verifyPackageBinary(extracted, source, false, target === 'deb' ? 'rpm' : 'deb'), /differs from expected/)
      bundled[250] ^= 1
      await writeFile(extracted, bundled)
      await assert.rejects(verifyPackageBinary(extracted, source, false, target), /differs from expected/)
      await writeFile(extracted, original)
      await assert.rejects(verifyPackageBinary(extracted, source, false, target), /differs from expected/)
    }
    await writeFile(source, fixture())
    await writeFile(extracted, fixture())
    await assert.rejects(verifyPackageBinary(extracted, source, false, 'deb'), /missing original Tauri bundle type token/)
    await assert.rejects(verifyPackageBinary(extracted, source, false, 'unknown'), /unsupported bundle type comparison/)
    await assert.rejects(verifyPackageBinary(extracted, source, false, 'toString'), /unsupported bundle type comparison/)
    for (const target of ['app', 'appimage']) {
      const report = await verifyPackageBinary(extracted, source, false, target)
      assert.equal(report.sha256, report.sourceSha256)
      const corrupted = fixture()
      corrupted[250] ^= 1
      await writeFile(extracted, corrupted)
      await assert.rejects(verifyPackageBinary(extracted, source, false, target), /differs from expected/)
      await writeFile(extracted, fixture())
    }
    // The upstream bundler selects the first token even if another remains.
    const repeated = fixture()
    repeated.write('__TAURI_BUNDLE_TYPE_VAR_UNK', 160)
    repeated.write('__TAURI_BUNDLE_TYPE_VAR_UNK', 200)
    await writeFile(source, repeated)
    repeated.write('__TAURI_BUNDLE_TYPE_VAR_DEB', 160)
    await writeFile(extracted, repeated)
    await verifyPackageBinary(extracted, source, false, 'deb')
    repeated.write('__TAURI_BUNDLE_TYPE_VAR_DEB', 200)
    await writeFile(extracted, repeated)
    await assert.rejects(verifyPackageBinary(extracted, source, false, 'deb'), /differs from expected/)
  } finally { await rm(temporary, { recursive: true, force: true }) }
})
test('updater candidate hash is derived before installation from an audited NSIS harness source', async () => {
  const temporary = await mkdtemp(join(tmpdir(), 'updater-candidate-audit-'))
  const source = join(temporary, 'candidate.exe')
  try {
    const bytes = fixture(process.arch, marker)
    bytes.write('__TAURI_BUNDLE_TYPE_VAR_UNK', 200)
    await writeFile(source, bytes)
    const candidate = await expectedPackageIdentity(source, true, 'nsis')
    assert.notEqual(candidate.sourceSha256, candidate.expectedSha256)
    // No installed/extracted executable exists when the updater derives its proof.
    const installed = join(temporary, 'installed.exe')
    bytes.write('__TAURI_BUNDLE_TYPE_VAR_NSS', 200)
    await writeFile(installed, bytes)
    assert.equal((await verifyBinary(installed, true)).sha256, candidate.expectedSha256)
    await writeFile(source, fixture())
    await assert.rejects(expectedPackageIdentity(source, true, 'nsis'), /harness identity/)
    await writeFile(source, fixture(process.arch === 'arm64' ? 'x64' : 'arm64', marker))
    await assert.rejects(expectedPackageIdentity(source, true, 'nsis'), /architecture mismatch/)
  } finally { await rm(temporary, { recursive: true, force: true }) }
})
test('bundle outputs skip the bundler tools directory', async () => {
  const temporary = await mkdtemp(join(tmpdir(), 'package-outputs-'))
  try {
    await mkdir(join(temporary, 'appimage/tools'), { recursive: true })
    await writeFile(join(temporary, 'appimage/Wowthing Sync_1.1.3_amd64.AppImage'), '')
    await writeFile(join(temporary, 'appimage/Wowthing Sync_1.1.3_amd64.AppImage.sig'), '')
    for (const tool of ['linuxdeploy-x86_64.AppImage', 'linuxdeploy-plugin-appimage-x86_64.AppImage', 'AppRun-x86_64']) await writeFile(join(temporary, 'appimage/tools', tool), '')
    assert.deepEqual((await bundleOutputs(temporary)).map(path => path.slice(temporary.length + 1)).sort(), [join('appimage', 'Wowthing Sync_1.1.3_amd64.AppImage'), join('appimage', 'Wowthing Sync_1.1.3_amd64.AppImage.sig')])
    assert.deepEqual((await bundleOutputs(join(temporary, 'appimage'))).filter(path => path.endsWith('.AppImage')).length, 1)
  } finally { await rm(temporary, { recursive: true, force: true }) }
})

test('AppImage packaging can rename a reused Cargo hard link before copying back to the kebab name', { skip: process.platform === 'win32' }, async (t) => {
  const directory = await mkdtemp(join(tmpdir(), 'appimage-hardlink-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  const cached = join(directory, 'cargo-deps-binary')
  const cargo = join(directory, 'wowthing-sync')
  const product = join(directory, 'Wowthing Sync')
  await writeFile(cached, fixture())
  await link(cached, product) // Previous RPM build.
  await clearBundleOutputs(directory, 'appimage', 'Wowthing Sync')
  await link(cached, cargo) // Cargo reuses the same binary.
  await rename(cargo, product)
  // POSIX rename is a no-op if both names still refer to the same inode.
  await assert.rejects(readFile(cargo), { code: 'ENOENT' })
  await cp(product, cargo)
  assert.deepEqual(await readFile(cargo), fixture())
  assert.deepEqual(await readFile(cached), fixture())
})
