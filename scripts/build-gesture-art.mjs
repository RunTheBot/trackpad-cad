// Editable vector sources for the native gesture previews. Runtime uses the
// checked-in PNGs; no image libraries or build steps are needed by Cargo.
import { Resvg } from '@resvg/resvg-js';
import { mkdir, writeFile } from 'node:fs/promises';
const out = new URL('../assets/gestures/', import.meta.url);
await mkdir(out, { recursive: true });
const arrow = 'fill="none" stroke="#62b6f3" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"';
const touch = (x, y) => `<circle cx="${x}" cy="${y}" r="4.5" fill="#62b6f3" stroke="#edf1f5" stroke-width="1"/>`;
const marks = {
  orbit: `${touch(117, 89)}${touch(155, 89)}<path ${arrow} d="M81 67Q136 32 191 67M81 67l2-10m-2 10 11-1M191 67l-2-10m2 10-11-1"/><path ${arrow} opacity=".65" d="M137 111v18m-4-4 4 4 4-4"/>`,
  pan: `${touch(117, 83)}${touch(155, 83)}<path ${arrow} d="M78 83H57l6-5m-6 5 6 5M195 83h21l-6-5m6 5-6 5M137 52V33l-5 6m5-6 5 6M137 115v18l-5-6m5 6 5-6"/>`,
  zoom: `${touch(109, 93)}${touch(164, 67)}<path ${arrow} d="M91 104l-20 12 3-9m-3 9 10 1M181 56l20-12-3 9m3-9-10-1"/><path ${arrow} stroke-dasharray="2 6" opacity=".4" d="M121 88l30-15"/>`,
  roll: `${touch(112, 106)}${touch(162, 58)}<path ${arrow} d="M101 57a47 38 0 0 1 82 29l-7-6m7 6 5-8M172 114a47 38 0 0 1-82-29l7 6m-7-6-5 8"/><circle cx="137" cy="84" r="2" fill="#62b6f3" opacity=".55"/>`,
};
for (const [name, mark] of Object.entries(marks)) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="280" height="188" viewBox="0 0 280 188">
  <rect x="22" y="16" width="236" height="146" rx="12" fill="#171a1d" stroke="#66727e" stroke-width="1.5"/>
  <rect x="28" y="22" width="224" height="134" rx="8" fill="#20262c" stroke="#303841"/>
  ${mark}</svg>`;
  await writeFile(new URL(`${name}.svg`, out), svg);
  await writeFile(new URL(`${name}.png`, out), new Resvg(svg, { fitTo: { mode: 'width', value: 560 } }).render().asPng());
}
console.log('Generated four native trackpad gesture previews.');
