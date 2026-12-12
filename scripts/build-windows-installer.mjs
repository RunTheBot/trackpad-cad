import { promises as fs } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
import { setupNsis } from './setup-nsis.mjs';

const repository = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
function quote(value) { return value.replaceAll('$', '$$').replaceAll('"', '$\\"'); }

async function contents(root, relative = '') {
  const files = [], directories = [];
  for (const entry of await fs.readdir(path.join(root, relative), { withFileTypes: true })) {
    const name = path.join(relative, entry.name);
    if (entry.isDirectory()) {
      const nested = await contents(root, name);
      files.push(...nested.files);
      directories.push(name, ...nested.directories);
    } else if (entry.isFile()) files.push(name);
    else throw new Error(`Installer payload must contain only files and directories: ${name}`);
  }
  return { files, directories };
}

export async function buildWindowsInstaller(tag, payloadDirectory, outputDirectory, { test = false } = {}) {
  if (process.platform !== 'win32') throw new Error('Build the Windows installer on Windows.');
  if (!/^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(tag)) throw new Error('Invalid release tag.');
  const payload = path.resolve(payloadDirectory);
  const version = tag.slice(1);
  const provenance = await fs.readFile(path.join(payload, 'VERSION.txt'), 'utf8');
  if (!provenance.startsWith(`TrackPad CAD ${version}\n`) || !provenance.includes('Platform: windows-x64')) {
    throw new Error('Installer payload does not match the Windows release version.');
  }
  for (const required of ['trackpad-cad.exe', 'extension/manifest.json', 'README.md', 'THIRD_PARTY.md']) {
    await fs.access(path.join(payload, required));
  }
  const compiler = process.env.NSIS_MAKENSIS || await setupNsis(path.join(repository, '.tools/nsis'));
  const nsis = path.dirname(compiler);
  await fs.mkdir(path.join(payload, 'licenses/nsis'), { recursive: true });
  await fs.copyFile(path.join(nsis, 'COPYING'), path.join(payload, 'licenses/nsis/COPYING'));
  const output = path.resolve(outputDirectory);
  await fs.mkdir(output, { recursive: true });
  const include = path.join(output, `uninstall-${tag}${test ? '-test' : ''}.nsh`);
  const { files, directories } = await contents(payload);
  const lines = ['!macro RemoveInstalledFiles'];
  // Delete only installed files. Never recursively remove the install directory or preferences.
  for (const file of files.filter(file => file !== 'trackpad-cad.exe').sort()) {
    lines.push(`  Delete "$INSTDIR\\${quote(file)}"`);
  }
  for (const directory of directories.sort((a, b) => b.split(path.sep).length - a.split(path.sep).length)) {
    lines.push(`  RMDir "$INSTDIR\\${quote(directory)}"`);
  }
  lines.push('!macroend', '');
  await fs.writeFile(include, lines.join('\n'));
  const installer = path.join(output, `trackpad-cad-${tag}-windows-x64${test ? '-test' : ''}-setup.exe`);
  execFileSync(compiler, [
    '/V2', '/WX', `/DAPP_VERSION=${version}`, `/DVERSION_NUM=${version.split('-')[0]}.0`,
    `/DPAYLOAD_DIR=${payload}`, `/DOUTPUT_FILE=${installer}`, `/DUNINSTALL_INCLUDE=${include}`,
    ...(test ? ['/DTEST_INSTALLER'] : []), path.join(repository, 'installer/windows.nsi'),
  ], { stdio: 'inherit' });
  console.log(`Built ${installer}`);
  return installer;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [tag, payload, output, mode] = process.argv.slice(2);
  if (!tag || !payload || !output || (mode && mode !== '--test')) throw new Error('Usage: build-windows-installer.mjs TAG PAYLOAD OUTPUT [--test]');
  await buildWindowsInstaller(tag, payload, output, { test: mode === '--test' });
}
