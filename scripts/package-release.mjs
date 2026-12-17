import { promises as fs } from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { createWindowsZip } from './windows-archive.mjs';

const platforms = {
  'windows-x64': { host: 'win32', target: 'x86_64-pc-windows-msvc' },
  'linux-x64': { host: 'linux', target: 'x86_64-unknown-linux-gnu' },
  'macos-arm64': { host: 'darwin', target: 'aarch64-apple-darwin', cpu: 0x0100000c },
};

function run(command, args, options = {}) {
  return execFileSync(command, args, { stdio: 'inherit', ...options });
}

async function copy(source, destination) {
  await fs.mkdir(path.dirname(destination), { recursive: true });
  await fs.cp(source, destination, { recursive: true, preserveTimestamps: true });
}

async function exists(file) {
  try { await fs.access(file); return true; } catch { return false; }
}

async function notices(metadata, destination) {
  await fs.mkdir(destination, { recursive: true });
  const index = [
    '# Dependency notices', '',
    'License texts for the locked target dependency graph, including build and test dependencies.', '',
    '| Package | Version | License | Source |', '| --- | --- | --- | --- |',
  ];
  for (const pkg of metadata.packages.toSorted((a, b) => a.name.localeCompare(b.name))) {
    if (pkg.name === 'trackpad-cad') continue;
    const root = path.dirname(pkg.manifest_path);
    const slug = `${pkg.name}-${pkg.version}`;
    const files = new Set((await fs.readdir(root, { withFileTypes: true }))
      .filter(file => file.isFile() && /license|licence|copying|notice|^ofl|unlicense/i.test(file.name))
      .map(file => path.join(root, file.name)));
    if (pkg.license_file) files.add(path.resolve(root, pkg.license_file));
    for (const file of files) {
      if (await exists(file)) await copy(file, path.join(destination, slug, path.basename(file)));
    }
    index.push(`| ${pkg.name} | ${pkg.version} | ${(pkg.license ?? 'See license file').replaceAll('|', ' or ')} | ${pkg.repository ?? pkg.source ?? ''} |`);
  }
  const rune = metadata.packages.find(pkg => pkg.name === 'rune');
  if (!rune) throw new Error('Rune dependency is missing from the release metadata.');
  const root = path.resolve(path.dirname(rune.manifest_path), '../..');
  for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES.md', 'crates/rune/assets/Inter-LICENSE.txt', 'crates/rune/assets/IBMPlexMono-LICENSE.txt']) {
    await copy(path.join(root, file), path.join(destination, 'rune', path.basename(file)));
  }
  const sysroot = execFileSync('rustc', ['--print', 'sysroot'], { encoding: 'utf8' }).trim();
  for (const file of ['COPYRIGHT-library.html', 'LICENSE-MIT', 'LICENSE-APACHE']) {
    const source = path.join(sysroot, 'share/doc/rust', file);
    if (await exists(source)) await copy(source, path.join(destination, `Rust-${file}`));
  }
  await fs.writeFile(path.join(destination, 'DEPENDENCIES.md'), `${index.join('\n')}\n`);
}

function verifyBinary(bytes, platform) {
  if (platform.host === 'win32') {
    const pe = bytes.readUInt32LE(0x3c);
    if (bytes.toString('ascii', 0, 2) !== 'MZ' || bytes.readUInt32LE(pe) !== 0x4550 || bytes.readUInt16LE(pe + 4) !== 0x8664) {
      throw new Error('Expected an x86-64 Windows PE executable.');
    }
  } else if (platform.host === 'linux') {
    if (!bytes.subarray(0, 4).equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46])) || bytes.readUInt16LE(18) !== 62) {
      throw new Error('Expected an x86-64 Linux ELF executable.');
    }
  } else if (bytes.readUInt32LE(0) !== 0xfeedfacf || bytes.readUInt32LE(4) !== platform.cpu) {
    throw new Error('The Mach-O executable does not match the requested macOS architecture.');
  }
}

