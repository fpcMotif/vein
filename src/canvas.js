// The 2D canvas. It writes what a script draws into a list of numbers, which canvas.rs replays when someone looks. It loads when a page first uses it.
(G, N, I) => {
"use strict";
let nextId = 1;
const gone = new FinalizationRegistry((id) => N.canvasFree(id));
const fail = (name, m) => new G.DOMException(m, name);
const ok = (...a) => { for (let i = 0; i < a.length; i++) if (!Number.isFinite(a[i])) return false; return true; };
const need = (n, a, what) => { if (a.length < n) throw new TypeError(what + ": " + n + " arguments required, but only " + a.length + " present"); };

// ---- colours
const colors = new Map();
const parsed = (s) => { let c = colors.get(s); if (c === undefined) { if (colors.size > 5000) colors.clear(); c = N.color(s, ""); if (c) for (let i = 0; i < 3; i++) c[i] = Math.round(c[i]); colors.set(s, c); } return c; };
const colorOf = (s, el) => { s = String(s).trim(); if (/^currentcolor$/i.test(s)) s = el && el.isConnected ? G.getComputedStyle(el).color : "#000000"; else if (/currentcolor|light-dark/i.test(s)) { const c = N.color(s, el && el.isConnected ? G.getComputedStyle(el).color : ""); if (c) for (let i = 0; i < 3; i++) c[i] = Math.round(c[i]); return c; } return parsed(s); };

// ---- matrices
const TAU = Math.PI * 2;
const times = (p, q) => [p[0] * q[0] + p[2] * q[1], p[1] * q[0] + p[3] * q[1], p[0] * q[2] + p[2] * q[3], p[1] * q[2] + p[3] * q[3], p[0] * q[4] + p[2] * q[5] + p[4], p[1] * q[4] + p[3] * q[5] + p[5]];
const mul4 = (p, q) => { const o = new Array(16); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) { let s = 0; for (let k = 0; k < 4; k++) s += p[k * 4 + r] * q[c * 4 + k]; o[c * 4 + r] = s; } return o; };
const flat = (m) => [m[0], m[1], 0, 0, m[2], m[3], 0, 0, 0, 0, 1, 0, m[4], m[5], 0, 1];
const NAMES = ["m11", "m12", "m13", "m14", "m21", "m22", "m23", "m24", "m31", "m32", "m33", "m34", "m41", "m42", "m43", "m44"], SHORT = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 };
const readMatrix = (v) => {
  if (v === undefined || v === null) return flat([1, 0, 0, 1, 0, 0]);
  if (typeof v === "string") {
    let m = flat([1, 0, 0, 1, 0, 0]); if (!v.trim() || v.trim() === "none") return m;
    for (const [, f, args] of v.matchAll(/([a-z0-9]+)\(([^)]*)\)/gi)) {
      const n = args.split(/[\s,]+/).filter(Boolean).map((s) => { const x = parseFloat(s); return s.endsWith("rad") ? x * 180 / Math.PI : s.endsWith("turn") ? x * 360 : x; }), M = new DOMMatrix();
      if (f === "matrix") M._m = flat(n); else if (f === "matrix3d") M._m = n; else if (f === "translate") M.translateSelf(n[0], n[1] || 0); else if (f === "translateX") M.translateSelf(n[0]); else if (f === "translateY") M.translateSelf(0, n[0]); else if (f === "translate3d") M.translateSelf(...n); else if (f === "scale") M.scaleSelf(n[0], n[1] ?? n[0]); else if (f === "scaleX") M.scaleSelf(n[0], 1); else if (f === "scaleY") M.scaleSelf(1, n[0]); else if (f === "rotate" || f === "rotateZ") M.rotateSelf(n[0]); else if (f === "skewX") M.skewXSelf(n[0]); else if (f === "skewY") M.skewYSelf(n[0]); else throw fail("SyntaxError", "Not a transform: " + v);
      m = mul4(m, M._m);
    }
    return m;
  }
  if (v._m) return v._m.slice();
  if (typeof v[Symbol.iterator] === "function") { const l = Array.from(v, Number); if (l.length === 6) return flat(l); if (l.length === 16) return l; throw new TypeError("A matrix has 6 or 16 numbers"); }
  const m = flat([1, 0, 0, 1, 0, 0]); NAMES.forEach((k, i) => { if (v[k] !== undefined) m[i] = +v[k]; }); for (const k in SHORT) if (v[k] !== undefined) m[SHORT[k]] = +v[k]; return m;
};
class DOMMatrixReadOnly {
  constructor(v) { this._m = readMatrix(v); }
  get is2D() { const m = this._m; return !m[2] && !m[3] && !m[6] && !m[7] && !m[8] && !m[9] && m[10] === 1 && !m[11] && !m[14] && m[15] === 1; }
  get isIdentity() { return this._m.every((v, i) => v === (i % 5 ? 0 : 1)); }
  _new(m) { const r = new DOMMatrix(); r._m = m; return r; }
  multiply(o) { return this._new(mul4(this._m, readMatrix(o))); }
  translate(x, y, z) { return this._new(this._m.slice()).translateSelf(x, y, z); }
  scale(...a) { return this._new(this._m.slice()).scaleSelf(...a); }
  scaleNonUniform(x = 1, y = 1) { return this.scale(x, y); }
  rotate(...a) { return this._new(this._m.slice()).rotateSelf(...a); }
  rotateFromVector(x, y) { return this.rotate(Math.atan2(y || 0, x || 0) * 180 / Math.PI); }
  rotateAxisAngle(x, y, z, a) { return this._new(this._m.slice()).rotateAxisAngleSelf(x, y, z, a); }
  skewX(a) { return this._new(this._m.slice()).skewXSelf(a); } skewY(a) { return this._new(this._m.slice()).skewYSelf(a); }
  flipX() { return this.multiply([-1, 0, 0, 1, 0, 0]); } flipY() { return this.multiply([1, 0, 0, -1, 0, 0]); }
  inverse() { return this._new(this._m.slice()).invertSelf(); }
  transformPoint(p = {}) { const m = this._m, x = p.x || 0, y = p.y || 0, z = p.z || 0, w = p.w ?? 1, f = (i) => m[i] * x + m[i + 4] * y + m[i + 8] * z + m[i + 12] * w; return new G.DOMPoint(f(0), f(1), f(2), f(3)); }
  toFloat32Array() { return new Float32Array(this._m); } toFloat64Array() { return new Float64Array(this._m); }
  toJSON() { const o = { is2D: this.is2D, isIdentity: this.isIdentity }; for (const k in SHORT) o[k] = this[k]; for (const k of NAMES) o[k] = this[k]; return o; }
  toString() { return this.is2D ? "matrix(" + [0, 1, 4, 5, 12, 13].map((i) => this._m[i]).join(", ") + ")" : "matrix3d(" + this._m.join(", ") + ")"; }
  static fromMatrix(o) { return new this(o); } static fromFloat32Array(a) { return new this(a); } static fromFloat64Array(a) { return new this(a); }
}
class DOMMatrix extends DOMMatrixReadOnly {
  multiplySelf(o) { this._m = mul4(this._m, readMatrix(o)); return this; } preMultiplySelf(o) { this._m = mul4(readMatrix(o), this._m); return this; }
  translateSelf(x = 0, y = 0, z = 0) { return this.multiplySelf([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1]); }
  scaleSelf(x = 1, y = x, z = 1, ox = 0, oy = 0, oz = 0) { this.translateSelf(ox, oy, oz); this.multiplySelf([x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1]); return this.translateSelf(-ox, -oy, -oz); }
  rotateSelf(x = 0, y, z) { if (y === undefined && z === undefined) return this.rotateAxisAngleSelf(0, 0, 1, x); return this.rotateAxisAngleSelf(0, 0, 1, z || 0).rotateAxisAngleSelf(0, 1, 0, y || 0).rotateAxisAngleSelf(1, 0, 0, x); }
  rotateAxisAngleSelf(x = 0, y = 0, z = 0, a = 0) { const l = Math.hypot(x, y, z); if (!l) return this; x /= l; y /= l; z /= l; a *= Math.PI / 180; const c = Math.cos(a), s = Math.sin(a), t = 1 - c; return this.multiplySelf([t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0, t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0, t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0, 0, 0, 0, 1]); }
  skewXSelf(a = 0) { return this.multiplySelf([1, 0, Math.tan(a * Math.PI / 180), 1, 0, 0]); } skewYSelf(a = 0) { return this.multiplySelf([1, Math.tan(a * Math.PI / 180), 0, 1, 0, 0]); }
  invertSelf() { // Gauss and Jordan
    const n = 4, a = [], m = this._m; for (let r = 0; r < n; r++) { a.push([]); for (let c = 0; c < n; c++) a[r].push(m[c * 4 + r]); for (let c = 0; c < n; c++) a[r].push(r === c ? 1 : 0); }
    for (let c = 0; c < n; c++) { let p = c; for (let r = c; r < n; r++) if (Math.abs(a[r][c]) > Math.abs(a[p][c])) p = r; if (!a[p][c]) { this._m = m.map(() => NaN); return this; } [a[c], a[p]] = [a[p], a[c]]; const d = a[c][c]; for (let k = 0; k < 8; k++) a[c][k] /= d; for (let r = 0; r < n; r++) if (r !== c) { const f = a[r][c]; if (f) for (let k = 0; k < 8; k++) a[r][k] -= f * a[c][k]; } }
    for (let r = 0; r < n; r++) for (let c = 0; c < n; c++) m[c * 4 + r] = a[r][c + 4] + 0; return this; }
  setMatrixValue(s) { this._m = readMatrix(s); return this; }
}
const fields = (from, set) => { const put = (k, i) => { const d = Object.getOwnPropertyDescriptor(from.prototype, k) || {}; Object.defineProperty(from.prototype, k, { configurable: true, enumerable: true, get: d.get || function () { return this._m[i]; }, set: set ? function (v) { this._m[i] = +v; } : undefined }); }; NAMES.forEach(put); for (const k in SHORT) put(k, SHORT[k]); };
fields(DOMMatrixReadOnly, false); fields(DOMMatrix, true);
const two = (v) => { const m = readMatrix(v); return [m[0], m[1], m[4], m[5], m[12], m[13]]; };

