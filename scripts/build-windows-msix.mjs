import { promises as fs } from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';
import { execFileSync, spawnSync } from 'node:child_process';

const repository = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const xml = value => value.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');

export function msixVersion(tag) {
  const match = /^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.exec(tag);
  if (!match || match.slice(1).some(value => Number(value) > 65535) || Number(match[1]) === 0) {
    throw new Error('MSIX requires a stable vMAJOR.MINOR.PATCH tag, major > 0, and components <= 65535. Use a new stable tag for each update.');
  }
  return `${match.slice(1).join('.')}.0`;
}

export async function windowsSdkTool(name) {
  const override = process.env[`MSIX_${name.toUpperCase()}`];
  if (override) { await fs.access(override); return override; }
  const root = path.join(process.env['ProgramFiles(x86)'] || 'C:/Program Files (x86)', 'Windows Kits/10/bin');
  const versions = (await fs.readdir(root)).filter(version => /^10\.\d+\.\d+\.\d+$/.test(version))
    .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
  for (const version of versions) {
    const tool = path.join(root, version, 'x64', `${name}.exe`);
    try { await fs.access(tool); return tool; } catch { /* Try the next installed SDK. */ }
  }
  throw new Error(`Install the Windows SDK with ${name}.exe or set MSIX_${name.toUpperCase()}.`);
}

export async function buildWindowsMsix(tag, payloadDirectory, outputDirectory, { requireSigned = false } = {}) {
  if (process.platform !== 'win32') throw new Error('Build MSIX on Windows.');
  const version = msixVersion(tag);
  const certificate = process.env.MSIX_CERTIFICATE_BASE64;
  if (requireSigned && !certificate) throw new Error('MSIX_CERTIFICATE_BASE64 is required for release signing.');
  const publisher = process.env.MSIX_PUBLISHER || 'CN=RunTheBot';
  const payload = path.resolve(payloadDirectory);
  const provenance = await fs.readFile(path.join(payload, 'VERSION.txt'), 'utf8');
  const lines = provenance.split(/\r?\n/);
  if (lines[0] !== `TrackPad CAD ${tag.slice(1)}` || !lines.includes('Platform: windows-x64')) {
    throw new Error('MSIX payload does not match the Windows release version.');
  }
  for (const required of ['trackpad-cad.exe', 'extension/manifest.json', 'README.md', 'THIRD_PARTY.md']) {
    await fs.access(path.join(payload, required));
  }
  const makeappx = await windowsSdkTool('makeappx');
  const output = path.resolve(outputDirectory);
  await fs.mkdir(output, { recursive: true });
  const installer = path.join(output, `trackpad-cad-${tag}-windows-x64.msix`);
  try { await fs.access(installer); throw new Error(`Output already exists: ${installer}`); }
  catch (error) { if (error.code !== 'ENOENT') throw error; }
  const parent = await fs.realpath(os.tmpdir());
  const work = await fs.mkdtemp(path.join(parent, 'trackpad-cad-msix-'));
  try {
    const stage = path.join(work, 'package');
    await fs.cp(payload, stage, { recursive: true });
    await fs.cp(path.join(repository, 'assets/msix'), path.join(stage, 'Assets'), { recursive: true });
    const template = await fs.readFile(path.join(repository, 'installer/AppxManifest.xml'), 'utf8');
    await fs.writeFile(path.join(stage, 'AppxManifest.xml'), template
      .replaceAll('@VERSION@', version).replaceAll('@PUBLISHER@', xml(publisher)));
    execFileSync(makeappx, ['pack', '/d', stage, '/p', installer], { stdio: 'inherit' });
    if (certificate) {
      const pfx = path.join(work, 'signing.pfx');
      await fs.writeFile(pfx, Buffer.from(certificate, 'base64'));
      const signtool = await windowsSdkTool('signtool');
      // Do not let child_process errors echo arguments containing the password.
      const result = spawnSync(signtool, ['sign', '/fd', 'SHA256', '/f', pfx,
        '/p', process.env.MSIX_CERTIFICATE_PASSWORD || '', '/tr', 'http://timestamp.digicert.com',
        '/td', 'SHA256', installer], { stdio: 'inherit' });
      if (result.status !== 0) throw new Error('MSIX signing failed. Check the certificate, password and publisher subject.');
      execFileSync(signtool, ['verify', '/pa', installer], { stdio: 'inherit' });
    }
  } catch (error) {
    await fs.rm(installer, { force: true });
    throw error;
  } finally {
    // Remove only this invocation's temporary directory, including its private key copy.
    if (path.dirname(await fs.realpath(work)) !== parent) throw new Error('Unexpected MSIX staging path.');
    await fs.rm(work, { recursive: true, force: true });
  }
  console.log(`Built ${installer}${certificate ? ' (signed)' : ' (unsigned; sign before installing)'}`);
  return installer;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [tag, payload, output, mode] = process.argv.slice(2);
  if (!tag || !payload || !output || (mode && mode !== '--require-signed')) {
    throw new Error('Usage: build-windows-msix.mjs TAG PAYLOAD OUTPUT [--require-signed]');
  }
  await buildWindowsMsix(tag, payload, output, { requireSigned: mode === '--require-signed' });
}
