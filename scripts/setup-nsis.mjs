import { promises as fs } from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';

// Official portable compiler; no global installation or administrative rights.
const version = '3.13';
const url = `https://downloads.sourceforge.net/project/nsis/NSIS%203/${version}/nsis-${version}.zip`;
const sha256 = 'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8';

async function download(address) {
  for (let redirects = 0; redirects < 8; redirects++) {
    if (new URL(address).protocol !== 'https:') throw new Error('NSIS downloads require HTTPS.');
    const response = await fetch(address, { redirect: 'manual' });
    if (response.status >= 300 && response.status < 400 && response.headers.has('location')) {
      const next = new URL(response.headers.get('location'), address);
      // Some mirrors advertise HTTP; request their HTTPS endpoint instead.
      if (next.protocol === 'http:') next.protocol = 'https:';
      address = next.href;
      continue;
    }
    if (!response.ok) throw new Error(`NSIS download failed: HTTP ${response.status}`);
    return Buffer.from(await response.arrayBuffer());
  }
  throw new Error('Too many NSIS download redirects.');
}

export async function setupNsis(directory) {
  if (process.platform !== 'win32') throw new Error('The portable NSIS compiler requires Windows.');
  const root = path.resolve(directory);
  const archive = path.join(root, `nsis-${version}.zip`);
  let bytes;
  try { bytes = await fs.readFile(archive); } catch {}
  if (!bytes || crypto.createHash('sha256').update(bytes).digest('hex') !== sha256) {
    let address = url;
    for (let attempt = 0; attempt < 3; attempt++) {
      bytes = await download(address);
      if (bytes.subarray(0, 4).equals(Buffer.from('504b0304', 'hex'))) break;
      // SourceForge sometimes returns its landing page instead of the archive.
      const link = bytes.toString('utf8').match(/https:\/\/downloads\.sourceforge\.net\/project\/nsis\/NSIS%203\/3\.13\/nsis-3\.13\.zip\?[^"'<>\s]+/);
      if (!link) throw new Error('SourceForge did not return the NSIS archive or its official download link.');
      address = link[0].replaceAll('&amp;', '&');
    }
    if (crypto.createHash('sha256').update(bytes).digest('hex') !== sha256) throw new Error('NSIS compiler checksum mismatch.');
    await fs.mkdir(root, { recursive: true });
    await fs.writeFile(archive, bytes);
  }
  const compiler = path.join(root, `nsis-${version}`, 'makensis.exe');
  try { await fs.access(compiler); } catch {
    execFileSync(path.join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-xf', archive, '-C', root], { stdio: 'inherit' });
  }
  return compiler;
}
