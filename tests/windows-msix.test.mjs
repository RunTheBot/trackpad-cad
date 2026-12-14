import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { buildWindowsMsix, msixVersion, windowsSdkTool } from '../scripts/build-windows-msix.mjs';

test('MSIX versions preserve stable update ordering and reject ambiguous versions', () => {
  assert.equal(msixVersion('v2.1.0'), '2.1.0.0');
  assert.equal(msixVersion('v2.1.65535'), '2.1.65535.0');
  for (const tag of ['v2.1.0-rc.1', 'v2.1.65536', 'v0.1.0', 'v02.1.0', '2.1.0', '../v2.1.0']) {
    assert.throws(() => msixVersion(tag), /MSIX requires/);
  }
});

test('Windows SDK validates and round-trips the MSIX payload with spaces in paths', {
  skip: process.platform !== 'win32',
}, async t => {
  const parent = await fs.realpath(os.tmpdir());
  const root = await fs.mkdtemp(path.join(parent, 'trackpad-cad-msix-test-'));
  t.after(async () => {
    assert.equal(path.dirname(await fs.realpath(root)), parent);
    await fs.rm(root, { recursive: true, force: true });
  });
  // Tests never use release credentials or register a package on the host.
  const saved = process.env.MSIX_CERTIFICATE_BASE64;
  delete process.env.MSIX_CERTIFICATE_BASE64;
  t.after(() => {
    if (saved === undefined) delete process.env.MSIX_CERTIFICATE_BASE64;
    else process.env.MSIX_CERTIFICATE_BASE64 = saved;
  });
  const payload = path.join(root, 'input package');
  const output = path.join(root, 'release output');
  await fs.mkdir(path.join(payload, 'extension'), { recursive: true });
  await fs.copyFile(path.join(process.env.SystemRoot, 'System32/where.exe'), path.join(payload, 'trackpad-cad.exe'));
  const files = {
    'VERSION.txt': 'TrackPad CAD 2.1.0\nCommit: test\nPlatform: windows-x64\n',
    'extension/manifest.json': '{"manifest_version":3}',
    'README.md': 'Test readme', 'THIRD_PARTY.md': 'Test notices',
  };
  for (const [name, text] of Object.entries(files)) await fs.writeFile(path.join(payload, name), text);
  await assert.rejects(buildWindowsMsix('v2.1.0', payload, output, { requireSigned: true }), /required for release signing/);
  await assert.rejects(buildWindowsMsix('v2.2.0', payload, output), /does not match/);
  const installer = await buildWindowsMsix('v2.1.0', payload, output);
  await assert.rejects(buildWindowsMsix('v2.1.0', payload, output), /already exists/);
  const unpacked = path.join(root, 'unpacked');
  execFileSync(await windowsSdkTool('makeappx'), ['unpack', '/p', installer, '/d', unpacked], { stdio: 'inherit' });
  for (const [name, text] of Object.entries(files)) assert.equal(await fs.readFile(path.join(unpacked, name), 'utf8'), text);
  assert.deepEqual(await fs.readFile(path.join(unpacked, 'trackpad-cad.exe')), await fs.readFile(path.join(payload, 'trackpad-cad.exe')));
  const manifest = await fs.readFile(path.join(unpacked, 'AppxManifest.xml'), 'utf8');
  assert.match(manifest, /Version="2.1.0.0"/);
  assert.match(manifest, /EntryPoint="Windows.FullTrustApplication"/);
  assert.match(manifest, /runFullTrust/);
  for (const [name, size] of [['StoreLogo', 50], ['Square44x44Logo', 44], ['Square150x150Logo', 150]]) {
    const png = await fs.readFile(path.join(unpacked, `Assets/${name}.png`));
    assert.equal(png.readUInt32BE(16), size);
    assert.equal(png.readUInt32BE(20), size);
  }
  await assert.rejects(fs.access(path.join(payload, 'AppxManifest.xml')), { code: 'ENOENT' });
  const checksums = path.join(root, 'SHA256SUMS.txt');
  execFileSync(process.execPath, [path.resolve('scripts/package-release.mjs'), 'checksums', output, checksums]);
  assert.match(await fs.readFile(checksums, 'utf8'), /^[a-f0-9]{64}  trackpad-cad-v2\.1\.0-windows-x64\.msix\n$/);
});