// ---- paths. A path is a list of the same numbers as in canvas.rs, with its texts in `s`
const radii = (w, h, r) => {
  const one = (v) => { const n = typeof v === "object" && v !== null ? [+(v.x ?? 0), +(v.y ?? 0)] : [+v, +v]; if (n[0] < 0 || n[1] < 0) throw new RangeError("A radius cannot be negative"); return n; };
  const l = (r === undefined ? [0] : typeof r === "object" && r !== null && typeof r[Symbol.iterator] === "function" ? [...r] : [r]).map(one);
  if (!l.length || l.length > 4) throw new RangeError("One to four radii, please");
  const [a, b = a, c = a, d = b] = l, W = Math.abs(w), H = Math.abs(h), fit = (z, s) => s > 0 ? z / s : 1, k = Math.min(1, fit(W, a[0] + b[0]), fit(W, c[0] + d[0]), fit(H, a[1] + d[1]), fit(H, b[1] + c[1])); return [a, b, c, d].map((r) => [r[0] * k, r[1] * k]);
};
const pathMethods = {
  moveTo(x, y) { x = +x; y = +y; if (ok(x, y)) this._op.push(4, x, y); },
  lineTo(x, y) { x = +x; y = +y; if (ok(x, y)) this._op.push(5, x, y); },
  quadraticCurveTo(a, b, x, y) { a = +a; b = +b; x = +x; y = +y; if (ok(a, b, x, y)) this._op.push(6, a, b, x, y); },
  bezierCurveTo(a, b, c, d, x, y) { a = +a; b = +b; c = +c; d = +d; x = +x; y = +y; if (ok(a, b, c, d, x, y)) this._op.push(7, a, b, c, d, x, y); },
  arc(x, y, r, a, b, back) { x = +x; y = +y; r = +r; a = +a; b = +b; if (!ok(x, y, r, a, b)) return; if (r < 0) throw fail("IndexSizeError", "The radius is negative"); this._op.push(8, x, y, r, r, 0, a, b, back ? 1 : 0); },
  ellipse(x, y, rx, ry, turn, a, b, back) { x = +x; y = +y; rx = +rx; ry = +ry; turn = +turn; a = +a; b = +b; if (!ok(x, y, rx, ry, turn, a, b)) return; if (rx < 0 || ry < 0) throw fail("IndexSizeError", "The radius is negative"); this._op.push(8, x, y, rx, ry, turn, a, b, back ? 1 : 0); },
  arcTo(a, b, c, d, r) { a = +a; b = +b; c = +c; d = +d; r = +r; if (!ok(a, b, c, d, r)) return; if (r < 0) throw fail("IndexSizeError", "The radius is negative"); this._op.push(9, a, b, c, d, r); },
  rect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (ok(x, y, w, h)) this._op.push(11, x, y, w, h); },
  roundRect(x, y, w, h, r) { x = +x; y = +y; w = +w; h = +h; if (!ok(x, y, w, h)) return; if (r !== undefined && (typeof r !== "object" ? !ok(+r) : typeof r[Symbol.iterator] === "function" ? ![...r].every((v) => typeof v === "object" && v ? ok(+(v.x ?? 0), +(v.y ?? 0)) : ok(+v)) : !ok(+(r.x ?? 0), +(r.y ?? 0)))) return; r = radii(w, h, r); const flip = w < 0 !== h < 0; if (w < 0) { x += w; w = -w; r = [r[1], r[0], r[3], r[2]]; } if (h < 0) { y += h; h = -h; r = [r[3], r[2], r[1], r[0]]; } this._op.push(12, x, y, w, h, flip ? 1 : 0, ...r[0], ...r[1], ...r[2], ...r[3]); },
  closePath() { this._op.push(13); },
};
const mix = (C, o) => { for (const k of Object.keys(o)) Object.defineProperty(C.prototype, k, { value: o[k], writable: true, configurable: true, enumerable: true }); };
class Path2D {
  constructor(p) { this._op = []; this._st = []; if (p instanceof Path2D) this.addPath(p); else if (p !== undefined) { this._op.push(42, 0); this._st.push(String(p)); } }
  addPath(p, m) { if (!(p instanceof Path2D)) throw new TypeError("Not a Path2D"); const o = p._op.slice(), st = p._st.slice(); if (m !== undefined) this._op.push(43, ...two(m)); this._add(o, st, this); if (m !== undefined) this._op.push(44); }
  _add(o, st, to) { if (!st.length) { for (let i = 0; i < o.length; i++) to._op.push(o[i]); return; } const k = to._st.length; to._st.push(...st); eachOp(o, (at, n) => { to._op.push(o[at]); if (o[at] === 42) to._op.push(o[at + 1] + k); else for (let i = 1; i <= n; i++) to._op.push(o[at + i]); }); }
}
mix(Path2D, pathMethods);
const SIZE = { 4: 2, 5: 2, 6: 4, 7: 6, 8: 8, 9: 5, 11: 4, 12: 13, 13: 0, 42: 1, 43: 6, 44: 0 };
const eachOp = (o, f) => { for (let i = 0; i < o.length; i += SIZE[o[i]] + 1) f(i, SIZE[o[i]]); };

