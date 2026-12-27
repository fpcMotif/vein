// Video and audio elements, and media that scripts put together themselves. Loaded when a page first uses one of them.
((G, N, D) => {
const { fire, timer, def, on } = D, fail = (n, m) => new G.DOMException(m, n);
const players = new Map(), strong = new Set(), waiting = new Set(), live = [];
const lost = new FinalizationRegistry((id) => { players.delete(id); N.mediaDo(id, 0); });
let nextId = 1;

class TimeRanges { constructor(l = []) { def(this, "_l", l); } get length() { return this._l.length / 2; } start(i) { return this._at(i, 0); } end(i) { return this._at(i, 1); } _at(i, k) { i >>>= 0; if (i >= this.length) throw fail("IndexSizeError", "There is no such range"); return this._l[i * 2 + k]; } }
class MediaError { constructor(code, message) { this.code = code; this.message = message; } }
for (const [i, k] of ["MEDIA_ERR_ABORTED", "MEDIA_ERR_NETWORK", "MEDIA_ERR_DECODE", "MEDIA_ERR_SRC_NOT_SUPPORTED"].entries()) MediaError[k] = MediaError.prototype[k] = i + 1;

const state = (el) => { let m = el._m; if (!m) { m = el._m = { id: 0, turn: 0, net: 0, ready: 0, paused: true, auto: true, waits: [], volume: 1, muted: el.hasAttribute("muted"), rate: 1, usual: 1, duration: NaN, w: 0, h: 0, from: null, seeking: false, ended: false, running: false, sound: true, here: [], played: [], error: null, src: "", tries: null, hold: null, object: null, meta: false, told: 0, poster: null, over: "", moved: 0, touched: false }; live.push(new WeakRef(el)); } return m; };
const now = (m) => m.id ? m.from !== null ? m.from : N.mediaRead(m.id)[2] : m.from || 0;
const later = (el, ...types) => { const m = el._m, turn = m.turn; timer(() => { for (const t of types) if (m.turn === turn) fire(el, new G.Event(t)); }, 0, [], false); };
const refuse = (m, e) => { for (const w of m.waits.splice(0)) w[1](e); };
const accept = (m) => { for (const w of m.waits.splice(0)) w[0](); };
const mark = (m) => { if (m.mark !== undefined) { const a = m.mark, b = now(m); m.mark = undefined; if (b > a) m.played.push([a, b]); } };

// ---- choosing what to play
function close(el) {
  const m = el._m; m.turn++; waiting.delete(el); strong.delete(el);
  if (m.id) { players.delete(m.id); N.mediaDo(m.id, 0); m.id = 0; }
  if (m.object && m.object._shut) m.object._shut(); m.object = m.hold = m.tries = null; m.meta = false;
}
function load(el) {
  const m = state(el), was = m.net;
  close(el);
  const at = was && m.ready ? 1 : 0; if (was === 2 || was === 1) later(el, "abort"); if (was) later(el, "emptied"); if (at) later(el, "timeupdate");
  if (!m.paused) { m.paused = true; refuse(m, fail("AbortError", "Something else is loaded now")); }
  Object.assign(m, { net: 3, ready: 0, duration: NaN, w: 0, h: 0, from: null, seeking: false, ended: false, running: false, auto: true, sound: true, here: [], played: [], mark: undefined, error: null, rate: m.usual, touched: false });
  choose(el);
}
// Takes the element's own address, or the first source inside it that works
function choose(el) {
  const m = el._m, turn = m.turn;
  Promise.resolve().then(() => {
    if (m.turn !== turn) return;
    if (m.given) { m.net = 2; later(el, "loadstart"); begin(el, m.given, ""); return; }
    const src = el.getAttribute("src");
    if (src !== null) { m.net = 2; later(el, "loadstart"); if (src === "") return broken(el, 4, "The address is empty"); m.src = D.resolve(src); prepare(el); return; }
    m.tries = { done: new Set() }; if (![...el.childNodes].some((c) => c._t === "source")) { m.net = 0; return; }
    m.net = 2; later(el, "loadstart"); next(el);
  });
}
function next(el) {
  const m = el._m;
  for (const s of el.childNodes) {
    if (s._t !== "source" || m.tries.done.has(s)) continue; m.tries.done.add(s); m.tries.last = s;
    const src = s.getAttribute("src"), type = s.getAttribute("type");
    if (!src || type && !N.mediaPlays(type)) { timer(() => fire(s, new G.Event("error")), 0, [], false); continue; }
    m.net = 2; m.src = D.resolve(src); prepare(el); return;
  }
  m.net = 3; waiting.delete(el);
}
function prepare(el) {
  const m = el._m, src = m.src, preload = (el.getAttribute("preload") || "").toLowerCase();
  if (preload === "none" && m.paused && !el.hasAttribute("autoplay")) { m.hold = () => begin(el, null, src, false); m.net = 1; later(el, "suspend"); } else begin(el, null, src, preload === "metadata" && m.paused && !el.hasAttribute("autoplay"));
}
function begin(el, object, src, meta) {
  const m = el._m; m.hold = null; m.net = 2;
  if (!object && src.startsWith("blob:")) { object = D.blobAt(src); if (!object) return broken(el, 4, "The blob is gone"); }
  m.meta = !object && !!meta;
  const id = m.id = nextId++, away = /^https?:/.test(src) && D.originOf(src) !== D.origin(), cors = away && el.hasAttribute("crossorigin");
  m.tainted = away && !cors; const part = /#(?:.*&)?t=(?:npt:)?(\d+(?:\.\d+)?)/.exec(src); if (part && m.from === null) m.from = +part[1]; players.set(id, new WeakRef(el)); strong.add(el); lost.register(el, id);
  if (object && object._mse) { N.mediaNew(id, 2); m.object = object; } else { if (object) N.mediaNew(id, 1, object._b); else N.mediaNew(id, 0, src, cors, m.meta); waiting.add(el); }
  N.mediaDo(id, 4, m.muted ? 0 : m.volume); if (m.rate !== 1) N.mediaDo(id, 3, m.rate); if (!m.paused) N.mediaDo(id, 1, 1);
  if (m.object) m.object._open(el, id);
}
function broken(el, code, why) {
  const m = el._m; waiting.delete(el); strong.delete(el);
  if (m.ready === 0 && m.tries) { const s = m.tries.last; if (m.id) { players.delete(m.id); N.mediaDo(m.id, 0); m.id = 0; } timer(() => fire(s, new G.Event("error")), 0, [], false); next(el); if (m.net !== 3) return; } else { m.error = new MediaError(m.ready ? code : 4, why); m.net = m.ready ? 1 : 3; later(el, "error"); }
  if (m.ready === 0) refuse(m, fail("NotSupportedError", why));
}

// The native side says that something changed
function news(id) {
  const el = players.get(id) && players.get(id).deref(), m = el && el._m; if (!m || m.id !== id || m.error) return;
  const v = N.mediaRead(id), [ready, long, at, w, h, bits, trouble] = v, say = [], old = m.ready, running = !!(bits & 1), ended = !!(bits & 2), seeking = !!(bits & 4);
  if (trouble) return broken(el, trouble, ["", "", "The file could not be loaded", "The file is broken", "Nothing here can be played"][trouble]);
  const here = v.slice(7), more = here.join() !== m.here.join(); m.here = here;
  if (long !== m.duration && !(long !== long && m.duration !== m.duration) && ready) { m.duration = long; say.push("durationchange"); }
  if ((w !== m.w || h !== m.h) && ready) { m.w = w; m.h = h; if (el._t === "video") { say.push("resize"); if (el._c && (m.touched || !el.hasAttribute("poster"))) { D.flush(); if (el._n) N.mediaSize(el._n, w, h); } } }
  m.ready = ready; m.sound = !!(bits & 16);
  if (!old && ready) { say.push("loadedmetadata"); if (m.from) { const t = m.from; m.from = null; seek(el, t); } else { m.from = null; if (m.meta) { waiting.delete(el); m.net = 1; say.push("suspend"); } } }
  if (old < 2 && ready >= 2 && !m.data) { m.data = true; waiting.delete(el); say.push("loadeddata"); }
  if (more && ready) say.push("progress");
  if (old < 3 && ready >= 3) { say.push("canplay", "canplaythrough"); if (el.hasAttribute("autoplay") && m.auto && m.paused && may(m)) { m.paused = false; m.touched = true; N.mediaDo(id, 1, 1); say.push("play"); } }
  if (m.seeking && !seeking && !(N.mediaRead(id)[5] & 4)) { m.seeking = false; say.push("timeupdate", "seeked"); }
  if (running !== m.running) { m.running = running; if (running) { m.mark = at; m.told = N.now(); say.push("playing"); accept(m); } else { mark(m); if (!m.paused && !ended && !m.seeking) say.push("waiting"); } }
  if (running && N.now() - m.told >= 240) { m.told = N.now(); say.push("timeupdate"); }
  if (ended && !m.ended) { if (el.hasAttribute("loop") && !m.paused) seek(el, 0); else { m.ended = true; say.push("timeupdate"); if (!m.paused) { m.paused = true; N.mediaDo(id, 1, 0); say.push("pause"); accept(m); } say.push("ended"); } }
  cues(el); if (!m.paused || m.ready < (m.meta ? 1 : 2)) strong.add(el); else strong.delete(el);
  if (say.length) { D.frameWanted(); later(el, ...say); }
}

// ---- playing
const may = (m) => D.acted() || m.muted || !m.volume || m.ready > 0 && !m.sound;
function play(el) {
  const m = state(el);
  return new Promise((ok, no) => {
    if (m.error && m.error.code === 4) return no(fail("NotSupportedError", m.error.message));
    if (!may(m)) return no(fail("NotAllowedError", "A page can only play sound after you have clicked or typed something in it"));
    m.auto = false; m.touched = true; if (m.net === 0) { load(el); m.auto = false; m.touched = true; }
    if (m.running && !m.paused) return ok();
    m.waits.push([ok, no]); if (m.ended) seek(el, 0);
    if (m.paused) { m.paused = false; strong.add(el); later(el, "play"); if (m.ready > 0 && m.ready < 3) later(el, "waiting"); }
    if (m.meta) { m.meta = false; if (m.net === 1) m.net = 2; }
    if (m.hold) m.hold(); else if (m.id) N.mediaDo(m.id, 1, 1);
  });
}
function pause(el) {
  const m = state(el); if (m.net === 0) load(el); m.auto = false;
  if (!m.paused) { mark(m); m.paused = true; m.running = false; if (m.id) N.mediaDo(m.id, 1, 0); later(el, "timeupdate", "pause"); refuse(m, fail("AbortError", "It was paused")); }
}
function seek(el, t) {
  const m = state(el); if (!m.ready || !m.id) { m.from = Math.max(0, t); return; }
  if (m.meta) { m.meta = false; if (m.net === 1) m.net = 2; }
  mark(m); m.running = false; t = Math.min(Math.max(0, t), m.duration === m.duration ? m.duration : t); m.touched = true; m.seeking = true; m.ended = false; N.mediaDo(m.id, 2, t); later(el, "seeking"); cues(el); D.frameWanted();
}
const loud = (el) => { const m = el._m; if (m.id) N.mediaDo(m.id, 4, m.muted ? 0 : m.volume); later(el, "volumechange"); D.frameWanted(); };
const number = (v) => { v = +v; if (!Number.isFinite(v)) throw new TypeError("Not a number"); return v; };

const members = {
  play() { return play(this); }, pause() { pause(this); }, load() { load(this); }, canPlayType(t) { return ["", "maybe", "probably"][N.mediaPlays(String(t))]; }, fastSeek(t) { seek(this, number(t)); },
  get paused() { return state(this).paused; }, get ended() { const m = state(this); return m.ended && !this.hasAttribute("loop"); }, get seeking() { return state(this).seeking; }, get duration() { return state(this).duration; }, get readyState() { return state(this).ready; }, get networkState() { return state(this).net; }, get error() { return state(this).error; },
  get currentTime() { return now(state(this)); }, set currentTime(t) { seek(this, number(t)); }, get currentSrc() { return state(this).src; },
  get volume() { return state(this).volume; }, set volume(v) { v = number(v); if (v < 0 || v > 1) throw fail("IndexSizeError", "The volume goes from 0 to 1"); const m = state(this); if (m.volume !== v) { m.volume = v; loud(this); } },
  get muted() { return state(this).muted; }, set muted(v) { const m = state(this); if (m.muted !== !!v) { m.muted = !!v; loud(this); } }, get defaultMuted() { return this.hasAttribute("muted"); }, set defaultMuted(v) { this.toggleAttribute("muted", !!v); },
  get playbackRate() { return state(this).rate; }, set playbackRate(v) { v = number(v); if (v < 0 || v > 16) throw fail("NotSupportedError", "This speed is not possible"); const m = state(this); if (m.rate === v) return; m.rate = v; if (m.id) N.mediaDo(m.id, 3, v); later(this, "ratechange"); },
  get defaultPlaybackRate() { return state(this).usual; }, set defaultPlaybackRate(v) { v = number(v); const m = state(this); if (m.usual !== v) { m.usual = v; later(this, "ratechange"); } }, preservesPitch: false,
  get buffered() { const m = state(this); return new TimeRanges(m.object && m.id ? N.mediaStore(m.id, 8) : m.here); }, get seekable() { const m = state(this); return new TimeRanges(m.ready && m.duration > 0 ? [0, m.duration === Infinity ? now(m) : m.duration] : []); },
  get played() { const m = state(this), l = m.played.slice(); if (m.mark !== undefined) l.push([m.mark, now(m)]); l.sort((a, b) => a[0] - b[0]); const o = []; for (const [a, b] of l) if (o.length && a <= o[o.length - 1] + 0.01) o[o.length - 1] = Math.max(b, o[o.length - 1]); else o.push(a, b); return new TimeRanges(o); },
  get srcObject() { return state(this).given || null; }, set srcObject(v) { if (v !== null && !(v instanceof MediaSource) && !(v instanceof G.Blob)) throw new TypeError("This cannot be played"); state(this).given = v; load(this); },
  get textTracks() { return tracksOf(this); }, addTextTrack(kind, label = "", language = "") { if (!KINDS.includes(kind)) throw new TypeError("Not a kind of text track: " + kind); const t = track(kind, String(label), String(language)); t._mode = "hidden"; t._ready = 2; tracksOf(this)._add(t, this); return t; },
};
const video = {
  get videoWidth() { return state(this).w; }, get videoHeight() { return state(this).h; }, getVideoPlaybackQuality() { return { creationTime: N.now(), totalVideoFrames: 0, droppedVideoFrames: 0, corruptedVideoFrames: 0 }; },
  requestVideoFrameCallback(f) { let last = -1; const m = state(this), look = (t) => { const at = now(m); if (m.ready >= 2 && at !== last && last !== -1) f(t, { presentationTime: t, expectedDisplayTime: t, width: m.w, height: m.h, mediaTime: at, presentedFrames: 0 }); else { last = at; ask.id = G.requestAnimationFrame(look); } }, ask = { id: G.requestAnimationFrame(look) }, id = (m.asks || (m.asks = [])).push(ask); return id; }, cancelVideoFrameCallback(id) { const a = (state(this).asks || [])[id - 1]; if (a) G.cancelAnimationFrame(a.id); },
};

// ---- subtitles and other text that goes with the time
const KINDS = ["subtitles", "captions", "descriptions", "chapters", "metadata"], hidden = Symbol(), sorted = (l) => l.sort((a, b) => a.startTime - b.startTime || b.endTime - a.endTime || a._at - b._at);
class TrackEvent extends G.Event { constructor(t, o = {}) { super(t, o); this.track = o.track || null; } }
class Listing { get length() { return this._l.length; } [Symbol.iterator]() { return this._l[Symbol.iterator](); } }
const listing = (C, l) => { const o = Object.create(C.prototype); def(o, "_l", l); return new Proxy(o, { get: (t, k) => typeof k === "string" && /^\d+$/.test(k) ? l[k] : Reflect.get(t, k, o), has: (t, k) => typeof k === "string" && /^\d+$/.test(k) ? k in l : k in t, set: (t, k, v) => typeof k === "string" && /^\d+$/.test(k) || Reflect.set(t, k, v, o), ownKeys: (t) => [...l.keys()].map(String).concat(Reflect.ownKeys(t)), getOwnPropertyDescriptor: (t, k) => typeof k === "string" && /^\d+$/.test(k) && k in l ? { value: l[k], enumerable: true, configurable: true, writable: false } : Reflect.getOwnPropertyDescriptor(t, k) }); };
class TextTrackCueList extends Listing { getCueById(id) { id = String(id); return id === "" ? null : this._l.find((c) => c.id === id) || null; } }
class TextTrackList extends G.EventTarget { get length() { return this._l.length; } [Symbol.iterator]() { return this._l[Symbol.iterator](); } getTrackById(id) { id = String(id); return id === "" ? null : this._l.find((t) => t.id === id) || null; }
  _add(t, el) { t._el = new WeakRef(el); // Track elements come first, in the order of the page
    let i = this._l.length; if (t._node) { i = 0; for (let n = t._node._q; n; n = n._q) if (n._tt) { const k = this._l.indexOf(n._tt); if (k >= 0) { i = k + 1; break; } } } this._l.splice(i, 0, t); for (; i < this._l.length; i++) this[i] = this._l[i]; timer(() => fire(this, new TrackEvent("addtrack", { track: t })), 0, [], false); }
  _drop(t) { const i = this._l.indexOf(t); if (i < 0) return; this._l.splice(i, 1); for (let k = i; k <= this._l.length; k++) if (k < this._l.length) this[k] = this._l[k]; else delete this[k]; t._el = null; timer(() => fire(this, new TrackEvent("removetrack", { track: t })), 0, [], false); } } on(TextTrackList.prototype, "addtrack", "removetrack", "change");
const tracksOf = (el) => { const m = state(el); if (!m.texts) { m.texts = Object.create(TextTrackList.prototype); def(m.texts, "_l", []); } return m.texts; };
const owner = (t) => t._el && t._el.deref();
class TextTrack extends G.EventTarget {
  get kind() { return this._node ? this._node.kind : this._kind; } get label() { return this._node ? this._node.label : this._label; } get language() { return this._node ? this._node.srclang : this._lang; } get id() { return this._node ? this._node.id : ""; } get inBandMetadataTrackDispatchType() { return ""; }
  get mode() { return this._mode; } set mode(v) { if (!["disabled", "hidden", "showing"].includes(v) || v === this._mode) return; this._mode = v; if (this._node) fetchText(this._node); const el = owner(this); if (el) { cues(el); const l = tracksOf(el); timer(() => fire(l, new G.Event("change")), 0, [], false); D.frameWanted(); } }
  get cues() { return this._mode === "disabled" ? null : this._list; } get activeCues() { return this._mode === "disabled" ? null : this._nowList; }
  addCue(c) { if (!(c instanceof TextTrackCue)) throw new TypeError("Not a cue"); if (c._track) c._track.removeCue(c); c._track = this; c._at = cueCount++; this._l.push(c); sorted(this._l); const el = owner(this); if (el) { cues(el); D.frameWanted(); } }
  removeCue(c) { const i = this._l.indexOf(c); if (i < 0) throw fail("NotFoundError", "The cue is not in this track"); this._l.splice(i, 1); c._track = null; const a = this._now.indexOf(c); if (a >= 0) { this._now.splice(a, 1); D.frameWanted(); } }
} on(TextTrack.prototype, "cuechange"); let cueCount = 0;
const track = (kind, label, lang, node = null) => { const t = Object.create(TextTrack.prototype), l = [], active = []; for (const [k, v] of Object.entries({ _kind: kind, _label: label, _lang: lang, _node: node, _l: l, _list: listing(TextTrackCueList, l), _now: active, _nowList: listing(TextTrackCueList, active), _mode: "disabled", _ready: 0, _el: null })) def(t, k, v); return t; };
class TextTrackCue extends G.EventTarget { constructor(k) { super(); if (k !== hidden) throw new TypeError("Illegal constructor"); } get track() { return this._track || null; } get startTime() { return this._from; } set startTime(v) { this._from = number(v); this._moved(); } get endTime() { return this._to; } set endTime(v) { v = +v; if (v !== v || v === -Infinity) throw new TypeError("Not a time"); this._to = v; this._moved(); } _moved() { const t = this._track; if (t) { sorted(t._l); const el = owner(t); if (el) cues(el); } } } on(TextTrackCue.prototype, "enter", "exit");
class VTTCue extends TextTrackCue { constructor(a, b, text) { super(hidden); if (arguments.length < 3) throw new TypeError("A cue needs a start, an end and a text"); a = number(a); b = +b; if (b !== b || b === -Infinity) throw new TypeError("Not a time"); for (const [k, v] of Object.entries({ _track: null, _from: a, _to: b, _at: 0 })) def(this, k, v); Object.assign(this, { id: "", pauseOnExit: false, text: String(text), region: null, vertical: "", snapToLines: true, line: "auto", lineAlign: "start", position: "auto", positionAlign: "auto", size: 100, align: "center" }); }
  getCueAsHTML() { const f = document.createDocumentFragment(); let at = f; const open = [];
    for (const w of this.text.match(/<[^>]*>?|[^<]+/g) || []) {
      const m = /^<(\/?)([a-z]*|[\d:.]+)((?:\.[^\s.>]+)*)(?:\s+([^>]*))?>?$/.exec(w); if (w[0] !== "<") { at.append(plain(w)); continue; } if (!m) continue; const [, end, name, classes, more] = m;
      if (end) { if (open.length && open[open.length - 1][0] === name || name === "ruby" && open.length > 1 && open[open.length - 1][0] === "rt") { if (name === "ruby" && open[open.length - 1][0] === "rt") open.pop(); open.pop(); at = open.length ? open[open.length - 1][1] : f; } continue; }
      if (/^\d/.test(name)) continue;
      const tag = { b: "b", i: "i", u: "u", ruby: "ruby", rt: "rt", c: "span", v: "span", lang: "span" }[name]; if (!tag || name === "rt" && !(open.length && open[open.length - 1][0] === "ruby")) continue; const n = document.createElement(tag); if (classes) n.className = classes.slice(1).replace(/\./g, " "); if (name === "v" && more) n.title = plain(more.trim().replace(/\s+/g, " ")); if (name === "lang" && more) n.lang = more.trim(); at.append(n); open.push([name, at = n]);
    } return f; } }
const plain = (s) => s.replace(/<[^>]*>/g, "").replace(/&(amp|lt|gt|nbsp|lrm|rlm);/g, (_, n) => ({ amp: "&", lt: "<", gt: ">", nbsp: "\u00a0", lrm: "\u200e", rlm: "\u200f" })[n]);
const seconds = (s) => { const m = /^(?:(\d{2,}):)?([0-5]\d):([0-5]\d)\.(\d{3})$/.exec(s); return m ? (+m[1] || 0) * 3600 + +m[2] * 60 + +m[3] + +m[4] / 1000 : NaN; };
function readText(s) {
  s = s.replace(/^\ufeff/, "").replace(/\0/g, "\ufffd").replace(/\r\n?/g, "\n"); if (!/^WEBVTT(?:[ \t\n]|$)/.test(s)) return null;
  const all = [], l = s.split("\n"); let i = 1; while (i < l.length && l[i] !== "" && !l[i].includes("-->")) i++;
  for (; i < l.length; i++) {
    if (l[i] === "") continue; let id = "";
    if (!l[i].includes("-->")) { id = l[i++]; if (i >= l.length || !l[i].includes("-->")) { while (i < l.length && l[i] !== "" && !l[i].includes("-->")) i++; if (i >= l.length || l[i] === "") continue; id = ""; } }
    const m = /^\s*(\S+?)\s*-->\s*(\S+)(.*)$/.exec(l[i]), a = m ? seconds(m[1]) : NaN, b = m ? seconds(m[2]) : NaN, text = []; while (i + 1 < l.length && l[i + 1] !== "" && !l[i + 1].includes("-->")) text.push(l[++i]);
    if (!(b > a)) continue; const c = new VTTCue(a, b, text.join("\n")); c.id = id; all.push(c);
    for (const w of m[3].trim().split(/\s+/)) { const k = w.slice(0, w.indexOf(":")), [v, side] = w.slice(k.length + 1).split(","), n = parseFloat(v), part = /^\d+(\.\d+)?%$/.test(v) && n <= 100; if (k === "align" && ["start", "center", "end", "left", "right"].includes(v)) c.align = v; else if (k === "vertical" && (v === "rl" || v === "lr")) c.vertical = v; else if (k === "size" && part) c.size = n; else if (k === "position" && part) { c.position = n; if (["line-left", "center", "line-right"].includes(side)) c.positionAlign = side; } else if (k === "line" && (part || /^-?\d+$/.test(v))) { c.line = n; c.snapToLines = !part; if (["start", "center", "end"].includes(side)) c.lineAlign = side; } }
  }
  return all;
}
// Loads the file of a track element once something wants its text
function fetchText(n) {
  const t = trackOf(n), src = n.getAttribute("src"); if (t._mode === "disabled" || !owner(t) || src === null || t._src === src) return; def(t, "_src", src); t._ready = 1; for (const c of t._l) c._track = null; t._l.length = 0; t._now.length = 0;
  const end = (good) => { t._ready = good ? 2 : 3; fire(n, new G.Event(good ? "load" : "error")); const el = owner(t); if (el) { cues(el); D.frameWanted(); } }; if (src === "") return void timer(() => end(false), 0, [], false);
  const url = D.resolve(src), el = owner(t); D.load(url, "GET", "", null, (st, u, h, b) => { if (t._src !== src) return; const l = st >= 200 && st < 300 ? readText(N.fromUtf8(b)) : null; for (const c of l || []) { c._track = t; c._at = cueCount++; t._l.push(c); } sorted(t._l); end(!!l); }, true);
}
const trackOf = (n) => n._tt || (n._tt = track("", "", "", n));
// Finds the text for this moment, and comes back when it changes
function cues(el) {
  const m = el._m, l = m.texts && m.texts._l; if (!l || !l.length) return; const at = now(m), playing = m.running && !m.paused; let next = Infinity;
  for (const t of l) {
    if (t._mode === "disabled") { t._now.length = 0; continue; } const was = t._now.slice(), is = []; if (m.ready) for (const c of t._l) { if (c._from <= at && at < c._to) is.push(c); for (const x of [c._from, c._to]) if (x > at && x < next) next = x; }
    if (was.length === is.length && was.every((c, i) => c === is[i])) continue; t._now.splice(0, was.length, ...is); D.frameWanted();
    for (const c of was) if (!is.includes(c)) { if (c.pauseOnExit && playing) pause(el); timer(() => fire(c, new G.Event("exit")), 0, [], false); } for (const c of is) if (!was.includes(c)) timer(() => fire(c, new G.Event("enter")), 0, [], false); timer(() => { fire(t, new G.Event("cuechange")); if (t._node) fire(t._node, new G.Event("cuechange")); }, 0, [], false);
  }
  if (m.next) { G.clearTimeout(m.next); m.next = 0; } if (playing && next < Infinity && m.rate) m.next = timer(() => { m.next = 0; cues(el); }, Math.max(2, (next - at) * 1000 / m.rate), [], false);
}
// Draws the text of the tracks that show, above `low`
function write(g, m, w, h, low) {
  const px = Math.max(12, Math.min(h * .05, 40)); g.font = px + "px sans-serif"; g.textBaseline = "middle"; let y = low - px * .5;
  for (const t of m.texts._l) if (t._mode === "showing" && (t.kind === "subtitles" || t.kind === "captions")) for (const c of t._now.slice().reverse()) {
    const lines = []; for (const row of plain(c.text).split("\n")) { let s = ""; for (const word of row.split(" ")) { const n = s ? s + " " + word : word; if (s && g.measureText(n).width > w * .9 * c.size / 100) { lines.push(s); s = word; } else s = n; } lines.push(s); }
    const high = px * 1.35, free = c.line === "auto", top = free ? y - lines.length * high : c.snapToLines ? c.line < 0 ? low + c.line * high - (lines.length - 1) * high : c.line * high : Math.min(low - lines.length * high, h * c.line / 100); if (free) y = top;
    const side = c.align === "start" || c.align === "left" ? 0 : c.align === "center" ? .5 : 1, x = w * (c.position === "auto" ? side ? side === 1 ? .95 : .5 : .05 : c.position / 100);
    lines.forEach((s, i) => { const wide = g.measureText(s).width, l = Math.max(4, Math.min(x - wide * side, w - wide - 4)), mid = top + (i + .5) * high; g.fillStyle = "rgba(0,0,0,.75)"; g.fillRect(l - px * .3, mid - high / 2, wide + px * .6, high); g.fillStyle = "#fff"; g.fillText(s, l, mid); });
  }
}

// ---- the controls, which are a picture over the video
const clock = (s) => { if (!(s >= 0) || s === Infinity) return "0:00"; s = Math.floor(s); const h = Math.floor(s / 3600), z = (n) => String(n).padStart(2, "0"); return (h ? h + ":" + z(Math.floor(s / 60) % 60) : Math.floor(s / 60)) + ":" + z(s % 60); };
// Where the line of the time starts and ends
const line = (w, m) => { const a = 48 + (m.duration >= 3600 ? 110 : 78); return [a, Math.max(a, w - 48)]; };
function controls(el) {
  const m = el._m, sound = el._t === "audio", texts = !sound && m.texts && m.texts._l.some((t) => t._mode === "showing" && t._now.length), wanted = el.hasAttribute("controls"); if (!wanted && !texts) { if (m.over) { m.over = ""; N.mediaOver(el._n, 0); } return; }
  const [w, tall] = D.size(el), bar = !wanted || w < 60 || tall < 20 || !sound && !m.paused && !(el._hover && N.now() - m.moved < 3000) ? 0 : sound ? tall : Math.min(40, tall), k = G.devicePixelRatio, at = now(m), high = texts ? tall : bar;
  if (!high || !w) { if (m.over) { m.over = ""; N.mediaOver(el._n, 0); } return; }
  const [a, b] = line(w, m), part = m.duration > 0 && m.duration < Infinity ? at / m.duration : 0, x = Math.round((a + (b - a) * part) * k), key = [el._n, w, high, k, bar, bar && [m.paused, clock(at), clock(m.duration), x, m.muted || !m.volume].join(), texts && m.texts._l.flatMap((t) => t._mode === "showing" ? t._now.map((c) => c._at + c.text) : [])].join(); if (key === m.over) return; m.over = key;
  const c = new G.OffscreenCanvas(Math.round(w * k), Math.round(high * k)), g = c.getContext("2d"), top = high - bar, mid = top + bar / 2, ink = sound ? "#222" : "#fff"; g.scale(k, k); if (texts) write(g, m, w, high, top);
  if (bar) {
    if (sound) { g.fillStyle = "#f1f3f4"; g.beginPath(); g.roundRect(0, 0, w, high, high / 2); g.fill(); } else { const s = g.createLinearGradient(0, top, 0, high); s.addColorStop(0, "rgba(0,0,0,.35)"); s.addColorStop(1, "rgba(0,0,0,.75)"); g.fillStyle = s; g.fillRect(0, top, w, bar); }
    g.fillStyle = ink; g.beginPath(); if (m.paused) { g.moveTo(18, mid - 8); g.lineTo(32, mid); g.lineTo(18, mid + 8); } else { g.rect(18, mid - 8, 4.5, 16); g.rect(27, mid - 8, 4.5, 16); } g.fill();
    g.font = "12px sans-serif"; g.textBaseline = "middle"; g.fillText(clock(at) + " / " + clock(m.duration), 44, mid + .5);
    if (b - a > 20) { const strip = (from, to, c) => { g.fillStyle = c; g.beginPath(); g.roundRect(from, mid - 2, Math.max(0, to - from), 4, 2); g.fill(); }; strip(a, b, sound ? "rgba(0,0,0,.2)" : "rgba(255,255,255,.35)"); strip(a, x / k, ink); g.beginPath(); g.arc(x / k, mid, 6, 0, 7); g.fill(); }
    const q = w - 32; g.fillStyle = g.strokeStyle = ink; g.beginPath(); g.moveTo(q, mid - 3); g.lineTo(q + 4, mid - 3); g.lineTo(q + 9, mid - 8); g.lineTo(q + 9, mid + 8); g.lineTo(q + 4, mid + 3); g.lineTo(q, mid + 3); g.fill(); g.lineWidth = 1.6; g.beginPath(); if (m.muted || !m.volume) { g.moveTo(q + 12, mid - 3); g.lineTo(q + 18, mid + 3); g.moveTo(q + 18, mid - 3); g.lineTo(q + 12, mid + 3); } else { g.arc(q + 10, mid, 4, -.9, .9); g.moveTo(q + 14.5, mid - 5); g.arc(q + 10, mid, 7.5, -.8, .8); } g.stroke();
  }
  g._send(); if (sound) N.canvasShow(el._n, g._sf.id); else N.mediaOver(el._n, g._sf.id); m.pic = g;
}
// Before a frame: puts videos on the elements they belong to
function show() {
  for (let i = live.length - 1; i >= 0; i--) {
    const el = live[i].deref(); if (!el) { live.splice(i, 1); continue; } const m = el._m; if (!el._n) continue;
    if (el._t === "video") {
      const poster = m.touched ? null : el.getAttribute("poster");
      if (poster) { if (!m.poster || m.poster.at !== poster) { const p = m.poster = { at: poster, sf: null }; D.load(D.resolve(poster), "GET", "", null, (st, u, h, b) => { const s = st >= 200 && st < 300 && D.drawing().surface(0, 0), z = s && N.canvasDecode(s.id, b); if (z && m.poster === p) { p.sf = s; p.n = 0; D.frameWanted(); } }); } else if (m.poster.sf && m.poster.n !== el._n) { m.poster.n = el._n; N.canvasShow(el._n, m.poster.sf.id); } } else if (m.id) N.mediaDo(m.id, 5, el._n);
    }
    controls(el);
  }
}
// The mouse on an element with controls. Says whether the controls used it
function press(el, what, e) {
  const m = state(el); m.moved = N.now(); if (!el.hasAttribute("controls")) return; D.frameWanted();
  const r = el.getBoundingClientRect(), x = e.clientX - r.left, bar = el._t === "audio" || e.clientY > r.bottom - 40, [a, b] = line(r.width, m), to = () => { if (m.duration > 0 && m.duration < Infinity) seek(el, m.duration * Math.min(1, Math.max(0, (x - a) / (b - a)))); };
  if (what === "mousedown") { m.drag = bar && x >= a - 6 && x <= b + 6 && b - a > 20; if (m.drag) to(); } else if (what === "mousemove") { if (m.drag && e.buttons & 1) to(); else m.drag = false; }
  else if (m.drag) m.drag = false; else if (bar && x > r.width - 44) { m.muted = !m.muted; loud(el); } else if (!bar || x < 44) { if (m.paused) play(el).catch(() => {}); else pause(el); }
}

// ---- media that a script puts together
class SourceBufferList extends G.EventTarget { constructor() { super(); def(this, "_l", []); } get length() { return this._l.length; } [Symbol.iterator]() { return this._l[Symbol.iterator](); } _set(l) { const n = Math.max(l.length, this._l.length); this._l = l; for (let i = 0; i < n; i++) if (i < l.length) this[i] = l[i]; else delete this[i]; } } on(SourceBufferList.prototype, "addsourcebuffer", "removesourcebuffer");
const types = (t) => /^\s*(video|audio)\/mp4\s*;/i.test(t) && N.mediaPlays(t) === 2, soon = (t, ...names) => timer(() => { for (const n of names) fire(t, new G.Event(n)); }, 0, [], false);
class MediaSource extends G.EventTarget {
  constructor() { super(); this._mse = true; this._id = 0; this._el = null; this._state = "closed"; this.sourceBuffers = new SourceBufferList(); this.activeSourceBuffers = new SourceBufferList(); }
  static isTypeSupported(t) { return types(String(t)); } static get canConstructInDedicatedWorker() { return false; }
  get readyState() { return this._state; } get duration() { if (this._state === "closed") return NaN; const d = N.mediaStore(this._id, 7); return d || NaN; }
  set duration(d) { d = +d; if (!(d >= 0)) throw new TypeError("Not a duration"); this._need(); if ([...this.sourceBuffers].some((b) => b.updating)) throw fail("InvalidStateError", "A buffer is being updated"); N.mediaStore(this._id, 6, 0, d); }
  _need() { if (this._state !== "open") throw fail("InvalidStateError", "The source is not open"); }
  _open(el, id) { this._el = el; this._id = id; this._state = "open"; soon(this, "sourceopen"); }
  _shut() { this._state = "closed"; this._el = null; for (const b of this.sourceBuffers) b._ms = null; this.sourceBuffers._set([]); this.activeSourceBuffers._set([]); soon(this, "sourceclose"); }
  _wake() { if (this._state === "ended") { this._state = "open"; N.mediaStore(this._id, 5, 0, 0); soon(this, "sourceopen"); } }
  addSourceBuffer(t) { t = String(t); if (!t) throw new TypeError("There is no type"); if (!types(t)) throw fail("NotSupportedError", "This type cannot be played: " + t); this._need(); const b = Object.create(SourceBuffer.prototype); Object.assign(b, { _ms: this, _i: N.mediaStore(this._id, 0), updating: false, mode: "segments", appendWindowStart: 0, appendWindowEnd: Infinity, _shift: 0, _size: 0, _turn: 0 }); const l = [...this.sourceBuffers, b]; this.sourceBuffers._set(l); this.activeSourceBuffers._set(l); soon(this.sourceBuffers, "addsourcebuffer"); return b; }
  removeSourceBuffer(b) { const l = [...this.sourceBuffers]; if (!l.includes(b)) throw fail("NotFoundError", "The buffer is not part of this source"); N.mediaStore(this._id, 2, b._i, 0, Infinity); b._ms = null; const rest = l.filter((x) => x !== b); this.sourceBuffers._set(rest); this.activeSourceBuffers._set(rest); soon(this.sourceBuffers, "removesourcebuffer"); }
  endOfStream(why) { this._need(); if ([...this.sourceBuffers].some((b) => b.updating)) throw fail("InvalidStateError", "A buffer is being updated"); this._state = "ended"; if (why) { const el = this._el; if (el) broken(el, why === "network" ? 2 : 3, "The script could not go on"); } else N.mediaStore(this._id, 5, 0, 1); soon(this, "sourceended"); }
  setLiveSeekableRange() {} clearLiveSeekableRange() {}
} on(MediaSource.prototype, "sourceopen", "sourceended", "sourceclose");
class SourceBuffer extends G.EventTarget {
  constructor() { super(); throw new TypeError("Illegal constructor"); }
  _need() { if (!this._ms) throw fail("InvalidStateError", "The buffer was removed"); if (this.updating) throw fail("InvalidStateError", "The buffer is being updated"); }
  _do(f) { this.updating = true; const turn = ++this._turn; soon(this, "updatestart"); timer(() => { if (this._turn !== turn || !this._ms) return; const good = f(); this.updating = false; if (good === false) { fire(this, new G.Event("error")); fire(this, new G.Event("updateend")); if (this._ms && this._ms._state === "open") this._ms.endOfStream("decode"); } else { fire(this, new G.Event("update")); fire(this, new G.Event("updateend")); } }, 0, [], false); }
  get buffered() { if (!this._ms) throw fail("InvalidStateError", "The buffer was removed"); return new TimeRanges(N.mediaStore(this._ms._id, 8, this._i)); }
  get timestampOffset() { return this._shift; } set timestampOffset(v) { v = number(v); this._need(); this._ms._wake(); this._shift = v; N.mediaStore(this._ms._id, 4, this._i, v); }
  appendBuffer(b) {
    if (!(b instanceof ArrayBuffer || ArrayBuffer.isView(b))) throw new TypeError("Not bytes"); this._need(); const ms = this._ms, el = ms._el; if (el && el._m.error) throw fail("InvalidStateError", "The element has an error"); ms._wake(); const u = (b instanceof ArrayBuffer ? new Uint8Array(b) : new Uint8Array(b.buffer, b.byteOffset, b.byteLength)).slice();
    // What was played long ago makes room for what comes
    this._size += u.length; if (this._size > 32e6) { const t = now(el._m) - 20; if (t > 0) N.mediaStore(ms._id, 2, this._i, 0, t); this._size = 16e6; }
    this._do(() => N.mediaStore(ms._id, 1, this._i, u));
  }
  remove(a, b) { this._need(); const d = this._ms.duration; if (!(a >= 0) || a > d || !(b > a)) throw new TypeError("Not a range"); this._ms._wake(); this._do(() => { N.mediaStore(this._ms._id, 2, this._i, a, b); }); }
  abort() { if (!this._ms) throw fail("InvalidStateError", "The buffer was removed"); this._ms._need(); if (this.updating) { this._turn++; this.updating = false; soon(this, "abort", "updateend"); } N.mediaStore(this._ms._id, 3, this._i); this.appendWindowStart = 0; this.appendWindowEnd = Infinity; }
  changeType(t) { this._need(); if (!types(String(t))) throw fail("NotSupportedError", "This type cannot be played: " + t); }
} on(SourceBuffer.prototype, "updatestart", "update", "updateend", "error", "abort");

return {
  members, video, news, show, press, classes: { TrackEvent, TextTrack, TextTrackList, TextTrackCue, TextTrackCueList, VTTCue, TimeRanges, MediaError, MediaSource, SourceBuffer, SourceBufferList },
  // The element, its address or a source inside it is new
  seen(el, fresh) { if (fresh) { state(el).given = null; load(el); } else if (state(el).net === 0) { if (el.hasAttribute("src") || [...el.childNodes].some((c) => c._t === "source")) load(el); } else if (el._m.tries && el._m.net === 3) next(el); },
  // Track elements
  textOf: trackOf, text(n, fresh) { const t = trackOf(n), up = n._p && /^(video|audio)$/.test(n._p._t) ? n._p : null, had = owner(t); if (up && had !== up) { if (had) tracksOf(had)._drop(t); tracksOf(up)._add(t, up); if (n.hasAttribute("default") && t._mode === "disabled" && !tracksOf(up)._l.some((x) => x !== t && x._mode === "showing" && x.kind === t.kind)) { t._mode = t.kind === "metadata" ? "hidden" : "showing"; } } if (fresh) t._src = undefined; fetchText(n); },
  textGone(n) { const t = n._tt, el = t && owner(t); if (el && n._p !== el) tracksOf(el)._drop(t); },
  gone(el) { const m = el._m; if (!m) return; if (!m.paused) pause(el); if (m.pic) { m.pic = null; m.over = ""; } },
  loading: () => waiting.size,
  picture(el) { const m = el._m; if (!m || m.ready < 2) return null; const p = N.mediaPicture(m.id); if (!p) return null; const s = D.drawing().kept(...p); s.tainted = m.tainted; return s; },
};
})
