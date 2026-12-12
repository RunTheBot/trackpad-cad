import path from 'node:path';
import { execFileSync } from 'node:child_process';

export function createWindowsZip(directory, base) {
  if (process.platform !== 'win32' || !process.env.SystemRoot) {
    throw new Error('Windows ZIP packaging requires Windows and SystemRoot.');
  }
  // Git Bash puts GNU tar first on PATH. It treats drive letters as remote hosts
  // and cannot produce ZIP files. Windows ships ZIP-capable bsdtar instead.
  const tar = path.join(process.env.SystemRoot, 'System32', 'tar.exe');
  execFileSync(tar, ['-a', '-cf', `${base}.zip`, base], {
    cwd: directory,
    stdio: 'inherit',
  });
}
