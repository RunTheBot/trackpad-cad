"""Validate and package only manifest-referenced extension files, without dependencies."""
import hashlib
import json
from pathlib import Path
import re
import struct
import sys
import zipfile


def package(tag, output, root=Path('extension')):
    root = root.resolve()
    manifest = json.loads((root / 'manifest.json').read_text(encoding='utf-8'))
    version = manifest['version']
    if not re.fullmatch(r'extension-v\d+(?:\.\d+){2,3}', tag) or tag != f'extension-v{version}':
        raise ValueError('Tag must be extension-v<manifest version>')
    if any(str(int(n)) != n or int(n) > 65535 for n in version.split('.')) or not any(int(n) for n in version.split('.')):
        raise ValueError('Invalid Chrome extension version')
    if manifest.get('manifest_version') != 3:
        raise ValueError('Expected manifest_version 3')
    files = {'manifest.json'}
    for content in manifest.get('content_scripts', []):
        files.update(content.get('js', []))
        files.update(content.get('css', []))
    icon_maps = [manifest.get('icons', {}), manifest.get('action', {}).get('default_icon', {})]
    for icons in icon_maps:
        for size, name in icons.items():
            icon = (root / name).resolve()
            if not icon.is_relative_to(root):
                raise ValueError('Icon escapes extension directory')
            data = icon.read_bytes()
            if data[:8] != b'\x89PNG\r\n\x1a\n' or struct.unpack('>II', data[16:24]) != (int(size), int(size)):
                raise ValueError(f'Invalid icon size: {name}')
            files.add(name)
    for name in files:
        source = root / name
        if Path(name).is_absolute() or '..' in Path(name).parts or not source.resolve().is_relative_to(root) or not source.is_file():
            raise ValueError(f'Invalid extension resource: {name}')
    output = Path(output)
    output.mkdir(parents=True, exist_ok=True)
    archive = output / f'trackpad-cad-extension-v{version}.zip'
    with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as zipped:
        for name in sorted(files):
            zipped.write(root / name, name)
    checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
    (output / 'SHA256SUMS.txt').write_text(f'{checksum}  {archive.name}\n', encoding='utf-8')
    print(f'Packaged {archive} ({len(files)} files)')


if __name__ == '__main__':
    if len(sys.argv) != 3:
        raise SystemExit('Usage: python scripts/package-extension.py extension-vVERSION OUTPUT')
    package(*sys.argv[1:])
