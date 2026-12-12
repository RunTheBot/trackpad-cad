import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { createWindowsZip } from '../scripts/windows-archive.mjs';

test('Windows packaging creates an extractable ZIP with drive letters and spaces', {
  skip: process.platform !== 'win32',
}, t => {
  const parent = fs.realpathSync(os.tmpdir());
  const root = fs.mkdtempSync(path.join(parent, 'trackpad-cad-archive-'));
  t.after(() => {
    assert.equal(path.dirname(fs.realpathSync(root)), parent);
    fs.rmSync(root, { recursive: true, force: true });
  });
  const directory = path.join(root, 'release output');
  const base = 'TrackPad CAD package';
  fs.mkdirSync(path.join(directory, base), { recursive: true });
  fs.writeFileSync(path.join(directory, base, 'VERSION.txt'), 'TrackPad CAD 2.1.0\n');
  fs.writeFileSync(path.join(directory, base, 'binary.bin'), Buffer.from([0, 1, 128, 255]));

  // An empty PATH proves this does not fall back to a shell's tar installation.
  const savedPath = process.env.PATH;
  try {
    process.env.PATH = '';
    createWindowsZip(directory, base);
  } finally {
    if (savedPath === undefined) delete process.env.PATH;
    else process.env.PATH = savedPath;
  }

  const archive = path.join(directory, `${base}.zip`);
  assert.equal(fs.readFileSync(archive).readUInt32LE(0), 0x04034b50);
  const extracted = path.join(root, 'extracted');
  fs.mkdirSync(extracted);
  execFileSync(path.join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-xf', archive, '-C', extracted]);
  assert.equal(fs.readFileSync(path.join(extracted, base, 'VERSION.txt'), 'utf8'), 'TrackPad CAD 2.1.0\n');
  assert.deepEqual(fs.readFileSync(path.join(extracted, base, 'binary.bin')), Buffer.from([0, 1, 128, 255]));
});
