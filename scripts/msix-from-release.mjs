import { promises as fs } from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { buildWindowsMsix } from './build-windows-msix.mjs';

const [tag, directory] = process.argv.slice(2);
if (process.platform !== 'win32' || !/^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(tag ?? '') || !directory) {
  throw new Error('Usage on Windows: msix-from-release.mjs TAG NEW_WORK_DIRECTORY');
}
const repository = process.env.GH_REPO || 'RunTheBot/trackpad-cad';
const work = path.resolve(directory);
await fs.mkdir(path.dirname(work), { recursive: true });
await fs.mkdir(work); // Refuse stale payloads or archives from an earlier attempt.
const downloads = path.join(work, 'downloads');
await fs.mkdir(downloads);
const base = `trackpad-cad-${tag}-windows-x64`;
const filename = `${base}.zip`;
execFileSync('gh', ['release', 'download', tag, '--repo', repository, '--pattern', filename,
  '--pattern', 'SHA256SUMS.txt', '--dir', downloads], { stdio: 'inherit' });
const sums = await fs.readFile(path.join(downloads, 'SHA256SUMS.txt'), 'utf8');
const expected = sums.split(/\r?\n/).find(line => line.endsWith(`  ${filename}`))?.split(/\s+/)[0];
const archive = path.join(downloads, filename);
const actual = crypto.createHash('sha256').update(await fs.readFile(archive)).digest('hex');
if (!/^[a-f0-9]{64}$/.test(expected ?? '') || actual !== expected) throw new Error('Published Windows ZIP checksum mismatch.');
const extracted = path.join(work, 'payload');
await fs.mkdir(extracted);
execFileSync(path.join(process.env.SystemRoot, 'System32/tar.exe'), ['-xf', archive, '-C', extracted], { stdio: 'inherit' });
const payload = path.join(extracted, base);
const provenance = await fs.readFile(path.join(payload, 'VERSION.txt'), 'utf8');
const source = execFileSync('gh', ['api', `repos/${repository}/commits/${encodeURIComponent(tag)}`, '--jq', '.sha'], { encoding: 'utf8' }).trim();
if (!/^[a-f0-9]{40}$/.test(source) || !provenance.split(/\r?\n/).includes(`Commit: ${source}`)) {
  throw new Error('Published ZIP source commit does not match the release tag.');
}
await buildWindowsMsix(tag, payload, path.join(work, 'output'), { requireSigned: true });
console.log(`Verified release source: ${source}`);
