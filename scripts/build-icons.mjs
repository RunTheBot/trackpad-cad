// Generated assets are checked in so Cargo and CI never need Node dependencies.
import { continuousRect } from './corners.mjs';
import { Resvg } from '@resvg/resvg-js';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
const root = new URL('../assets/', import.meta.url);
const icon = new URL('icon.svg', root);
const source = await readFile(icon, 'utf8');
// Keep the foreground editable and the standalone SVG ready to export.
const svg = source.replace(/<path id="tile-outline" d="[^"]*"/,
  `<path id="tile-outline" d="${continuousRect(5, 5, 246, 246, 84)}"`);
if (svg !== source) await writeFile(icon, svg);
const tray = await readFile(new URL('tray.svg', root));
const render = (source, size) => new Resvg(source, {
  fitTo: { mode: 'width', value: size }, font: { loadSystemFonts: false },
}).render().asPng();
await writeFile(new URL('icon.png', root), render(svg, 256));
await writeFile(new URL('tray.png', root), render(tray, 44));
const msixIcons = new URL('msix/', root);
await mkdir(msixIcons, { recursive: true });
for (const [name, size] of [['StoreLogo', 50], ['Square44x44Logo', 44], ['Square150x150Logo', 150]]) {
  await writeFile(new URL(`${name}.png`, msixIcons), render(svg, size));
}
const extensionIcons = new URL('../extension/icons/', import.meta.url);
await mkdir(extensionIcons, { recursive: true });
for (const size of [16, 32, 48, 128]) {
  await writeFile(new URL(`icon-${size}.png`, extensionIcons), render(svg, size));
}
const sizes = [16, 24, 32, 48, 64, 128, 256];
const images = sizes.map(size => render(svg, size));
const header = Buffer.alloc(6 + sizes.length * 16);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(sizes.length, 4);
let offset = header.length;
sizes.forEach((size, i) => {
  const pos = 6 + i * 16;
  header[pos] = header[pos + 1] = size === 256 ? 0 : size;
  header.writeUInt16LE(1, pos + 4);
  header.writeUInt16LE(32, pos + 6);
  header.writeUInt32LE(images[i].length, pos + 8);
  header.writeUInt32LE(offset, pos + 12);
  offset += images[i].length;
});
await writeFile(new URL('icon.ico', root), Buffer.concat([header, ...images]));
const entries = [[16, 'icp4'], [32, 'icp5'], [64, 'icp6'], [128, 'ic07'], [256, 'ic08'], [512, 'ic09'], [1024, 'ic10']].map(([size, type]) => {
  const png = render(svg, size);
  const head = Buffer.alloc(8);
  head.write(type);
  head.writeUInt32BE(png.length + 8, 4);
  return Buffer.concat([head, png]);
});
const icns = Buffer.alloc(8);
icns.write('icns');
icns.writeUInt32BE(8 + entries.reduce((sum, entry) => sum + entry.length, 0), 4);
await writeFile(new URL('icon.icns', root), Buffer.concat([icns, ...entries]));
console.log('Generated app, extension, Windows, macOS and tray icons.');
