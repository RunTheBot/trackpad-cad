// A seventh-degree Bézier can put four controls on each straight edge.
// At both ends the first three derivatives are parallel to that edge,
// with nonzero speed. Curvature and d(curvature)/ds therefore start at
// zero (G3). The quarter steps give a diagonal inset of 51/256 of reach.
const controls = [[0, 0], [.25, 0], [.5, 0], [.75, 0],
  [1, .25], [1, .5], [1, .75], [1, 1]];

function evaluate(points, t) {
  while (points.length > 1) {
    points = points.slice(1).map(([x, y], i) => [
      (1 - t) * points[i][0] + t * x, (1 - t) * points[i][1] + t * y,
    ]);
  }
  return points[0];
}

// SVG supports only cubic Béziers. Match the position and tangent of
// the source curve at each subdivision, including the two straight joins.
const steps = 8;
const derivative = controls.slice(1).map(([x, y], i) =>
  [7 * (x - controls[i][0]), 7 * (y - controls[i][1])]);
const corner = Array.from({ length: steps + 1 }, (_, i) => {
  const t = i / steps;
  const point = evaluate(controls, t);
  const velocity = evaluate(derivative, t);
  const handle = sign => point.map((v, axis) => v + sign * velocity[axis] / (3 * steps));
  return { point, incoming: handle(-1), outgoing: handle(1) };
});

export function continuousRect(x, y, width, height, reach) {
  const r = Math.min(reach, width / 2, height / 2);
  const turns = [
    (u, v) => [x + width - r + u, y + v],
    (u, v) => [x + width - v, y + height - r + u],
    (u, v) => [x + r - u, y + height - v],
    (u, v) => [x + v, y + r - u],
  ];
  return turns.map((turn, index) => {
    const xy = ([u, v]) => turn(u * r, v * r).map(n => +n.toFixed(4)).join(' ');
    let path = (index ? 'L' : 'M') + xy(corner[0].point);
    for (let i = 1; i <= steps; ++i) {
      path += 'C' + [corner[i - 1].outgoing, corner[i].incoming, corner[i].point].map(xy).join(' ');
    }
    return path;
  }).join('') + 'Z';
}
