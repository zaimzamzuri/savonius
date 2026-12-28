// The shape of the Brain: points on two folded halves, the lobes at the sides, the little brain at the back and the stem.
// x left to right, y up, z to the front. Each point has 8 numbers: x y z, the way it faces (nx ny nz), how bright it is by itself, its part.
// Most points lie on the lines between the folds. The folds are the zero lines of waves of one length that run in all directions.
function* shape(count = 12000, seed = 7) { // hands out what it has so far now and then, so that a phone does not stand still
 
  let s = seed; const rnd = () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296), nor = () => Math.sqrt(-2 * Math.log(rnd() + 1e-9)) * Math.cos(6.28318 * rnd());
  const W = Array.from({ length: 20 }, () => { const v = [nor(), nor(), nor()], k = 6.28318 / .2 / Math.hypot(...v); return [v[0] * k, v[1] * k, v[2] * k, rnd() * 6.28318]; }), g = [0, 0, 0];
  const field = (x, y, z) => { let f = 0; g[0] = g[1] = g[2] = 0; for (const w of W) { const a = w[0] * x + w[1] * y + w[2] * z + w[3], q = Math.sin(a) / 3.16; f += Math.cos(a) / 3.16; g[0] -= w[0] * q; g[1] -= w[1] * q; g[2] -= w[2] * q; } return f; };
  // centre, radii, share of the points, part (0 half, 1 side lobe, 2 little brain, 3 stem), side
  const E = []; for (const h of [-1, 1]) E.push([h * .035, .16, -.02, .60, .60, .93, .35, 0, h], [h * .36, -.235, .17, .235, .225, .53, .09, 1, h], [h * .19, -.39, -.60, .30, .205, .29, .052, 2, h]);
  E.push([0, -.50, -.36, .10, .30, .11, .016, 3, 0]);
  const inside = (e, x, y, z) => ((x - e[0]) / e[3]) ** 2 + ((y - e[1]) / e[4]) ** 2 + ((z - e[2]) / e[5]) ** 2 < .985, out = []; let guard = 0;
  while (out.length < count * 8 && guard++ < count * 40) {
    if (!(guard % 1500)) yield null;
    let r = rnd(), e = E[6]; for (const c of E) { if (r < c[6]) { e = c; break; } r -= c[6]; }
    let a = nor(), b = nor(), c = nor(), l = Math.hypot(a, b, c); a /= l; b /= l; c /= l; const p = e[7], h = e[8];
    if (rnd() > Math.hypot(a / e[3], b / e[4], c / e[5]) * Math.min(e[3], e[4], e[5])) continue; // an even spread
    let x, y, z, nx, ny, nz, f = 0; const line = p < 2 && rnd() < .7, put = () => { x = e[0] + a * e[3]; y = e[1] + b * e[4]; z = e[2] + c * e[5]; nx = a / e[3]; ny = b / e[4]; nz = c / e[5]; l = Math.hypot(nx, ny, nz); nx /= l; ny /= l; nz /= l; }; put();
    if (p < 2) for (let k = 0; k < (line ? 4 : 1); k++) { f = field(x, y, z); if (!line) break; const d = g[0] * nx + g[1] * ny + g[2] * nz, tx = g[0] - d * nx, ty = g[1] - d * ny, tz = g[2] - d * nz, t = Math.max(-.03, Math.min(.03, -(f + .12) / (tx * tx + ty * ty + tz * tz + 1) )); x += tx * t; y += ty * t; z += tz * t; a = (x - e[0]) / e[3]; b = (y - e[1]) / e[4]; c = (z - e[2]) / e[5]; l = Math.hypot(a, b, c); a /= l; b /= l; c /= l; put(); }
    if (line && Math.abs(field(x, y, z) + .12) > .12) continue;
    if (p === 0) { if (y < -.17 + .1 * Math.max(0, -z)) continue; if (x * h < .02) { if (rnd() > .25) continue; x = h * .02; nx = -h; ny *= .2; nz *= .2; } } else if (h && x * h < .015) continue;
    if (E.some((o) => o !== e && o[8] === h && o[7] !== 3 && inside(o, x, y, z) && !(p === 0 && o[7] === 1 && y > -.06))) continue;
    let v = p === 2 ? Math.max(0, Math.cos((y + .16 * z) * 95)) ** 2 : p === 3 ? .4 : line ? 1 : .62 * Math.max(0, Math.min(1, .25 + f)); if (p === 2 && v < .35) continue; if (v < .05) continue;
    if (p === 0) { x *= 1 - .13 * Math.max(0, z); y -= .05 * Math.max(0, z - .45); }
    if (p < 2) { const d = line ? -.012 : .02 * Math.tanh(f * 1.6); x += nx * d; y += ny * d; z += nz * d; }
    out.push(x, y, z, nx, ny, nz, v, p);
  }
  yield new Float32Array(out);
}
// Draws the Brain with light: every point adds its light to a picture in memory, a glow is laid around it, and the result goes to the canvas.
// All of it is done by the processor, 30 pictures a second at most, and only while the canvas can be seen.
const INK = { mint: [.32, 1, .72], ask: [.55, .8, 1], gold: [1, .72, .25], red: [1, .33, .22], white: [.95, 1, .97], dim: [.25, .45, .38] };
export async function light(canvas, { still = false, back = [6, 40, 30], yaw = 1.0, pitch = .16, size = .47, lift = 0, points = 12000, most = 430000 } = {}) {
  const cv = canvas.getContext('2d', { willReadFrequently: true }); let W = 0, H = 0, S = 1, D = 1, w4, h4, F, A, A2, row0, row1, im, px;
  let P = null; for (const got of shape(points)) if (got) P = got; else await new Promise((r) => setTimeout(r));
  const n = P.length / 8, V = new Float32Array(n * 3), net = [], rnd = ((s) => () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296))(11);
  // the inside: small cells and what joins them
  const cell = []; while (cell.length < 44) { const p = [rnd() * 1.1 - .55, rnd() * .9 - .25, rnd() * 1.6 - .8]; if ((p[0] / .56) ** 2 + ((p[1] - .16) / .5) ** 2 + (p[2] / .84) ** 2 < 1) cell.push(p); }
  cell.forEach((a, i) => cell.map((b, j) => [Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]), j]).sort((x, y) => x[0] - y[0]).slice(1, 4).forEach(([, j]) => { if (i < j || !net.some((q) => q[0] === j && q[1] === i)) net.push([i, j]); }));
  const LUT = [0, 1, 2].map((c) => Uint8ClampedArray.from({ length: 2048 }, (_, i) => back[c] + (255 - back[c]) * (1 - Math.exp(-i / 2048 * 5))));
  const resize = () => {
    const r = canvas.getBoundingClientRect(); if (!r.width) return; D = Math.min(devicePixelRatio || 1, Math.sqrt(most / (r.width * r.height)), 2); W = Math.round(r.width * D) & ~3; H = Math.round(r.height * D) & ~3; canvas.width = W; canvas.height = H;
    w4 = W >> 2; h4 = H >> 2; F = new Float32Array(W * H * 3); A = new Float32Array(w4 * h4 * 3); A2 = new Float32Array(w4 * h4 * 3); row0 = new Float32Array(W * 3); row1 = new Float32Array(W * 3); im = cv.createImageData(W, H); px = im.data; for (let i = 3; i < px.length; i += 4) px[i] = 255; S = Math.min(r.width * size, r.height * size * 1.16) * D;
  };
  let a = yaw, b = pitch, spin = 0, held = false, ca, sa, cb, sb; const turn = (x0, y0, z0) => { const x = ca * x0 + sa * z0, z1 = -sa * x0 + ca * z0; return [x, cb * y0 - sb * z1, sb * y0 + cb * z1]; };
  const spot = ([x0, y0, z0]) => { const [x, y, z] = turn(x0, y0, z0), k = 3.4 / (3.4 - z); return [W / 2 + x * S * k, H / 2 - (y + lift) * S * k, z]; };
  const dot = (x, y, r, g, bl) => { const xi = x | 0, yi = y | 0; if (xi < 0 || yi < 0 || xi > W - 2 || yi > H - 2) return; const fx = x - xi, fy = y - yi; let q = (yi * W + xi) * 3, w = (1 - fx) * (1 - fy); F[q] += r * w; F[q + 1] += g * w; F[q + 2] += bl * w; w = fx * (1 - fy); F[q + 3] += r * w; F[q + 4] += g * w; F[q + 5] += bl * w; q += W * 3; w = (1 - fx) * fy; F[q] += r * w; F[q + 1] += g * w; F[q + 2] += bl * w; w = fx * fy; F[q + 3] += r * w; F[q + 4] += g * w; F[q + 5] += bl * w; };
  const halo = (x, y, r, g, bl) => { const q = ((y >> 2) * w4 + (x >> 2)) * 3; if (x < 0 || y < 0 || x >= w4 * 4 || y >= h4 * 4) return; A[q] += r; A[q + 1] += g; A[q + 2] += bl; };
  const ball = (x, y, rad, c, v, h = 1) => { const R = Math.ceil(rad * D * 2.1), s = 1 / (rad * D * rad * D * .5); for (let j = -R; j <= R; j++) for (let i = -R; i <= R; i++) { const e = Math.exp(-(i * i + j * j) * s) * v, xi = (x + i) | 0, yi = (y + j) | 0; if (e < .01 || xi < 0 || yi < 0 || xi >= W || yi >= H) continue; const q = (yi * W + xi) * 3; F[q] += c[0] * e; F[q + 1] += c[1] * e; F[q + 2] += c[2] * e; } const k = v * h * rad * rad * .06; for (const [i, j] of [[0, 0], [4, 0], [-4, 0], [0, 4], [0, -4], [6, 6], [-6, 6], [6, -6], [-6, -6]]) halo(x + i, y + j, c[0] * k, c[1] * k, c[2] * k); };
  const thread = (x0, y0, x1, y1, c, v, bend = 0) => { const l = Math.hypot(x1 - x0, y1 - y0), m = Math.max(2, l / 1.3 | 0), nx = -(y1 - y0) * bend, ny = (x1 - x0) * bend; for (let i = 0; i <= m; i++) { const t = i / m, u = t * (1 - t) * 4 * .5; dot(x0 + (x1 - x0) * t + nx * u, y0 + (y1 - y0) * t + ny * u, c[0] * v, c[1] * v, c[2] * v); } };
  const notes = new Map(), fx = new Set(), wave = []; let pointer = null, last = 0, on = false, tick = 0, count = 0;
  const onpath = (p0, p1, bend, t) => { const u = t * (1 - t) * 2; return [p0[0] + (p1[0] - p0[0]) * t - (p1[1] - p0[1]) * bend * u, p0[1] + (p1[1] - p0[1]) * t + (p1[0] - p0[0]) * bend * u]; };
  const at = (p) => (p.length === 3 ? spot(p) : [p[0] * W, p[1] * H]); // three numbers: a place in the Brain; two: a share of the picture
  const frame = (now) => {
    const T = now / 1000; if (!held && !still) { spin *= .94; a += spin; const home = yaw + Math.sin(T * .33) * .34; a += (home - a) * (Math.abs(spin) > .002 ? 0 : .022); b += (pitch + Math.sin(T * .21) * .05 - b) * .03; }
    ca = Math.cos(a); sa = Math.sin(a); cb = Math.cos(b); sb = Math.sin(b); F.fill(0); A.fill(0);
    for (let i = wave.length - 1; i >= 0; i--) if (now - wave[i].t > wave[i].ms) wave.splice(i, 1);
    const Wv = wave.map((w) => ({ ...w, r: (now - w.t) / w.ms * 2.5, f: 1 - (now - w.t) / w.ms })), M = pointer && [pointer[0] * W, pointer[1] * H], near = (90 * D) ** 2, gain = 3.1 * Math.max(1, D * .82);
    for (let i = 0, q = 0; q < n; i += 8, q++) {
      const x0 = P[i], y0 = P[i + 1], z0 = P[i + 2], x = ca * x0 + sa * z0, z1 = -sa * x0 + ca * z0, y = cb * y0 - sb * z1, z = sb * y0 + cb * z1, nz = sb * P[i + 4] + cb * (-sa * P[i + 3] + ca * P[i + 5]), k = 3.4 / (3.4 - z), X = W / 2 + x * S * k, Y = H / 2 - (y + lift) * S * k;
      const rim = 1 - Math.abs(nz), r3 = rim * rim * rim, f = P[i + 6]; let v = (nz > 0 ? f * (.13 + .42 * nz) + r3 * .42 * f : .035 * f + r3 * .13) * (.8 + .2 * Math.sin(T * 1.7 + q * 2.399)) * gain, r = v * (.17 + r3 * .4), g = v * .92, bl = v * .64;
      for (const w of Wv) { const d = Math.hypot(x0 - w.p[0], y0 - w.p[1], z0 - w.p[2]), e = 1 - Math.abs(d - w.r) / .2; if (e > 0) { const u = e * e * w.f * (nz > -.2 ? 1 : .3) * (.35 + f) * w.v * gain; r += w.c[0] * u; g += w.c[1] * u; bl += w.c[2] * u; } }
      if (M && nz > -.1) { const d = (X - M[0]) ** 2 + (Y - M[1]) ** 2; if (d < near) { const u = (1 - d / near) ** 2 * f * 1.1 * gain; r += u * .6; g += u; bl += u * .8; } }
      dot(X, Y, r, g, bl); halo(X, Y, r * .06, g * .06, bl * .06);
    }
    const C = cell.map(spot); net.forEach(([i, j], k) => { const p = C[i], q = C[j]; thread(p[0], p[1], q[0], q[1], INK.mint, .05); const t = (T * (.35 + (k % 5) * .07) + k * .37) % 2.4; if (t < 1 && !still) ball(p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, 1.5, INK.mint, .5 * Math.sin(t * 3.1416), 1.4); });
    for (const p of C) ball(p[0], p[1], 1.7, INK.mint, .28);
    for (const m of notes.values()) { const p = spot(m.p), age = Math.min(1, (now - m.t) / 500), c = INK[m.on ? m.c : 'dim'], hot = Math.max(0, 1 - (now - m.hot) / 1500), beat = 1 + .13 * Math.sin(T * 2.6 + m.p[0] * 9); if (m.tie) { const q = m.tie(W, H, D); if (q) thread(p[0], p[1], q[0], q[1], c, (m.on ? .3 : .12) * age + hot * .6); } ball(p[0], p[1], (m.on ? 6.2 : 4) * age * beat * (1 + hot * .8), c, .85 + hot, 2.2 + hot * 4); if (m.on) ball(p[0], p[1], 2.6 * age, INK.white, 1); }
    for (const e of fx) { const t = (now - e.t) / e.ms; if (t < 0) continue; if (t >= 1) { fx.delete(e); e.done?.(); continue; } e.draw(t, now); }
    // the glow: three soft passes over a picture of a quarter of the size
    for (let r = 0; r < 6; r++) { const s = r & 1 ? w4 * 3 : 3, src = r & 1 ? A2 : A, to = r & 1 ? A : A2; for (let i = s * 2; i < src.length - s * 2; i++) to[i] = (src[i - s * 2] + src[i - s] + src[i] + src[i + s] + src[i + s * 2]) * .2; }
    const stretch = (y4, R) => { y4 = Math.max(0, Math.min(h4 - 1, y4)); for (let x = 0; x < W; x++) { const u = Math.max(0, (x - 1.5) / 4), i = Math.min(w4 - 2, u | 0), t = u - i, q = (y4 * w4 + i) * 3; for (let c = 0; c < 3; c++) R[x * 3 + c] = A[q + c] + (A[q + 3 + c] - A[q + c]) * t; } };
    let up = -9; for (let y = 0; y < H; y++) { const u = (y - 1.5) / 4, i = Math.floor(u), t = u - i; if (i !== up) { stretch(i, row0); stretch(i + 1, row1); up = i; } let q = y * W * 4, o = y * W * 3; for (let x = 0; x < W * 3; x += 3, q += 4, o += 3) { px[q] = LUT[0][Math.min(2047, (F[o] + row0[x] + (row1[x] - row0[x]) * t) * 512 | 0)]; px[q + 1] = LUT[1][Math.min(2047, (F[o + 1] + row0[x + 1] + (row1[x + 1] - row0[x + 1]) * t) * 512 | 0)]; px[q + 2] = LUT[2][Math.min(2047, (F[o + 2] + row0[x + 2] + (row1[x + 2] - row0[x + 2]) * t) * 512 | 0)]; } }
    cv.putImageData(im, 0, 0);
  };
  const loop = (now) => { if (!on) return; if (now - last > 30) { const t = performance.now(); last = now; frame(performance.now()); const c = performance.now() - t; tick = tick * .95 + c * .05; if (!(++count % 30)) canvas.dataset.ms = tick.toFixed(1); if (tick > 24 && most > 130000) { most *= .7; tick = 12; resize(); } } requestAnimationFrame(loop); };
  const once = () => { if (still && F) frame(performance.now()); };
  resize(); new ResizeObserver(() => { resize(); if (!on || still) F && frame(performance.now()); }).observe(canvas);
  new IntersectionObserver(([e]) => { const see = e.isIntersecting; if (see && !on && !still) { on = true; requestAnimationFrame(loop); } else if (!see) on = false; me.seen = see; me.onsee?.(see); }).observe(canvas);
  let grip = null; canvas.addEventListener('pointerdown', (e) => { if (still) return; grip = [e.clientX, e.clientY, a, b]; held = true; canvas.setPointerCapture(e.pointerId); me.ondrag?.(); });
  canvas.addEventListener('pointermove', (e) => { const r = canvas.getBoundingClientRect(); pointer = [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height]; if (grip) { const old = a; a = grip[2] + (e.clientX - grip[0]) / r.width * 3.6; spin = (a - old) * .7; if (e.pointerType === 'mouse') b = Math.max(-.7, Math.min(1.1, grip[3] + (e.clientY - grip[1]) / r.height * 2)); } });
  for (const k of ['pointerup', 'pointercancel', 'lostpointercapture']) canvas.addEventListener(k, () => { grip = null; held = false; }); canvas.addEventListener('pointerleave', () => { pointer = null; });
  const run = (ms, draw, delay = 0) => new Promise((done) => { if (still) return done(); fx.add({ t: performance.now() + delay, ms, draw, done }); });
  const comet = (from, to, c, ms, bend = .25, back = 0) => run(ms, (t) => { const p = at(from), q = at(to), h = t < .5 ? 2 * t * t : 1 - (2 - 2 * t) ** 2 / 2; for (let i = 0; i < 24; i++) { const u = h - i * .011; if (u < 0) break; const s = onpath(p, q, bend, u); ball(s[0], s[1], 4.4 * (1 - i / 26), INK[c], .8 * (1 - i / 24), 1.5); } const s = onpath(p, q, bend, h); ball(s[0], s[1], 2.4, INK.white, 1.2); }, back);
  const me = {
    seen: false, once, comet, INK, at, get D() { return D; }, get took() { return tick; }, frame: (t) => frame(t),
    place: (sx, sy, sz) => { const c = Math.cos(yaw), s = Math.sin(yaw), cp = Math.cos(pitch), sp = Math.sin(pitch), y = cp * sy + sp * sz, z1 = -sp * sy + cp * sz; return [c * sx - s * z1, y, s * sx + c * z1]; }, // a place as it looks from the front
    note: (id, p, c, tie) => { notes.set(id, { p, c, tie, on: true, t: still ? -1e4 : performance.now(), hot: -1e4 }); once(); }, drop: (id) => { notes.delete(id); once(); }, set: (id, v) => { const m = notes.get(id); if (m) m.on = v; once(); }, fire: (id) => { const m = notes.get(id); if (m) m.hot = performance.now(); },
    wave: (p, c = 'mint', ms = 1500, v = 1) => { if (!still) wave.push({ p, c: INK[c], t: performance.now(), ms, v }); },
    wall: (x, y, c, ms = 1100) => run(ms, (t) => { const q = at([x, y]), f = Math.sin(Math.min(1, t * 1.6) * 3.1416); for (let i = -40; i <= 40; i++) { const s = i / 40, X = q[0] - Math.cos(s * 1.2) * 46 * D + 46 * D, Y = q[1] + Math.sin(s * 1.2) * 62 * D; dot(X, Y, INK[c][0] * f * 1.6, INK[c][1] * f * 1.6, INK[c][2] * f * 1.6); halo(X, Y, INK[c][0] * f * .5, INK[c][1] * f * .5, INK[c][2] * f * .5); } }),
  };
  if (still) frame(0); return me;
}