// ---- paints
class CanvasGradient { addColorStop(at, c) { at = +at; if (!Number.isFinite(at)) throw new TypeError("Not a number"); if (at < 0 || at > 1) throw fail("IndexSizeError", "A stop lies between 0 and 1"); const v = colorOf(c); if (!v) throw fail("SyntaxError", "Not a color: " + c); let i = this._s.length; while (i && this._s[i - 1][0] > at) i--; this._s.splice(i, 0, [at, v[0], v[1], v[2], v[3]]); } }
const gradient = (kind, v) => { const g = Object.create(CanvasGradient.prototype); g._k = kind; g._v = v; g._s = []; return g; };
class CanvasPattern { setTransform(m) { this._m = two(m); } }
class TextMetrics {}
class ImageData {
  constructor(a, b, c, o) {
    if (arguments.length < 2) throw new TypeError("ImageData: 2 arguments required"); if (typeof a === "object") { const w = b >>> 0; if (!(a instanceof Uint8ClampedArray)) throw new TypeError("Not a Uint8ClampedArray"); if (!w || a.length % (4 * w) || !a.length) throw fail("InvalidStateError", "The size does not fit the data"); const h = a.length / 4 / w; if (c !== undefined && c >>> 0 !== h) throw fail("IndexSizeError", "The height does not fit the data"); this._w = w; this._h = h; Object.defineProperty(this, "data", { value: a, enumerable: true }); }
    else { this._w = a >>> 0; this._h = b >>> 0; if (!this._w || !this._h) throw fail("IndexSizeError", "The size is zero"); Object.defineProperty(this, "data", { value: new Uint8ClampedArray(this._w * this._h * 4), enumerable: true }); }
  }
  get width() { return this._w; } get height() { return this._h; } get colorSpace() { return "srgb"; } get pixelFormat() { return "rgba-unorm8"; }
}
class ImageBitmap { get width() { return this._sf ? this._sf.w : 0; } get height() { return this._sf ? this._sf.h : 0; } close() { this._sf = null; } }
const surface = (w, h) => { const s = { id: nextId++, w, h, tainted: false }; gone.register(s, s.id); return s; };