async function pack(tag, name, target, metadataFile, output, docs) {
  const platform = platforms[name];
  if (!/^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(tag)) throw new Error('Invalid release tag.');
  if (!platform || platform.target !== target || platform.host !== process.platform) {
    throw new Error('Package platform, Rust target, and build host must match.');
  }
  const version = tag.slice(1);
  const metadata = JSON.parse(await fs.readFile(metadataFile, 'utf8'));
  const pkg = metadata.packages.find(pkg => pkg.name === 'trackpad-cad');
  if (pkg?.version !== version) throw new Error('Release tag does not match Cargo package version.');
  const binary = path.resolve('target', target, `release/trackpad-cad${platform.host === 'win32' ? '.exe' : ''}`);
  verifyBinary(await fs.readFile(binary), platform);
  // This waits for GUI-subsystem Windows executables too.
  run(binary, ['--version']);
  run(binary, ['replay', 'examples/roll.jsonl']);
  const base = `trackpad-cad-${tag}-${name}`;
  const out = path.resolve(output);
  const stage = path.join(out, base);
  // Never delete or reuse an existing staging tree, which could contain stale files.
  await fs.mkdir(stage, { recursive: false });
  for (const file of ['README.md', 'THIRD_PARTY.md']) await copy(path.join(docs, file), path.join(stage, file));
  // Older release tags predate the project license file.
  if (await exists(path.join(docs, 'LICENSE'))) await copy(path.join(docs, 'LICENSE'), path.join(stage, 'LICENSE'));
  await copy('Cargo.lock', path.join(stage, 'Cargo.lock'));
  await copy('extension', path.join(stage, 'extension'));
  if (await exists('fusion')) await copy('fusion', path.join(stage, 'fusion'));
  // The Inventor add-in needs Autodesk's interop DLL to build, which CI runners do not have, so the
  // add-in is built on a machine with Inventor and committed to native/inventor-dotnet/prebuilt
  // (see docs/inventor-addin-release.md). Releases must include it; old tags predate the add-in.
  if (platform.host === 'win32' && await exists('native/inventor-dotnet')) {
    const prebuilt = path.resolve('native/inventor-dotnet/prebuilt');
    for (const file of ['TrackPadCad.Inventor.dll', 'TrackPadCad.Inventor.deps.json']) {
      if (!await exists(path.join(prebuilt, file))) throw new Error(`Missing prebuilt Inventor add-in file ${file}; see docs/inventor-addin-release.md`);
      await copy(path.join(prebuilt, file), path.join(stage, 'inventor', file));
    }
  }
  // The SolidWorks add-in needs no SolidWorks files to build, so the release job builds it first.
  if (platform.host === 'win32' && await exists('native/solidworks-dotnet')) {
    const file = 'TrackPadCad.SolidWorks.dll';
    const built = path.resolve('native/solidworks-dotnet/bin/Release/net48', file);
    if (!await exists(built)) throw new Error(`Missing ${file}; run: dotnet build native/solidworks-dotnet -c Release`);
    await copy(built, path.join(stage, 'solidworks', file));
  }
  await notices(metadata, path.join(stage, 'licenses'));
  const sha = execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
  await fs.writeFile(path.join(stage, 'VERSION.txt'), `TrackPad CAD ${version}\nCommit: ${sha}\nPlatform: ${name}\n`);
  if (platform.host === 'darwin') {
    const app = path.join(stage, 'TrackPad CAD.app');
    const executable = path.join(app, 'Contents/MacOS/trackpad-cad');
    await copy(binary, executable);
    await copy('assets/icon.icns', path.join(app, 'Contents/Resources/icon.icns'));
    await fs.chmod(executable, 0o755);
    await fs.writeFile(path.join(app, 'Contents/Info.plist'), `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>trackpad-cad</string>
<key>CFBundleIdentifier</key><string>app.trackpadcad.desktop</string>
<key>CFBundleIconFile</key><string>icon.icns</string>
<key>CFBundleName</key><string>TrackPad CAD</string>
<key>CFBundleDisplayName</key><string>TrackPad CAD</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>${version}</string>
<key>CFBundleVersion</key><string>${version}</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>\n`);
    run('codesign', ['--force', '--deep', '--sign', '-', app]);
    run('codesign', ['--verify', '--deep', '--strict', app]);
    run('ditto', ['-c', '-k', '--sequesterRsrc', '--keepParent', stage, path.join(out, `${base}.zip`)]);
  } else if (platform.host === 'win32') {
    await copy(binary, path.join(stage, 'trackpad-cad.exe'));
    createWindowsZip(out, base);
  } else {
    const executable = path.join(stage, 'trackpad-cad');
    await copy(binary, executable);
    await fs.chmod(executable, 0o755);
    await copy('assets/icon.png', path.join(stage, 'app.trackpadcad.desktop.png'));
    await fs.writeFile(path.join(stage, 'app.trackpadcad.desktop.desktop'), `[Desktop Entry]\nType=Application\nName=TrackPad CAD\nComment=Native trackpad navigation for Onshape\nExec=trackpad-cad --background\nIcon=app.trackpadcad.desktop\nTerminal=false\nCategories=Graphics;Engineering;\n`);
    run('tar', ['-czf', path.join(out, `${base}.tar.gz`), '-C', out, base]);
  }
  console.log(`Packaged ${base} from ${sha}`);
}

async function checksums(directory, output) {
  const files = (await fs.readdir(directory)).filter(file => /\.(zip|tar\.gz|exe|msix)$/.test(file)).sort();
  if (!files.length) throw new Error('No release archives found.');
  const lines = [];
  for (const file of files) {
    const bytes = await fs.readFile(path.join(directory, file));
    lines.push(`${crypto.createHash('sha256').update(bytes).digest('hex')}  ${file}`);
  }
  await fs.writeFile(output, `${lines.join('\n')}\n`);
  console.log(`Checksums written for ${files.length} release archives.`);
}

const [command, ...args] = process.argv.slice(2);
if (command === 'package' && args.length === 6) {
  await fs.mkdir(path.resolve(args[4]), { recursive: true });
  await pack(...args);
} else if (command === 'checksums' && args.length === 2) {
  await checksums(...args);
} else {
  throw new Error('Usage: package-release.mjs package TAG PLATFORM TARGET METADATA OUTPUT DOCS | checksums DIRECTORY OUTPUT');
}
