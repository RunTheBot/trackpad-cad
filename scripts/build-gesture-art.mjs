// Editable vector sources for the native gesture previews. Runtime uses the
// checked-in PNGs; no image libraries or build steps are needed by Cargo.
import { continuousRect } from './corners.mjs';
import { Resvg } from '@resvg/resvg-js';
import { mkdir, writeFile } from 'node:fs/promises';
const out = new URL('../assets/gestures/', import.meta.url);
await mkdir(out, { recursive: true });
const arrow = 'fill="none" stroke="#52acff" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"';
const touch = (x, y) => `<circle cx="${x}" cy="${y}" r="10" fill="#52acff" opacity=".18"/><circle cx="${x}" cy="${y}" r="6" fill="#52acff" stroke="#d9edff" stroke-width="1"/>`;
// All marks share the trackpad's center, (140, 94). Arrowheads follow the
// path tangent, with identical length and spread for every gesture.
const head = (x, y, angle) => {
  const a = angle * Math.PI / 180;
  const back = [x - 7 * Math.cos(a), y - 7 * Math.sin(a)];
  const p = (side) => `${back[0] + side * 4 * Math.sin(a)} ${back[1] - side * 4 * Math.cos(a)}`;
  return `<path ${arrow} d="M${p(1)}L${x} ${y}L${p(-1)}"/>`;
};
const line = (x1, y1, x2, y2) => `<path ${arrow} d="M${x1} ${y1}L${x2} ${y2}"/>${head(x2, y2, Math.atan2(y2-y1, x2-x1)*180/Math.PI)}`;
const arc = (start, end) => {
  const point = (degrees) => [140 + 50 * Math.cos(degrees * Math.PI / 180), 94 + 50 * Math.sin(degrees * Math.PI / 180)];
  const [sx, sy] = point(start);
  const [ex, ey] = point(end);
  return `<path ${arrow} d="M${sx} ${sy}A50 50 0 0 1 ${ex} ${ey}"/>${head(ex, ey, end + 90)}`;
};
// A centered stroke makes the metal rim a constant normal offset from the glass.
const pad = continuousRect(9, 11, 262, 164, 36);
const marks = {
  orbit: `${touch(121, 94)}${touch(159, 94)}<path ${arrow} d="M84 68Q140 32 196 68M140 116V140"/>${head(84,68,147)}${head(196,68,33)}${head(140,140,90)}`,
  pan: `${touch(121, 94)}${touch(159, 94)}${line(99,94,68,94)}${line(181,94,212,94)}${line(140,69,140,46)}${line(140,119,140,142)}`,
  zoom: `${touch(115, 108)}${touch(165, 80)}${line(99,117,75,131)}${line(181,71,205,57)}<path ${arrow} stroke-dasharray="2 6" opacity=".4" d="M127 101L153 87"/>`,
  roll: `${touch(118, 116)}${touch(162, 72)}${arc(-135,-15)}${arc(45,165)}<circle cx="140" cy="94" r="2" fill="#52acff" opacity=".55"/>`,
};
for (const [name, mark] of Object.entries(marks)) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="280" height="188" viewBox="0 0 280 188">
  <defs>
    <linearGradient id="rim" x2="0" y2="1">
      <stop stop-color="#d6d6dc"/><stop offset=".55" stop-color="#717177"/><stop offset="1" stop-color="#a0a0a6"/>
    </linearGradient>
    <linearGradient id="glass" x2="0" y2="1">
      <stop stop-color="#404044"/><stop offset="1" stop-color="#29292c"/>
    </linearGradient>
  </defs>
  <path d="${pad}" transform="translate(0 2)" fill="#101012" stroke="#101012" stroke-width="2"/>
  <path d="${pad}" fill="url(#glass)" stroke="url(#rim)" stroke-width="2"/>
  ${mark}</svg>`;
  await writeFile(new URL(`${name}.svg`, out), svg);
  await writeFile(new URL(`${name}.png`, out), new Resvg(svg, { fitTo: { mode: 'width', value: 1120 } }).render().asPng());
}
console.log('Generated four native trackpad gesture previews.');
