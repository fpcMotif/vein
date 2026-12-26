// element.animate(), the Web Animations API. It loads when a page first uses it.
(G, N, I) => {
"use strict";
const kebab = (k) => k === "cssFloat" ? "float" : k === "cssOffset" ? "offset" : k.startsWith("--") ? k : k.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
const plain = new Set(["offset", "easing", "composite", "computedOffset"]);
const bad = (m) => new TypeError(m);

// ---- easing
const bezier = (a, b, c, d) => { const at = (p, q, t) => ((1 - 3 * q + 3 * p) * t + (3 * q - 6 * p)) * t * t + 3 * p * t; return (x) => {
  if (x <= 0) return x * (a > 0 ? b / a : b === 0 && c > 0 ? d / c : 0); if (x >= 1) return 1 + (x - 1) * (c < 1 ? (d - 1) / (c - 1) : c === 1 && a < 1 ? (b - 1) / (a - 1) : 0);
  let lo = 0, hi = 1, t = x; for (let i = 0; i < 40; i++) { const e = at(a, c, t) - x; if (Math.abs(e) < 1e-7) break; if (e > 0) hi = t; else lo = t; t = (lo + hi) / 2; } return at(b, d, t); }; };
const named = { linear: (x) => x, ease: bezier(.25, .1, .25, 1), "ease-in": bezier(.42, 0, 1, 1), "ease-out": bezier(0, 0, .58, 1), "ease-in-out": bezier(.42, 0, .58, 1), "step-start": (x, before) => before ? 0 : 1, "step-end": (x) => x >= 1 ? 1 : 0 };
const easings = new Map();
function easing(s) {
  s = String(s).trim().toLowerCase(); let f = named[s] || easings.get(s); if (f) return f;
  const m = /^([a-z-]+)\((.*)\)$/.exec(s), a = m && m[2].split(",").map((x) => x.trim());
  if (m && m[1] === "cubic-bezier" && a.length === 4) { const n = a.map(Number); if (n.every(isFinite) && n[0] >= 0 && n[0] <= 1 && n[2] >= 0 && n[2] <= 1) f = bezier(...n); }
  else if (m && m[1] === "steps" && +a[0] > 0) { const n = +a[0], how = a[1] || "end", up = /start|both/.test(how) ? 1 : 0, all = how === "jump-none" ? n - 1 : how === "jump-both" ? n + 1 : n; if (all > 0) f = (x, before) => { let k = Math.floor(x * n) + up; if (before && x * n % 1 === 0) k--; if (x >= 0 && k < 0) k = 0; if (x <= 1 && k > all) k = all; return k / all; }; }
  else if (m && m[1] === "linear" && a.length > 1) { const p = []; for (const x of a) { const w = x.split(/\s+/), v = +w.find((y) => !y.endsWith("%")), at = w.filter((y) => y.endsWith("%")).map((y) => parseFloat(y) / 100); if (!isFinite(v)) throw bad("Not an easing: " + s); if (!at.length) p.push([null, v]); else for (const o of at) p.push([o, v]); }
    if (p[0][0] === null) p[0][0] = 0; if (p[p.length - 1][0] === null) p[p.length - 1][0] = Math.max(1, ...p.map((x) => x[0] || 0)); spread(p);
    f = (x) => { let i = 1; while (i < p.length - 1 && x > p[i][0]) i++; const [o, v] = p[i - 1], [q, w] = p[i]; return q === o ? w : v + (w - v) * (x - o) / (q - o); }; }
  if (!f) throw bad("Not an easing: " + s); easings.set(s, f); return f;
}
/** Fills in the places that were left out, evenly between their neighbours. */
function spread(p) { for (let i = 1; i < p.length; i++) if (p[i][0] === null) { let j = i; while (p[j][0] === null) j++; const a = p[i - 1][0], b = p[j][0]; for (let k = i; k < j; k++) p[k][0] = a + (b - a) * (k - i + 1) / (j - i + 1); } }

// ---- values between two values
const parts = new Map();
function split(s) {
  let r = parts.get(s); if (r) return r; r = []; if (parts.size > 2000) parts.clear();
  const re = /((?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\([^()]*\)|#[0-9a-f]{3,8}\b)|(?<![\w-])([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(%|[a-z]+)?|([a-z][\w-]*(?!\())/gi; let last = 0, m;
  const text = (t) => { if (t) r.push(t.replace(/\s+/g, " ")); };
  while ((m = re.exec(s))) { const c = m[1] || m[4] ? N.color(m[0], "") : null; if (m[4] && !c) continue; text(s.slice(last, m.index)); last = re.lastIndex; r.push(m[2] !== undefined ? { n: +m[2], u: (m[3] || "").toLowerCase() } : { c }); }
  text(s.slice(last)); parts.set(s, r); return r;
}
const lerp = (a, b, p) => a + (b - a) * p, short = (n) => String(+n.toFixed(5));
function blend(k, a, b, p) {
  if (a === b || p === 0) return a; if (p === 1) return b;
  if (k === "visibility") return a === "visible" || b === "visible" ? p > 0 && p < 1 ? "visible" : p <= 0 ? a : b : p < .5 ? a : b;
  if (a === "none" && b !== "none") a = still(k, b); else if (b === "none") b = still(k, a);
  const x = split(a), y = split(b); if (x.length !== y.length) return p < .5 ? a : b;
  let o = ""; for (let i = 0; i < x.length; i++) { const v = x[i], w = y[i];
    if (typeof v === "string" || typeof w === "string") { if (v !== w) return p < .5 ? a : b; o += v; }
    else if (v.c || w.c) { if (!v.c || !w.c) return p < .5 ? a : b; const al = Math.min(1, Math.max(0, lerp(v.c[3], w.c[3], p))); o += "rgba(" + [0, 1, 2].map((j) => short(al ? Math.min(255, Math.max(0, lerp(v.c[j] * v.c[3], w.c[j] * w.c[3], p) / al)) : 0)).join(", ") + ", " + short(al) + ")"; }
    else if (v.u === w.u || v.n === 0 && !v.u || w.n === 0 && !w.u) { const n = lerp(v.n, w.n, p); o += k === "z-index" || k === "order" ? Math.round(n) : short(n) + (v.u || w.u); }
    else if (!v.u || !w.u) return p < .5 ? a : b;
    else o += "calc(" + short(v.n * (1 - p)) + v.u + " + " + short(w.n * p) + w.u + ")"; }
  return o;
}
/** What "none" means next to a list of functions or shadows. */
const still = (k, s) => /shadow/.test(k) ? s.replace(/((?:rgba?|hsla?)\([^()]*\)|#[0-9a-f]+)|([+-]?[\d.]+)([a-z]*)/gi, (_, c, n, u) => c ? "transparent" : "0" + u) : s.replace(/([\w-]+)\(([^()]*)\)/g, (_, f, a) => /^matrix/.test(f) ? f + (f === "matrix" ? "(1, 0, 0, 1, 0, 0)" : "(1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1)") : f + "(" + a.replace(/[+-]?(\d+\.?\d*|\.\d+)/g, /^(scale|brightness|contrast|saturate|opacity)/i.test(f) ? "1" : "0") + ")");

// ---- key frames and timing
function read(input) {
  let l = []; if (input == null) return l;
  if (typeof input[Symbol.iterator] === "function") l = [...input].map((f) => ({ ...f }));
  else { const own = {}, n = {}; for (const k in input) (plain.has(k) ? own : n)[k] = [].concat(input[k]);
    const at = new Map(); for (const k in n) n[k].forEach((v, i, a) => { const o = a.length === 1 ? 1 : i / (a.length - 1); if (!at.has(o)) at.set(o, { computedOffset: o }); at.get(o)[k] = v; });
    l = [...at.values()].sort((a, b) => a.computedOffset - b.computedOffset); l.forEach((f, i) => { if (own.offset && own.offset[i] !== undefined) f.offset = own.offset[i]; if (own.easing) f.easing = own.easing[i % own.easing.length]; if (own.composite) f.composite = own.composite[i % own.composite.length]; }); if (!own.offset) l.forEach((f) => f._o = f.computedOffset); }
  let was = 0; for (const f of l) { f.offset = f.offset == null ? null : +f.offset; if (f.offset !== null && !(f.offset >= was && f.offset <= 1)) throw bad("The offsets must go up from 0 to 1"); if (f.offset !== null) was = f.offset; easing(f.easing = f.easing || "linear"); }
  const p = l.map((f) => [f.offset ?? f._o ?? null]); if (p.length) { if (p[p.length - 1][0] === null) p[p.length - 1][0] = 1; if (p[0][0] === null) p[0][0] = 0; spread(p); }
  return l.map((f, i) => { const o = { offset: f.offset, computedOffset: p[i][0], easing: f.easing, composite: f.composite || "auto" }; for (const k in f) if (!plain.has(k) && k !== "_o") o[k] = String(f[k]); return o; });
}
function timing(o) {
  const t = { delay: 0, endDelay: 0, fill: "auto", iterationStart: 0, iterations: 1, duration: "auto", direction: "normal", easing: "linear" };
  if (typeof o === "number") t.duration = o; else if (o) for (const k in t) if (o[k] !== undefined) t[k] = o[k];
  return check(t);
}
function check(t) { if (t.duration !== "auto" && !(+t.duration >= 0)) throw bad("Not a duration: " + t.duration); if (!(t.iterations >= 0)) throw bad("Not a count: " + t.iterations); if (!(t.iterationStart >= 0)) throw bad("Not a start: " + t.iterationStart); easing(t.easing); return t; }

class AnimationEffect {
  constructor(t) { this._t = t; } getTiming() { return { ...this._t }; }
  updateTiming(o = {}) { this._t = check({ ...this._t, ...o }); if (this._a) this._a._update(); }
  getComputedTiming() { const t = this._t, d = this._long, c = this._run(this._a ? this._a.currentTime : null); return { ...t, fill: t.fill === "auto" ? "none" : t.fill, duration: d, activeDuration: d * t.iterations || 0, endTime: this._end, localTime: this._a ? this._a.currentTime : null, progress: c ? c.p : null, currentIteration: c ? c.i : null }; }
  get _long() { return this._t.duration === "auto" ? 0 : +this._t.duration; } get _end() { const t = this._t; return Math.max(0, t.delay + (this._long * t.iterations || 0) + t.endDelay); }
  /** How far it is at a time: the share of one round, and which round. Nothing when it has no effect then. */
  _run(now, back) {
    if (now === null) return null; const t = this._t, d = this._long, all = d * t.iterations || 0, end = this._end, begin = Math.max(Math.min(t.delay, end), 0), stop = Math.max(Math.min(t.delay + all, end), 0);
    let phase = now < begin || back && now === begin ? "before" : now > stop || !back && now === stop ? "after" : "active", x;
    if (phase === "before") { if (t.fill !== "backwards" && t.fill !== "both") return null; x = Math.max(now - t.delay, 0); } else if (phase === "after") { if (t.fill !== "forwards" && t.fill !== "both") return null; x = Math.max(Math.min(now - t.delay, all), 0); } else x = now - t.delay;
    let whole = d ? x / d : phase === "before" ? 0 : t.iterations; whole += t.iterationStart;
    let one = whole === Infinity ? t.iterationStart % 1 : whole % 1; if (one === 0 && phase !== "before" && x === all && t.iterations !== 0) one = 1; const i = phase === "after" && t.iterations === Infinity ? Infinity : one === 1 ? Math.floor(whole) - 1 : Math.floor(whole);
    const flip = t.direction === "reverse" || t.direction === "alternate" && i % 2 === 1 || t.direction === "alternate-reverse" && i % 2 === 0; const dir = flip ? 1 - one : one;
    return { p: easing(t.easing)(dir, phase === "before" && !flip || phase === "after" && flip), i };
  }
}
class KeyframeEffect extends AnimationEffect {
  constructor(el, frames, o) { if (el instanceof KeyframeEffect) { super({ ...el._t }); this.target = el.target; this._k = el._k; this.composite = el.composite; } else { super(timing(o)); this.target = el; this._k = read(frames); this.composite = o && o.composite || "replace"; } this.pseudoElement = o && o.pseudoElement || null; }
  getKeyframes() { return this._k.map((f) => ({ ...f })); } setKeyframes(f) { this._k = read(f); this._p = null; if (this._a) this._a._update(); }
  /** For each property its values in order. An end that was left out is what the element has by itself. */
  get _props() {
    if (this._p) return this._p; const m = new Map(), el = this.target, own = (k) => { const keep = el._fx; el._fx = ""; I.touch(el); const v = N_computed(el, k); el._fx = keep; I.touch(el); return v; };
    for (const f of this._k) for (const k in f) if (!plain.has(k)) { const c = kebab(k); if (!m.has(c)) m.set(c, []); if (f[k] !== "" && N.styleValid(c, f[k])) m.get(c).push([f.computedOffset, f[k], f.easing]); }
    for (const [k, l] of m) { if (!l.length) { m.delete(k); continue; } if (l[0][0] > 0) l.unshift([0, own(k), "linear"]); if (l[l.length - 1][0] < 1) l.push([1, own(k), "linear"]); if (this.composite === "add" && /^(transform|filter)$/.test(k)) { const o = own(k); if (o && o !== "none") for (const v of l) v[1] = v[1] === "none" ? o : o + " " + v[1]; } }
    return this._p = m;
  }
  _apply(now, back, out) { const c = this._run(now, back); if (!c || !this.target) return; for (const [k, l] of this._props) { let i = 0; while (i < l.length - 2 && c.p >= l[i + 1][0]) i++; const [a, v, e] = l[i], [b, w] = l[i + 1]; out.set(k, blend(k, v, w, b === a ? c.p < a ? 0 : 1 : easing(e)((c.p - a) / (b - a)))); } }
}
const N_computed = (el, k) => G.getComputedStyle(el).getPropertyValue(k);

// ---- animations
let time = N.now(), order = 1; const live = new Set(), shown = new Set();
class AnimationTimeline { get currentTime() { return time; } } class DocumentTimeline extends AnimationTimeline {} const timeline = new DocumentTimeline();
const promise = () => { let done, fail; const p = new Promise((a, b) => { done = a; fail = b; }); p.catch(() => {}); return { p, done, fail }; };
class Animation extends G.EventTarget {
  constructor(effect = null, line = timeline) { super(); this.id = ""; this._e = effect; this.timeline = line; this._s = null; this._hold = null; this._r = 1; this._o = order++; this._f = promise(); this._done = false; this.pending = false; this.replaceState = "active"; if (effect) effect._a = this; this._ready = Promise.resolve(this); }
  get effect() { return this._e; } set effect(e) { const old = this._e; if (old) { old._a = null; repaint(old.target); } this._e = e; if (e) e._a = this; this._update(); }
  get startTime() { return this._s; } set startTime(v) { if (v === null) { this._hold = this.currentTime; this._s = null; } else { this._s = +v; this._hold = null; } this._update(); }
  get currentTime() { return this._hold !== null ? this._hold : this._s === null ? null : (time - this._s) * this._r; }
  set currentTime(v) { if (v === null) { if (this.currentTime !== null) throw bad("An animation that runs has a time"); return; } if (this._hold !== null || this._s === null || this._r === 0) { this._hold = +v; if (!this._paused && this._s === null) this._s = null; } else this._s = time - v / this._r; this._update(true); }
  get playbackRate() { return this._r; } set playbackRate(v) { const t = this.currentTime; this._r = +v; if (t !== null) this.currentTime = t; }
  updatePlaybackRate(v) { this.playbackRate = v; } get ready() { return this._ready; } get finished() { return this._f.p; } get _end() { return this._e ? this._e._end : 0; }
  get playState() { const t = this.currentTime; if (t === null && !this._on2) return "idle"; if (this._paused) return "paused"; return t !== null && (this._r > 0 && t >= this._end || this._r < 0 && t <= 0) ? "finished" : "running"; }
  play() { const t = this.currentTime, end = this._end; let at = t; if (this._r >= 0 && (t === null || t < 0 || t >= end)) at = 0; else if (this._r < 0 && (t === null || t <= 0 || t > end)) { if (end === Infinity) throw new G.DOMException("It has no end to start from", "InvalidStateError"); at = end; } this._paused = false; this._on2 = true; if (this._r === 0) { this._hold = at; } else { this._s = time - at / this._r; this._hold = null; } this._update(); }
  pause() { let t = this.currentTime; if (t === null) t = this._r >= 0 ? 0 : this._end; this._hold = t; this._s = null; this._paused = this._on2 = true; this._update(); }
  reverse() { this._r = -this._r; const t = this.currentTime; if (this._s !== null && t !== null) { const was = (time - this._s) * -this._r; this._s = time - was / this._r; if (was < 0 || was > this._end) { this._s = null; this._hold = was; } } this.play(); }
  finish() { if (this._r === 0 || this._r > 0 && this._end === Infinity) throw new G.DOMException("It never ends", "InvalidStateError"); this._paused = false; this._on2 = true; this._hold = this._r > 0 ? this._end : 0; this._s = time - this._hold / this._r; this._update(true); }
  cancel() { if (this.playState !== "idle") { this._f.fail(new G.DOMException("The animation was cancelled", "AbortError")); this._f = promise(); this._done = false; I.later(() => I.fire(this, new G.AnimationPlaybackEvent("cancel", { currentTime: null, timelineTime: time }))); } this._s = this._hold = null; this._paused = this._on2 = false; live.delete(this); if (this._e) repaint(this._e.target); }
  persist() { this.replaceState = "persisted"; }
  commitStyles() { const el = this._e && this._e.target; if (!el) return; const m = new Map(); this._e._apply(this.currentTime, this._r < 0, m); for (const [k, v] of m) el.style.setProperty(k, v); }
  /** After a change: is it over, and what does the element look like now? */
  _update() {
    const state = this.playState; if (state === "idle") return; live.add(this);
    if (state === "finished") { if (this._hold === null) { this._hold = this._r > 0 ? Math.max(this._end, 0) : 0; if (this._s !== null && Math.abs((time - this._s) * this._r - this._hold) < 1e-6) this._hold = null; } if (!this._done) { this._done = true; const f = this._f; Promise.resolve().then(() => { if (this._done && this._f === f && this.playState === "finished") { f.done(this); I.later(() => I.fire(this, new G.AnimationPlaybackEvent("finish", { currentTime: this.currentTime, timelineTime: time }))); } }); } }
    else if (this._done) { this._done = false; this._f = promise(); }
    if (this._e) repaint(this._e.target); I.wanted();
  }
}
I.on(Animation.prototype, "finish", "cancel", "remove");
class AnimationPlaybackEvent extends G.Event { constructor(t, o = {}) { super(t, o); this.currentTime = o.currentTime ?? null; this.timelineTime = o.timelineTime ?? null; } }
const of = (el) => [...live].filter((a) => a._e && a._e.target === el).sort((a, b) => a._o - b._o);
function repaint(el) {
  if (!el) return; const out = new Map(); for (const a of of(el)) a._e._apply(a.currentTime, a._r < 0, out);
  let s = ""; for (const [k, v] of out) s += ";" + k + ":" + v + "!important"; if (s !== (el._fx || "")) { el._fx = s; I.touch(el); }
}
/** Before each picture. Returns whether something still moves. */
const frame = (now) => {
  time = now; let on = false; const els = new Set();
  for (const a of [...live]) { const s = a.playState; if (s === "running") { on = true; els.add(a._e && a._e.target); } else if (s === "finished" && !a._done) { a._update(); els.add(a._e && a._e.target); }
    // One that is over and left nothing behind can be forgotten
    if (s === "finished" && a._done && a._e && !a._e._run(a.currentTime, a._r < 0)) { live.delete(a); els.add(a._e.target); } }
  for (const el of els) repaint(el); return on;
};
return { frame, classes: { Animation, AnimationEffect, KeyframeEffect, AnimationTimeline, DocumentTimeline, AnimationPlaybackEvent }, timeline,
  animate(el, frames, o) { time = Math.max(time, N.now()); const a = new Animation(new KeyframeEffect(el, frames, o)); if (o && typeof o === "object" && o.id) a.id = o.id; a.play(); return a; },
  list: (el, deep) => [...live].filter((a) => { const t = a._e && a._e.target, s = a.playState; return t && (el === null || t === el || deep && el.contains(t)) && s !== "idle" && (s !== "finished" || a._e._run(a.currentTime, false)); }).sort((a, b) => a._o - b._o) };
}
