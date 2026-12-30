// @ts-check
// Fan curve maths (no DOM).

/**
 * The fan curve through sorted points [[x, y]]: straight segments, or (smooth)
 * exactly the curve d3's curveMonotoneX draws (Steffen's monotone cubic), which is
 * what the service evaluates. Flat before the first and after the last point.
 */
export function curveFn(points, smooth) {
  const pts = [...points].sort((a, b) => a[0] - b[0]);
  const n = pts.length;
  if (!n) return () => 0;
  if (n === 1) return () => pts[0][1];
  const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
  let m = null;
  if (smooth && n > 2) {
    const sign = (v) => (v < 0 ? -1 : 1);
    m = new Array(n).fill(0);
    for (let i = 1; i < n - 1; i++) {
      const h0 = xs[i] - xs[i - 1], h1 = xs[i + 1] - xs[i];
      const s0 = (ys[i] - ys[i - 1]) / (h0 || (h1 < 0 && -0)), s1 = (ys[i + 1] - ys[i]) / (h1 || (h0 < 0 && -0));
      const p = (s0 * h1 + s1 * h0) / (h0 + h1);
      m[i] = (sign(s0) + sign(s1)) * Math.min(Math.abs(s0), Math.abs(s1), 0.5 * Math.abs(p)) || 0;
    }
    const slope2 = (i, j, t) => { const hh = xs[j] - xs[i]; return hh ? (3 * (ys[j] - ys[i]) / hh - t) / 2 : t; };
    m[0] = slope2(0, 1, m[1]);
    m[n - 1] = slope2(n - 2, n - 1, m[n - 2]);
  }
  return (x) => {
    if (x <= xs[0]) return ys[0];
    if (x >= xs[n - 1]) return ys[n - 1];
    let i = 0;
    while (i < n - 2 && x > xs[i + 1]) i++;
    const hh = xs[i + 1] - xs[i];
    const t = (x - xs[i]) / hh;
    if (!m) return ys[i] + (ys[i + 1] - ys[i]) * t;
    const t2 = t * t, t3 = t2 * t;
    return (2 * t3 - 3 * t2 + 1) * ys[i] + (t3 - 2 * t2 + t) * hh * m[i] + (-2 * t3 + 3 * t2) * ys[i + 1] + (t3 - t2) * hh * m[i + 1];
  };
}
