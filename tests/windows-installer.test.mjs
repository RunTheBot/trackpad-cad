import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync, spawnSync } from 'node:child_process';
import { buildWindowsInstaller } from '../scripts/build-windows-installer.mjs';

test('NSIS installs, upgrades, preserves preferences and unrelated files, then uninstalls', {
  skip: process.platform !== 'win32' || !process.env.NSIS_TEST_PAYLOAD,
  timeout: 240000,
}, async () => {
  const appName = 'TrackPad CAD Installer Test';
  const key = 'HKCU\\Software\\TrackPad CAD\\InstallerTest';
  const uninstallKey = `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${appName}`;
  const reg = path.join(process.env.SystemRoot, 'System32/reg.exe');
  const query = (name, ...args) => spawnSync(reg, ['query', name, ...args, '/reg:64'], { encoding: 'utf8' });
  assert.notEqual(query(key).status, 0, 'A previous installer test registration must not be overwritten.');
  assert.notEqual(query(uninstallKey).status, 0, 'A previous test uninstaller must not be overwritten.');
  const parent = await fs.realpath(os.tmpdir());
  const root = await fs.mkdtemp(path.join(parent, 'trackpad-cad-installer-'));
  const installed = path.join(root, 'Installed App');
  const output = path.join(root, 'output');
  const payload = path.resolve(process.env.NSIS_TEST_PAYLOAD);
  const provenance = await fs.readFile(path.join(payload, 'VERSION.txt'), 'utf8');
  const version = provenance.match(/^TrackPad CAD (.+)$/m)[1];
  const preferences = path.join(process.env.LOCALAPPDATA, 'TrackPad CAD/settings.json');
  async function digest(file) {
    try { return crypto.createHash('sha256').update(await fs.readFile(file)).digest('hex'); }
    catch (error) { if (error.code === 'ENOENT') return null; throw error; }
  }
  const savedPreferences = await digest(preferences);
  const setup = await buildWindowsInstaller(`v${version}`, payload, output, { test: true });
  const startMenu = path.join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs', appName);
  const startup = path.join(process.env.APPDATA, 'Microsoft/Windows/Start Menu/Programs/Startup', `${appName}.lnk`);

  execFileSync(setup, ['/S', `/D=${installed}`], { windowsVerbatimArguments: true });
  assert.equal(await digest(path.join(installed, 'trackpad-cad.exe')), await digest(path.join(payload, 'trackpad-cad.exe')));
  await fs.access(path.join(installed, 'extension/manifest.json'));
  await fs.access(path.join(installed, 'licenses/nsis/COPYING'));
  await fs.access(path.join(startMenu, `${appName}.lnk`));
  assert.equal(query(uninstallKey, '/v', 'DisplayVersion').status, 0);
  assert.equal(query(key, '/v', 'InstallLocation').stdout.includes(installed), true);
  assert.equal(await digest(preferences), savedPreferences);
  assert.equal(await digest(startup), null, 'Login startup is opt-in.');
  await fs.writeFile(path.join(installed, 'keep-me.txt'), 'User file must survive uninstall.');

  // Preserve a previously selected login option across upgrade.
  execFileSync(reg, ['add', key, '/v', 'Startup', '/t', 'REG_DWORD', '/d', '1', '/f', '/reg:64'], { stdio: 'pipe' });
  execFileSync(setup, ['/S', `/D=${installed}`], { windowsVerbatimArguments: true });
  await fs.access(startup);
  assert.equal(await fs.readFile(path.join(installed, 'keep-me.txt'), 'utf8'), 'User file must survive uninstall.');
  assert.equal(await digest(preferences), savedPreferences);

  // NSIS normally forks an uninstaller from a temporary directory; poll completion.
  execFileSync(path.join(installed, 'uninstall.exe'), ['/S']);
  const deadline = Date.now() + 20000;
  while (Date.now() < deadline) {
    if (query(uninstallKey).status !== 0 && await digest(path.join(installed, 'uninstall.exe')) === null) break;
    await new Promise(resolve => setTimeout(resolve, 200));
  }
  assert.equal(await digest(path.join(installed, 'trackpad-cad.exe')), null);
  assert.equal(await digest(path.join(installed, 'uninstall.exe')), null);
  assert.notEqual(query(uninstallKey).status, 0);
  assert.notEqual(query(key).status, 0);
  assert.equal(await digest(path.join(startMenu, `${appName}.lnk`)), null);
  assert.equal(await digest(startup), null);
  assert.equal(await digest(preferences), savedPreferences);
  assert.equal(await fs.readFile(path.join(installed, 'keep-me.txt'), 'utf8'), 'User file must survive uninstall.');
  assert.equal(path.dirname(await fs.realpath(root)), parent);
  await fs.rm(root, { recursive: true, force: true });
});