// ---- the context
const BLENDS = ["source-over", "source-in", "source-out", "source-atop", "destination-over", "destination-in", "destination-out", "destination-atop", "lighter", "copy", "xor", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity", "clear"];
const CAPS = ["butt", "round", "square"], JOINS = ["miter", "round", "bevel"], ALIGN = ["start", "end", "left", "right", "center"], VARIANTS = ["normal", "small-caps", "all-small-caps", "petite-caps", "all-petite-caps", "unicase", "titling-caps"], BASE = ["alphabetic", "top", "hanging", "middle", "ideographic", "bottom"];
const fresh = () => ({ m: [1, 0, 0, 1, 0, 0], fill: "#000000", stroke: "#000000", alpha: 1, blend: 0, width: 1, cap: 0, join: 0, miter: 10, dash: [], dashAt: 0, shadow: "rgba(0, 0, 0, 0)", sc: [0, 0, 0, 0], blur: 0, sx: 0, sy: 0, font: "10px sans-serif", align: 0, base: 0, dir: "inherit", space: "0px", words: "0px", kern: "auto", stretch: "normal", caps: "normal", render: "auto", lang: "inherit", smooth: true, quality: "low", filter: "none" });
class Base {
  _start(canvas, sf, opts) { this.canvas = canvas; this._sf = sf; this._opts = opts; this._op = []; this._st = []; this._s = fresh(); this._saved = []; this._textSent = false; }
  // Sends what was drawn so far to the native side
  _send() { const o = this._op; if (o.length) { this._op = []; N.canvas(this._sf.id, new Float64Array(o), this._st.join("\0")); this._st = []; } }
  _did() { if (!this._dirty) { this._dirty = true; I.draws(this.canvas); } if (this._op.length > 200000) this._send(); }
  _str(s) { this._st.push(s.replaceAll("\0", " ")); return this._st.length - 1; }
  _clean() { this._op = []; this._st = []; this._s = fresh(); this._saved = []; this._textSent = false; this._op.push(45); this._did(); }
  reset() { this._clean(); }
  isContextLost() { return false; }
  getContextAttributes() { return { alpha: true, colorSpace: "srgb", desynchronized: false, willReadFrequently: false, ...this._opts }; }
  save() { const s = this._s; this._saved.push({ ...s, m: s.m.slice(), dash: s.dash.slice() }); this._op.push(0); }
  restore() { const s = this._saved.pop(); if (!s) return; this._s = s; this._op.push(1); this._textSent = false; }

  // transforms
  _mat(m) { this._s.m = m; this._op.push(2, m[0], m[1], m[2], m[3], m[4], m[5]); }
  transform(a, b, c, d, e, f) { a = +a; b = +b; c = +c; d = +d; e = +e; f = +f; if (ok(a, b, c, d, e, f)) this._mat(times(this._s.m, [a, b, c, d, e, f])); }
  setTransform(a, b, c, d, e, f) { const m = arguments.length <= 1 ? two(a) : [+a, +b, +c, +d, +e, +f]; if (ok(...m)) this._mat(m); }
  resetTransform() { this._mat([1, 0, 0, 1, 0, 0]); }
  getTransform() { return new DOMMatrix(this._s.m); }
  scale(x, y) { this.transform(x, 0, 0, y, 0, 0); }
  translate(x, y) { this.transform(1, 0, 0, 1, x, y); }
  rotate(a) { const c = Math.cos(a), s = Math.sin(a); this.transform(c, s, -s, c, 0, 0); }

  // state
  get globalAlpha() { return this._s.alpha; } set globalAlpha(v) { v = +v; if (v >= 0 && v <= 1) { this._s.alpha = v; this._op.push(25, v); } }
  get globalCompositeOperation() { return BLENDS[this._s.blend]; } set globalCompositeOperation(v) { const i = BLENDS.indexOf(String(v)); if (i >= 0) { this._s.blend = i; this._op.push(26, i); } }
  get lineWidth() { return this._s.width; } set lineWidth(v) { v = +v; if (v > 0 && v < Infinity) { this._s.width = v; this._op.push(27, v); } }
  get lineCap() { return CAPS[this._s.cap]; } set lineCap(v) { const i = CAPS.indexOf(String(v)); if (i >= 0) { this._s.cap = i; this._op.push(28, i); } }
  get lineJoin() { return JOINS[this._s.join]; } set lineJoin(v) { const i = JOINS.indexOf(String(v)); if (i >= 0) { this._s.join = i; this._op.push(29, i); } }
  get miterLimit() { return this._s.miter; } set miterLimit(v) { v = +v; if (v > 0 && v < Infinity) { this._s.miter = v; this._op.push(30, v); } }
  setLineDash(l) { l = Array.from(l, Number); if (!l.every((v) => v >= 0 && v < Infinity)) return; if (l.length & 1) l = l.concat(l); this._s.dash = l; this._dash(); } getLineDash() { return this._s.dash.slice(); }
  get lineDashOffset() { return this._s.dashAt; } set lineDashOffset(v) { v = +v; if (Number.isFinite(v)) { this._s.dashAt = v; this._dash(); } }
  _dash() { const d = this._s.dash, on = d.some((v) => v > 0) ? d : []; this._op.push(31, on.length, ...on, this._s.dashAt); }
  get shadowColor() { return this._s.shadow; } set shadowColor(v) { const c = colorOf(v, this.canvas); if (c) { this._s.shadow = c[4]; this._s.sc = c; this._shadow(); } }
  get shadowBlur() { return this._s.blur; } set shadowBlur(v) { v = +v; if (v >= 0 && v < Infinity) { this._s.blur = v; this._shadow(); } }
  get shadowOffsetX() { return this._s.sx; } set shadowOffsetX(v) { v = +v; if (Number.isFinite(v)) { this._s.sx = v; this._shadow(); } }
  get shadowOffsetY() { return this._s.sy; } set shadowOffsetY(v) { v = +v; if (Number.isFinite(v)) { this._s.sy = v; this._shadow(); } }
  _shadow() { const s = this._s, c = s.sc; this._op.push(32, c[0], c[1], c[2], c[3], s.blur, s.sx, s.sy); }
  get imageSmoothingEnabled() { return this._s.smooth; } set imageSmoothingEnabled(v) { this._s.smooth = !!v; this._smooth(); }
  get imageSmoothingQuality() { return this._s.quality; } set imageSmoothingQuality(v) { if (["low", "medium", "high"].includes(String(v))) { this._s.quality = String(v); this._smooth(); } }
  _smooth() { this._op.push(35, !this._s.smooth ? 0 : this._s.quality === "low" ? 1 : 2); }
  get filter() { return this._s.filter; } set filter(v) { v = String(v); this._s.filter = v; this._op.push(36, this._str(v)); }

  // paints
  get fillStyle() { return this._s.fill; } set fillStyle(v) { this._paint(0, "fill", v); }
  get strokeStyle() { return this._s.stroke; } set strokeStyle(v) { this._paint(1, "stroke", v); }
  _paint(line, k, v) { if (typeof v === "string" && v === this._s[k]) return; if (v instanceof CanvasGradient || v instanceof CanvasPattern) { this._s[k] = v; return; } const c = colorOf(v, this.canvas); if (c) { this._s[k] = c[4]; this._op.push(20 + line, c[0], c[1], c[2], c[3]); } }
  // A gradient can change after it was chosen, so it is sent when it is used
  _use(line) { const p = line ? this._s.stroke : this._s.fill; if (typeof p === "string") return;
    if (p instanceof CanvasGradient) { const o = this._op; o.push(22, line, p._k, p._v[0], p._v[1], p._v[2], p._v[3] || 0, p._v[4] || 0, p._v[5] || 0, p._s.length); for (const s of p._s) o.push(s[0], s[1], s[2], s[3], s[4]); }
    else { if (p._sf.tainted) this._sf.tainted = true; this._op.push(22, line, 3, p._sf.id, p._x, p._y, ...p._m); } }
  createLinearGradient(a, b, c, d) { need(4, arguments, "createLinearGradient"); const v = [+a, +b, +c, +d]; if (!ok(...v)) throw new TypeError("Not a number"); return gradient(0, v); }
  createRadialGradient(a, b, c, d, e, f) { need(6, arguments, "createRadialGradient"); const v = [+a, +b, +c, +d, +e, +f]; if (!ok(...v)) throw new TypeError("Not a number"); if (c < 0 || f < 0) throw fail("IndexSizeError", "The radius is negative"); return gradient(1, v); }
  createConicGradient(a, x, y) { need(3, arguments, "createConicGradient"); const v = [+a, +x, +y]; if (!ok(...v)) throw new TypeError("Not a number"); return gradient(2, v); }
  createPattern(src, how) { how = how === null || how === "" ? "repeat" : String(how); if (!["repeat", "repeat-x", "repeat-y", "no-repeat"].includes(how)) throw fail("SyntaxError", "Not a repetition: " + how); const from = source(src); if (!from) return null; const sf = surface(from.w, from.h); N.canvasCopy(sf.id, from.id, 0, 0, from.w, from.h, from.w, from.h, true); sf.tainted = from.tainted; const p = Object.create(CanvasPattern.prototype); p._sf = sf; p._x = how === "repeat" || how === "repeat-x" ? 1 : 0; p._y = how === "repeat" || how === "repeat-y" ? 1 : 0; p._m = [1, 0, 0, 1, 0, 0]; return p; }

  // drawing
  beginPath() { this._op.push(3); }
  _path(p, f) { this._op.push(40, 3); Path2D.prototype._add(p._op, p._st, this); f(); this._op.push(41); }
  fill(a, b) { const p = a instanceof Path2D, rule = p ? b : a; if (rule !== undefined && rule !== "nonzero" && rule !== "evenodd") throw new TypeError("Not a fill rule: " + rule); const go = () => { this._use(0); this._op.push(14, rule === "evenodd" ? 1 : 0); }; if (p) this._path(a, go); else go(); this._did(); }
  stroke(p) { if (p !== undefined && !(p instanceof Path2D)) throw new TypeError("Not a Path2D"); const go = () => { this._use(1); this._op.push(15); }; if (p) this._path(p, go); else go(); this._did(); }
  clip(a, b) { const p = a instanceof Path2D, rule = p ? b : a; if (rule !== undefined && rule !== "nonzero" && rule !== "evenodd") throw new TypeError("Not a fill rule: " + rule); const go = () => this._op.push(16, rule === "evenodd" ? 1 : 0); if (p) this._path(a, go); else go(); }
  fillRect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!ok(x, y, w, h) || !w || !h) return; this._use(0); this._op.push(17, x, y, w, h); this._did(); }
  strokeRect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!ok(x, y, w, h) || !w && !h) return; this._use(1); this._op.push(18, x, y, w, h); this._did(); }
  clearRect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!ok(x, y, w, h) || !w || !h) return; this._op.push(19, x, y, w, h); this._did(); }
  _hit(line, a, b, c, d) { let p = null; if (a instanceof Path2D) { p = a; a = b; b = c; c = d; } a = +a; b = +b; if (!ok(a, b)) return false; if (p) { this._op.push(40, 3); Path2D.prototype._add(p._op, p._st, this); } this._send(); const r = N.canvasHit(this._sf.id, a, b, line, c === "evenodd"); if (p) this._op.push(41); return r; }
  isPointInPath(a, b, c, d) { return this._hit(false, a, b, c, d); }
  isPointInStroke(a, b, c) { return this._hit(true, a, b, c); }
  drawFocusIfNeeded() {}

  // text
  get font() { return this._s.font; } set font(v) { v = String(v); const f = fontOf(v, this.canvas); if (f) { this._s.font = f; this._textSent = false; } }
  get textAlign() { return ALIGN[this._s.align]; } set textAlign(v) { const i = ALIGN.indexOf(String(v)); if (i >= 0) { this._s.align = i; this._textSent = false; } }
  get textBaseline() { return BASE[this._s.base]; } set textBaseline(v) { const i = BASE.indexOf(String(v)); if (i >= 0) { this._s.base = i; this._textSent = false; } }
  get direction() { return this._s.dir; } set direction(v) { if (["ltr", "rtl", "inherit"].includes(String(v))) { this._s.dir = String(v); this._textSent = false; } }
  get letterSpacing() { return this._s.space; } set letterSpacing(v) { this._length("space", v); }
  get wordSpacing() { return this._s.words; } set wordSpacing(v) { this._length("words", v); }
  _length(k, v) { const m = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(px|em|rem|pt|pc|in|cm|mm|q|ch|ex|vw|vh|lh|cap|ic)$/i.exec(String(v).trim()); if (m) { this._s[k] = +m[1] + m[2].toLowerCase(); this._textSent = false; } }
  _choice(k, v, l) { if (l.includes(v = String(v))) { this._s[k] = v; this._textSent = false; } }
  get fontKerning() { return this._s.kern; } set fontKerning(v) { this._choice("kern", v, ["auto", "normal", "none"]); }
  get fontStretch() { return this._s.stretch; } set fontStretch(v) { this._choice("stretch", v, ["ultra-condensed", "extra-condensed", "condensed", "semi-condensed", "normal", "semi-expanded", "expanded", "extra-expanded", "ultra-expanded"]); }
  get fontVariantCaps() { return this._s.caps; } set fontVariantCaps(v) { this._choice("caps", v, VARIANTS); }
  get textRendering() { return this._s.render; } set textRendering(v) { this._choice("render", v, ["auto", "optimizeSpeed", "optimizeLegibility", "geometricPrecision"]); }
  get lang() { return this._s.lang; } set lang(v) { this._s.lang = String(v); }
  _space(v) { if (v === "0px") return 0; const em = parseFloat(this._s.font.match(/([\d.]+)px/)?.[1] || 10), n = parseFloat(v), u = v.replace(/^[^a-z]*/, ""); return u === "ch" ? n * N.canvasText("0", this._s.font, 0, 0, false, 0, 0, 0)[0] : n * unit(u, em); }
  _look() { const s = this._s; return VARIANTS.indexOf(/(^| )small-caps /.test(s.font) && s.caps === "normal" ? "small-caps" : s.caps) + (s.kern === "none" ? 16 : 0); }
  _rtl() { const s = this._s; return s.dir === "rtl" || s.dir === "inherit" && this.canvas.isConnected && this._direction() === "rtl"; }
  _direction() { const e = this.canvas.closest && this.canvas.closest("[dir]"); return e ? e.getAttribute("dir") : "ltr"; }
  _text(line, t, x, y, most) { x = +x; y = +y; if (!ok(x, y) || most !== undefined && !(+most > 0)) return; const s = this._s; if (!this._textSent) { this._op.push(33, this._str(s.font), s.align, s.base, this._rtl() ? 1 : 0, this._space(s.space), this._space(s.words), this._look()); this._textSent = true; } this._use(line); this._op.push(37, line, this._str(String(t)), x, y, most === undefined ? -1 : +most); this._did(); }
  fillText(t, x, y, most) { need(3, arguments, "fillText"); this._text(0, t, x, y, most); }
  strokeText(t, x, y, most) { need(3, arguments, "strokeText"); this._text(1, t, x, y, most); }
  measureText(t) { const s = this._s, v = N.canvasText(String(t), s.font, s.align, s.base, this._rtl(), this._space(s.space), this._space(s.words), this._look()), r = new TextMetrics(); ["width", "actualBoundingBoxLeft", "actualBoundingBoxRight", "actualBoundingBoxAscent", "actualBoundingBoxDescent", "fontBoundingBoxAscent", "fontBoundingBoxDescent"].forEach((k, i) => { r[k] = v[i] + 0; }); const at = v[7], up = v[5] - at, down = v[6] + at, em = parseFloat(s.font.match(/([\d.]+)px/)?.[1] || 10), k = up + down > 0 ? em / (up + down) : 1; r.emHeightAscent = up * k + at; r.emHeightDescent = down * k - at; r.alphabeticBaseline = at + 0; r.hangingBaseline = up * .8 + at; r.ideographicBaseline = at - down; return r; }

  // pictures
  drawImage(src, ...a) {
    if (a.length !== 2 && a.length !== 4 && a.length !== 8) throw new TypeError("drawImage: wrong number of arguments"); const from = source(src); a = a.map(Number); if (!from || !ok(...a)) return;
    let [sx, sy, sw, sh, dx, dy, dw, dh] = a.length === 8 ? a : [0, 0, from.w, from.h, a[0], a[1], a[2] ?? from.vw ?? from.w, a[3] ?? from.vh ?? from.h];
    if (sw < 0) { sx += sw; sw = -sw; } if (sh < 0) { sy += sh; sh = -sh; } if (!sw || !sh || !dw || !dh) return; if (dw < 0) { dx += dw; dw = -dw; } if (dh < 0) { dy += dh; dh = -dh; }
    // Only the part of the source that is there is drawn
    const l = Math.max(sx, 0), t = Math.max(sy, 0), r = Math.min(sx + sw, from.w), b = Math.min(sy + sh, from.h); if (l >= r || t >= b) return; const kx = dw / sw, ky = dh / sh; dx += (l - sx) * kx; dy += (t - sy) * ky;
    if (from.tainted) this._sf.tainted = true; this._op.push(38, from.id, l, t, r - l, b - t, dx, dy, (r - l) * kx, (b - t) * ky); this._did(); if (from.once || from.ctx === this) this._send();
  }
  createImageData(a, b) { if (a === null || arguments.length === 1 && !(a instanceof ImageData)) throw new TypeError("Not an ImageData"); return typeof a === "object" && a !== null ? new ImageData(a.width, a.height) : new ImageData(size(a), size(b)); }
  getImageData(x, y, w, h) { need(4, arguments, "getImageData"); x = int(x); y = int(y); w = int(w); h = int(h); if (!w || !h) throw fail("IndexSizeError", "The size is zero"); if (this._sf.tainted) throw fail("SecurityError", "The canvas has a picture from another site"); if (w < 0) { x += w; w = -w; } if (h < 0) { y += h; h = -h; } if (w * h > 0x20000000) throw new TypeError("The size is too large"); const d = new ImageData(w, h); this._send(); N.canvasGet(this._sf.id, x, y, w, h, new Uint8Array(d.data.buffer)); return d; }
  putImageData(d, x, y, a = 0, b = 0, w = d.width, h = d.height) { if (!(d instanceof ImageData)) throw new TypeError("Not an ImageData"); x = int(x); y = int(y); a = int(a); b = int(b); w = int(w); h = int(h); if (w < 0) { a += w; w = -w; } if (h < 0) { b += h; h = -h; } if (a < 0) { w += a; a = 0; } if (b < 0) { h += b; b = 0; } w = Math.min(w, d.width - a); h = Math.min(h, d.height - b); if (w <= 0 || h <= 0) return; this._send(); N.canvasPut(this._sf.id, d.width, new Uint8Array(d.data.buffer, d.data.byteOffset, d.data.byteLength), a, b, w, h, x + a, y + b); this._did(); }
}
const int = (v) => { v = +v; if (!Number.isFinite(v)) throw new TypeError("Not a number"); return Math.trunc(v); }, size = (v) => { v = Math.abs(int(v)); if (!v) throw fail("IndexSizeError", "The size is zero"); return v; };
mix(Base, pathMethods);
// Turns a font into the way it is written back: in order, with its size in pixels
const fonts = new Map(), GENERIC = /^(serif|sans-serif|monospace|cursive|fantasy|system-ui|ui-serif|ui-sans-serif|ui-monospace|ui-rounded|math|emoji)$/i;
const unit = (u, em) => ({ px: 1, pt: 4 / 3, pc: 16, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, q: 24 / 25.4, em, "%": em / 100, ex: em / 2, ch: em / 2, cap: em * .7, ic: em, lh: em * 1.2, rem: rootSize(), rex: rootSize() / 2, rch: rootSize() / 2, rcap: rootSize() * .7, ric: rootSize(), vw: (G.innerWidth || 0) / 100, vh: G.innerHeight / 100, vmin: Math.min(G.innerWidth, G.innerHeight) / 100, vmax: Math.max(G.innerWidth, G.innerHeight) / 100 })[u];
const sizeIn = (el) => parseFloat(G.getComputedStyle(el).fontSize) || 16, rootSize = () => G.document ? sizeIn(G.document.documentElement) : 16;
const WORDS = { "xx-small": 9, "x-small": 10, small: 13, medium: 16, large: 18, "x-large": 24, "xx-large": 32, "xxx-large": 48 };
const family = (t) => { const l = t.match(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[^,"']+|,/g); if (!l || l.join("") !== t) return null; const out = []; let want = true; for (let p of l) { p = p.trim(); if (!p) continue; if (p === ",") { if (want) return null; want = true; continue; } if (!want) return null; want = false; if (p[0] === '"') out.push(p); else if (p[0] === "'") out.push('"' + p.slice(1, -1).replace(/"/g, '\\"') + '"'); else if (!/^-?(?:[a-z_\u0080-\uffff]|\\.)(?:[\w\u0080-\uffff-]|\\.)*(?: +-?(?:[a-z_\u0080-\uffff]|\\.)(?:[\w\u0080-\uffff-]|\\.)*)*$/i.test(p) || /^(inherit|initial|unset|revert|default)$/i.test(p)) return null; else out.push(GENERIC.test(p) ? p.toLowerCase() : p); } return want ? null : out.join(", "); };
const readFont = (v, el) => {
  const t = v.trim().replace(/\s+/g, " "), m = /(?:^| )((?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?(px|pt|pc|in|cm|mm|q|em|rem|ex|ch|cap|ic|rex|rch|rcap|ric|lh|vw|vh|vmin|vmax|%)|(?:xx?x?-)?(?:small|large)|medium|smaller|larger)(?: ?\/ ?[\w.%-]+)? (.+)$/i.exec(t); if (!m) return null;
  let style = "", caps = "", weight = "", width = "", normal = 0;
  for (const w of t.slice(0, m.index).toLowerCase().split(" ")) { if (!w) continue; if (w === "normal") normal++; else if (/^(italic|oblique)$/.test(w) && !style) style = w; else if (w === "small-caps" && !caps) caps = w; else if ((/^(bold|bolder|lighter)$/.test(w) || +w >= 1 && +w <= 1000) && !weight) weight = w; else if (/^(ultra-|extra-|semi-)?(condensed|expanded)$/.test(w) && !width) width = w; else return null; }
  if (normal + !!style + !!caps + !!weight + !!width > 4) return null;
  const f = family(m[3]); if (!f) return null; const u = m[2] && m[2].toLowerCase(), rel = !u && /er$/i.test(m[1]) || u && !/^(px|pt|pc|in|cm|mm|q)$/.test(u), em = rel ? el && el.isConnected ? sizeIn(el) : 10 : 10;
  const size = u ? parseFloat(m[1]) * unit(u, em) : /er$/i.test(m[1]) ? em * (/^s/i.test(m[1]) ? 1 / 1.2 : 1.2) : WORDS[m[1].toLowerCase()];
  return { rel, css: [style, caps, weight === "400" ? "" : weight === "700" ? "bold" : weight, width, +size.toFixed(4) + "px", f].filter(Boolean).join(" ") };
};
const fontOf = (v, el) => { let f = fonts.get(v); if (f !== undefined) return f; f = readFont(v, el); if (f && f.rel) return f.css; if (fonts.size > 500) fonts.clear(); fonts.set(v, f = f && f.css); return f; };
const bare = () => { throw new TypeError("Illegal constructor"); };
class CanvasRenderingContext2D { constructor() { bare(); } }
class OffscreenCanvasRenderingContext2D { constructor() { bare(); } }
for (const k of Reflect.ownKeys(Base.prototype)) if (k !== "constructor") { const d = Object.getOwnPropertyDescriptor(Base.prototype, k); d.enumerable = k[0] !== "_"; for (const C of [CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D]) Object.defineProperty(C.prototype, k, d); }

// ---- what can be drawn: another canvas, a picture on the page, or an ImageBitmap
function source(s) {
  if (s instanceof ImageBitmap) { if (!s._sf) throw fail("InvalidStateError", "The bitmap is closed"); return s._sf; }
  if (s instanceof OffscreenCanvas || G.HTMLCanvasElement && s instanceof G.HTMLCanvasElement) { if (!s.width || !s.height) throw fail("InvalidStateError", "The canvas is empty"); const c = s._cx; if (!c) { const sf = surface(s.width, s.height); N.canvasSize(sf.id, s.width, s.height); return sf; } if (!c._sf) throw fail("InvalidStateError", "The canvas was given away"); c._send(); return { id: c._sf.id, w: s.width, h: s.height, tainted: c._sf.tainted, ctx: c, once: true }; }
  const p = I.picture && I.picture(s, surface); if (p === undefined) throw new TypeError("This cannot be drawn on a canvas"); return p;
}
const contextOf = (el, kind, opts, C) => {
  if (kind === undefined) throw new TypeError("getContext: 1 argument required"); kind = String(kind);
  if (el._cx) return el._ck === kind ? el._cx : null;
  if (kind === "bitmaprenderer") { const c = { canvas: el, _sf: surface(el.width, el.height), _send() {}, _dirty: false, transferFromImageBitmap(b) { const from = b && b._sf; this._sf = from || surface(el.width, el.height); if (!from) N.canvasSize(this._sf.id, el.width, el.height); else b.close(); I.draws(el); this._dirty = true; } }; N.canvasSize(c._sf.id, el.width, el.height); el._ck = kind; return el._cx = c; }
  if (kind !== "2d") return null;
  const c = Object.create(C.prototype), sf = surface(el.width, el.height); N.canvasSize(sf.id, sf.w, sf.h); c._start(el, sf, opts); el._ck = kind; I.live && I.live(el); return el._cx = c;
};
// Setting the size, even to what it was, empties a canvas
const resized = (el) => { const c = el._cx; if (!c) return; const s = c._sf, w = el.width, h = el.height; if (s.w !== w || s.h !== h) { s.w = w; s.h = h; N.canvasSize(s.id, w, h); } s.tainted = false; if (c._clean) c._clean(); };
const file = (el, type, q) => { const c = el._cx; if (!el.width || !el.height) return null; let s = c && c._sf; if (!s) { s = surface(el.width, el.height); N.canvasSize(s.id, s.w, s.h); } if (s.tainted) throw fail("SecurityError", "The canvas has a picture from another site"); if (c) c._send(); type = String(type || "image/png").toLowerCase(); const jpeg = type === "image/jpeg"; q = typeof q === "number" && q >= 0 && q <= 1 ? q : .92; return new G.Blob([N.canvasFile(s.id, jpeg ? Math.round(q * 100) : -1)], { type: jpeg ? type : "image/png" }); };
const base64 = (b) => { let s = ""; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192)); return G.btoa(s); };
const toDataURL = (el, type, q) => { const f = file(el, type, q); return f ? "data:" + f.type + ";base64," + base64(f._b) : "data:,"; };

class OffscreenCanvas extends G.EventTarget {
  constructor(w, h) { super(); if (arguments.length < 2) throw new TypeError("OffscreenCanvas: 2 arguments required"); this._w = w >>> 0; this._h = h >>> 0; }
  get width() { return this._w; } set width(v) { this._w = v >>> 0; resized(this); } get height() { return this._h; } set height(v) { this._h = v >>> 0; resized(this); }
  getContext(k, o) { if (this._gone) throw fail("InvalidStateError", "The canvas was given away"); return contextOf(this, k, o, OffscreenCanvasRenderingContext2D); }
  convertToBlob(o = {}) { try { const f = file(this, o.type, o.quality); return f ? Promise.resolve(f) : Promise.reject(fail("IndexSizeError", "The canvas is empty")); } catch (e) { return Promise.reject(e); } }
  transferToImageBitmap() { const c = this._cx; if (!c) throw fail("InvalidStateError", "The canvas has no context"); c._send(); const b = bitmap(c._sf, 0, 0, this._w, this._h, this._w, this._h); c._op.push(19, -1e5, -1e5, 2e5, 2e5); return b; }
}
const bitmap = (from, x, y, w, h, tw, th, smooth = true, flip = false) => { const sf = surface(tw, th), b = Object.create(ImageBitmap.prototype); N.canvasCopy(sf.id, from.id, x, y, w, h, tw, th, smooth, flip); sf.tainted = from.tainted; b._sf = sf; return b; };
async function createImageBitmap(src, ...a) {
  const o = typeof a[a.length - 1] === "object" ? a.pop() : {}; let from;
  if (src instanceof G.Blob) { const id = nextId++, s = N.canvasDecode(id, src._b); if (!s) throw fail("InvalidStateError", "The picture could not be read"); from = { id, w: s[0], h: s[1], tainted: false }; gone.register(from, id); }
  else if (src instanceof ImageData) { from = surface(src.width, src.height); N.canvasSize(from.id, from.w, from.h); N.canvasPut(from.id, src.width, new Uint8Array(src.data.buffer, src.data.byteOffset, src.data.byteLength), 0, 0, src.width, src.height, 0, 0); }
  else { from = source(src); if (!from) throw fail("InvalidStateError", "The picture is not ready"); }
  let [x, y, w, h] = a.length >= 4 ? a.map(int) : [0, 0, from.w, from.h]; if (!w || !h) throw new RangeError("The size is zero"); if (w < 0) { x += w; w = -w; } if (h < 0) { y += h; h = -h; }
  const tw = o.resizeWidth || (o.resizeHeight ? Math.round(w * o.resizeHeight / h) : w), th = o.resizeHeight || (o.resizeWidth ? Math.round(h * o.resizeWidth / w) : h);
  return bitmap(from, x, y, w, h, tw, th, o.resizeQuality !== "pixelated", o.imageOrientation === "flipY");
}
// Pictures that came with a message
const kept = (id, w, h) => { const s = { id, w, h, tainted: false }; gone.register(s, id); return s; }, bitmapOf = (sf, tainted) => { const b = Object.create(ImageBitmap.prototype); sf.tainted = !!tainted; b._sf = sf; return b; };
return { kept, bitmap: bitmapOf, context: (el, k, o) => contextOf(el, k, o, CanvasRenderingContext2D), resized, toDataURL, file, surface, classes: { DOMMatrix, DOMMatrixReadOnly, WebKitCSSMatrix: DOMMatrix, Path2D, CanvasGradient, CanvasPattern, TextMetrics, ImageData, ImageBitmap, CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D, OffscreenCanvas, createImageBitmap } };
}
