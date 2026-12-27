// The DOM, written in JavaScript so that JavaScriptCore compiles page code and DOM code together.
// The native side only holds what is on the page. It hears about changes in one batch, when a frame or a layout read needs them.
"use strict";
// A block, not a function: JavaScriptCore would read a function twice, once to check it and once to run it
{
const G = globalThis, N = G.__vein; delete G.__vein; const builtin = N.work ? new Set(Object.getOwnPropertyNames(G)) : null;
const HTML = "http://www.w3.org/1999/xhtml", SVG = "http://www.w3.org/2000/svg", MATH = "http://www.w3.org/1998/Math/MathML";
const NS = [HTML, SVG, MATH, null];
const def = (o, k, v) => {
  // `Object.prototype.toString` tells what kind of thing the page has
  if (o === globalThis && typeof v === "function" && v.prototype && !Object.hasOwn(v.prototype, Symbol.toStringTag)) Object.defineProperty(v.prototype, Symbol.toStringTag, { value: k === "webkitURL" ? "URL" : k, configurable: true });
  return Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false });
};
const report = (e) => {
  N.log(2, "Uncaught " + (e && e.stack ? (e.name || "Error") + ": " + e.message + "\n" + e.stack : String(e)));
  if (reporting) return;
  reporting = true;
  try { const ev = new ErrorEvent("error", { message: e && e.message || String(e), error: e, cancelable: true }); if (typeof G.onerror === "function") if (G.onerror(ev.message, e && e.sourceURL || "", e && e.line || 0, e && e.column || 0, e) === true) ev.preventDefault(); fire(G, ev); if (trouble && !ev.defaultPrevented) trouble(e); } catch (_) {} finally { reporting = false; }
};
let reporting = false, trouble = null;

// ---- the batch that goes to the native side
let ops = new Int32Array(1 << 14), at = 0, text = [];
const names = new Map();
let newNames = [], nextId = 1, freeIds = [];
const dirtyKids = [], dirtyAttrs = [], dirtyText = [], gone = [];
const dirtyAttrSeen = new Map();
let docChanged = false, checkingObservers = false;
const markAttr = (el, k) => {
  const s = dirtyAttrSeen.get(el);
  if (s === k) return;
  if (s === undefined) dirtyAttrSeen.set(el, k);
  else if (typeof s === "string") dirtyAttrSeen.set(el, new Set([s, k]));
  else { if (s.has(k)) return; s.add(k); }
  dirtyAttrs.push(el, k); docChanged = true;
};
const need = (n) => { if (at + n > ops.length) { const b = new Int32Array(Math.max(ops.length * 2, at + n)); b.set(ops); ops = b; } };
const nameId = (s) => { let i = names.get(s); if (i === undefined) { i = names.size; names.set(s, i); newNames.push(s); } return i; };
const attrText = (el, k) => { if (k === "style" && el._st && el._st._d) return el._st._write(); const v = el._a.get(k); return (k === "src" || k === "href") && v.charCodeAt(0) === 98 && v.startsWith("blob:") ? plainUrl(v) : v; };

// What is drawn inside `p`: a host shows its shadow tree, and a slot shows the host's children that chose it
let shadows = 0;
const rootOf = (n) => { while (n._p) n = n._p; return n; };
function slotted(s) {
  const root = rootOf(s); if (root._k !== 11 || !root.host) return null;
  const name = s._a && s._a.get("name") || "", o = [];
  for (let k = root.host._f; k; k = k._r) if (k._k === 3 ? name === "" : k._k === 1 && (k._a && k._a.get("slot") || "") === name) o.push(k);
  return o.length ? o : null;
}
const slotsOf = (sr) => { const o = []; walk(sr, (e) => { if (e._t === "slot") o.push(e); }); return o; };
const drawn = (p) => { if (!p._n || !p._c || p._dk) return; p._dk = true; dirtyKids.push(p); docChanged = true; };
const reslot = (host) => { if (host._sr) for (const s of slotsOf(host._sr)) drawn(s); };
const scopeOf = (n) => { const r = rootOf(n); return r._k === 11 && r.host ? r._id : 0; };

// Rewrites a shadow tree's style sheet so that it only reaches that tree. Its elements carry vs="id" and its host vh="id".
function scopeCss(css, id) {
  const me = '[vs="' + id + '"]', host = '[vh="' + id + '"]'; let i = 0;
  const skip = () => { // from i to the next { } or ; at this level
    for (let d = 0; i < css.length; i++) {
      const c = css[i];
      if (c === '"' || c === "'") { for (i++; i < css.length && css[i] !== c; i++) if (css[i] === "\\") i++; }
      else if (c === "/" && css[i + 1] === "*") { const e = css.indexOf("*/", i + 2); i = e < 0 ? css.length : e + 1; }
      else if (c === "(" || c === "[") d++; else if (c === ")" || c === "]") d--;
      else if (d <= 0 && (c === "{" || c === "}" || c === ";")) return c;
    }
    return "";
  };
  const selector = (s) => splitTop(s, ",").map((x) => {
    x = x.trim(); let hit = false;
    x = x.replace(/:host-context\(([^()]*(?:\([^()]*\)[^()]*)*)\)/g, (_, a) => ":is(" + a + ") " + host)
      .replace(/:host\(([^()]*(?:\([^()]*\)[^()]*)*)\)/g, (_, a) => host + ":is(" + a + ")").replace(/:host(?![\w-])/g, host)
      .replace(/([^\s>]*)::slotted\(([^()]*(?:\([^()]*\)[^()]*)*)\)/g, (_, a, b) => { hit = true; return (a || "slot") + me + ">" + b; });
    if (hit) return x;
    let d = 0, last = 0; for (let j = 0; j < x.length; j++) { const c = x[j]; if (c === "(" || c === "[") d++; else if (c === ")" || c === "]") d--; else if (d === 0 && /[\s>+~]/.test(c)) last = j + 1; }
    const tail = x.slice(last); if (tail.includes(host)) return x;
    const p = tail.search(/::|:(before|after|first-line|first-letter)\b/), at = p < 0 ? x.length : last + p;
    return x.slice(0, at) + me + x.slice(at);
  }).join(",");
  const rules = () => {
    let o = "";
    while (i < css.length) {
      const b = i, c = skip(), head = css.slice(b, i);
      if (c === "") return o + head;
      if (c === "}") { return o + head; }
      i++;
      if (c === ";") { o += head + ";"; continue; }
      const h = head.replace(/\/\*[^]*?\*\//g, "").trim();
      if (/^@(media|supports|layer|container|scope|starting-style)/i.test(h)) { o += h + "{" + rules() + "}"; i++; continue; }
      const from = i; for (let d = 1; i < css.length;) { const e = skip(); i++; if (e === "{") d++; else if (e === "}" && --d === 0) break; else if (e === "") break; }
      o += (h[0] === "@" ? h : selector(h)) + "{" + css.slice(from, i);
    }
    return o;
  };
  return rules();
}
const splitTop = (s, sep) => { const o = []; let d = 0, b = 0; for (let i = 0; i < s.length; i++) { const c = s[i]; if (c === "(" || c === "[") d++; else if (c === ")" || c === "]") d--; else if (c === sep && d === 0) { o.push(s.slice(b, i)); b = i + 1; } } o.push(s.slice(b)); return o; };
let scope = 0;                      // the shadow tree being sent, 0 in the page itself
const textOf = (n) => scope && n._p && n._p._t === "style" ? scopeCss(n._v, scope) : n._v;

function emitNew(n) {
  const id = n._n = freeIds.length ? freeIds.pop() : nextId++;
  if (n._k === 1) {
    if (n._st && n._st._d) n._st._write();
    const a = n._a, sr = n._sr, c = (a ? a.size : 0) + (scope ? 1 : 0) + (sr ? 1 : 0);
    need(5 + c * 2);
    ops[at++] = 1; ops[at++] = id; ops[at++] = nameId(n._t); ops[at++] = n._x; ops[at++] = c;
    if (scope) mark("vs", scope);
    if (sr) mark("vh", sr._id);
    if (a) for (let l = a.l, i = 0; i < l.length; i += 2) { const v = l[i] === "src" ? attrText(n, "src") : l[i + 1]; ops[at++] = nameId(l[i]); ops[at++] = v.length; text.push(v); }
    if (sr || n._f || shadows && n._t === "slot") emitKids(n, scope);
  } else { const v = textOf(n); need(3); ops[at++] = n._k === 3 ? 2 : 3; ops[at++] = id; ops[at++] = v.length; text.push(v); }
  if (n._dk) n._dk = false; if (n._da) n._da = false; if (n._fx) markAttr(n, "style");
}
const mark = (k, v) => { v = String(v); ops[at++] = nameId(k); ops[at++] = v.length; text.push(v); };
function emitKids(p, s) {
  if (shadows && (p._sr || p._t === "slot")) {
    const outer = scope, l = p._sr ? null : slotted(p);
    if (l) { scope = scopeOf(l[0]); for (const k of l) k._as = p; p._took = l; emitList(p, l); }
    else { scope = p._sr ? p._sr._id : s; const o = []; for (let k = (p._sr || p)._f; k; k = k._r) o.push(k); if (p._sr) o.push(...p._sr._sheets); emitList(p, o); }
    scope = outer; return;
  }
  const outer = scope; scope = s;
  let c = 0;
  for (let k = p._f; k; k = k._r) { if (!k._n) emitNew(k); c++; }
  need(3 + c);
  ops[at++] = 4; ops[at++] = p._n; ops[at++] = c;
  for (let k = p._f; k; k = k._r) ops[at++] = k._n;
  scope = outer;
}
function emitList(p, l) { for (const k of l) if (!k._n) emitNew(k); need(3 + l.length); ops[at++] = 4; ops[at++] = p._n; ops[at++] = l.length; for (const k of l) ops[at++] = k._n; }
function release(n, freed) {
  if (n._n) { freed.push(n._n); n._n = 0; }
  for (let k = n._f; k; k = k._r) release(k, freed);
  if (n._sr) { for (let k = n._sr._f; k; k = k._r) release(k, freed); for (const k of n._sr._sheets) release(k, freed); }
}
function flush() {
  if (!docChanged) return;
  docChanged = false;
  for (let i = 0; i < dirtyKids.length; i++) { const p = dirtyKids[i]; if (p._dk) { p._dk = false; if (p._c && p._n) emitKids(p, shadows ? scopeOf(p) : 0); } }
  for (let i = 0; i < dirtyAttrs.length; i += 2) {
    const el = dirtyAttrs[i], k = dirtyAttrs[i + 1];
    if (!el._n) continue;
    let v = k === "vh" ? String(el._sr._id) : el._a && el._a.has(k) || k === "style" && el._st ? attrText(el, k) : undefined;
    if (k === "style" && el._fx) v = (v || "") + el._fx;
    need(4); ops[at++] = 5; ops[at++] = el._n; ops[at++] = nameId(k); ops[at++] = v === undefined ? -1 : v.length;
    if (v !== undefined) text.push(v);
  }
  for (const n of dirtyText) { n._da = false; if (n._n) { need(3); if (shadows) scope = scopeOf(n); const v = textOf(n); scope = 0; ops[at++] = 6; ops[at++] = n._n; ops[at++] = v.length; text.push(v); } }
  const freed = [];
  for (const n of gone) if (!n._c && n._n) { need(2); ops[at++] = 7; ops[at++] = n._n; release(n, freed); }
  dirtyKids.length = dirtyAttrs.length = dirtyText.length = gone.length = 0; dirtyAttrSeen.clear();
  const dirtyGeom = at > 0;
  if (dirtyGeom) N.sync(ops, at, text.length === 1 ? text[0] : text.join(""), newNames.join("\n"), newNames.length);
  if (!checkingObservers && dirtyGeom && (sizeWatch.size || seeWatch.size)) frameAsked = true;
  for (let i = 0; i < freed.length; i++) freeIds.push(freed[i]);
  at = 0; text = []; newNames = [];
  if (ops.length > (1 << 16)) ops = new Int32Array(1 << 14);
}
const box = new Float64Array(16);
const measure = (n, what) => { flush(); if (!n._c || !n._n) { box.fill(0); return false; } return N.measure(n._n, what, box); };

// ---- events
class Event {
  constructor(type, o) {
    this.type = String(type); this.bubbles = !!(o && o.bubbles); this.cancelable = !!(o && o.cancelable); this.composed = !!(o && o.composed);
    this.target = null; this.currentTarget = null; this.eventPhase = 0; this.timeStamp = N.now(); this.isTrusted = false;
    this._stop = 0; this.defaultPrevented = false; this._path = null; this._passive = false;
  }
  preventDefault() { if (this.cancelable && !this._passive) this.defaultPrevented = true; }
  stopPropagation() { this._stop |= 1; }
  stopImmediatePropagation() { this._stop |= 3; }
  composedPath() { return this._path ? this._path.slice() : []; }
  initEvent(t, b, c) { if (this.eventPhase) return; this._stop = 0; this.defaultPrevented = false; this._blank = false; this.type = String(t); this.bubbles = !!b; this.cancelable = !!c; }
  get srcElement() { return this.target; }
  get returnValue() { return !this.defaultPrevented; } set returnValue(v) { if (!v) this.preventDefault(); }
  get cancelBubble() { return !!(this._stop & 1); } set cancelBubble(v) { if (v) this._stop |= 1; }
}
for (const [i, k] of ["NONE", "CAPTURING_PHASE", "AT_TARGET", "BUBBLING_PHASE"].entries()) for (const o of [Event, Event.prototype]) Object.defineProperty(o, k, { value: i, enumerable: true });
const eventClass = (name, base, fields) => {
  const C = { [name]: class extends base { constructor(t, o) { super(t, o); for (const k in fields) this[k] = o && o[k] !== undefined ? o[k] : fields[k]; } } }[name];
  def(G, name, C); return C;
};
def(G, "Event", Event);
const CustomEvent = eventClass("CustomEvent", Event, { detail: null });
CustomEvent.prototype.initCustomEvent = function (t, b, c, d) { this.initEvent(t, b, c); this.detail = d; };
const ErrorEvent = eventClass("ErrorEvent", Event, { message: "", filename: "", lineno: 0, colno: 0, error: null });
const UIEvent = eventClass("UIEvent", Event, { detail: 0, view: null });
const mods = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false };
const MouseEvent = eventClass("MouseEvent", UIEvent, { ...mods, clientX: 0, clientY: 0, screenX: 0, screenY: 0, button: 0, buttons: 0, relatedTarget: null, movementX: 0, movementY: 0 });
Object.defineProperties(MouseEvent.prototype, { x: { get() { return this.clientX; } }, y: { get() { return this.clientY; } }, pageX: { get() { return this.clientX + G.scrollX; } }, pageY: { get() { return this.clientY + G.scrollY; } }, offsetX: { get() { return this.clientX - (this.target.getBoundingClientRect ? this.target.getBoundingClientRect().x : 0); } }, offsetY: { get() { return this.clientY - (this.target.getBoundingClientRect ? this.target.getBoundingClientRect().y : 0); } } });
MouseEvent.prototype.getModifierState = function (k) { return !!this[{ Control: "ctrlKey", Shift: "shiftKey", Alt: "altKey", Meta: "metaKey" }[k]]; };
eventClass("PointerEvent", MouseEvent, { pointerId: 1, width: 1, height: 1, pressure: 0, pointerType: "mouse", isPrimary: true });
eventClass("WheelEvent", MouseEvent, { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 });
eventClass("DragEvent", MouseEvent, { dataTransfer: null });
eventClass("KeyboardEvent", UIEvent, { ...mods, key: "", code: "", location: 0, repeat: false, isComposing: false, keyCode: 0, which: 0, charCode: 0 });
eventClass("FocusEvent", UIEvent, { relatedTarget: null });
eventClass("InputEvent", UIEvent, { data: null, inputType: "", isComposing: false });
eventClass("CompositionEvent", UIEvent, { data: "" });
eventClass("SubmitEvent", Event, { submitter: null });
eventClass("PopStateEvent", Event, { state: null });
eventClass("HashChangeEvent", Event, { oldURL: "", newURL: "" });
eventClass("MessageEvent", Event, { data: null, origin: "", lastEventId: "", source: null, ports: [] });
eventClass("ProgressEvent", Event, { lengthComputable: false, loaded: 0, total: 0 });
eventClass("StorageEvent", Event, { key: null, oldValue: null, newValue: null, url: "" });
eventClass("PromiseRejectionEvent", Event, { promise: null, reason: undefined });
eventClass("TransitionEvent", Event, { propertyName: "", elapsedTime: 0, pseudoElement: "" });
eventClass("AnimationEvent", Event, { animationName: "", elapsedTime: 0, pseudoElement: "" });
eventClass("ClipboardEvent", Event, { clipboardData: null });

const SCROLLS = new Set(["touchstart", "touchmove", "wheel", "mousewheel"]);   // listeners for these cannot stop the page from scrolling, unless they say so
function listen(t, type, fn, o) {
  if (o && o.signal !== undefined && !(o.signal instanceof AbortSignal)) throw new TypeError("Not a signal"); if (!fn) return; type = String(type);
  const capture = typeof o === "boolean" ? o : !!(o && o.capture), h = t._h || (t._h = new Map());
  let l = h.get(type); if (!l) h.set(type, l = []);
  for (const e of l) if (e.fn === fn && e.capture === capture) return;
  if (o && o.signal) { if (o.signal.aborted) return; o.signal.addEventListener("abort", () => unlisten(t, type, fn, o)); }
  l.push({ fn, capture, once: !!(o && o.once), passive: o && o.passive !== undefined ? !!o.passive : SCROLLS.has(type) && (t === G || t === document || t === document.body || t === document.documentElement), off: false });
}
function unlisten(t, type, fn, o) {
  const l = t._h && t._h.get(type), capture = typeof o === "boolean" ? o : !!(o && o.capture);
  if (l) for (let i = 0; i < l.length; i++) if (l[i].fn === fn && l[i].capture === capture) { l[i].off = true; t._h.set(type, l.filter((_, j) => j !== i)); return; }
}
function run(t, e, phase, at = phase) {
  const l = t._h && t._h.get(e.type);
  e.currentTarget = t; e.eventPhase = at;
  if (l) for (let i = 0; i < l.length; i++) {
    const r = l[i];
    if (r.off || (phase === 1) !== r.capture) continue;
    if (r.once) unlisten(t, e.type, r.fn, r.capture);
    e._passive = r.passive;
    const old = G.event; G.event = e;
    try { if (typeof r.fn === "function") r.fn.call(t, e); else if (r.fn.handleEvent) r.fn.handleEvent(e); } catch (x) { report(x); }
    G.event = old; e._passive = false;
    if (e._stop & 2) return;
  }
  if (phase !== 1 && t !== G) {
    const f = handlerOf(t, e.type);
    if (f) { const old = G.event; G.event = e; try { if (f.call(t, e) === false) e.preventDefault(); } catch (x) { report(x); } G.event = old; }
  } else if (phase !== 1 && t === G && e.type !== "error") { const f = G["on" + e.type]; if (typeof f === "function") { const old = G.event; G.event = e; try { if (f.call(G, e) === false) e.preventDefault(); } catch (x) { report(x); } G.event = old; } }
}
function handlerOf(t, type) {
  const o = t._on ? t._on.get(type) : undefined; if (o !== undefined) return o;
  if (t._a) { const s = t._a.get("on" + type); if (s) { let f = null; try { f = new Function("event", "with(document){with(this){" + s + "\n}}"); } catch (x) { report(x); } (t._on || (t._on = new Map())).set(type, f); return f; } }
  return null;
}
function fire(t, e) {
  e.target = t;
  if (!t._k) { e._path = [t]; if (!(e._stop & 1)) run(t, e, 1, 2); if (!(e._stop & 1)) run(t, e, 2); e.currentTarget = null; e.eventPhase = 0; e._stop = 0; return !e.defaultPrevented; }
  const path = [t];
  for (let p = t._p || (t instanceof ShadowRoot && e.composed ? t.host : null); p; p = p._p || (p instanceof ShadowRoot && e.composed ? p.host : null)) path.push(p);
  if (path[path.length - 1] === document && e.type !== "load") path.push(G);
  e._path = path;
  const hosts = path.some((n) => n instanceof ShadowRoot);
  const aim = (i) => { if (!hosts) return; let x = t; for (let j = 0; j < i; j++) if (path[j] instanceof ShadowRoot) x = path[j].host; e.target = x; };
  for (let i = path.length - 1; i > 0 && !(e._stop & 1); i--) { aim(i); run(path[i], e, 1); }
  aim(0); if (!(e._stop & 1)) run(t, e, 1, 2); if (!(e._stop & 1)) run(t, e, 2);
  if (e.bubbles) for (let i = 1; i < path.length && !(e._stop & 1); i++) { aim(i); run(path[i], e, 3); }
  e.target = t; e.currentTarget = null; e.eventPhase = 0; e._stop = 0;
  return !e.defaultPrevented;
}
class EventTarget {
  addEventListener(t, f, o) { listen(this, t, f, o); }
  removeEventListener(t, f, o) { unlisten(this, t, f, o); }
  dispatchEvent(e) { if (!(e instanceof Event)) throw new TypeError("Not an event"); if (e.eventPhase || e._blank) throw new DOMException("The event has no type yet, or is on its way", "InvalidStateError"); e.isTrusted = false; if (e.type === "click" && this._k === 1 && !e._native) return click(this, e); return fire(this, e); }
}
def(G, "EventTarget", EventTarget);
for (const k of ["addEventListener", "removeEventListener", "dispatchEvent"]) def(G, k, function (a, b, c) { const fn = G.Window && G.Window.prototype[k] !== G[k] ? G.Window.prototype[k] : EventTarget.prototype[k]; return fn.call(this === undefined || this === null ? G : this, a, b, c); });

// ---- the tree
// Attributes in one flat array: name, value, name, value. Elements have few, so this beats a Map in time and size
class Attrs {
  constructor(l) { this.l = l; }
  get size() { return this.l.length >> 1; }
  get(k) { const l = this.l; for (let i = 0; i < l.length; i += 2) if (l[i] === k) return l[i + 1]; return undefined; }
  has(k) { const l = this.l; for (let i = 0; i < l.length; i += 2) if (l[i] === k) return true; return false; }
  set(k, v) { const l = this.l; for (let i = 0; i < l.length; i += 2) if (l[i] === k) { l[i + 1] = v; return; } l.push(k, v); }
  delete(k) { const l = this.l; for (let i = 0; i < l.length; i += 2) if (l[i] === k) { l.splice(i, 2); return true; } return false; }
  keys() { return this.l.filter((_, i) => !(i & 1)); }
  *[Symbol.iterator]() { const l = this.l; for (let i = 0; i < l.length; i += 2) yield [l[i], l[i + 1]]; }
}
const CODES = ["IndexSizeError", , "HierarchyRequestError", "WrongDocumentError", "InvalidCharacterError", , "NoModificationAllowedError", "NotFoundError", "NotSupportedError", "InUseAttributeError", "InvalidStateError", "SyntaxError", "InvalidModificationError", "NamespaceError", "InvalidAccessError", , "TypeMismatchError", "SecurityError", "NetworkError", "AbortError", "URLMismatchError", "QuotaExceededError", "TimeoutError", "InvalidNodeTypeError", "DataCloneError"];
class DOMException extends Error { constructor(m, n) { super(m); def(this, "name", n || "Error"); def(this, "code", CODES.indexOf(n) + 1); } }
def(G, "DOMException", DOMException); for (const [i, k] of ["INDEX_SIZE_ERR", "DOMSTRING_SIZE_ERR", "HIERARCHY_REQUEST_ERR", "WRONG_DOCUMENT_ERR", "INVALID_CHARACTER_ERR", "NO_DATA_ALLOWED_ERR", "NO_MODIFICATION_ALLOWED_ERR", "NOT_FOUND_ERR", "NOT_SUPPORTED_ERR", "INUSE_ATTRIBUTE_ERR", "INVALID_STATE_ERR", "SYNTAX_ERR", "INVALID_MODIFICATION_ERR", "NAMESPACE_ERR", "INVALID_ACCESS_ERR", "VALIDATION_ERR", "TYPE_MISMATCH_ERR", "SECURITY_ERR", "NETWORK_ERR", "ABORT_ERR", "URL_MISMATCH_ERR", "QUOTA_EXCEEDED_ERR", "TIMEOUT_ERR", "INVALID_NODE_TYPE_ERR", "DATA_CLONE_ERR"].entries()) DOMException[k] = DOMException.prototype[k] = i + 1;
def(G, "reportError", (e) => report(e));
let observers = 0;                 // how many MutationObservers listen
const ids = new Map();             // id -> element, or an array when several share it
const freshIds = [];               // ids no script has been able to see as a global name yet
const addId = (el, v) => { const o = ids.get(v); if (o === undefined) { ids.set(v, el); freshIds.push(v); } else if (Array.isArray(o)) o.push(el); else ids.set(v, [o, el]); };
const dropId = (el, v) => { const o = ids.get(v); if (o === el) ids.delete(v); else if (Array.isArray(o)) { const i = o.indexOf(el); if (i >= 0) o.splice(i, 1); if (o.length === 1) ids.set(v, o[0]); } };
let version = 0;                   // goes up whenever the tree or a class changes
const dirty = (p) => { version++; if (shadows) { if (p._k === 11 && p.host) { drawn(p.host); return; } if (p._sr) { reslot(p); return; } } if (p._c && p._n && !p._dk) { p._dk = true; dirtyKids.push(p); docChanged = true; } };

let late = null;                   // work to do once a tree change is complete
// While a page opens, videos wait for the scripts before them, as they would if the page came in bit by bit
let held = null;
const screen = (n) => { if (n._t === "track") cinema().text(n); else if (n._t !== "source") cinema().seen(n); else if (n._p && /^(video|audio)$/.test(n._p._t)) cinema().seen(n._p); };
const letGo = (s) => { while (held && held.length && (!s || held[0]._n < s._n)) { const n = held.shift(); if (n._c) screen(n); } if (!s) held = null; };
const loadIframe = (n) => { const turn = n._ift = (n._ift || 0) + 1; timer(() => { if (n._c && n._ift === turn) { ensureIframe(n); fire(n, new Event("load")); } }, 0, [], false); };
function connect(n) {
  n._c = true;
  if (n._k === 1) {
    if (n._a) { const i = n._a.get("id"); if (i) addId(n, i); }
    if (n._t === "script" && !n._ran) (late || (late = [])).push(n, 1);
    else if (n._ce) (late || (late = [])).push(n, 2);
    else if (n._t.indexOf("-") > 0 && defined.size) { const d = defined.get(n._t); if (d) (late || (late = [])).push(n, 4); }
    if (n._t === "img" && n._a && !n._im) startPicture(n); else if (n._t === "link" && n._a && !n._im) startSheet(n); else if (n._t === "video" || n._t === "audio" || n._t === "source" || n._t === "track") { if (held) held.push(n); else screen(n); } else if (n._t === "iframe") loadIframe(n);
    if (n._sr) connect(n._sr);
  }
  for (let k = n._f; k; k = k._r) connect(k);
}
function disconnect(n) {
  n._c = false;
  if (n._k === 1) { if (n._a) { const i = n._a.get("id"); if (i) dropId(n, i); } if (n._ce) (late || (late = [])).push(n, 3); if (n === active) active = null; if (n._tt) cinema().textGone(n); if (n._m) timer(() => { if (!n._c) cinema().gone(n); }, 0, [], false); if (n._t === "link" && n._im) { unblock(n._im); coming.delete(n); n._im = null; } if (n._t === "iframe") { if (n._cw) n._cw.closed = true; n._cw = n._cd = null; n._ift = (n._ift || 0) + 1; } if (n._sr) disconnect(n._sr); if (shadows && n._t === "slot") unslot(n); }
  for (let k = n._f; k; k = k._r) disconnect(k);
}
// The children a removed slot was showing leave the page with it, so another slot has to draw them again
function unslot(s) { const f = []; for (const k of s._took || []) if (k._as === s) { k._as = null; release(k, f); if (k._p) reslot(k._p); } for (const i of f) freeIds.push(i); s._took = null; }
function settle() {
  while (late) {
    const l = late; late = null;
    for (let i = 0; i < l.length; i += 2) { const n = l[i];
      try { switch (l[i + 1]) { case 1: if (n._c) runScript(n); break; case 2: if (n._c && n.connectedCallback) n.connectedCallback(); break; case 3: if (!n._c && n.disconnectedCallback) n.disconnectedCallback(); break; case 4: if (!n._ce) upgrade(n); } } catch (e) { report(e); } }
  }
}
// A child list someone holds stays right while the tree changes
const drop = (l, n) => { const m = l.length; if (l[m - 1] === n) l.length = m - 1; else if (l[0] === n) l.shift(); else l.splice(l.indexOf(n), 1); };
const add = (l, n, before) => { if (!before) l.push(n); else l.splice(l.indexOf(before), 0, n); };
function unlink(n) {
  const p = n._p, a = n._q, b = n._r;
  if (observers) record(p, "childList", null, null, [], [n], a, b);
  if (a) a._r = b; else p._f = b;
  if (b) b._q = a; else p._l = a;
  if (p._kc) drop(p._kc, n); if (p._ch && n._k === 1) drop(p._ch, n);
  n._p = n._q = n._r = null; if (n._tt && !n._c) cinema().textGone(n);
  dirty(p);
  if (n._n) { gone.push(n); docChanged = true; }
  if (n._c) disconnect(n);
}
function adoptSubtree(n, doc) {
  const d = doc === document ? null : doc;
  if (n._doc !== d) n._doc = d;
  for (let k = n._f; k; k = k._r) adoptSubtree(k, doc);
}
function link(p, n, before) {
  if (n._p) unlink(n);
  const pDoc = p._k === 9 ? p : p.ownerDocument;
  if ((n._k === 9 ? n : n.ownerDocument) !== pDoc) adoptSubtree(n, pDoc);
  const a = before ? before._q : p._l;
  n._p = p;
  if (a) { n._q = a; a._r = n; } else { if (n._q) n._q = null; p._f = n; }
  if (before) { n._r = before; before._q = n; } else { if (n._r) n._r = null; p._l = n; }
  if (p._kc) add(p._kc, n, before);
  if (p._ch && n._k === 1) { let b = before; while (b && b._k !== 1) b = b._r; add(p._ch, n, b); }
  dirty(p);
  if (p._c) connect(n); else if ((p._t === "video" || p._t === "audio") && (n._t === "track" || n._t === "source")) screen(n);
  if (observers) record(p, "childList", null, null, [n], [], a, before);
}
function insert(p, n, before) {
  if (!n || !n._k) throw new TypeError("Argument 1 is not a Node");
  if (n === p || n._f && contains(n, p)) throw new DOMException("The new child contains the parent", "HierarchyRequestError");
  if (before && before._p !== p) throw new DOMException("The reference node is not a child of this node", "NotFoundError");
  if (before === n) before = n._r;
  if (n._k === 11) { while (n._f) link(p, n._f, before); } else link(p, n, before);
  if (late) settle();
  return n;
}
const contains = (a, b) => { for (; b; b = b._p) if (b === a) return true; return false; };
const asNode = (v) => v && v._k ? v : new Text(v);
const clear = (p) => { while (p._l) unlink(p._l); };

class NodeList extends Array {
  item(i) { return this[i] || null; }
  namedItem(n) { return this.find((e) => e.id === n || e.getAttribute("name") === n) || null; }
  static get [Symbol.species]() { return Array; }
}
def(G, "NodeList", NodeList); def(G, "HTMLCollection", class HTMLCollection extends NodeList {}); def(G, "HTMLAllCollection", class HTMLAllCollection {});
const list = (a) => Object.setPrototypeOf(a, NodeList.prototype);

class Node extends EventTarget {
  constructor(k) { super(); this._k = k; }
  get nodeType() { return this._k; }
  get parentNode() { return this._p; }
  get parentElement() { const p = this._p; return p && p._k === 1 ? p : null; }
  get firstChild() { return this._f; } get lastChild() { return this._l; }
  get nextSibling() { return this._r; } get previousSibling() { return this._q; }
  get isConnected() { return this._c; }
  get ownerDocument() { if (this._k === 9) return null; const r = rootOf(this); return r._k === 9 ? r : r._doc || this._doc || document; }
  get baseURI() { return (this._k === 9 ? this : this.ownerDocument).baseURI; }
  get childNodes() {
    if (!this._kc) { const a = this._kc = new NodeList(); for (let k = this._f; k; k = k._r) a.push(k); }
    return this._kc;
  }
  hasChildNodes() { return this._f !== null; }
  appendChild(n) { return insert(this, n, null); }
  insertBefore(n, b) { return insert(this, n, b || null); }
  removeChild(n) { if (!n || n._p !== this) throw new DOMException("The node to be removed is not a child of this node", "NotFoundError"); unlink(n); if (late) settle(); return n; }
  replaceChild(n, o) { if (o._p !== this) throw new DOMException("The node to be replaced is not a child of this node", "NotFoundError"); const b = o._r === n ? n._r : o._r; unlink(o); insert(this, n, b); return o; }
  contains(n) { return contains(this, n); }
  getRootNode(o) { let n = this; for (;;) { while (n._p) n = n._p; if (o && o.composed && n instanceof ShadowRoot) n = n.host; else return n; } }
  isSameNode(n) { return n === this; }
  isEqualNode(n) { return !!n && (n === this || n.nodeType === this.nodeType && (this._k === 1 ? this.outerHTML === n.outerHTML : this._k === 10 ? this.name === n.name && this.publicId === n.publicId && this.systemId === n.systemId : this._v === n._v)); }
  compareDocumentPosition(o) {
    if (o === this) return 0;
    if (contains(this, o)) return 20; if (contains(o, this)) return 10;
    const up = (n) => { const a = []; for (; n; n = n._p) a.push(n); return a.reverse(); }, a = up(this), b = up(o);
    if (a[0] !== b[0]) return 35;
    let i = 0; while (a[i] === b[i]) i++;
    for (let k = a[i]; k; k = k._r) if (k === b[i]) return 4;
    return 2;
  }
  normalize() { for (let k = this._f; k;) { const r = k._r; if (k.nodeType === 3) { if (!k._v) unlink(k); else if (r && r.nodeType === 3) { k.data += r._v; unlink(r); continue; } } else k.normalize(); k = r; } }
  get textContent() { if (this._v !== undefined) return this._v; if (this._k === 9 || this._k === 10) return null; const f = this._f; if (!f) return ""; if (!f._r && (f._k === 3 || f._k === 4)) return f._v; const o = []; collect(this, o); return o.join(""); }
  set textContent(v) {
    if (this._v !== undefined) { this.data = v; return; }
    if (this._k === 9 || this._k === 10) return;
    v = v == null ? "" : String(v);
    const f = this._f;
    if (f && !f._r && f.nodeType === 3 && v && !observers) { f.data = v; return; }
    clear(this); if (v) link(this, new Text(v), null); if (late) settle();
  }
  get nodeValue() { return this._v !== undefined ? this._v : null; } set nodeValue(v) { if (this._v !== undefined) this.data = v; }
  cloneNode(deep) { return cloneTree(this, !!deep, this._k === 9 ? this : this.ownerDocument); }
  lookupNamespaceURI() { return HTML; }
}
function cloneRaw(src, deep, doc) {
  const n = src._copy(true);
  if (doc !== document) n._doc = doc;
  if (deep) for (let k = src._f; k; k = k._r) { const c = cloneRaw(k, true, doc), q = n._l; c._p = n; if (q) { c._q = q; q._r = c; } else n._f = c; n._l = c; }
  return n;
}
function cloneTree(src, deep, doc) {
  const root = cloneRaw(src, deep, doc);
  version++;
  if (doc === document && defined.size) {
    const l = []; if (root._k === 1) l.push(root); if (deep) walk(root, (e) => l.push(e));
    for (const e of l) upgrade(e);
  }
  return root;
}
const collect = (n, o) => { for (let k = n._f; k; k = k._r) if (k._k === 3 || k._k === 4) o.push(k._v); else if (k._k === 1) collect(k, o); };
for (const [i, k] of ["ELEMENT_NODE", "ATTRIBUTE_NODE", "TEXT_NODE", "CDATA_SECTION_NODE", , , "PROCESSING_INSTRUCTION_NODE", "COMMENT_NODE", "DOCUMENT_NODE", "DOCUMENT_TYPE_NODE", "DOCUMENT_FRAGMENT_NODE"].entries()) if (k) Node[k] = Node.prototype[k] = i + 1;
for (const [k, v] of Object.entries({ DISCONNECTED: 1, PRECEDING: 2, FOLLOWING: 4, CONTAINS: 8, CONTAINED_BY: 16 })) Node["DOCUMENT_POSITION_" + k] = Node.prototype["DOCUMENT_POSITION_" + k] = v;
for (const [k, v] of [["_p", null], ["_f", null], ["_l", null], ["_r", null], ["_q", null], ["_n", 0], ["_c", false], ["_dk", false], ["_da", false], ["_h", null], ["_kc", null], ["_ch", null], ["_a", null], ["_st", null], ["_on", null], ["_doc", null]]) def(Node.prototype, k, v);
def(G, "Node", Node);

// A list that is looked up again after the page has changed
const live = (root, ok) => {
  let seen = -1; const l = new G.HTMLCollection();
  const now = () => { if (seen !== version) { seen = version; let n = 0; walk(root, (e) => { if (ok(e)) l[n++] = e; }); l.length = n; } return l; };
  return new Proxy(l, { get: (_, k) => now()[k], has: (_, k) => k in now(), ownKeys: () => Reflect.ownKeys(now()), getOwnPropertyDescriptor: (_, k) => Reflect.getOwnPropertyDescriptor(now(), k) });
};
// What parents share, and what children share
const parentMixin = {
  append(...a) { for (const n of a) insert(this, asNode(n), null); },
  prepend(...a) { const b = this._f; for (const n of a) insert(this, asNode(n), b); },
  replaceChildren(...a) { clear(this); for (const n of a) insert(this, asNode(n), null); if (late) settle(); },
  get children() { if (!this._ch) { const a = this._ch = new G.HTMLCollection(); for (let k = this._f; k; k = k._r) if (k._k === 1) a.push(k); } return this._ch; },
  get firstElementChild() { let k = this._f; while (k && k._k !== 1) k = k._r; return k; },
  get lastElementChild() { let k = this._l; while (k && k._k !== 1) k = k._q; return k; },
  get childElementCount() { let c = 0; for (let k = this._f; k; k = k._r) if (k._k === 1) c++; return c; },
  querySelector(s) { return query(this, String(s), true); },
  querySelectorAll(s) { return query(this, String(s), false); },
  getElementsByTagName(t) { t = String(t); const l = t.toLowerCase(); return live(this, (e) => t === "*" || (e._x ? e._t === t : e._t === l)); },
  getElementsByTagNameNS(_, t) { return this.getElementsByTagName(t); },
  getElementsByClassName(c) { const w = String(c).split(/\s+/).filter(Boolean); return live(this, (e) => w.length > 0 && w.every((x) => hasClass(e, x))); },
};
const childMixin = {
  remove() { if (this._p) { unlink(this); if (late) settle(); } },
  before(...a) { for (const n of a) insert(this._p, asNode(n), this); },
  after(...a) { const p = this._p, b = this._r; for (const n of a) insert(p, asNode(n), b); },
  replaceWith(...a) { const p = this._p, b = this._r; if (!p) return; unlink(this); for (const n of a) insert(p, asNode(n), b); if (late) settle(); },
  get nextElementSibling() { let k = this._r; while (k && k._k !== 1) k = k._r; return k; },
  get previousElementSibling() { let k = this._q; while (k && k._k !== 1) k = k._q; return k; },
};
const mix = (C, m) => Object.defineProperties(C.prototype, Object.getOwnPropertyDescriptors(m));
function walk(root, f) { for (let n = root._f; n;) { if (n._k === 1) f(n); if (n._f) n = n._f; else { while (n && !n._r) { n = n._p; if (n === root) return; } if (!n) return; n = n._r; } } }

class CharacterData extends Node {
  constructor(k, v) { super(k); this._v = v === undefined ? "" : String(v); }
  get data() { return this._v; }
  set data(v) { v = v == null ? "" : String(v); const old = this._v; if (v === old && !observers) return; this._v = v; if (this._n && !this._da) { this._da = true; dirtyText.push(this); docChanged = true; } if (observers) record(this, "characterData", null, old, [], [], null, null); }
  get length() { return this._v.length; }
  _at(o) { o >>>= 0; if (o > this._v.length) throw new DOMException("The text is shorter than that", "IndexSizeError"); return o; } appendData(s) { this.data += s; } substringData(o, c) { o = this._at(o); return this._v.slice(o, o + (c >>> 0)); }
  insertData(o, s) { o = this._at(o); this.data = this._v.slice(0, o) + s + this._v.slice(o); } deleteData(o, c) { o = this._at(o); c >>>= 0; this.data = this._v.slice(0, o) + this._v.slice(o + c); } replaceData(o, c, s) { o = this._at(o); c >>>= 0; this.data = this._v.slice(0, o) + s + this._v.slice(o + c); }
}
mix(CharacterData, childMixin); def(G, "CharacterData", CharacterData);
class Text extends CharacterData {
  constructor(v) { super(3, v); }
  get nodeName() { return "#text"; } get wholeText() { return this._v; }
  splitText(o) { o = this._at(o); const t = new Text(this._v.slice(o)); this.data = this._v.slice(0, o); if (this._p) insert(this._p, t, this._r); return t; }
  _copy() { return new Text(this._v); }
}
class CDATASection extends Text { get nodeType() { return 4; } get nodeName() { return "#cdata-section"; } _copy() { return new CDATASection(this._v); } }
class Comment extends CharacterData { constructor(v) { super(8, v); } get nodeName() { return "#comment"; } _copy() { return new Comment(this._v); } }
class ProcessingInstruction extends CharacterData { constructor(t, v) { super(8, v); this.target = t; } get nodeType() { return 7; } get nodeName() { return this.target; } _copy() { return new ProcessingInstruction(this.target, this._v); } }
class DocumentType extends Node { constructor(n = "html", p = "", s = "") { super(10); this.name = String(n); this.publicId = String(p); this.systemId = String(s); } get nodeName() { return this.name; } _copy() { return new DocumentType(this.name, this.publicId, this.systemId); } }
mix(DocumentType, childMixin);
def(G, "Text", Text); def(G, "CDATASection", CDATASection); def(G, "Comment", Comment); def(G, "ProcessingInstruction", ProcessingInstruction); def(G, "DocumentType", DocumentType);

class DocumentFragment extends Node { constructor() { super(11); } get nodeName() { return "#document-fragment"; } getElementById(i) { return query(this, "#" + CSS.escape(i), true); } _copy() { return new DocumentFragment(); } }
mix(DocumentFragment, parentMixin); def(G, "DocumentFragment", DocumentFragment);
let shadowId = 0;
class ShadowRoot extends DocumentFragment {
  constructor(host, o) { super(); this.host = host; this.mode = o.mode; this._id = ++shadowId; this._sheets = []; this._ado = []; this.delegatesFocus = !!o.delegatesFocus; this.slotAssignment = o.slotAssignment || "named"; }
  get adoptedStyleSheets() { return this._ado; }
  set adoptedStyleSheets(v) { this._ado = [...v]; for (const e of this._sheets) if (e._n) { e._c = false; gone.push(e); } this._sheets = this._ado.map((s) => { (s._hrs || (s._hrs = new Set())).add(this); const e = make("style", 1); link(e, new Text(s._text()), null); return e; }); drawn(this.host); }
  get styleSheets() { return list([...this.querySelectorAll("style")].map((s) => s.sheet)); }
  get innerHTML() { return inner(this); } set innerHTML(v) { setInner(this, "div", v); }
  get activeElement() { return active && contains(this, active) ? active : null; }
  elementFromPoint(x, y) { return document.elementFromPoint(x, y); }
  elementsFromPoint(x, y) { return document.elementsFromPoint(x, y); }
  getSelection() { return document.getSelection(); }
}
def(G, "ShadowRoot", ShadowRoot);

// ---- attributes and elements
class Attr { constructor(el, n) { this.ownerElement = el; this.name = this.localName = this.nodeName = n; this.namespaceURI = null; this.nodeType = 2; this.specified = true; } get value() { return this.ownerElement ? this.ownerElement.getAttribute(this.name) : this._v || ""; } set value(v) { if (this.ownerElement) this.ownerElement.setAttribute(this.name, v); else this._v = String(v); } }
def(G, "Attr", Attr);
const hasClass = (e, c) => { const s = e._a && e._a.get("class"); if (!s) return false; if (s === c) return true; let i = s.indexOf(c); for (const l = c.length; i >= 0; i = s.indexOf(c, i + 1)) if ((i === 0 || s.charCodeAt(i - 1) <= 32) && (i + l === s.length || s.charCodeAt(i + l) <= 32)) return true; return false; };
function setAttr(el, k, v) {
  const a = el._a || (el._a = new Attrs([])), old = a.get(k), t = el._t;
  if (t === "img" && (k === "src" || k === "srcset") || t === "canvas" && el._cx && (k === "width" || k === "height")) { a.set(k, v); if (t === "img") startPicture(el); else painter.resized(el); }
  if (old === v && !observers && !el._ce) return;
  if (shadows && (k === "slot" && el._p && el._p._sr || k === "name" && el._t === "slot")) { a.set(k, v); const h = k === "slot" ? el._p : rootOf(el).host; if (h) reslot(h); }
  if (k === "style") { el._st = null; } else if (k === "id" && el._c) { if (old) dropId(el, old); if (v) addId(el, v); }
  if (k === "class") version++;
  if (k === "src" && (t === "video" || t === "audio")) { a.set(k, v); cinema().seen(el, true); } else if (k === "src" && t === "track" && el._tt) { a.set(k, v); cinema().text(el, true); } else if (t === "iframe" && (k === "src" || k === "srcdoc")) { if (el._cw) el._cw.closed = true; el._cw = el._cd = null; if (el._c) loadIframe(el); }
  if (k.charCodeAt(0) === 111 && k.charCodeAt(1) === 110 && el._on) el._on.delete(k.slice(2));
  a.set(k, v);
  if (t === "link" && (k === "href" || k === "rel") && el._c) startSheet(el);
  if (t === "script" && k === "src" && el._c && !el._ran) runScript(el);
  if (el._n) markAttr(el, k);
  if (observers) record(el, "attributes", k, old === undefined ? null : old, [], [], null, null);
  if (el._ce && el._ce.has(k)) try { el.attributeChangedCallback(k, old === undefined ? null : old, v, null); } catch (e) { report(e); }
}
function delAttr(el, k) {
  if (k === "style" && el._st) { attrText(el, k); el._st = null; }
  if (!el._a || !el._a.has(k)) return;
  const old = el._a.get(k); el._a.delete(k);
  if (el._t === "link" && (k === "href" || k === "rel") && el._im) { unblock(el._im); coming.delete(el); el._im = null; }
  if (k === "id" && el._c && old) dropId(el, old);
  if (el._n) markAttr(el, k);
  if (observers) record(el, "attributes", k, old, [], [], null, null);
  if (el._ce && el._ce.has(k)) try { el.attributeChangedCallback(k, old, null, null); } catch (e) { report(e); }
}
// The attribute list stays right while attributes come and go: libraries loop until it is empty
class NamedNodeMap {
  constructor(el) { this._e = el; }
  get length() { return this._e.getAttributeNames().length; }
  item(i) { const k = this._e.getAttributeNames()[i]; return k === undefined ? null : new Attr(this._e, k); }
  getNamedItem(k) { return this._e.getAttributeNode(k); } setNamedItem(a) { return this._e.setAttributeNode(a); }
  getNamedItemNS(_, k) { return this.getNamedItem(k); } setNamedItemNS(a) { return this.setNamedItem(a); }
  removeNamedItem(k) { const a = this._e.getAttributeNode(k); if (!a) throw new DOMException("There is no attribute " + k, "NotFoundError"); return this._e.removeAttributeNode(a); }
  removeNamedItemNS(_, k) { return this.removeNamedItem(k); }
  *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this.item(i); }
}
def(G, "NamedNodeMap", NamedNodeMap);
const attrTraps = {
  get(m, k) { if (typeof k === "string") { const c = k.charCodeAt(0); if (c >= 48 && c <= 57) return m.item(+k) || undefined; if (!(k in NamedNodeMap.prototype) && k !== "_e") return m.getNamedItem(k) || undefined; } const v = m[k]; return typeof v === "function" ? v.bind(m) : v; },
  has: (m, k) => typeof k === "string" && /^\d+$/.test(k) ? +k < m.length : k in m || typeof k === "string" && m._e.hasAttribute(k),
  ownKeys: (m) => [...m._e.getAttributeNames().keys()].map(String).concat("_e"), getOwnPropertyDescriptor: (m, k) => k === "_e" ? Reflect.getOwnPropertyDescriptor(m, k) : { value: m.item(+k), enumerable: true, configurable: true },
};
class DOMTokenList {
  constructor(el, k) { this._e = el; this._k2 = k; }
  _s() { const v = this._e.getAttribute(this._k2); return v ? v.split(/\s+/).filter(Boolean) : []; }
  _w(s) { setAttr(this._e, this._k2, s.join(" ")); }
  contains(c) { return this._k2 === "class" ? hasClass(this._e, String(c)) : this._s().includes(c); }
  add(...a) { const s = this._s(), n = s.length; for (const c of a) { if (c === "" || /\s/.test(c)) throw new DOMException("Invalid token", c === "" ? "SyntaxError" : "InvalidCharacterError"); if (!s.includes(String(c))) s.push(String(c)); } if (s.length !== n) this._w(s); }
  remove(...a) { const s = this._s(), r = s.filter((c) => !a.includes(c)); if (r.length !== s.length) this._w(r); }
  toggle(c, f) { const h = this.contains(c); if (f === undefined ? h : !f) { if (h) this.remove(c); return false; } if (!h) this.add(c); return true; }
  replace(a, b) { const s = this._s(), i = s.indexOf(a); if (i < 0) return false; s[i] = b; this._w([...new Set(s)]); return true; }
  item(i) { return this._s()[i] || null; } get length() { return this._s().length; }
  get value() { return this._e.getAttribute(this._k2) || ""; } set value(v) { setAttr(this._e, this._k2, String(v)); }
  supports() { return true; } toString() { return this.value; } forEach(f, t) { this._s().forEach((c, i) => f.call(t, c, i, this)); }
  [Symbol.iterator]() { return this._s()[Symbol.iterator](); } entries() { return this._s().entries(); } keys() { return this._s().keys(); } values() { return this._s().values(); }
}
def(G, "DOMTokenList", DOMTokenList);

const dash = (s) => s === "cssFloat" ? "float" : s.replace(/^(webkit|moz|ms)(?=[A-Z])/i, "-$1").replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
// Values the CSS parser has already judged. Numbers count as alike, so an animation asks only once
const judged = new Map();
const valid = (k, v) => { const id = k + ":" + v.replace(/\d+(\.\d+)?/g, (x) => +x === 0 ? "0" : "1"); let ok = judged.get(id); if (ok === undefined) { ok = N.styleValid(k, v); if (judged.size > 5000) judged.clear(); judged.set(id, ok); } return ok; };
const LONG = /^(margin|padding|border|background|font|inset|flex|grid|overflow|transition|animation|outline|list-style|text-decoration|gap|place)/; // written last, so it wins over the shorthand before it
class CSSStyleDeclaration {
  constructor(el) {
    this._e = el; this._m = new Map(); this._d = false;
    const s = el && el._a && el._a.get("style"); if (s) this._parse(s);
  }
  _parse(s) { this._m.clear(); let d = 0, q = 0, b = 0; const put = (x) => { const i = x.indexOf(":"); if (i > 0) { const k = x.slice(0, i).trim(); this._m.set(k.startsWith("--") ? k : k.toLowerCase(), x.slice(i + 1).trim()); } };
    for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); if (q) { if (c === q) q = 0; } else if (c === 34 || c === 39) q = c; else if (c === 40) d++; else if (c === 41) d--; else if (c === 59 && d <= 0) { put(s.slice(b, i)); b = i + 1; } } put(s.slice(b)); }
  _write() { let s = ""; for (const [k, v] of this._m) s += (s ? " " : "") + k + ": " + v + ";"; const el = this._e; this._d = false; if (el && el._k === 1) (el._a || (el._a = new Attrs([]))).set("style", s); return s; }
  _touch() { const el = this._e; if (!el) return; if (el._rule) { el._sync(); return; } if (observers) { const old = el._a && el._a.get("style"); this._write(); record(el, "attributes", "style", old === undefined ? null : old, [], [], null, null); if (el._n) markAttr(el, "style"); return; }
    if (!this._d) { this._d = true; if (el._n) markAttr(el, "style"); } }
  setProperty(k, v, p) { if (v == null || v === "") { this.removeProperty(k); return; } v = String(v); if (!k.startsWith("--")) { k = k.toLowerCase(); if (!valid(k, v)) return; if (this._m.size && LONG.test(k)) this._m.delete(k); } if (p) v += " !" + p; if (this._m.get(k) !== v) { this._m.set(k, v); this._touch(); } }
  removeProperty(k) { if (!this._m.size) return ""; const v = this.getPropertyValue(k); if (this._m.delete(k)) this._touch(); else if (v !== "" && !k.startsWith("--")) { this._parse(N.styleRemove(this.cssText, k)); this._touch(); } return v; }
  getPropertyValue(k) { const v = this._m.get(k); return v === undefined ? this._m.size && !k.startsWith("--") ? N.styleValue(this.cssText, k) : "" : v.replace(/\s*!important$/, ""); }
  getPropertyPriority(k) { return /!important$/.test(this._m.get(k) || "") ? "important" : ""; }
  get cssText() { return this._d ? this._write() : this._m.size ? this._write() : ""; } set cssText(v) { this._parse(String(v)); this._d = false; this._touch(); }
  get length() { return this._m.size; } item(i) { return [...this._m.keys()][i] || ""; }
  [Symbol.iterator]() { return this._m.keys(); }
}
const PROPS = "alignContent alignItems alignSelf all animation animationDelay animationDirection animationDuration animationFillMode animationIterationCount animationName animationPlayState animationTimingFunction appearance aspectRatio backdropFilter backfaceVisibility background backgroundAttachment backgroundBlendMode backgroundClip backgroundColor backgroundImage backgroundOrigin backgroundPosition backgroundPositionX backgroundPositionY backgroundRepeat backgroundSize blockSize border borderBlock borderBottom borderBottomColor borderBottomLeftRadius borderBottomRightRadius borderBottomStyle borderBottomWidth borderCollapse borderColor borderImage borderInline borderLeft borderLeftColor borderLeftStyle borderLeftWidth borderRadius borderRight borderRightColor borderRightStyle borderRightWidth borderSpacing borderStyle borderTop borderTopColor borderTopLeftRadius borderTopRightRadius borderTopStyle borderTopWidth borderWidth bottom boxShadow boxSizing caretColor clear clip clipPath color colorScheme columnCount columnGap columns columnWidth contain containerName containerType content contentVisibility cssFloat cursor direction display fill fillOpacity fillRule filter flex flexBasis flexDirection flexFlow flexGrow flexShrink flexWrap float font fontFamily fontFeatureSettings fontKerning fontSize fontStretch fontStyle fontVariant fontVariantNumeric fontWeight gap grid gridArea gridAutoColumns gridAutoFlow gridAutoRows gridColumn gridColumnEnd gridColumnGap gridColumnStart gridGap gridRow gridRowEnd gridRowGap gridRowStart gridTemplate gridTemplateAreas gridTemplateColumns gridTemplateRows height hyphens inlineSize inset insetBlock insetInline isolation justifyContent justifyItems justifySelf left letterSpacing lineHeight listStyle listStyleImage listStylePosition listStyleType margin marginBlock marginBottom marginInline marginLeft marginRight marginTop mask maskImage maxBlockSize maxHeight maxInlineSize maxWidth minBlockSize minHeight minInlineSize minWidth mixBlendMode objectFit objectPosition offset opacity order outline outlineColor outlineOffset outlineStyle outlineWidth overflow overflowAnchor overflowWrap overflowX overflowY overscrollBehavior padding paddingBlock paddingBottom paddingInline paddingLeft paddingRight paddingTop perspective perspectiveOrigin placeContent placeItems placeSelf pointerEvents position quotes resize right rotate rowGap scale scrollBehavior scrollMargin scrollPadding scrollSnapAlign scrollSnapType shapeOutside stroke strokeDasharray strokeDashoffset strokeLinecap strokeLinejoin strokeOpacity strokeWidth tableLayout tabSize textAlign textDecoration textDecorationColor textDecorationLine textDecorationStyle textIndent textOverflow textRendering textShadow textTransform textUnderlineOffset textWrap top touchAction transform transformOrigin transformStyle transition transitionDelay transitionDuration transitionProperty transitionTimingFunction translate unicodeBidi userSelect verticalAlign visibility webkitAppearance webkitBackdropFilter webkitBackgroundClip webkitBoxOrient webkitFontSmoothing webkitLineClamp webkitOverflowScrolling webkitTapHighlightColor webkitTextFillColor webkitTransform webkitTransition webkitUserSelect whiteSpace width willChange wordBreak wordSpacing wordWrap writingMode zIndex zoom".split(" ");
for (const p of PROPS) { const k = dash(p), d = { get() { return this.getPropertyValue(k); }, set(v) { this.setProperty(k, v); }, configurable: true, enumerable: true }; Object.defineProperty(CSSStyleDeclaration.prototype, p, d); if (k !== p) Object.defineProperty(CSSStyleDeclaration.prototype, k, { ...d, enumerable: false }); }
def(G, "CSSStyleDeclaration", CSSStyleDeclaration);
class ComputedStyle extends CSSStyleDeclaration {
  getPropertyValue(k) { flush(); const el = this._e; return el && el._c && el._n ? N.computed(el._n, k) : el && el._st ? el._st.getPropertyValue(k) : ""; }
  setProperty() { throw new DOMException("Computed styles are read only", "NoModificationAllowedError"); }
  get cssText() { return ""; } get length() { return 0; }
}

class DOMRect { constructor(x = 0, y = 0, w = 0, h = 0) { this.x = x; this.y = y; this.width = w; this.height = h; } get left() { return this.x; } get top() { return this.y; } get right() { return this.x + this.width; } get bottom() { return this.y + this.height; } toJSON() { const { x, y, width, height, left, top, right, bottom } = this; return { x, y, width, height, left, top, right, bottom }; } }
def(G, "DOMRect", DOMRect); def(G, "DOMRectReadOnly", DOMRect);

const VOID = new Set("area base br col embed hr img input link meta source track wbr".split(" "));
const RAW = new Set("style script xmp iframe noembed noframes noscript plaintext".split(" "));
const escText = (s) => /[&<>\xa0]/.test(s) ? s.replace(/[&<>\xa0]/g, (c) => c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : "&nbsp;") : s;
const escAttr = (s) => /[&"\xa0]/.test(s) ? s.replace(/[&"\xa0]/g, (c) => c === "&" ? "&amp;" : c === '"' ? "&quot;" : "&nbsp;") : s;
function write(n, o) {
  if (n._k === 3 || n._k === 4) { o.push(n._p && RAW.has(n._p._t) ? n._v : escText(n._v)); return; }
  if (n.target !== undefined && n.nodeType === 7) { o.push("<?", n.target, " ", n._v, ">"); return; } if (n._k === 8) { o.push("<!--", n._v, "-->"); return; }
  if (n._k === 10) { o.push("<!DOCTYPE ", n.name, ">"); return; }
  if (n._k === 1) {
    o.push("<", n._t); if (n._st && n._st._d) n._st._write();
    if (n._a) for (let l = n._a.l, i = 0; i < l.length; i += 2) o.push(" ", l[i], '="', escAttr(l[i + 1]), '"');
    o.push(">"); if (VOID.has(n._t)) return;
    for (let k = n._t === "template" && n._content ? n._content._f : n._f; k; k = k._r) write(k, o);
    o.push("</", n._t, ">");
  } else for (let k = n._f; k; k = k._r) write(k, o);
}
const inner = (n) => { const o = []; for (let k = n._t === "template" && n._content ? n._content._f : n._f; k; k = k._r) write(k, o); return o.join(""); };

// Rebuild a parsed tree. `base` is the native id of its first node, or 0 when the native side does not keep it.
let tplDoc = null;
const templateDoc = () => tplDoc || (tplDoc = new Document());
function build(p, data, base, doc = null) {
  const [t, s, nm] = data, name = nm ? nm.split("\n") : []; let i = 0, c = 0, id = base;
  const kids = (p, d) => {
    let q = null;
    for (let left = t[i++]; left > 0; left--) {
      const k = t[i++]; let n;
      if (k <= 2) {
        n = make(name[t[i++]], k, true); if (base) n._n = id++;
        const a = t[i++]; if (a) { const m = []; for (let j = 0; j < a; j++) { const nn = name[t[i++]], l = t[i++]; m.push(nn, s.substr(c, l)); c += l; } n._a = new Attrs(m); }
        const tpl = t[i++]; if (tpl) { const f = n._content = new DocumentFragment(); f._isTpl = true; f._doc = templateDoc(); const b = base; base = 0; kids(f, f._doc); base = b; }
        kids(n, d);
      } else { const l = t[i++]; n = k === 3 ? new Text(s.substr(c, l)) : new Comment(s.substr(c, l)); c += l; if (base) n._n = id++; }
      if (d) n._doc = d;
      n._p = p; if (q) { n._q = q; q._r = n; } else p._f = n; q = n;
    }
    if (q) p._l = q; version++;
  };
  kids(p, doc); return id;
}
// Reads simple, well-formed HTML without the full parser. Returns null when the text needs one of the standard's special rules
const EASY = new Set("div span p b i u s em strong small a button label ul ol li h1 h2 h3 h4 h5 h6 section article header footer main nav aside code br img input hr sub sup time mark kbd abbr figure figcaption blockquote dl".split(" "));
const BLOCKS = new Set("div p ul ol li h1 h2 h3 h4 h5 h6 section article header footer main nav aside hr figure figcaption blockquote dl".split(" "));
const ENTITY = { amp: "&", lt: "<", gt: ">", quot: '"', nbsp: "\xa0", "#39": "'", "#x27": "'" };
const plain = (s) => { let ok = true; const o = s.indexOf("&") < 0 ? s : s.replace(/&([#\w]*)(;?)/g, (m, n, e) => { const c = ENTITY[n]; if (e && c !== undefined) return c; if (n !== "") ok = false; return m; }); return ok ? o : null; };
const TAG = /<(?:\/([a-z][a-z0-9]*)|([a-z][a-z0-9]*)((?:\s+[a-z_@:][\w:.@-]*(?:="[^"]*"|='[^']*')?)*)\s*(\/?))>/y, ATTR = /([a-z_@:][\w:.@-]*)(?:="([^"]*)"|='([^']*)')?/gy;
function easy(html, ctx) {
  if (!EASY.has(ctx) && ctx !== "body" && ctx !== "td" && ctx !== "th" || /[\r\0]/.test(html)) return null;
  const f = new DocumentFragment(); let p = f, i = 0;
  const open = [];
  const add = (n) => { const q = p._l; n._p = p; if (q) { n._q = q; q._r = n; } else p._f = n; p._l = n; };
  while (i < html.length) {
    let j = html.indexOf("<", i); if (j < 0) j = html.length;
    if (j > i) { const v = plain(html.slice(i, j)); if (v === null) return null; add(new Text(v)); i = j; continue; }
    if (html.startsWith("<!--", i)) { const e = html.indexOf("-->", i + 4); if (e < 0) return null; const v = html.slice(i + 4, e); if (/^-?>|--/.test(v) || v.endsWith("-") || v.endsWith("<!-")) return null; add(new Comment(v)); i = e + 3; continue; }
    TAG.lastIndex = i; const m = TAG.exec(html); if (!m) return null; i = TAG.lastIndex;
    if (m[1] !== undefined) { if (open.pop() !== m[1]) return null; p = p._p; continue; }
    const t = m[2]; if (!EASY.has(t)) return null;
    if (open.length) {
      if (BLOCKS.has(t) && open.includes("p") || t[0] === "h" && t.length === 2 && t !== "hr" && open.some((x) => /^h[1-6]$/.test(x))) return null;
      if ((t === "a" || t === "button" || t === "li") && open.includes(t) && !(t === "li" && /^[uo]l$/.test(open[open.length - 1]))) return null;
    }
    const n = make(t, 1);
    if (m[3]) {
      const a = []; ATTR.lastIndex = 0; const src = m[3]; let at = 0;
      for (;;) { while (at < src.length && src.charCodeAt(at) <= 32) at++; if (at >= src.length) break; ATTR.lastIndex = at; const x = ATTR.exec(src); if (!x) return null; at = ATTR.lastIndex; const raw = x[2] !== undefined ? x[2] : x[3], v = raw === undefined ? "" : plain(raw); if (v === null) return null; for (let k = 0; k < a.length; k += 2) if (a[k] === x[1]) return null; a.push(x[1], v); }
      n._a = new Attrs(a);
    }
    add(n);
    if (VOID.has(t)) continue;
    if (m[4]) return null;
    open.push(t); p = n;
  }
  return open.length ? null : f;
}
function setInner(p, ctx, html) {
  html = html == null ? "" : String(html);
  const doc = p._k === 9 ? p : p.ownerDocument, inert = doc !== document;
  clear(p);
  if (html) {
    if (!/[<&\r\0]/.test(html)) link(p, ownDoc(doc, new Text(html)), null);
    else {
      let f = defined.size || inert ? null : easy(html, ctx);
      if (!f) { f = new DocumentFragment(); if (inert) f._doc = doc; build(f, N.parse(html, ctx), 0, inert ? doc : null); }
      if (!quiet) walk(f, (e) => { if (e._t === "script") e._ran = true; });
      const up = !inert && defined.size ? [] : null;
      if (up) walk(f, (e) => { if (e._t.indexOf("-") > 0 && defined.has(e._t)) up.push(e); });
      while (f._f) link(p, f._f, null);
      if (up) for (const e of up) if (!e._ce) upgrade(e);
    }
  }
  if (late) settle();
}
let quiet = false, hovered = null;

class Element extends Node {
  constructor(t, x) { super(1); if (t === undefined) { const d = making || defs.get(new.target); if (!d) throw new TypeError("Illegal constructor"); t = d.name || d; x = 0; } this._t = t; if (x) this._x = x; }
  get localName() { return this._t; } get tagName() { return this._x ? this._t : this._up || (this._up = this._t.toUpperCase()); } get nodeName() { return this.tagName; }
  get namespaceURI() { return NS[this._x]; } get prefix() { return null; }
  get id() { return this._a && this._a.get("id") || ""; } set id(v) { setAttr(this, "id", String(v)); }
  get className() { return this._a && this._a.get("class") || ""; } set className(v) { setAttr(this, "class", String(v)); }
  get classList() { return this._cl || (this._cl = new DOMTokenList(this, "class")); } set classList(v) { this.className = v; }
  get part() { return this._pt || (this._pt = new DOMTokenList(this, "part")); } set part(v) { setAttr(this, "part", String(v)); }
  get slot() { return this.getAttribute("slot") || ""; } set slot(v) { setAttr(this, "slot", String(v)); }
  getAttribute(k) { if (!this._x) k = k.toLowerCase(); if (k === "style" && this._st && this._st._d) this._st._write(); const v = this._a ? this._a.get(k) : undefined; return v === undefined ? null : v; }
  setAttribute(k, v) { k = String(k); if (!this._x) k = k.toLowerCase(); setAttr(this, k, String(v)); }
  removeAttribute(k) { delAttr(this, this._x ? k : k.toLowerCase()); }
  hasAttribute(k) { return this.getAttribute(k) !== null; }
  toggleAttribute(k, f) { const h = this.hasAttribute(k); if (f === undefined ? h : !f) { if (h) this.removeAttribute(k); return false; } if (!h) this.setAttribute(k, ""); return true; }
  getAttributeNS(_, k) { return this.getAttribute(k); } setAttributeNS(_, k, v) { setAttr(this, k, String(v)); } removeAttributeNS(_, k) { delAttr(this, k); } hasAttributeNS(_, k) { return this.hasAttribute(k); }
  getAttributeNames() { this.getAttribute("style"); return this._a ? [...this._a.keys()] : []; } hasAttributes() { return !!this._a && this._a.size > 0; }
  getAttributeNode(k) { return this.hasAttribute(k) ? new Attr(this, k) : null; } setAttributeNode(a) { const v = a.value; a.ownerElement = this; setAttr(this, a.name, v); return null; } removeAttributeNode(a) { a._v = a.value; delAttr(this, a.name); a.ownerElement = null; return a; }
  getAttributeNodeNS(_, k) { return this.getAttributeNode(k); } setAttributeNodeNS(a) { return this.setAttributeNode(a); }
  get attributes() { return this._am || (this._am = new Proxy(new NamedNodeMap(this), attrTraps)); }
  matches(s) { return compile(String(s))(this, this); }
  webkitMatchesSelector(s) { return this.matches(s); }
  closest(s) { const f = compile(String(s)); for (let n = this; n && n._k === 1; n = n._p) if (f(n, this)) return n; return null; }
  get innerHTML() { return inner(this); } set innerHTML(v) { if (this._t === "template") setInner(this.content, "template", v); else setInner(this, this._t, v); }
  get outerHTML() { const o = []; write(this, o); return o.join(""); }
  set outerHTML(v) { const f = new DocumentFragment(); setInner(f, this._p && this._p._t || "div", v); this.replaceWith(f); }
  insertAdjacentHTML(w, h) { const f = new DocumentFragment(), out = /^(beforebegin|afterend)$/i.test(w); setInner(f, out ? this._p._t || "div" : this._t, h); this._near(w, f); }
  insertAdjacentElement(w, e) { return this._near(w, e); } insertAdjacentText(w, s) { this._near(w, new Text(s)); }
  _near(w, n) { switch (w.toLowerCase()) { case "beforebegin": return this._p ? insert(this._p, n, this) : null; case "afterbegin": return insert(this, n, this._f); case "beforeend": return insert(this, n, null); case "afterend": return this._p ? insert(this._p, n, this._r) : null; } throw new DOMException("Bad position", "SyntaxError"); }
  getBoundingClientRect() { measure(this, 0); return new DOMRect(box[0], box[1], box[2], box[3]); }
  getClientRects() { return measure(this, 0) ? [this.getBoundingClientRect()] : []; }
  get clientWidth() { if (this === document.documentElement) return G.innerWidth; measure(this, 1); return box[4]; } get clientHeight() { if (this === document.documentElement) return G.innerHeight; measure(this, 1); return box[5]; }
  get clientLeft() { measure(this, 1); return box[6]; } get clientTop() { measure(this, 1); return box[7]; }
  get scrollWidth() { measure(this, 1); return box[8]; } get scrollHeight() { measure(this, 1); return box[9]; }
  get scrollLeft() { measure(this, 1); return box[10]; } set scrollLeft(v) { this._scroll(+v, NaN); } get scrollTop() { measure(this, 1); return box[11]; } set scrollTop(v) { this._scroll(NaN, +v); }
  _scroll(x, y) { flush(); if (this._n) N.scroll(this._n, x, y); }
  scrollTo(x, y) { if (typeof x === "object") this._scroll(x.left === undefined ? NaN : +x.left, x.top === undefined ? NaN : +x.top); else this._scroll(+x, +y); } scroll(x, y) { this.scrollTo(x, y); }
  scrollBy(x, y) { if (typeof x === "object") { y = x.top || 0; x = x.left || 0; } this._scroll(this.scrollLeft + x, this.scrollTop + y); }
  scrollIntoView(o) {
    const how = o === false ? "end" : o && o.block || "start", side = o && o.inline || "nearest";
    const by = (a, b, lo, hi, w) => w === "start" ? a - lo : w === "end" ? b - hi : w === "center" ? (a + b - lo - hi) / 2 : a >= lo && b <= hi ? 0 : b - a > hi - lo || a < lo ? a - lo : b - hi;
    for (let p = this._p; p && p._k === 1 && p !== document.documentElement; p = p._p) {
      if (p._t === "body" || !/auto|scroll|hidden/.test(G.getComputedStyle(p).overflowY + G.getComputedStyle(p).overflowX)) continue;
      const r = this.getBoundingClientRect(), q = p.getBoundingClientRect(), x = q.left + p.clientLeft, y = q.top + p.clientTop;
      p.scrollBy(by(r.left, r.right, x, x + p.clientWidth, side), by(r.top, r.bottom, y, y + p.clientHeight, how));
    }
    const r = this.getBoundingClientRect(); G.scrollTo(G.scrollX + by(r.left, r.right, 0, G.innerWidth, side), G.scrollY + by(r.top, r.bottom, 0, G.innerHeight, how));
  }
  attachShadow(o) { if (this._sr) throw new DOMException("Already has a shadow root", "NotSupportedError"); shadows++; const s = this._sr = new ShadowRoot(this, o); s._c = this._c; if (this._n) { need(4); markAttr(this, "vh"); drawn(this); } return s; }
  get shadowRoot() { return this._sr && this._sr.mode === "open" ? this._sr : null; }
  animate(f, o) { return motion().animate(this, f, o); } getAnimations(o) { return moves ? moves.list(this, !!(o && o.subtree)) : []; }
  setPointerCapture() {} releasePointerCapture() {} hasPointerCapture() { return false; } requestFullscreen() { return Promise.reject(new TypeError("Not supported")); } checkVisibility() { return measure(this, 0) && box[2] > 0; }
  _copy(raw) { const n = make(this._t, this._x + 1, raw); if (this._st && this._st._d) this._st._write(); if (this._a) { n._a = new Attrs(this._a.l.slice()); if (n._ce) for (const [k, v] of n._a) if (n._ce.has(k)) n.attributeChangedCallback(k, null, v, null); } if (this._v2 !== undefined) n._v2 = this._v2; if (this._content) { n._content = cloneRaw(this._content, true, templateDoc()); n._content._isTpl = true; } if (this._ran) n._ran = true; return n; }
}
def(Element.prototype, "_k", 1); def(Element.prototype, "_x", 0);
for (const k of ["_ce", "_sr", "_ds", "_cl", "_pt", "_up", "_am"]) Element.prototype[k] = null;
mix(Element, parentMixin); mix(Element, childMixin); def(G, "Element", Element);
const EVENTS = "abort canplaythrough durationchange emptied seeked seeking stalled suspend animationcancel animationend animationiteration animationstart auxclick beforeinput blur cancel canplay change click close contextmenu copy cut dblclick drag dragend dragenter dragleave dragover dragstart drop ended error focus focusin focusout gotpointercapture input invalid keydown keypress keyup load loadeddata loadedmetadata loadstart lostpointercapture mousedown mouseenter mouseleave mousemove mouseout mouseover mouseup paste pause play playing pointercancel pointerdown pointerenter pointerleave pointermove pointerout pointerover pointerup progress ratechange reset resize scroll scrollend select selectionchange selectstart submit timeupdate toggle touchcancel touchend touchmove touchstart transitionend transitionstart volumechange waiting wheel".split(" ");
const onProps = (P) => { for (const e of EVENTS) Object.defineProperty(P, "on" + e, { get() { return handlerOf(this, e); }, set(f) { (this._on || (this._on = new Map())).set(e, typeof f === "function" ? f : null); }, configurable: true, enumerable: true }); };

// The same for one class that is not an element
const on = (P, ...names) => { for (const e of names) Object.defineProperty(P, "on" + e, { get() { return handlerOf(this, e); }, set(f) { (this._on || (this._on = new Map())).set(e, typeof f === "function" ? f : null); }, configurable: true, enumerable: true }); };
const dataKey = (k) => "data-" + k.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
const dataTraps = {
  get: (el, k) => { if (typeof k !== "string") return undefined; const v = el.getAttribute(dataKey(k)); return v === null ? undefined : v; },
  set: (el, k, v) => { setAttr(el, dataKey(k), String(v)); return true; }, has: (el, k) => typeof k === "string" && el.hasAttribute(dataKey(k)), deleteProperty: (el, k) => { delAttr(el, dataKey(k)); return true; },
  ownKeys: (el) => el.getAttributeNames().filter((k) => k.startsWith("data-")).map((k) => k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())),
  getOwnPropertyDescriptor: (el, k) => { const v = dataTraps.get(el, k); return v === undefined ? undefined : { value: v, writable: true, enumerable: true, configurable: true }; },
};
const sharedProps = {
  get style() { return this._st || (this._st = new CSSStyleDeclaration(this)); }, set style(v) { this.style.cssText = v; },
  get dataset() { return this._ds || (this._ds = new Proxy(this, { ...dataTraps, getPrototypeOf: () => Object.prototype })); },
  get tabIndex() { const v = this.getAttribute("tabindex"); return v !== null ? parseInt(v) || 0 : /^(a|button|input|select|textarea)$/.test(this._t) ? 0 : -1; }, set tabIndex(v) { setAttr(this, "tabindex", String(v)); },
  focus() { focus(this); }, blur() { if (active === this) focus(null); },
};
// The text as a person sees it: without what is hidden, with line breaks where blocks and rows end
const BREAKS = /^(block|flex|grid|table|table-caption|list-item|flow-root)( |$)/, NO_TEXT = /^(audio|canvas|iframe|img|input|meter|object|progress|textarea|video)$/;
const UNSEEN = /^(clipPath|defs|desc|linearGradient|marker|mask|metadata|pattern|radialGradient|stop|symbol)$/;
const seenText = (top) => {
  if (!top._c) return top.textContent;
  flush();
  const css = (e, k) => e._n ? N.computed(e._n, k) : "";
  for (let e = top; e && e._k === 1; e = e._p) { const d = css(e, "display"); if (d === "none" || !d) return top.textContent; }
  // `need` line breaks and a space wait for more text, because nothing follows the last line
  let out = "", need = 0, space = false, fresh = true;
  const put = (t) => { if (need && out) out += "\n".repeat(need); else if (space && !fresh) out += " "; out += t; need = 0; space = fresh = false; };
  const lineEnd = (n) => { need = Math.max(need, n); space = false; fresh = true; };
  const text = (v, ws, change) => {
    if (!v) return;
    if (change === "uppercase") v = v.toUpperCase(); else if (change === "lowercase") v = v.toLowerCase();
    else if (change === "capitalize") v = v.replace(/(^|[^\p{L}\p{N}\p{M}'\u2019])(\p{L})/gu, (_, x, y) => x + y.toUpperCase());
    if (/^(pre|pre-wrap|break-spaces)$/.test(ws)) { put(v); return; }
    const all = ws === "pre-line" ? v.split("\n") : [v];
    for (let i = 0; i < all.length; i++) {
      if (i) { space = false; put("\n"); fresh = true; }
      const t = all[i].replace(/[ \t\n\f\r]+/g, " "); if (!t) continue;
      const mid = t.replace(/^ | $/g, "");
      if (t[0] === " ") space = true;
      if (mid) { put(mid); if (t[t.length - 1] === " ") space = true; }
    }
  };
  const inside = (e) => {
    let own = null;
    for (let k = e._f; k; k = k._r) {
      if (k._k === 1) walk(k);
      else if (k._k === 3 || k._k === 4) { own || (own = [css(e, "visibility"), css(e, "white-space"), css(e, "text-transform")]); if (own[0] === "visible") text(k.data, own[1], own[2]); }
    }
  };
  const last = (e, d) => { for (let k = e.nextElementSibling; k; k = k.nextElementSibling) if (css(k, "display") === d) return false; return true; };
  const walk = (e) => {
    const t = e._t, option = t === "option" || t === "optgroup", d = css(e, "display");
    if (d === "none" && !option || !d && !option || UNSEEN.test(t) || RAW.has(t) && t !== "style" && t !== "script") return;
    if (NO_TEXT.test(t)) { if (BREAKS.test(d)) lineEnd(1); else put(""); return; }
    if (t === "br") { space = false; if (css(e, "visibility") === "visible") { put("\n"); fresh = true; } return; }
    if (t === "select" || option) { lineEnd(1); if (t === "option") text(e.textContent, "", ""); else for (const k of e.children) if (/^opt/.test(k._t)) walk(k); lineEnd(1); return; }
    const n = t === "p" ? 2 : BREAKS.test(d) ? 1 : 0;
    if (n) lineEnd(n);
    // An inline block has lines of its own
    const box = d.startsWith("inline-");
    if (box) { put(""); fresh = true; }
    if (t === "details" && !e.hasAttribute("open")) { for (const k of e.children) if (k._t === "summary") { walk(k); break; } } else inside(e);
    if (box) space = fresh = false;
    if (d === "table-cell" && !last(e, d)) { space = false; put("\t"); fresh = true; }
    if (d === "table-row" && !(last(e, d) && lastGroup(e))) { space = false; put("\n"); fresh = true; }
    if (n) lineEnd(n);
  };
  const lastGroup = (row) => { const g = row._p; if (!g || !/-group$/.test(css(g, "display"))) return true; for (let k = g.nextElementSibling; k; k = k.nextElementSibling) if (/-group$/.test(css(k, "display")) && k.firstElementChild) return false; return true; };
  if (NO_TEXT.test(top._t) || top._t === "br") return "";
  if (top._t === "select" || top._t === "optgroup") walk(top); else inside(top);
  return out;
};
const lines = (v) => {
  const f = document.createDocumentFragment();
  (v === null ? "" : String(v)).split(/\r\n|\r|\n/).forEach((t, i) => { if (i) f.append(document.createElement("br")); if (t) f.append(t); });
  return f;
};
class HTMLElement extends Element {
  get offsetWidth() { measure(this, 0); return Math.round(box[2]); } get offsetHeight() { measure(this, 0); return Math.round(box[3]); }
  get offsetLeft() { measure(this, 2); return Math.round(box[12]); } get offsetTop() { measure(this, 2); return Math.round(box[13]); }
  get offsetParent() { if (!measure(this, 0) || this._t === "body") return null; for (let p = this._p; p && p._k === 1; p = p._p) if (p._t === "body" || G.getComputedStyle(p).position !== "static") return p; return null; }
  get innerText() { return seenText(this); } set innerText(v) { this.replaceChildren(lines(v)); }
  get outerText() { return seenText(this); }
  set outerText(v) {
    const p = this._p; if (!p) throw new DOMException("The element has no parent", "NoModificationAllowedError");
    const f = lines(v); if (!f.firstChild) f.append("");
    const before = this.previousSibling, after = this.nextSibling; p.replaceChild(f, this);
    const join = (k) => { const r = k && k.nextSibling; if (r && k._k === 3 && r._k === 3) { k.data += r.data; r.remove(); } };
    if (after) join(after.previousSibling); join(before);
  }
  get hidden() { return this.hasAttribute("hidden"); } set hidden(v) { this.toggleAttribute("hidden", !!v); }
  get isContentEditable() { const c = this.closest("[contenteditable]"); return !!c && c.getAttribute("contenteditable") !== "false"; }
  get contentEditable() { return this.getAttribute("contenteditable") || "inherit"; } set contentEditable(v) { setAttr(this, "contenteditable", String(v)); }
  get draggable() { return this.getAttribute("draggable") === "true"; } set draggable(v) { setAttr(this, "draggable", String(v)); }
  click() { click(this, new MouseEvent("click", { bubbles: true, cancelable: true, composed: true })); }
  attachInternals() { return { setFormValue() {}, setValidity() {}, states: new Set(), form: null }; }
}
mix(HTMLElement, sharedProps); onProps(HTMLElement.prototype); def(G, "HTMLElement", HTMLElement);
class SVGAnimatedString { constructor(e) { this._e = e; } get baseVal() { return this._e.getAttribute("class") || ""; } set baseVal(v) { setAttr(this._e, "class", String(v)); } get animVal() { return this.baseVal; } toString() { return this.baseVal; } }
def(G, "SVGAnimatedString", SVGAnimatedString);
class SVGElement extends Element { get className() { return new SVGAnimatedString(this); } get ownerSVGElement() { return this._p && this._p.closest ? this._p.closest("svg") : null; } getBBox() { const r = this.getBoundingClientRect(); return new DOMRect(0, 0, r.width, r.height); } getTotalLength() { return 0; } }
mix(SVGElement, sharedProps); onProps(SVGElement.prototype); def(G, "SVGElement", SVGElement); def(G, "SVGSVGElement", class SVGSVGElement extends SVGElement {}); def(G, "MathMLElement", class MathMLElement extends Element {});

// Reflected attributes: s = text, b = yes/no, n = number, u = address
const reflect = (C, spec) => { for (const w of spec.split(" ")) { const [n, t = "s", at0] = w.split(":"), a = at0 || n.toLowerCase();
  Object.defineProperty(C.prototype, n, { configurable: true, enumerable: true, get: t === "b" ? function () { return this.hasAttribute(a); } : t === "n" ? function () { return parseInt(this.getAttribute(a)) || 0; } : t === "u" ? function () { const v = this.getAttribute(a); return v === null ? "" : resolve(v); } : function () { return this.getAttribute(a) || ""; }, set: t === "b" ? function (v) { this.toggleAttribute(a, !!v); } : function (v) { this.setAttribute(a, String(v)); } }); } };
reflect(HTMLElement, "title lang dir accessKey autofocus:b inert:b popover nonce role:s ariaLabel:s:aria-label ariaHidden:s:aria-hidden ariaExpanded:s:aria-expanded");
const TAGS = new Map();
// Makes elements without going through five constructors. The fields must be those of Node and Element, in the same order
const quick = (C) => { function E(t, x) { this._t = t; if (x) this._x = x; } E.prototype = C.prototype; return E; };
const tag = (cls, tags, spec, base = HTMLElement, extra) => { const C = { [cls]: class extends base {} }[cls]; if (spec) reflect(C, spec); if (extra) mix(C, extra); def(G, cls, C); const Q = quick(C); for (const t of tags.split(" ")) if (t) TAGS.set(t, Q); return C; };
const urlParts = {}; for (const k of ["protocol", "host", "hostname", "port", "pathname", "search", "hash", "origin", "username", "password"]) Object.defineProperty(urlParts, k, { get() { try { return new URL(this.href)[k]; } catch (_) { return ""; } }, set(v) { try { const u = new URL(this.href); u[k] = v; this.href = u.href; } catch (_) {} }, enumerable: true, configurable: true });
tag("HTMLAnchorElement", "a", "href:u target rel download hreflang type", HTMLElement, { ...{}, toString() { return this.href; }, get relList() { return new DOMTokenList(this, "rel"); }, get text() { return this.textContent; } }); mix(G.HTMLAnchorElement, urlParts);
tag("HTMLAreaElement", "area", "href:u target rel alt"); tag("HTMLDivElement", "div", "align"); tag("HTMLSpanElement", "span"); tag("HTMLParagraphElement", "p", "align"); tag("HTMLHeadingElement", "h1 h2 h3 h4 h5 h6"); tag("HTMLUListElement", "ul"); tag("HTMLOListElement", "ol", "start:n reversed:b type"); tag("HTMLLIElement", "li", "value:n"); tag("HTMLBRElement", "br"); tag("HTMLHRElement", "hr"); tag("HTMLPreElement", "pre"); tag("HTMLQuoteElement", "blockquote q", "cite:u"); tag("HTMLDListElement", "dl");
tag("HTMLHtmlElement", "html"); tag("HTMLHeadElement", "head"); tag("HTMLBodyElement", "body"); tag("HTMLTitleElement", "title", "", HTMLElement, { get text() { return this.textContent; }, set text(v) { this.textContent = v; } }); tag("HTMLMetaElement", "meta", "name content httpEquiv:s:http-equiv charset media"); tag("HTMLBaseElement", "base", "href:u target");
tag("HTMLLinkElement", "link", "href:u rel type media as crossOrigin integrity disabled:b sizes", HTMLElement, { get relList() { return new DOMTokenList(this, "rel"); }, get sheet() { return /\bstylesheet\b/i.test(this.getAttribute("rel") || "") ? this._sheet || (this._sheet = new CSSStyleSheet(this)) : null; } });
tag("HTMLStyleElement", "style", "media type disabled:b", HTMLElement, { get sheet() { return this._sheet || (this._sheet = new CSSStyleSheet(this)); } });
tag("HTMLScriptElement", "script", "src:u type noModule:b defer:b crossOrigin integrity", HTMLElement, { get text() { return this.textContent; }, set text(v) { this.textContent = v; }, get async() { return this._async !== undefined ? this._async : true; }, set async(v) { this._async = !!v; } });
G.HTMLScriptElement.supports = (t) => t === "classic" || t === "module";
tag("HTMLImageElement", "img", "src:u alt srcset sizes loading decoding crossOrigin useMap referrerPolicy fetchPriority", HTMLElement, { get width() { return parseInt(this.getAttribute("width")) || this.offsetWidth; }, set width(v) { setAttr(this, "width", String(v)); }, get height() { return parseInt(this.getAttribute("height")) || this.offsetHeight; }, set height(v) { setAttr(this, "height", String(v)); }, get naturalWidth() { const p = this._im; return p && p.w ? p.w : (measure(this, 3), box[14]); }, get naturalHeight() { const p = this._im; return p && p.h ? p.h : (measure(this, 3), box[15]); }, get x() { return this.getBoundingClientRect().x; }, get y() { return this.getBoundingClientRect().y; }, get complete() { const p = this._im; return !p || p.state > 0; }, get currentSrc() { return this.src; }, decode() { const p = this._im; return new Promise((ok, no) => { if (p && p.state === 1 && !p.empty) ok(); else if (!p || p.state) no(new DOMException("There is no picture", "EncodingError")); else p.waits.push([ok, no]); }); } });
const IFRAME_GLOBALS = "Object Array Function String Number Boolean Symbol BigInt Math JSON RegExp Date Promise Map Set WeakMap WeakSet WeakRef ArrayBuffer Uint8Array Int8Array Uint8ClampedArray Int16Array Uint16Array Int32Array Uint32Array Float32Array Float64Array DataView Error TypeError RangeError SyntaxError ReferenceError URIError EvalError DOMException URL URLSearchParams Headers Request Response FormData Blob File FileReader XMLHttpRequest AbortController AbortSignal TextEncoder TextDecoder EventTarget Window Node Element HTMLElement SVGElement MathMLElement Document HTMLDocument XMLDocument DocumentType DocumentFragment ShadowRoot CharacterData Text Comment CDATASection ProcessingInstruction Attr NodeList HTMLCollection DOMTokenList NamedNodeMap CSSStyleDeclaration CSSStyleSheet CSSRule CSSRuleList CSSStyleRule CSSMediaRule CSSKeyframesRule CSSKeyframeRule DOMRect DOMRectReadOnly DOMParser XMLSerializer Range Selection TreeWalker Event CustomEvent UIEvent MouseEvent PointerEvent WheelEvent KeyboardEvent FocusEvent InputEvent MessageEvent ErrorEvent MutationObserver ResizeObserver IntersectionObserver PerformanceObserver Performance PerformanceEntry PerformanceMark PerformanceMeasure PerformanceNavigationTiming Crypto".split(" ");
function ensureIframe(el) {
  if (!el._c) return null;
  if (el._cw) return el._cw;
  const hasDoc = el.hasAttribute("srcdoc"), raw = (el.getAttribute("src") || "").trim();
  const u = hasDoc ? "about:srcdoc" : !raw || /^javascript:/i.test(raw) ? "about:blank" : el.src || "about:blank";
  if (!hasDoc && /^https?:/i.test(u) && originOf(u) !== here[10]) {
    const xw = { closed: false, parent: G, top: G, opener: null, length: 0, postMessage() {}, focus() {}, blur() {}, close() { xw.closed = true; } };
    xw.window = xw.self = xw.frames = xw; el._cd = null; return el._cw = xw;
  }
  const d = new Document(), cw = Object.create(Window.prototype);
  let parts = N.url(u, document.baseURI) || ["about:blank", "about:", "", "", "", "", "", "blank", "", "", here[10]];
  if (parts[10] === "null") parts = [...parts.slice(0, 10), here[10]];
  const loc = Object.create(Location.prototype);
  UP.forEach((k, i) => Object.defineProperty(loc, k, { get: () => parts[i], set: k === "origin" ? undefined : (v) => { if (k === "href") el.src = v; else { const r = N.urlSet(parts[0], k, String(v)); if (r) el.src = r[0]; } }, enumerable: true, configurable: true }));
  Object.assign(loc, { assign(v) { el.src = v; }, replace(v) { el.src = v; }, reload() {}, toString: () => parts[0] });
  d.defaultView = cw; d._loc = loc; d.readyState = "complete";
  if (hasDoc) build(d, N.parse(el.getAttribute("srcdoc") || "", "#document"), 0, d);
  if (!d.documentElement) { const h = make("html", 1); link(h, make("head", 1), null); link(h, make("body", 1), null); link(d, h, null); }
  for (const k of IFRAME_GLOBALS) if (k in G) cw[k] = G[k];
  Object.assign(cw, {
    window: cw, self: cw, frames: cw, parent: G, top: G, opener: null, frameElement: el, document: d, location: loc,
    navigator: G.navigator, customElements: G.customElements, performance: G.performance, crypto: G.crypto, console: G.console,
    localStorage: G.localStorage, sessionStorage: G.sessionStorage, screen: G.screen, visualViewport: G.visualViewport,
    history: { length: 1, state: null, scrollRestoration: "auto", pushState() {}, replaceState() {}, back() {}, forward() {}, go() {} },
    origin: parts[10], isSecureContext: G.isSecureContext, crossOriginIsolated: false, closed: false, name: el.name || "", length: 0,
    devicePixelRatio: G.devicePixelRatio, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, screenX: 0, screenY: 0,
    getComputedStyle: G.getComputedStyle, getSelection: () => d.getSelection(), matchMedia: G.matchMedia,
    requestAnimationFrame: G.requestAnimationFrame, cancelAnimationFrame: G.cancelAnimationFrame,
    requestIdleCallback: G.requestIdleCallback, cancelIdleCallback: G.cancelIdleCallback,
    setTimeout: G.setTimeout, clearTimeout: G.clearTimeout, setInterval: G.setInterval, clearInterval: G.clearInterval, queueMicrotask: G.queueMicrotask,
    atob: G.atob, btoa: G.btoa, fetch: G.fetch, reportError: G.reportError,
    scrollTo() {}, scroll() {}, scrollBy() {}, focus() {}, blur() {}, close() { cw.closed = true; }, stop() {}, print() {}, alert: G.alert, confirm: G.confirm, prompt: G.prompt,
    postMessage(msg, to, tr) {
      if (!arguments.length) throw new TypeError("postMessage: 1 argument required");
      const o = to !== null && typeof to === "object" ? to : { targetOrigin: to, transfer: tr };
      let want = o.targetOrigin === undefined ? "/" : String(o.targetOrigin);
      if (want !== "*" && want !== "/") { const r = N.url(want, ""); if (!r) throw new DOMException("Not an origin: " + want, "SyntaxError"); want = r[10]; }
      const m = mails(), p = m.pack(msg, m.listOf(o));
      if (want === "*" || want === "/" || want === parts[10]) timer(() => { if (!cw.closed) { const e = m.open(p); e.source = G; e.origin = here[10]; fire(cw, e); } }, 0, [], false);
    },
  });
  Object.defineProperties(cw, { innerWidth: { get: () => el.clientWidth, configurable: true }, innerHeight: { get: () => el.clientHeight, configurable: true }, outerWidth: { get: () => el.clientWidth, configurable: true }, outerHeight: { get: () => el.clientHeight, configurable: true } });
  el._cd = d; return el._cw = cw;
}
tag("HTMLPictureElement", "picture"); tag("HTMLSourceElement", "source", "src:u srcset type media sizes"); tag("HTMLIFrameElement", "iframe", "src:u name width height allow sandbox srcdoc referrerPolicy loading", HTMLElement, { get contentWindow() { return ensureIframe(this); }, get contentDocument() { ensureIframe(this); return this._cd || null; }, getSVGDocument() { return this.contentDocument; } });
const Media = tag("HTMLMediaElement", "", "src:u controls:b autoplay:b loop:b", HTMLElement, { get preload() { const v = (this.getAttribute("preload") || "").toLowerCase(); return v === "none" || v === "metadata" ? v : "auto"; }, set preload(v) { setAttr(this, "preload", String(v)); }, get crossOrigin() { const v = this.getAttribute("crossorigin"); return v === null ? null : /^use-credentials$/i.test(v) ? "use-credentials" : "anonymous"; }, set crossOrigin(v) { if (v === null) this.removeAttribute("crossorigin"); else setAttr(this, "crossorigin", String(v)); } }); tag("HTMLVideoElement", "video", "poster:u width:n height:n playsInline:b", Media); tag("HTMLAudioElement", "audio", "", Media); tag("HTMLTrackElement", "track", "src:u srclang label default:b", HTMLElement, { get kind() { const v = this.getAttribute("kind"); return v === null ? "subtitles" : /^(subtitles|captions|descriptions|chapters|metadata)$/i.test(v) && !/[^a-z]/i.test(v) ? v.toLowerCase() : "metadata"; }, set kind(v) { setAttr(this, "kind", String(v)); }, get track() { return cinema().textOf(this); }, get readyState() { return cinema().textOf(this)._ready; } }); for (const [i, k] of ["NONE", "LOADING", "LOADED", "ERROR"].entries()) G.HTMLTrackElement[k] = G.HTMLTrackElement.prototype[k] = i;
for (const [i, k] of ["HAVE_NOTHING", "HAVE_METADATA", "HAVE_CURRENT_DATA", "HAVE_FUTURE_DATA", "HAVE_ENOUGH_DATA"].entries()) Media[k] = Media.prototype[k] = i; for (const [i, k] of ["NETWORK_EMPTY", "NETWORK_IDLE", "NETWORK_LOADING", "NETWORK_NO_SOURCE"].entries()) Media[k] = Media.prototype[k] = i;
// The code for video and audio loads when a page first uses it
let theater = null, acted = N.alone;
const cinema = () => { if (!theater) { theater = N.lib("media")(G, N, { fire, timer, def, on, resolve, blobAt, flush, originOf, load, drawing, frameWanted, origin: () => here[10], acted: () => acted, size: (el) => { measure(el, 1); return [box[4], box[5]]; } }); mix(Media, theater.members); mix(G.HTMLVideoElement, theater.video); for (const k in theater.classes) def(G, k, theater.classes[k]); } return theater; };
for (const [C, names] of [[Media, "play pause load canPlayType fastSeek paused ended seeking duration readyState networkState error currentTime currentSrc volume muted defaultMuted playbackRate defaultPlaybackRate preservesPitch buffered seekable played srcObject textTracks addTextTrack"], [G.HTMLVideoElement, "videoWidth videoHeight getVideoPlaybackQuality requestVideoFrameCallback cancelVideoFrameCallback"]]) for (const k of names.split(" ")) Object.defineProperty(C.prototype, k, { configurable: true, enumerable: true, get() { cinema(); return this[k]; }, set(v) { cinema(); this[k] = v; } });
for (const k of ["TrackEvent", "TextTrack", "TextTrackList", "TextTrackCue", "TextTrackCueList", "VTTCue", "TimeRanges", "MediaError", "MediaSource", "SourceBuffer", "SourceBufferList"]) Object.defineProperty(G, k, { configurable: true, enumerable: false, get() { return cinema().classes[k]; }, set(v) { def(G, k, v); } });
tag("HTMLCanvasElement", "canvas", "", HTMLElement, { get width() { return this.hasAttribute("width") ? sizeOf(this.getAttribute("width"), 300) : 300; }, set width(v) { setAttr(this, "width", String(v >>> 0)); }, get height() { return this.hasAttribute("height") ? sizeOf(this.getAttribute("height"), 150) : 150; }, set height(v) { setAttr(this, "height", String(v >>> 0)); }, getContext(k, o) { return drawing().context(this, k, o); }, toDataURL(t, q) { return drawing().toDataURL(this, t, q); }, toBlob(f, t, q) { const b = drawing().file(this, t, q); timer(f, 0, [b], false); }, transferControlToOffscreen() { const o = new G.OffscreenCanvas(this.width, this.height); o._shows = this; this._cx = { _sf: null, _send() {} }; this._ck = "placeholder"; return o; }, captureStream() { throw new DOMException("Not supported", "NotSupportedError"); } });
const sizeOf = (s, d) => { const m = /^\s*\+?(\d+)/.exec(s); return m ? +m[1] : d; };
// Canvas code loads when a page first uses it
let painter = null; const painted = new Set(), contexts = [];
const drawing = () => { if (!painter) { painter = N.lib("canvas")(G, N, { picture: (s, surface) => pictureOf(s, surface), draws: (el) => { painted.add(el); frameWanted(); }, live: (el) => { if (el._t) contexts.push(new WeakRef(el)); } }); for (const k in painter.classes) def(G, k, painter.classes[k]); } return painter; };
for (const k of ["DOMMatrix", "DOMMatrixReadOnly", "WebKitCSSMatrix", "Path2D", "CanvasGradient", "CanvasPattern", "TextMetrics", "ImageData", "ImageBitmap", "CanvasRenderingContext2D", "OffscreenCanvasRenderingContext2D", "OffscreenCanvas", "createImageBitmap"]) Object.defineProperty(G, k, { configurable: true, enumerable: false, get() { return drawing().classes[k]; }, set(v) { def(G, k, v); } });
class DOMPointReadOnly { constructor(x = 0, y = 0, z = 0, w = 1) { this.x = +x; this.y = +y; this.z = +z; this.w = +w; } matrixTransform(m) { return new G.DOMMatrixReadOnly(m).transformPoint(this); } toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; } static fromPoint(p = {}) { return new this(p.x, p.y, p.z, p.w); } } def(G, "DOMPointReadOnly", DOMPointReadOnly); def(G, "DOMPoint", class DOMPoint extends DOMPointReadOnly {});
// Before a frame: draws what is waiting, and gives a canvas that came back on the page its picture again
function showCanvases() {
  if (theater) theater.show();
  if (!painter) return;
  for (const el of painted) { const c = el._cx; if (!c) continue; c._send(); c._dirty = false; if (el._to) { N.canvasSend(el._to[1], c._sf.id, el._to[0]); continue; } const on = el._shows || el; if (on._n) { N.canvasShow(on._n, c._sf.id); on._shown = on._n; } }
  painted.clear();
  for (let i = contexts.length - 1; i >= 0; i--) { const el = contexts[i].deref(); if (!el) contexts.splice(i, 1); else if (el._n && el._shown !== el._n && el._cx._sf) { el._cx._send(); N.canvasShow(el._n, el._cx._sf.id); el._shown = el._n; } }
}

// ---- fonts that scripts bring, and waiting for those of the style sheets
let fontSet = null, fontWaits = null;
class FontFace {
  constructor(family, src, o = {}) { this.family = String(family); this.style = o.style || "normal"; this.weight = String(o.weight || "normal"); this.stretch = o.stretch || "normal"; this.unicodeRange = o.unicodeRange || "U+0-10FFFF"; this.featureSettings = o.featureSettings || "normal"; this.display = o.display || "auto"; this.status = "unloaded"; def(this, "_src", src); def(this, "_go", null); this.loaded = new Promise((ok, no) => { def(this, "_ok", ok); def(this, "_no", no); }); this.loaded.catch(() => {}); if (typeof src !== "string") { const b = src instanceof ArrayBuffer ? new Uint8Array(src) : new Uint8Array(src.buffer, src.byteOffset, src.byteLength); def(this, "_go", this.loaded); this._got(b.slice()); } }
  load() { if (this._go) return this.loaded; def(this, "_go", this.loaded); this.status = "loading"; const m = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)/.exec(this._src); if (!m) this._bad("SyntaxError"); else load(resolve(m[1] ?? m[2] ?? m[3]), "GET", "", null, (st, u, h, b) => { if (st >= 200 && st < 300) this._got(b); else this._bad("NetworkError"); }, true); return this.loaded; }
  _got(b) { if (!N.fontAdd(this.family.replace(/^(["'])(.*)\1$/, "$2"), this.weight, this.style, b, false)) return this._bad("SyntaxError"); def(this, "_bytes", b); this.status = "loaded"; if (document.fonts.has(this)) this._use(); this._ok(this); }
  _use() { if (this._bytes && !this._in) { def(this, "_in", true); N.fontAdd(this.family.replace(/^(["'])(.*)\1$/, "$2"), this.weight, this.style, this._bytes, true); docChanged = true; } }
  _bad(name) { this.status = "error"; this._no(new DOMException("The font could not be read", name)); }
}
class FontFaceSet extends EventTarget {
  constructor() { super(); def(this, "_l", new Set()); }
  add(f) { this._l.add(f); f._use(); return this; } delete(f) { return this._l.delete(f); } clear() { this._l.clear(); } has(f) { return this._l.has(f); } get size() { return this._l.size; } forEach(f, t) { for (const x of this._l) f.call(t, x, x, this); } keys() { return this._l.keys(); } values() { return this._l.values(); } entries() { return this._l.entries(); } [Symbol.iterator]() { return this._l.values(); }
  get status() { return fontWaits || N.busy() ? "loading" : "loaded"; }
  get ready() { return settledFonts().then(() => this); }
  load(css) { const l = [...this._l].filter((f) => String(css).includes(f.family.replace(/["']/g, ""))); return Promise.all(l.map((f) => f.load())).then((l) => settledFonts().then(() => l)); }
  check(css) { return ![...this._l].some((f) => f.status !== "loaded" && String(css).includes(f.family.replace(/["']/g, ""))); }
}
// Resolves once nothing the style sheets asked for is on its way
function settledFonts() { flush(); if (!fontWaits) { fontWaits = []; freshPictures = true; } return new Promise((r) => fontWaits.push(r)); }
def(G, "FontFace", FontFace); def(G, "FontFaceSet", FontFaceSet);
// ---- pictures: `load` and `error` events, and pictures that are not on the page
const coming = new Set(); let seenNews = -1, freshPictures = false;
function startPicture(el) {
  const src = el.getAttribute("src") || (el.hasAttribute("srcset") ? el.getAttribute("srcset").trim().split(/[\s,]+/)[0] : ""), p = el._im = { url: "", state: 0, w: 0, h: 0, sf: null, waits: [] };
  if (!src) { p.state = el.hasAttribute("src") ? 2 : 1; p.empty = true; if (p.state === 2) timer(() => { if (el._im === p) settled(el, p, false); }, 0, [], false); return; }
  p.url = resolve(src); blocking++; p.blocks = true;
  // A script often adds a new picture to the page right after it sets the address
  timer(() => {
    if (el._im !== p) return unblock(p);
    p.away = originOf(p.url) !== here[10] && !/^(data|blob):/.test(p.url);
    if (el._c && !(p.away && el.hasAttribute("crossorigin"))) { coming.add(el); freshPictures = true; return; }
    fetchPicture(el, p);
  }, 0, [], false);
}
const isSheet = (el) => /\bstylesheet\b/i.test(el.getAttribute("rel") || "");
function startSheet(el) {
  if (el._im) { unblock(el._im); coming.delete(el); el._im = null; }
  if (!el._c || !isSheet(el)) return;
  const href = (el.getAttribute("href") || "").trim(), p = el._im = { url: "", state: 0, w: 0, h: 0, sf: null, waits: [] };
  if (!href) { p.state = el.hasAttribute("href") ? 2 : 1; p.empty = true; if (p.state === 2) timer(() => { if (el._im === p) settled(el, p, false); }, 0, [], false); return; }
  p.url = resolve(href); blocking++; p.blocks = true;
  timer(() => {
    if (el._im !== p || !el._c) return unblock(p);
    coming.add(el); freshPictures = true;
  }, 0, [], false);
}
const unblock = (p) => { if (p.blocks) { p.blocks = false; blocking--; } };
function fetchPicture(el, p) { const cors = p.away && el.hasAttribute("crossorigin"), cred = !cors || (el.getAttribute("crossorigin") || "").toLowerCase() === "use-credentials" ? 2 : 1; load(p.url, "GET", "", null, (st, u, h, b) => { if (el._im !== p) return unblock(p); const s = st >= 200 && st < 300 && drawing().surface(0, 0), z = s && N.canvasDecode(s.id, b); if (z) { s.w = p.w = z[0]; s.h = p.h = z[1]; s.tainted = p.away && !cors; p.sf = s; } settled(el, p, !!z); }, cors, cred); }
function settled(el, p, good) { unblock(p); p.state = good ? 1 : 2; fire(el, new Event(good ? "load" : "error")); for (const [ok, no] of p.waits.splice(0)) good ? ok() : no(new DOMException("The picture could not be read", "EncodingError")); }
function lookAtPictures() {
  freshPictures = false; flush(); const l = [...coming], ids = new Int32Array(l.length), out = new Float64Array(l.length * 2); l.forEach((el, i) => { ids[i] = el._n || 0; }); N.images(ids, out); seenNews = N.finished();
  l.forEach((el, i) => { const p = el._im, w = out[i * 2]; if (!p || p.state) { coming.delete(el); return; } if (!el._c) { coming.delete(el); if (el._t === "link") { unblock(p); el._im = null; } else fetchPicture(el, p); return; } if (w === 0) return; coming.delete(el); if (w > 0) { p.w = w; p.h = out[i * 2 + 1]; } settled(el, p, w > 0); });
  return l.length !== coming.size;
}
// What `drawImage` gets for something that is not a canvas: nothing while it is on its way, `undefined` if it is not a picture
function pictureOf(s, surface) {
  if (s && s._t === "video") return cinema().picture(s); if (!(s && s._t === "img")) return s && s.localName === "image" && s.ownerSVGElement !== undefined ? null : undefined;
  const p = s._im; if (!p || p.state !== 1) { if (p && p.state === 2 && !p.empty) throw new DOMException("The picture is broken", "InvalidStateError"); return null; }
  if (!p.sf && s._n) { const f = surface(0, 0), z = N.canvasImage(f.id, s._n); if (z) { f.w = z[0]; f.h = z[1]; f.tainted = p.away; p.sf = f; } } return p.sf;
}
tag("HTMLTableElement", "table", "", HTMLElement, { get rows() { return this.querySelectorAll("tr"); }, get tBodies() { return this.querySelectorAll("tbody"); }, get tHead() { return this.querySelector("thead"); }, insertRow() { const r = make("tr", 1); (this.tBodies[0] || this).appendChild(r); return r; } });
tag("HTMLTableSectionElement", "tbody thead tfoot", "", HTMLElement, { get rows() { return this.children; } }); tag("HTMLTableRowElement", "tr", "", HTMLElement, { get cells() { return this.children; }, get rowIndex() { return [...this.closest("table").rows].indexOf(this); }, insertCell() { return this.appendChild(make("td", 1)); } }); tag("HTMLTableCellElement", "td th", "colSpan:n rowSpan:n headers scope"); tag("HTMLTableColElement", "col colgroup", "span:n"); tag("HTMLTableCaptionElement", "caption");
tag("HTMLTemplateElement", "template", "", HTMLElement, { get content() { if (!this._content) { const f = this._content = new DocumentFragment(); f._isTpl = true; f._doc = templateDoc(); } return this._content; } });
tag("HTMLSlotElement", "slot", "name", HTMLElement, { assignedNodes() { const h = this.getRootNode().host; return h ? [...h.childNodes].filter((n) => (n.slot || "") === this.name) : []; }, assignedElements() { return this.assignedNodes().filter((n) => n._k === 1); } });
tag("HTMLDetailsElement", "details", "open:b name"); tag("HTMLDialogElement", "dialog", "open:b", HTMLElement, { show() { this.open = true; }, showModal() { this.open = true; }, close(v) { if (this.open) { this.open = false; this.returnValue = v || ""; fire(this, new Event("close")); } } }); tag("HTMLProgressElement", "progress", "value:n max:n"); tag("HTMLMeterElement", "meter", "value:n max:n min:n"); tag("HTMLTimeElement", "time", "dateTime"); tag("HTMLUnknownElement", "");
const validity = { validity: { get() { return { valid: true }; } }, willValidate: { get() { return true; } }, validationMessage: { get() { return ""; } }, checkValidity: { value() { return true; } }, reportValidity: { value() { return true; } }, setCustomValidity: { value() {} }, form: { get() { const f = this.getAttribute("form"); return f ? document.getElementById(f) : this.closest("form"); } }, labels: { get() { return this.id ? document.querySelectorAll('label[for="' + CSS.escape(this.id) + '"]') : list([]); } } };
const field = (C) => Object.defineProperties(C.prototype, validity);
const textual = { select() { this.setSelectionRange(0, this.value.length); }, setSelectionRange(a, b) { this._sel = [a, b]; }, get selectionStart() { return this._sel ? this._sel[0] : this.value.length; }, set selectionStart(v) { this._sel = [v, this.selectionEnd]; }, get selectionEnd() { return this._sel ? this._sel[1] : this.value.length; }, set selectionEnd(v) { this._sel = [this.selectionStart, v]; }, get textLength() { return this.value.length; } };
const setValue = (el, v) => { el._v2 = v; if (el._n) { flush(); N.value(el._n, v); } };
field(tag("HTMLInputElement", "input", "name placeholder disabled:b required:b readOnly:b multiple:b autocomplete min max step pattern accept maxLength:n size:n src:u alt list defaultValue:s:value defaultChecked:b:checked", HTMLElement, {
  get type() { return (this.getAttribute("type") || "text").toLowerCase(); }, set type(v) { setAttr(this, "type", String(v)); },
  get value() { if (this._v2 !== undefined) return this._v2; const v = this.getAttribute("value"); return v !== null ? v : /^(checkbox|radio)$/.test(this.type) ? "on" : ""; }, set value(v) { v = v == null ? "" : String(v); if (/^(checkbox|radio|hidden|submit|button|reset|image)$/.test(this.type)) setAttr(this, "value", v); else setValue(this, v); },
  get valueAsNumber() { return parseFloat(this.value); }, get files() { return this._files || (this._files = list([])); }, get indeterminate() { return !!this._ind; }, set indeterminate(v) { this._ind = !!v; },
  get checked() { return this._ck !== undefined ? this._ck : this.hasAttribute("checked"); },
  set checked(v) { this._ck = !!v; if (v && this.type === "radio" && this.name) { const root = this.form || document; for (const r of root.querySelectorAll('input[type="radio"]')) if (r !== this && r.name === this.name && r.checked) { r._ck = false; if (r._n) N.check(r._n, false); } } if (this._n) { flush(); N.check(this._n, this._ck); } }, stepUp() { this.value = String((parseFloat(this.value) || 0) + (parseFloat(this.step) || 1)); }, stepDown() { this.value = String((parseFloat(this.value) || 0) - (parseFloat(this.step) || 1)); },
})); mix(G.HTMLInputElement, textual);
field(tag("HTMLTextAreaElement", "textarea", "name placeholder disabled:b required:b readOnly:b rows:n cols:n maxLength:n wrap", HTMLElement, { get type() { return "textarea"; }, get value() { return this._v2 !== undefined ? this._v2 : this.textContent; }, set value(v) { setValue(this, v == null ? "" : String(v)); }, get defaultValue() { return this.textContent; }, set defaultValue(v) { this.textContent = v; } })); mix(G.HTMLTextAreaElement, textual);
field(tag("HTMLButtonElement", "button", "name value disabled:b formAction:u", HTMLElement, { get type() { return (this.getAttribute("type") || "submit").toLowerCase(); }, set type(v) { setAttr(this, "type", String(v)); } }));
field(tag("HTMLSelectElement", "select", "name disabled:b required:b multiple:b size:n", HTMLElement, { get type() { return this.multiple ? "select-multiple" : "select-one"; }, get options() { return this.querySelectorAll("option"); }, get length() { return this.options.length; }, get selectedOptions() { return list(this.options.filter((o) => o.selected)); }, get selectedIndex() { const o = this.options, i = o.findIndex((x) => x._sd !== undefined ? x._sd : x.hasAttribute("selected")); return i < 0 && !this.multiple && o.length && !this._none ? 0 : i; }, set selectedIndex(i) { this._none = i < 0; this.options.forEach((o, j) => { o._sd = j === i; }); }, get value() { const o = this.options[this.selectedIndex]; return o ? o.value : ""; }, set value(v) { this.selectedIndex = this.options.findIndex((o) => o.value === String(v)); }, add(o, b) { insert(this, o, b && b._k ? b : null); } }));
tag("HTMLOptionElement", "option", "disabled:b label", HTMLElement, { get value() { const v = this.getAttribute("value"); return v !== null ? v : this.text; }, set value(v) { setAttr(this, "value", String(v)); }, get text() { return this.textContent.trim().replace(/\s+/g, " "); }, set text(v) { this.textContent = v; }, get selected() { const s = this.closest("select"); if (this._sd !== undefined) return this._sd; return s && !s.multiple ? s.options[s.selectedIndex] === this : this.hasAttribute("selected"); }, set selected(v) { const s = this.closest("select"); if (s && !s.multiple && v) for (const o of s.options) o._sd = false; this._sd = !!v; }, get defaultSelected() { return this.hasAttribute("selected"); }, set defaultSelected(v) { this.toggleAttribute("selected", !!v); }, get index() { const s = this.closest("select"); return s ? s.options.indexOf(this) : 0; } });
tag("HTMLOptGroupElement", "optgroup", "disabled:b label"); tag("HTMLLabelElement", "label", "htmlFor:s:for", HTMLElement, { get control() { return this.htmlFor ? document.getElementById(this.htmlFor) : this.querySelector("input,select,textarea,button"); } }); tag("HTMLFieldSetElement", "fieldset", "disabled:b name"); tag("HTMLLegendElement", "legend"); field(tag("HTMLOutputElement", "output", "name"));
tag("HTMLFormElement", "form", "action:u method target name noValidate:b enctype autocomplete", HTMLElement, { get elements() { return this.querySelectorAll("input,select,textarea,button,fieldset,output"); }, get length() { return this.elements.length; }, checkValidity() { return true; }, reportValidity() { return true; }, reset() { if (fire(this, new Event("reset", { bubbles: true, cancelable: true }))) for (const e of this.elements) { delete e._v2; delete e._ck; if (e._n && e._t !== "select") { flush(); if (e.type === "checkbox" || e.type === "radio") N.check(e._n, e.checked); else if (e._t !== "button" && e._t !== "fieldset") N.value(e._n, e.value); } } }, requestSubmit(b) { if (fire(this, new G.SubmitEvent("submit", { bubbles: true, cancelable: true, submitter: b || null }))) this.submit(); }, submit() { const d = new URLSearchParams(new FormData(this)), u = new URL(this.getAttribute("action") || location.href, document.baseURI), get = (this.method || "get").toLowerCase() === "get", tgt = this.target; if (get) u.search = d.toString(); const body = get ? null : d.toString(); if (tgt && !/^_(self|top|parent)$/i.test(tgt)) { if (tgt.toLowerCase() === "_blank") N.navigate(u.href, body, 1); else { let w = namedWins.get(tgt); if (!w || w.closed) { w = remoteWin(mails().randId()); w.opener = G; namedWins.set(tgt, w); } N.navigate(u.href, body, 1, w._id, tgt); } } else if (get) go(u.href); else N.navigate(u.href, body); } });

const defs = new Map(), defined = new Map(), waiting = new Map(); let making = null;
const BARE = new Set("abbr acronym address article aside b basefont bdi bdo big center cite code dd dfn dt em figcaption figure footer header hgroup i kbd main mark menu nav nobr noembed noframes noscript plaintext rp rt ruby s samp search section small strike strong sub summary sup tt u var wbr".split(" "));
const Other = quick(G.HTMLElement), Unknown = quick(G.HTMLUnknownElement), Svg = quick(SVGElement);
function make(t, k, raw = false) {
  if (k === 1) {
    if (!raw && t.indexOf("-") > 0 && defined.size) { const d = defined.get(t); if (d) { const pm = making; making = t; try { const e = new d.cls(); e._ce = d.seen; return e; } catch (x) { report(x); } finally { making = pm; } } }
    const C = TAGS.get(t); return new (C || (t.indexOf("-") > 0 || BARE.has(t) ? Other : Unknown))(t, 0);
  }
  return k === 2 ? t === "svg" ? new G.SVGSVGElement(t, 1) : new Svg(t, 1) : new G.MathMLElement(t, 2);
}
function upgrade(el) {
  const d = defined.get(el._t); if (!d || el._ce) return;
  const pr = reuse, pm = making;
  Object.setPrototypeOf(el, d.cls.prototype); reuse = el; making = el._t;
  try { new d.cls(); } catch (x) { report(x); } finally { reuse = pr; making = pm; }
  el._ce = d.seen;
  if (el._a) for (const [k, v] of [...el._a]) if (d.seen.has(k)) try { el.attributeChangedCallback(k, null, v, null); } catch (x) { report(x); }
  if (el._c && el.connectedCallback) try { el.connectedCallback(); } catch (x) { report(x); }
}
let reuse = null;
{ // `new Element()` during an upgrade returns the element being upgraded, and class fields land on it
  const Plain = HTMLElement; const H = function HTMLElement(...a) { if (reuse) { const r = reuse; reuse = null; return r; } return Reflect.construct(Plain, a, new.target || Plain); };
  H.prototype = Plain.prototype; Object.setPrototypeOf(H, Plain); def(G, "HTMLElement", H); Object.defineProperty(H.prototype, "constructor", { value: H, configurable: true, writable: true });
}
const goodName = (n) => /^[a-z][^\0\t\n\f\r \/>A-Z]*$/.test(n) && n.includes("-") && !/^(annotation-xml|color-profile|font-face(-(src|uri|format|name))?|missing-glyph)$/.test(n), badName = (n) => new DOMException("Not a name for an element: " + n, "SyntaxError");
class CustomElementRegistry { constructor() { throw new TypeError("Illegal constructor"); } } def(G, "CustomElementRegistry", CustomElementRegistry);
def(G, "customElements", Object.setPrototypeOf({ define(name, cls) { name = String(name); if (typeof cls !== "function" || !cls.prototype) throw new TypeError("Not a class for an element"); if (!goodName(name)) throw badName(name); if (defs.has(cls)) throw new DOMException("This class is used already", "NotSupportedError"); if (defined.has(name)) throw new DOMException(name + " is already defined", "NotSupportedError"); const d = { cls, name, seen: new Set(cls.observedAttributes || []) }; defined.set(name, d); defs.set(cls, d); const l = []; walk(document, (e) => { if (e._t === name) l.push(e); }); l.forEach(upgrade); const w = waiting.get(name); if (w) { waiting.delete(name); w.forEach((f) => f(cls)); } }, get(n) { const d = defined.get(n); return d && d.cls; }, getName(c) { const d = defs.get(c); return d ? d.name : null; }, whenDefined(n) { n = String(n); if (!goodName(n)) return Promise.reject(badName(n)); const d = defined.get(n); return d ? Promise.resolve(d.cls) : new Promise((r) => { const w = waiting.get(n); if (w) w.push(r); else waiting.set(n, [r]); }); }, upgrade(n) { if (rootOf(n)._isTpl) return; const l = []; if (n._k === 1) l.push(n); walk(n, (e) => l.push(e)); for (const e of l) { e._doc = null; upgrade(e); } } }, CustomElementRegistry.prototype));

// ---- selectors, compiled to closures
const cache = new Map();
function compile(s) { let f = cache.get(s); if (!f) { if (cache.size > 2000) cache.clear(); cache.set(s, f = parseSel(s)); } return f; }
function query(root, s, one) {
  if (/^#[\w-]+$/.test(s) && root._c && !Array.isArray(ids.get(s.slice(1)))) { const e = ids.get(s.slice(1)), ok = e && e !== root && contains(root, e) ? e : null; return one ? ok : ok ? NodeList.of(ok) : new NodeList(); }
  const f = compile(s), o = one ? null : new NodeList(), only = f.only;
  for (let n = root._f; n;) {
    if (n._k === 1 && (only === undefined || n._t === only) && f(n, root)) { if (one) return n; o.push(n); }
    if (n._f) n = n._f; else { while (n !== root && !n._r) { n = n._p; if (!n) return o; } if (n === root) break; n = n._r; }
  }
  return o;
}
function parseSel(src) {
  let i = 0; const bad = () => { throw new DOMException("'" + src + "' is not a valid selector", "SyntaxError"); };
  const ws = () => { while (/\s/.test(src[i] || "")) i++; };
  const ident = () => { let o = ""; for (; i < src.length;) { const c = src[i]; if (c === "\\") { i++; const h = /^[0-9a-f]{1,6}\s?/i.exec(src.slice(i)); if (h) { o += String.fromCodePoint(parseInt(h[0], 16)); i += h[0].length; } else o += src[i++]; } else if (/[\w-]/.test(c) || c > "\x7f") { o += c; i++; } else break; } return o || bad(); };
  const args = () => { let d = 1, b = ++i; for (; i < src.length && d; i++) if (src[i] === "(") d++; else if (src[i] === ")") d--; if (d) bad(); return src.slice(b, i - 1).trim(); };
  const nth = (a, type, end) => { const of = / of (.+)$/.exec(a), f = of && parseSel(of[1]); a = a.replace(/ of .+$/, "").replace(/\s+/g, "").toLowerCase(); let A = 0, B = 0; if (a === "odd") { A = 2; B = 1; } else if (a === "even") A = 2; else { const m = /^([+-]?\d*)n([+-]\d+)?$/.exec(a); if (m) { A = m[1] === "" || m[1] === "+" ? 1 : m[1] === "-" ? -1 : +m[1]; B = +(m[2] || 0); } else if (/^[+-]?\d+$/.test(a)) B = +a; else bad(); }
    return (e) => { let c = 0; if (f && !f(e, e)) return false; for (let k = e; k; k = end ? k._r : k._q) if (k._k === 1 && (!type || k._t === e._t) && (!f || f(k, k))) c++; const r = c - B; return A ? r / A >= 0 && r % A === 0 : r === 0; }; };
  const pseudo = () => {
    if (src[i] === ":") { i++; ident(); return () => false; }
    const n = ident().toLowerCase(), a = src[i] === "(" ? args() : null;
    switch (n) {
      case "first-child": return (e) => { for (let k = e._q; k; k = k._q) if (k._k === 1) return false; return true; };
      case "last-child": return (e) => { for (let k = e._r; k; k = k._r) if (k._k === 1) return false; return true; };
      case "only-child": return (e) => !e.nextElementSibling && !e.previousElementSibling;
      case "first-of-type": return nth("1", true, false); case "last-of-type": return nth("1", true, true); case "only-of-type": { const x = nth("1", true, false), y = nth("1", true, true); return (e) => x(e) && y(e); }
      case "nth-child": return nth(a, false, false); case "nth-last-child": return nth(a, false, true); case "nth-of-type": return nth(a, true, false); case "nth-last-of-type": return nth(a, true, true);
      case "empty": return (e) => { for (let k = e._f; k; k = k._r) if (k._k !== 8) return false; return true; };
      case "root": return (e) => e === document.documentElement; case "scope": return (e, r) => r._k === 1 ? e === r : e === document.documentElement;
      case "not": { const f = parseSel(a); return (e, r) => !f(e, r); } case "is": case "where": case "matches": case "-webkit-any": return parseSel(a);
      case "has": { const f = parseSel(a.split(/,(?![^(]*\))/).map((x) => /^\s*[>+~]/.test(x) ? ":scope" + x : ":scope " + x).join(",")); return (e) => { let hit = false; walk(e, (k) => { if (!hit && f(k, e)) hit = true; }); if (!hit && /^\s*[+~]/.test(a)) for (let k = e._r; k && !hit; k = k._r) if (k._k === 1 && f(k, e)) hit = true; return hit; }; }
      case "checked": return (e) => e._t === "option" ? e.selected : e.checked === true; case "disabled": return (e) => "disabled" in e && (e.disabled || !!e.closest("fieldset[disabled]")); case "enabled": return (e) => "disabled" in e && !e.disabled;
      case "focus": case "focus-visible": return (e) => e === active; case "focus-within": return (e) => !!active && contains(e, active); case "hover": return (e) => e._hover === true; case "active": return () => false;
      case "link": case "any-link": return (e) => e._t === "a" && e.hasAttribute("href"); case "visited": case "target": case "indeterminate": case "autofill": case "-webkit-autofill": case "fullscreen": case "modal": case "popover-open": case "invalid": case "user-invalid": return () => false;
      case "required": return (e) => e.required === true; case "optional": return (e) => e.required === false; case "read-only": return (e) => e.readOnly !== false; case "read-write": return (e) => e.readOnly === false; case "valid": return () => true; case "placeholder-shown": return (e) => !!e.placeholder && !e.value; case "defined": return () => true; case "lang": case "dir": return () => false;
      case "host": return () => false;
    }
    return bad();
  };
  let tail;                         // the tag the last part asks for, so that others are skipped without a call
  const compound = () => {
    const t = []; let c = src[i], tagName = null; tail = undefined;
    if (c === "*") i++; else if (c && /[\w\\-]/.test(c) || c > "\x7f") tagName = ident();
    if (src[i] === "|" && src[i + 1] !== "=") { i++; tagName = src[i] === "*" ? (i++, null) : ident(); }
    if (tagName) { const l = tagName.toLowerCase(), n = tagName; if (l === n) tail = l; t.push((e) => e._t === l || e._t === n); }
    for (;;) {
      c = src[i];
      if (c === "#") { i++; const v = ident(); t.push((e) => e._a !== null && e._a.get("id") === v); }
      else if (c === ".") { i++; const v = ident(); t.push((e) => hasClass(e, v)); }
      else if (c === ":") { i++; t.push(pseudo()); }
      else if (c === "[") {
        i++; ws(); let k = ident(); if (src[i] === "|" && src[i + 1] !== "=") { i++; k += ":" + ident(); } ws(); let op = "", v = "", ci = false;
        if (src[i] !== "]") { op = src[i] === "=" ? "=" : src[i++] + "="; if (src[i] !== "=") bad(); i++; ws(); const q = src[i]; if (q === '"' || q === "'") { i++; for (; src[i] !== q; ) { if (i >= src.length) bad(); if (src[i] === "\\") i++; v += src[i++]; } i++; } else v = ident(); ws(); if (/[is]/i.test(src[i])) { ci = /i/i.test(src[i]); i++; ws(); } }
        if (src[i++] !== "]") bad();
        const low = k.toLowerCase(), want = ci ? v.toLowerCase() : v, has = (e) => { if (k === "style" && e._st) e.getAttribute("style"); if (!e._a) return undefined; const x = e._a.get(e._x ? k : low); return x !== undefined && ci ? x.toLowerCase() : x; };
        t.push(op === "" ? (e) => has(e) !== undefined : op === "=" ? (e) => has(e) === want : op === "~=" ? (e) => { const x = has(e); return x !== undefined && x.split(/\s+/).includes(want); } : op === "|=" ? (e) => { const x = has(e); return x !== undefined && (x === want || x.startsWith(want + "-")); } : op === "^=" ? (e) => { const x = has(e); return x !== undefined && want !== "" && x.startsWith(want); } : op === "$=" ? (e) => { const x = has(e); return x !== undefined && want !== "" && x.endsWith(want); } : op === "*=" ? (e) => { const x = has(e); return x !== undefined && want !== "" && x.includes(want); } : bad());
      } else break;
    }
    if (!t.length) { if (src[i - 1] !== "*") bad(); return () => true; }
    if (t.length === 1) return t[0];
    if (t.length === 2) { const [a, b] = t; return (e, r) => a(e, r) && b(e, r); }
    return (e, r) => { for (let j = 0; j < t.length; j++) if (!t[j](e, r)) return false; return true; };
  };
  const complex = () => {
    ws(); let m = compound();
    for (;;) {
      const b = i; ws(); let c = src[i];
      if (c === undefined || c === ",") return m;
      if (c === ">" || c === "+" || c === "~") { i++; ws(); } else if (b === i) bad(); else c = " ";
      const left = m, right = compound();
      m = c === " " ? (e, r) => { if (!right(e, r)) return false; for (let p = e._p; p && p._k === 1; p = p._p) if (left(p, r)) return true; return false; }
        : c === ">" ? (e, r) => right(e, r) && e._p !== null && e._p._k === 1 && left(e._p, r)
        : c === "+" ? (e, r) => { if (!right(e, r)) return false; const p = e.previousElementSibling; return p !== null && left(p, r); }
        : (e, r) => { if (!right(e, r)) return false; for (let p = e.previousElementSibling; p; p = p.previousElementSibling) if (left(p, r)) return true; return false; };
    }
  };
  const all = [complex()]; while (src[i] === ",") { i++; all.push(complex()); }
  if (i < src.length) bad();
  if (all.length === 1) { all[0].only = tail; return all[0]; }
  return (e, r) => { for (let j = 0; j < all.length; j++) if (all[j](e, r)) return true; return false; };
}

// ---- focus, clicks, and what they do by default
let active = null;
function focus(el) {
  if (el && !el._c || el === active) return;
  const old = active; active = el;
  if (el) { flush(); if (el._n) N.focus(el._n); } else N.focus(0);
  const F = G.FocusEvent;
  if (old) { if (old._changed) { old._changed = false; fire(old, new Event("change", { bubbles: true })); } fire(old, new F("blur", { relatedTarget: el })); fire(old, new F("focusout", { bubbles: true, relatedTarget: el })); }
  if (el) { fire(el, new F("focus", { relatedTarget: old })); fire(el, new F("focusin", { bubbles: true, relatedTarget: old })); }
}
function click(t, e) {
  if (t.disabled) return true;
  let box1 = null, was; const inp = t.closest("input");
  if (inp && (inp.type === "checkbox" || inp.type === "radio")) { box1 = inp; was = inp.checked; inp.checked = inp.type === "radio" ? true : !was; }
  const ok = fire(t, e); if (ok && e && t._m) theater.press(t, "click", e);
  if (!ok) { if (box1) box1.checked = was; return ok; }
  if (box1) { if (box1.checked !== was) { fire(box1, new G.InputEvent("input", { bubbles: true })); fire(box1, new Event("change", { bubbles: true })); } return ok; }
  const el = t.closest("a[href],button,input,label,summary"); if (!el) return ok;
  if (el._t === "a") { const h = el.getAttribute("href"); if (!/^javascript:/i.test(h)) go(resolve(h), e && (e.metaKey || e.ctrlKey) || el.target && !/^_(self|top|parent)$/i.test(el.target) ? 1 : 0); }
  else if (el._t === "summary") { const d = el._p; if (d && d._t === "details") { d.open = !d.open; fire(d, new Event("toggle")); } }
  else if (el._t === "label") { const c = el.control; if (c && c !== t && !contains(c, t)) { c.focus(); c.click(); } }
  else if (el.type === "submit" || el.type === "image") { const f = el.form; if (f) f.requestSubmit(el); } else if (el.type === "reset" && el.form) el.form.reset();
  return ok;
}
const byNative = (id, root = document) => { let hit = null; if (id) walk(root, (e) => { if (e._n === id) hit = e; else if (e._sr && !hit) hit = byNative(id, e._sr); }); return hit; };

// What a key does when the page lets it. Returns false when it was used up here
function keyDefault(t, e) {
  if (e.ctrlKey || e.metaKey || e.altKey) return true;
  if (e.key === "Enter" && t._t === "input" && !/^(button|submit|reset|checkbox|radio|file|image)$/.test(t.type)) {
    if (t._changed) { t._changed = false; fire(t, new Event("change", { bubbles: true })); }
    const f = t.form; if (!f) return true;
    const b = [...f.elements].find((x) => (x._t === "button" || x._t === "input") && (x.type === "submit" || x.type === "image"));
    if (b) b.click(); else f.requestSubmit(); return false;
  }
  if (e.key === "Enter" && t._t === "a" && t.hasAttribute("href") || (e.key === "Enter" || e.key === " ") && (t._t === "button" || t._t === "summary" || t._t === "input" && /^(button|submit|reset)$/.test(t.type)) || e.key === " " && t._t === "input" && /^(checkbox|radio)$/.test(t.type)) { t.click(); return false; }
  return true;
}

// Accept is 1, reject (with everything inside) is 2, skip is 3
class TreeWalker {
  constructor(root, show, filter) { this.root = root; this.whatToShow = show; this.filter = filter; this.currentNode = root; }
  _ok(n) { if (!(this.whatToShow >>> (n.nodeType - 1) & 1)) return 3; const f = this.filter; return !f ? 1 : typeof f === "function" ? +f(n) : +f.acceptNode(n); }
  nextNode() {
    let n = this.currentNode, r = 1;
    for (;;) {
      while (r !== 2 && n._f) { n = n._f; r = this._ok(n); if (r === 1) return this.currentNode = n; }
      while (n && n !== this.root && !n._r) n = n._p;
      if (!n || n === this.root) return null;
      n = n._r; r = this._ok(n); if (r === 1) return this.currentNode = n;
    }
  }
  previousNode() {
    let n = this.currentNode;
    while (n !== this.root) {
      let q = n._q;
      while (q) { n = q; let r = this._ok(n); while (r !== 2 && n._l) { n = n._l; r = this._ok(n); } if (r === 1) return this.currentNode = n; q = n._q; }
      if (n === this.root || !n._p) return null;
      n = n._p; if (this._ok(n) === 1) return this.currentNode = n;
    }
    return null;
  }
  parentNode() { let n = this.currentNode; while (n && n !== this.root) { n = n._p; if (n && this._ok(n) === 1) return this.currentNode = n; } return null; }
  _down(a, b) {
    let n = this.currentNode[a];
    while (n) {
      const r = this._ok(n); if (r === 1) return this.currentNode = n;
      if (r === 3 && n[a]) { n = n[a]; continue; }
      while (!n[b]) { n = n._p; if (!n || n === this.root || n === this.currentNode) return null; }
      n = n[b];
    }
    return null;
  }
  firstChild() { return this._down("_f", "_r"); } lastChild() { return this._down("_l", "_q"); }
  _side(a, b) {
    let n = this.currentNode; if (n === this.root) return null;
    for (;;) {
      let k = n[a];
      while (k) { n = k; const r = this._ok(n); if (r === 1) return this.currentNode = n; k = r === 2 || !n[b] ? n[a] : n[b]; }
      n = n._p; if (!n || n === this.root || this._ok(n) === 1) return null;
    }
  }
  nextSibling() { return this._side("_r", "_f"); } previousSibling() { return this._side("_q", "_l"); }
}
def(G, "TreeWalker", TreeWalker);

// ---- document
const ownDoc = (d, n) => { if (d !== document) n._doc = d; return n; };
class Document extends Node {
  constructor() { super(9); this._c = false; this.readyState = "loading"; this.currentScript = null; this.defaultView = null; }
  get nodeName() { return "#document"; } get documentElement() { return this.firstElementChild; } get body() { const h = this.documentElement; for (let k = h && h._f; k; k = k._r) if (k._t === "body") return k; return null; } set body(b) { if (this.body) this.body.replaceWith(b); else this.documentElement.appendChild(b); } get head() { const h = this.documentElement; for (let k = h && h._f; k; k = k._r) if (k._t === "head") return k; return null; }
  get title() { const t = this.querySelector("title"); return t ? t.textContent.trim().replace(/\s+/g, " ") : ""; } set title(v) { let t = this.querySelector("title"); if (!t) { if (!this.head) return; t = this.head.appendChild(make("title", 1)); } t.textContent = v; }
  createElement(t, o) { t = String(t); if (!/^[A-Za-z_:][^\s/>\0]*$/.test(t)) throw new DOMException("Invalid tag name", "InvalidCharacterError"); return ownDoc(this, make(low(t), 1, this !== document)); }
  createElementNS(ns, t) { t = String(t); const i = t.indexOf(":"); return ownDoc(this, make(i >= 0 ? t.slice(i + 1) : t, ns === SVG ? 2 : ns === MATH ? 3 : 1, this !== document)); }
  createTextNode(s) { return ownDoc(this, new Text(s)); } createComment(s) { return ownDoc(this, new Comment(s)); } createCDATASection(s) { return ownDoc(this, new CDATASection(s)); } createProcessingInstruction(t, v) { t = String(t); v = String(v); if (!/^[A-Za-z_:\u00c0-\uffff][\w:.\-\u00b7-\uffff]*$/.test(t) || v.includes("?>")) throw new DOMException("Not a processing instruction", "InvalidCharacterError"); return ownDoc(this, new ProcessingInstruction(t, v)); } createDocumentFragment() { return ownDoc(this, new DocumentFragment()); } createAttribute(n) { return new Attr(null, String(n)); } createAttributeNS(_, n) { return new Attr(null, String(n)); }
  createEvent(t) { const C = { event: "Event", events: "Event", htmlevents: "Event", svgevents: "Event", customevent: "CustomEvent", uievent: "UIEvent", uievents: "UIEvent", mouseevent: "MouseEvent", mouseevents: "MouseEvent", keyboardevent: "KeyboardEvent", focusevent: "FocusEvent", messageevent: "MessageEvent", storageevent: "StorageEvent", compositionevent: "CompositionEvent", dragevent: "DragEvent", hashchangeevent: "HashChangeEvent", beforeunloadevent: "Event" }[String(t).toLowerCase()]; if (!C) throw new DOMException("Not a kind of event: " + t, "NotSupportedError"); const e = new G[C](""); e._blank = true; return e; } createRange() { const r = new Range(); r.startContainer = r.endContainer = this; return r; }
  importNode(n, d) { return cloneTree(n, !!d, this); } adoptNode(n) { if (n._p) n.remove(); adoptSubtree(n, this); return n; }
  createTreeWalker(root, show = 0xFFFFFFFF, filter = null) { return new TreeWalker(root, show, filter); }
  createNodeIterator(root, show = 0xFFFFFFFF, filter = null) { const w = new TreeWalker(root, show, filter); let first = true; return { root, whatToShow: show, filter, get referenceNode() { return w.currentNode; }, nextNode() { if (first) { first = false; if (w._ok(root) === 1) return root; } return w.nextNode(); }, previousNode() { return w.previousNode(); }, detach() {} }; }
  getElementById(i) { i = String(i); if (this === document) { const e = ids.get(i); if (e === undefined) return null; if (!Array.isArray(e)) return e; } let first = null; walk(this, (n) => { if (!first && n._a && n._a.get("id") === i) first = n; }); return first; }
  getElementsByName(n) { return this.querySelectorAll('[name="' + n + '"]'); }
  get activeElement() { return active || this.body; } hasFocus() { return true; }
  get timeline() { return motion().timeline; } getAnimations() { return moves ? moves.list(null) : []; } get URL() { return (this._loc || location).href; } get documentURI() { return this.URL; } get baseURI() { const u0 = this.URL, b = this._f && this.querySelector("base[href]"), u = b && N.url(b.getAttribute("href"), u0); return u && !/^(data|javascript):/.test(u[0]) ? u[0] : u0; } get location() { return this._loc === undefined ? location : this._loc; } set location(v) { (this._loc || location).href = v; } get domain() { return (this._loc || location).hostname; } get referrer() { return ""; } get characterSet() { return "UTF-8"; } get charset() { return "UTF-8"; } get contentType() { return "text/html"; } get compatMode() { return "CSS1Compat"; } get doctype() { return this._dt !== undefined ? this._dt : (this._dt = new DocumentType("html")); }
  get cookie() { return N.cookies(); } set cookie(v) { N.setCookie(String(v)); }
  get hidden() { return shown === "hidden"; } get visibilityState() { return shown; } get scripts() { return this.querySelectorAll("script"); } get forms() { return this.querySelectorAll("form"); } get images() { return this.querySelectorAll("img"); } get links() { return this.querySelectorAll("a[href],area[href]"); } get all() { if (!this._all) { const fn = (i) => i === undefined ? null : typeof i === "number" ? this.getElementsByTagName("*")[i] || null : this.getElementById(String(i)); Object.setPrototypeOf(fn, G.HTMLAllCollection.prototype); this._all = N.htmldda(new Proxy(fn, { get: (_, k) => k === "length" ? this.getElementsByTagName("*").length : k === "item" || k === "namedItem" ? fn : typeof k === "string" && /^\d+$/.test(k) ? fn(+k) : k in G.HTMLAllCollection.prototype ? G.HTMLAllCollection.prototype[k] : typeof k === "string" ? this.getElementById(k) || undefined : fn[k], has: (_, k) => typeof k === "string" && /^\d+$/.test(k) ? +k < this.getElementsByTagName("*").length : k === "length" || k === "item" || k === "namedItem" || typeof k === "string" && !!this.getElementById(k) })); } return this._all; } get styleSheets() { return list([...this.querySelectorAll("style,link")].map((s) => s.sheet).filter(Boolean)); } get adoptedStyleSheets() { return this._as || []; } set adoptedStyleSheets(v) { this._as = [...v]; for (const s of this._as) if (!s._e) { const e = make("style", 1); e.textContent = s._text(); s._e = e; (this.head || this.documentElement || this).appendChild(e); } }
  get scrollingElement() { return this.documentElement; } get fullscreenElement() { return null; } get fonts() { return fontSet || (fontSet = new FontFaceSet()); } get implementation() { return this._imp || (this._imp = { createHTMLDocument: (t) => new DOMParser().parseFromString("<title>" + escText(t || "") + "</title>", "text/html"), createDocumentType: (n, p = "", s = "") => new DocumentType(n, p, s), createDocument: (ns, q, dt = null) => { const d = new XMLDocument(); d._dt = dt || null; if (q) d.appendChild(d.createElementNS(ns, q)); return d; }, hasFeature: () => true }); }
  elementFromPoint(x, y) { flush(); return byNative(N.hit(x, y)); } elementsFromPoint(x, y) { const o = []; for (let e = this.elementFromPoint(x, y); e && e._k === 1; e = e._p) o.push(e); return o; }
  getSelection() { return this._sel || (this._sel = new Selection()); }
  write(...a) {
    const h = a.join("");
    if (this !== document) {
      if (this._wbuf === undefined || this._wbuf === null) { clear(this); this._wbuf = ""; }
      this._wbuf += h; clear(this);
      quiet = true; try { build(this, N.parse(this._wbuf, "#document"), 0, this); } finally { quiet = false; }
      if (!this.documentElement) { const e = make("html", 1); link(e, make("head", 1), null); link(e, make("body", 1), null); link(this, e, null); }
      return;
    }
    const s = this.currentScript; quiet = true; try { if (s && s._p) { const f = new DocumentFragment(); setInner(f, "body", h); insert(s._p, f, s._r); } else if (this.body) this.body.insertAdjacentHTML("beforeend", h); } finally { quiet = false; }
  }
  writeln(...a) { this.write(...a, "\n"); }
  open(t, r) { if (arguments.length >= 3) return G.open(t, r); if (this !== document) { clear(this); this._wbuf = ""; this.readyState = "loading"; } return this; }
  close() { if (this !== document) { this._wbuf = null; this.readyState = "complete"; } }
  execCommand() { return false; } queryCommandSupported() { return false; } _copy() { return new Document(); }
}
const lows = new Map(), low = (t) => { let l = lows.get(t); if (l === undefined) lows.set(t, l = t.toLowerCase()); return l; };
mix(Document, parentMixin); onProps(Document.prototype); def(G, "Document", Document); def(G, "HTMLDocument", Document);
class XMLDocument extends Document { _copy() { return new XMLDocument(); } } def(G, "XMLDocument", XMLDocument);
const document = new Document(); document.defaultView = G;
class Range {
  constructor() { this.startContainer = this.endContainer = document; this.startOffset = this.endOffset = 0; }
  get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
  get commonAncestorContainer() {
    if (this.startContainer === this.endContainer) return this.startContainer;
    const anc = new Set(); for (let n = this.startContainer; n; n = n._p) anc.add(n);
    for (let n = this.endContainer; n; n = n._p) if (anc.has(n)) return n;
    return this.startContainer;
  }
  setStart(n, o) { this.startContainer = n; this.startOffset = o; } setEnd(n, o) { this.endContainer = n; this.endOffset = o; }
  setStartBefore(n) { this.setStart(n._p, n._p.childNodes.indexOf(n)); } setEndAfter(n) { this.setEnd(n._p, n._p.childNodes.indexOf(n) + 1); }
  setStartAfter(n) { this.setStart(n._p, n._p.childNodes.indexOf(n) + 1); } setEndBefore(n) { this.setEnd(n._p, n._p.childNodes.indexOf(n)); }
  selectNode(n) { this.setStartBefore(n); this.setEndAfter(n); } selectNodeContents(n) { this.setStart(n, 0); this.setEnd(n, n._v !== undefined ? n._v.length : n.childNodes.length); }
  collapse(s) { if (s) this.setEnd(this.startContainer, this.startOffset); else this.setStart(this.endContainer, this.endOffset); }
  _span() { if (this.startContainer !== this.endContainer) return []; return this.startContainer.childNodes.slice(this.startOffset, this.endOffset); }
  deleteContents() {
    if (this.collapsed) return;
    if (this.startContainer === this.endContainer && this.startContainer._v !== undefined) this.startContainer.data = this.startContainer._v.slice(0, this.startOffset) + this.startContainer._v.slice(this.endOffset);
    else this._span().forEach((n) => n.remove());
    this.collapse(true);
  }
  extractContents() {
    const f = new DocumentFragment();
    if (this.startContainer === this.endContainer && this.startContainer._v !== undefined) { f.appendChild(new Text(this.startContainer._v.slice(this.startOffset, this.endOffset))); this.deleteContents(); return f; }
    for (const n of this._span()) f.appendChild(n);
    this.collapse(true); return f;
  }
  cloneContents() {
    const f = new DocumentFragment();
    if (this.startContainer === this.endContainer && this.startContainer._v !== undefined) { f.appendChild(new Text(this.startContainer._v.slice(this.startOffset, this.endOffset))); return f; }
    if (this.startContainer !== this.endContainer) { const s = this.toString(); if (s) f.appendChild(new Text(s)); return f; }
    for (const n of this._span()) f.appendChild(n.cloneNode(true));
    return f;
  }
  insertNode(n) {
    if (this.startContainer._v !== undefined) { const rest = this.startContainer.splitText(this.startOffset); if (rest._p) insert(rest._p, n, rest); }
    else insert(this.startContainer, n, this.startContainer.childNodes[this.startOffset] || null);
  }
  createContextualFragment(h) { const f = new DocumentFragment(); quiet = true; try { setInner(f, this.startContainer._t || "div", h); } finally { quiet = false; } return f; }
  getBoundingClientRect() { const n = this.startContainer; return n._k === 1 ? n.getBoundingClientRect() : n._p && n._p.getBoundingClientRect ? n._p.getBoundingClientRect() : new DOMRect(); }
  getClientRects() { return [this.getBoundingClientRect()]; } cloneRange() { return Object.assign(new Range(), this); } detach() {}
  toString() {
    const sc = this.startContainer, so = this.startOffset, ec = this.endContainer, eo = this.endOffset;
    if (sc === ec) return sc._v !== undefined ? sc._v.slice(so, eo) : sc.childNodes.slice(so, eo).map((n) => n.textContent).join("");
    const anc = this.commonAncestorContainer; let on = false, out = "";
    const step = (n) => {
      if (n === sc && sc._v !== undefined) { on = true; out += sc._v.slice(so); return false; }
      if (n === ec && ec._v !== undefined) { if (on) out += ec._v.slice(0, eo); return true; }
      if (n._v !== undefined) { if (on && (n._k === 3 || n._k === 4)) out += n._v; return false; }
      const kids = n.childNodes;
      for (let i = 0; i <= kids.length; i++) {
        if (n === sc && i === so) on = true;
        if (n === ec && i === eo) return true;
        if (i < kids.length && step(kids[i])) return true;
      }
      return false;
    };
    step(anc); return out;
  }
}
for (const [i, k] of ["START_TO_START", "START_TO_END", "END_TO_END", "END_TO_START"].entries()) Range[k] = Range.prototype[k] = i;
def(G, "Range", Range);
class Selection {
  constructor() { this._r = null; }
  get rangeCount() { return this._r ? 1 : 0; }
  get isCollapsed() { return !this._r || this._r.collapsed; }
  get anchorNode() { return this._r ? this._r.startContainer : null; }
  get anchorOffset() { return this._r ? this._r.startOffset : 0; }
  get focusNode() { return this._r ? this._r.endContainer : null; }
  get focusOffset() { return this._r ? this._r.endOffset : 0; }
  get baseNode() { return this.anchorNode; } get baseOffset() { return this.anchorOffset; }
  get extentNode() { return this.focusNode; } get extentOffset() { return this.focusOffset; }
  get type() { return !this._r ? "None" : this._r.collapsed ? "Caret" : "Range"; }
  getRangeAt(i) { if (!this._r || i !== 0) throw new DOMException("No range", "IndexSizeError"); return this._r; }
  addRange(r) { if (r instanceof Range) this._r = r; }
  removeRange(r) { if (this._r === r) this._r = null; }
  removeAllRanges() { this._r = null; } empty() { this._r = null; }
  collapse(n, o = 0) { if (!n) { this._r = null; return; } const r = new Range(); r.setStart(n, o); r.setEnd(n, o); this._r = r; }
  setPosition(n, o = 0) { this.collapse(n, o); }
  collapseToStart() { if (this._r) this._r.collapse(true); } collapseToEnd() { if (this._r) this._r.collapse(false); }
  selectAllChildren(n) { const r = new Range(); r.selectNodeContents(n); this._r = r; }
  setBaseAndExtent(a, ao, f, fo) { const r = new Range(); r.setStart(a, ao); r.setEnd(f, fo); this._r = r; }
  extend(n, o = 0) { if (!this._r) this.collapse(n, o); else this._r.setEnd(n, o); }
  containsNode(n) { return !!this._r && (this._r.startContainer === n || this._r.endContainer === n || contains(this._r.commonAncestorContainer, n)); }
  deleteFromDocument() { if (this._r) this._r.deleteContents(); }
  toString() { return this._r ? this._r.toString() : ""; }
}
def(G, "Selection", Selection);
class DOMParser { parseFromString(s, t) { const d = /\bxml\b/i.test(t || "") ? new XMLDocument() : new Document(); build(d, N.parse(String(s), "#document"), 0, d); return d; } } def(G, "DOMParser", DOMParser); def(G, "XMLSerializer", class XMLSerializer { serializeToString(n) { const o = []; write(n, o); return o.join(""); } });
class CSSRuleList extends Array { item(i) { return this[i] || null; } static get [Symbol.species]() { return Array; } } def(G, "CSSRuleList", CSSRuleList);
function splitCssRules(css) {
  const out = []; let i = 0; const n = css.length;
  const ws = () => {
    while (i < n) {
      if (css.charCodeAt(i) <= 32) i++;
      else if (css.charCodeAt(i) === 47 && css.charCodeAt(i + 1) === 42) { const e = css.indexOf("\x2a\x2f", i + 2); i = e < 0 ? n : e + 2; }
      else if (css.startsWith("<!--", i)) i += 4;
      else if (css.startsWith("-->", i)) i += 3;
      else break;
    }
  };
  for (;;) {
    ws(); if (i >= n) break;
    const b = i; let d = 0, q = 0, opened = false;
    for (; i < n; i++) {
      const c = css.charCodeAt(i);
      if (q) { if (c === 92) i++; else if (c === q) q = 0; }
      else if (c === 34 || c === 39) q = c;
      else if (c === 47 && css.charCodeAt(i + 1) === 42) { const e = css.indexOf("\x2a\x2f", i + 2); i = e < 0 ? n - 1 : e + 1; }
      else if (c === 123) { d++; opened = true; }
      else if (c === 125) { if (--d <= 0) { i++; break; } }
      else if (c === 59 && !opened && d === 0) { i++; break; }
    }
    const r = css.slice(b, i).trim(); if (r) out.push(r);
  }
  return out;
}
function findBrace(s) {
  let q = 0, p = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (q) { if (c === 92) i++; else if (c === q) q = 0; }
    else if (c === 34 || c === 39) q = c;
    else if (c === 47 && s.charCodeAt(i + 1) === 42) { const e = s.indexOf("\x2a\x2f", i + 2); i = e < 0 ? s.length - 1 : e + 1; }
    else if (c === 40 || c === 91) p++;
    else if (c === 41 || c === 93) { if (p > 0) p--; }
    else if (c === 123 && p === 0) return i;
  }
  return -1;
}
class CSSRule {
  constructor(sheet, parent = null) { this.parentStyleSheet = sheet || null; this.parentRule = parent; this.type = 0; this._raw = ""; }
  get cssText() { return this._raw; }
}
for (const [k, v] of Object.entries({ STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7, KEYFRAME_RULE: 8, NAMESPACE_RULE: 10, SUPPORTS_RULE: 12 })) CSSRule[k] = CSSRule.prototype[k] = v;
class CSSStyleRule extends CSSRule {
  constructor(sel, body, sheet, parent, raw, type = 1) { super(sheet, parent); this.type = type; this._sel = sel; this._body = body; this._st = null; this._rule = true; this._raw = raw || null; }
  get selectorText() { return this._sel; } set selectorText(v) { this._sel = String(v); this._sync(); }
  get style() { if (!this._st) { this._st = new CSSStyleDeclaration(this); if (this._body) this._st._parse(this._body); } return this._st; }
  get cssText() { if (this._raw) return this._raw; const s = this.style.cssText; return this._sel + (s ? " { " + s + " }" : " { }"); }
  _sync() { this._raw = null; if (this.parentRule && this.parentRule._sync) this.parentRule._sync(); else if (this.parentStyleSheet) this.parentStyleSheet._out(); }
}
class CSSMediaRule extends CSSRule {
  constructor(head, body, sheet, parent, raw) {
    super(sheet, parent);
    const m = /^@([a-z-]+)\s*([^]*)$/i.exec(head), kind = (m && m[1] || "media").toLowerCase(), cond = (m && m[2] || "").trim();
    this.type = kind === "media" ? 4 : kind === "supports" ? 12 : 0;
    this._head = head; this.conditionText = cond; this._raw = raw || null;
    const med = cond ? cond.split(",").map((x) => x.trim()) : [];
    med.mediaText = cond; med.item = (i) => med[i] || null;
    med.appendMedium = (x) => { med.push(String(x)); med.mediaText = med.join(", "); this._head = "@" + kind + " " + med.mediaText; this._sync(); };
    med.deleteMedium = (x) => { const j = med.indexOf(String(x)); if (j >= 0) { med.splice(j, 1); med.mediaText = med.join(", "); this._head = "@" + kind + " " + med.mediaText; this._sync(); } };
    med.toString = () => med.mediaText; this.media = med;
    this.cssRules = new CSSRuleList(...splitCssRules(body).map((x) => makeRule(x, sheet, this, false)));
  }
  get rules() { return this.cssRules; }
  insertRule(r, i = 0) { i = i === undefined ? 0 : +i; if (i < 0 || i > this.cssRules.length || i !== i) throw new DOMException("Index out of bounds", "IndexSizeError"); this.cssRules.splice(i, 0, makeRule(r, this.parentStyleSheet, this, true)); this._sync(); return i; }
  deleteRule(i) { i = +i; if (i < 0 || i >= this.cssRules.length || i !== i) throw new DOMException("Index out of bounds", "IndexSizeError"); this.cssRules.splice(i, 1); this._sync(); }
  get cssText() { return this._raw || this._head + " {" + (this.cssRules.length ? " " + this.cssRules.map((x) => x.cssText).join(" ") + " }" : " }"); }
  _sync() { this._raw = null; if (this.parentRule && this.parentRule._sync) this.parentRule._sync(); else if (this.parentStyleSheet) this.parentStyleSheet._out(); }
}
class CSSKeyframeRule extends CSSRule {
  constructor(k, body, sheet, parent, raw) { super(sheet, parent); this.type = 8; this._k3 = k; this._body = body; this._st = null; this._rule = true; this._raw = raw || null; }
  get keyText() { return this._k3; } set keyText(v) { this._k3 = String(v); this._sync(); }
  get style() { if (!this._st) { this._st = new CSSStyleDeclaration(this); if (this._body) this._st._parse(this._body); } return this._st; }
  get cssText() { if (this._raw) return this._raw; const s = this.style.cssText; return this._k3 + (s ? " { " + s + " }" : " { }"); }
  _sync() { this._raw = null; if (this.parentRule && this.parentRule._sync) this.parentRule._sync(); else if (this.parentStyleSheet) this.parentStyleSheet._out(); }
}
class CSSKeyframesRule extends CSSRule {
  constructor(head, body, sheet, parent, raw) {
    super(sheet, parent); this.type = 7; this._head = head; this._raw = raw || null;
    this.name = head.replace(/^@(-webkit-)?keyframes\s+/i, "").replace(/^(["'])(.*)\1$/, "$2").trim();
    this.cssRules = new CSSRuleList(...splitCssRules(body).map((x) => { const b = findBrace(x), c = x.lastIndexOf("}"); return b < 0 ? new CSSKeyframeRule(x, "", sheet, this, x) : new CSSKeyframeRule(x.slice(0, b).trim(), c > b ? x.slice(b + 1, c).trim() : x.slice(b + 1).trim(), sheet, this, x); }));
  }
  appendRule(r) { const x = String(r).trim(), b = findBrace(x), c = x.lastIndexOf("}"); if (b >= 0) { this.cssRules.push(new CSSKeyframeRule(x.slice(0, b).trim(), c > b ? x.slice(b + 1, c).trim() : "", this.parentStyleSheet, this, x)); this._sync(); } }
  deleteRule(k) { k = String(k).trim(); const i = this.cssRules.findIndex((x) => x.keyText === k); if (i >= 0) { this.cssRules.splice(i, 1); this._sync(); } }
  findRule(k) { k = String(k).trim(); return this.cssRules.find((x) => x.keyText === k) || null; }
  get cssText() { return this._raw || this._head + " {" + (this.cssRules.length ? " " + this.cssRules.map((x) => x.cssText).join(" ") + " }" : " }"); }
  _sync() { this._raw = null; if (this.parentRule && this.parentRule._sync) this.parentRule._sync(); else if (this.parentStyleSheet) this.parentStyleSheet._out(); }
}
function makeRule(s, sheet, parent, strict) {
  s = String(s).trim();
  if (strict) { const l = splitCssRules(s); if (l.length !== 1) throw new DOMException("Bad CSS rule", "SyntaxError"); s = l[0]; }
  const b = findBrace(s);
  if (b < 0) {
    if (strict && !/^@(import|charset|namespace|layer)\b/i.test(s)) throw new DOMException("Bad CSS rule", "SyntaxError");
    const r = new CSSRule(sheet, parent); r.type = /^@import/i.test(s) ? 3 : /^@namespace/i.test(s) ? 10 : /^@charset/i.test(s) ? 2 : 0; r._raw = s; return r;
  }
  if (strict && !s.endsWith("}")) throw new DOMException("Bad CSS rule", "SyntaxError");
  const c = s.lastIndexOf("}"), head = s.slice(0, b).trim(), body = c > b ? s.slice(b + 1, c).trim() : s.slice(b + 1).trim();
  if (/^@(media|supports|layer|container)\b/i.test(head)) return new CSSMediaRule(head, body, sheet, parent, s);
  if (/^@(-webkit-)?keyframes\b/i.test(head)) return new CSSKeyframesRule(head, body, sheet, parent, s);
  if (/^@font-face\b/i.test(head)) return new CSSStyleRule("@font-face", body, sheet, parent, s, 5);
  if (head.charCodeAt(0) === 64) { const r = new CSSRule(sheet, parent); r._raw = s; r.cssRules = new CSSRuleList(); return r; }
  return new CSSStyleRule(head, body, sheet, parent, s, 1);
}
class CSSStyleSheet {
  constructor(e) { this._e = e && e._k ? e : null; this._css = ""; this._r = null; this._src = null; this._hrs = null; this.disabled = !!(e && !e._k && e.disabled); this.type = "text/css"; }
  get ownerNode() { return this._e; }
  get href() { return this._e && this._e._t === "link" ? this._e.href || null : null; }
  get media() { const m = this._e && this._e.getAttribute("media") || ""; return { mediaText: m, length: m ? 1 : 0, item: (i) => i === 0 && m ? m : null, toString: () => m }; }
  _load() {
    const e = this._e;
    if (e && e._t === "style") { const t = e.textContent; if (this._r === null || t !== this._src) { this._src = t; this._r = new CSSRuleList(...splitCssRules(t).map((x) => makeRule(x, this, null, false))); } }
    else if (!this._r) this._r = new CSSRuleList();
    return this._r;
  }
  get cssRules() { return this._load(); } get rules() { return this._load(); }
  insertRule(r, i = 0) { const l = this._load(); i = i === undefined ? 0 : +i; if (i < 0 || i > l.length || i !== i) throw new DOMException("Index out of bounds", "IndexSizeError"); l.splice(i, 0, makeRule(r, this, null, true)); this._out(); return i; }
  deleteRule(i) { const l = this._load(); i = +i; if (i < 0 || i >= l.length || i !== i) throw new DOMException("Index out of bounds", "IndexSizeError"); l.splice(i, 1); this._out(); }
  addRule(sel, style, i) { return this.insertRule(sel + " { " + (style || "") + " }", i === undefined ? this.cssRules.length : i); }
  removeRule(i = 0) { this.deleteRule(i); }
  replaceSync(s) { s = String(s); this._css = s; this._r = new CSSRuleList(...splitCssRules(s).map((x) => makeRule(x, this, null, false))); this._out(); }
  replace(s) { this.replaceSync(s); return Promise.resolve(this); }
  _text() { return this._r ? this._r.map((x) => x.cssText).join("\n") : this._css; }
  _out() {
    const s = this._text(); this._css = s;
    if (this._e && this._e._t === "style") { this._src = s; this._e.textContent = s; }
    if (this._hrs) for (const sr of this._hrs) if (sr._ado.includes(this)) sr.adoptedStyleSheets = sr._ado;
  }
}
def(G, "CSSRule", CSSRule); def(G, "CSSStyleRule", CSSStyleRule); def(G, "CSSMediaRule", CSSMediaRule); def(G, "CSSKeyframesRule", CSSKeyframesRule); def(G, "CSSKeyframeRule", CSSKeyframeRule); def(G, "CSSStyleSheet", CSSStyleSheet);
def(G, "CSS", { escape: (s) => { s = String(s); let o = ""; for (let i = 0; i < s.length; i++) { const c = s[i]; o += c === "\0" ? "\ufffd" : /[\x01-\x1f\x7f]/.test(c) || /\d/.test(c) && (i === 0 || i === 1 && s[0] === "-") ? "\\" + s.charCodeAt(i).toString(16) + " " : c === "-" && s.length === 1 || !/[\w-]/.test(c) && c < "\x80" ? "\\" + c : c; } return o; }, supports: () => true });
def(G, "NodeFilter", { SHOW_ALL: -1, SHOW_ELEMENT: 1, SHOW_ATTRIBUTE: 2, SHOW_TEXT: 4, SHOW_CDATA_SECTION: 8, SHOW_PROCESSING_INSTRUCTION: 64, SHOW_COMMENT: 128, SHOW_DOCUMENT: 256, SHOW_DOCUMENT_TYPE: 512, SHOW_DOCUMENT_FRAGMENT: 1024, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 });

// ---- observers
let queued = [];
class MutationObserver { constructor(f) { this._f2 = f; this._q2 = []; this._t2 = []; } observe(n, o) { if (!this._t2.length) { observers++; queued.push(this); } this._t2 = this._t2.filter((x) => x.n !== n); this._t2.push({ n, o: { ...o, attributes: o.attributes || o.attributes === undefined && !!(o.attributeFilter || o.attributeOldValue), characterData: o.characterData || o.characterData === undefined && !!o.characterDataOldValue } }); } disconnect() { if (this._t2.length) { observers--; queued = queued.filter((x) => x !== this); } this._t2 = []; this._q2 = []; } takeRecords() { const q = this._q2; this._q2 = []; return q; } }
def(G, "MutationObserver", MutationObserver); def(G, "WebKitMutationObserver", MutationObserver);
let mutScheduled = false;
function record(target, type, attributeName, oldValue, addedNodes, removedNodes, previousSibling, nextSibling) {
  for (const m of queued) for (const { n, o } of m._t2) {
    if (!o[type] || n !== target && !(o.subtree && contains(n, target)) || type === "attributes" && o.attributeFilter && !o.attributeFilter.includes(attributeName)) continue;
    m._q2.push({ type, target, attributeName, attributeNamespace: null, oldValue: type === "attributes" && o.attributeOldValue || type === "characterData" && o.characterDataOldValue ? oldValue : null, addedNodes: list(addedNodes.slice()), removedNodes: list(removedNodes.slice()), previousSibling, nextSibling });
    if (!mutScheduled) { mutScheduled = true; queueMicrotask(() => { mutScheduled = false; for (const x of queued.slice()) { const q = x.takeRecords(); if (q.length) try { x._f2.call(x, q, x); } catch (e) { report(e); } } }); }
    break;
  }
}
const sizeWatch = new Set();
class ResizeObserver { constructor(f) { this._f2 = f; this._t2 = new Map(); } observe(e) { this._t2.set(e, null); sizeWatch.add(this); frameWanted(); } unobserve(e) { this._t2.delete(e); } disconnect() { this._t2.clear(); sizeWatch.delete(this); } _check() { const out = []; for (const [e, old] of this._t2) { measure(e, 1); const w = box[4], h = box[5]; if (old && old[0] === w && old[1] === h) continue; this._t2.set(e, [w, h]); const s = [{ inlineSize: w, blockSize: h }]; out.push({ target: e, contentRect: new DOMRect(0, 0, w, h), contentBoxSize: s, borderBoxSize: s, devicePixelContentBoxSize: s }); } if (out.length) try { this._f2.call(this, out, this); } catch (x) { report(x); } } } def(G, "ResizeObserver", ResizeObserver);
const seeWatch = new Set(); let seenWatch = -1;
class IntersectionObserver { constructor(f, o) { this._f2 = f; this._t2 = new Map(); this.root = o && o.root || null; this.rootMargin = o && o.rootMargin || "0px"; this.thresholds = [].concat(o && o.threshold !== undefined ? o.threshold : 0); this._m2 = parseFloat(this.rootMargin) || 0; this._mp = /%/.test(this.rootMargin); } observe(e) { this._t2.set(e, null); seeWatch.add(this); frameWanted(); } unobserve(e) { this._t2.delete(e); } disconnect() { this._t2.clear(); seeWatch.delete(this); } takeRecords() { return []; }
  _check() { const out = [], W = G.innerWidth, H = G.innerHeight, m = this._mp ? this._m2 * H / 100 : this._m2; for (const [e, old] of this._t2) { const r = e.getBoundingClientRect(), x = Math.max(r.left, -m), y = Math.max(r.top, -m), w = Math.min(r.right, W + m) - x, h = Math.min(r.bottom, H + m) - y, on = e._c && w >= 0 && h >= 0, full = on && w > 0 && h > 0, ratio = on ? r.width * r.height ? w * h / (r.width * r.height) : 1 : 0; let step = on ? (full ? 2 : 1) : 0; for (const t of this.thresholds) if (on && ratio >= t) step += 2; if (old === step) continue; this._t2.set(e, step); if (old === null || old !== step) out.push({ target: e, isIntersecting: on && (this.thresholds[0] === 0 || ratio >= this.thresholds[0]), intersectionRatio: ratio, boundingClientRect: r, intersectionRect: on ? new DOMRect(x, y, w, h) : new DOMRect(), rootBounds: new DOMRect(0, 0, W, H), time: N.now() }); } if (out.length) try { this._f2.call(this, out, this); } catch (x) { report(x); } } } def(G, "IntersectionObserver", IntersectionObserver);
def(G, "PerformanceObserver", class PerformanceObserver { observe() {} disconnect() {} takeRecords() { return []; } static get supportedEntryTypes() { return ["navigation", "mark", "measure", "resource", "paint"]; } });

// ---- time
const heap = []; let timerId = 1, seq = 0; const liveTimers = new Map();
const less = (a, b) => a.t < b.t || a.t === b.t && a.s < b.s;
const push = (x) => { let i = heap.push(x) - 1; while (i) { const p = i - 1 >> 1; if (!less(x, heap[p])) break; heap[i] = heap[p]; i = p; } heap[i] = x; };
const pop = () => { const top = heap[0], x = heap.pop(), n = heap.length; if (n) { let i = 0; for (;;) { let c = 2 * i + 1; if (c >= n) break; if (c + 1 < n && less(heap[c + 1], heap[c])) c++; if (!less(heap[c], x)) break; heap[i] = heap[c]; i = c; } heap[i] = x; } return top; };
const timer = (f, ms, a, every) => { ms = Math.max(+ms || 0, every ? 1 : 0); const x = { id: timerId++, f: typeof f === "function" ? f : new Function(String(f)), a, t: N.now() + ms, s: seq++, every: every ? ms : -1 }; liveTimers.set(x.id, x); push(x); return x.id; };
const stopTimer = (id) => { const x = liveTimers.get(id); if (x) { liveTimers.delete(id); x.f = null; x.a = null; } };
const nextTimer = (now) => { while (heap.length && heap[0].f === null) pop(); return heap.length ? Math.max(0, heap[0].t - now) : -1; };
const nextWait = (now) => { const t = nextTimer(now); return frameAsked ? (t >= 0 && t < 16 ? t : 16) : t; };
// Animations from scripts, which most pages do without
let moves = null; const motion = () => { if (!moves) { moves = N.lib("animate")(G, N, { fire, on, wanted: frameWanted, later: (f) => timer(f, 0, [], false), touch: (el) => { if (el._n) markAttr(el, "style"); } }); for (const k in moves.classes) def(G, k, moves.classes[k]); } return moves; };
for (const k of ["Animation", "AnimationEffect", "KeyframeEffect", "AnimationTimeline", "DocumentTimeline", "AnimationPlaybackEvent"]) Object.defineProperty(G, k, { configurable: true, enumerable: false, get() { return motion().classes[k]; }, set(v) { def(G, k, v); } });
let frames = new Map(), frameId = 1, frameAsked = false, frameRan = false; const frameWanted = () => { frameAsked = true; };
def(G, "setTimeout", function setTimeout(f, ms, ...a) { return timer(f, ms, a, false); }); def(G, "setInterval", function setInterval(f, ms, ...a) { return timer(f, ms, a, true); }); def(G, "clearTimeout", stopTimer); def(G, "clearInterval", stopTimer);
def(G, "requestAnimationFrame", function requestAnimationFrame(f) { frames.set(frameId, f); frameAsked = true; return frameId++; }); def(G, "cancelAnimationFrame", (i) => { frames.delete(i); });
def(G, "requestIdleCallback", (f) => timer(() => f({ didTimeout: false, timeRemaining: () => 10 }), 1, [], false)); def(G, "cancelIdleCallback", stopTimer);
if (!G.queueMicrotask) def(G, "queueMicrotask", (f) => { Promise.resolve().then(() => { try { f(); } catch (e) { report(e); } }); });
// Messages on their way inside this heap: who gets it, the message as messages.js packed it, and more fields for its event
let channelQueue = [];
let mailer = null, sharesBlobs = false;
const mails = () => mailer || (mailer = N.lib("messages")(G, N, {
  fire, report, timer, on, blobs, make, load, resolveOr: (u) => { const r = N.url(u, document.baseURI); return r && r[0]; }, originOf, origin: () => here[10], blob: blobAt, shareBlobs() { sharesBlobs = true; }, fetchModule, prepare, link: (m) => linkAll(m, new Set()), evaluate,
  classes: { Event, EventTarget, DOMException, MessageEvent: G.MessageEvent, Blob, File: G.File }, canvas: () => painter && painter.classes, loadNow: (u) => loadNow(u, "GET", "", null, false),
  deliver(p, m, more) { channelQueue.push([p, m, more]); }, undelivered(p) { const l = channelQueue.filter((x) => x[0] === p).map((x) => x[1]); channelQueue = channelQueue.filter((x) => x[0] !== p); return l; }, forget(w) { channelQueue = channelQueue.filter((x) => x[0]._w !== w); },
  shape: (x) => x instanceof DOMRect ? ["DOMRect", [x.x, x.y, x.width, x.height]] : x instanceof DOMPointReadOnly ? [x.constructor.name, [x.x, x.y, x.z, x.w]] : null, reshape: (k, a) => new { DOMRect, DOMPointReadOnly, DOMPoint: G.DOMPoint }[k](...a), host: (x) => remoteSet.has(x) || x instanceof Headers || x instanceof Request || x instanceof Response || x instanceof URL || x instanceof URLSearchParams || x instanceof FormData || x === location || x === G.navigator,
  bitmap: (sf, tainted) => drawing().bitmap(sf, tainted), picture: ([id, w, h]) => drawing().kept(id, w, h), fonts(to) { Object.defineProperty(to, "fonts", { get: () => document.fonts, configurable: true }); }, onTrouble(f) { trouble = f; },
  // Where a canvas shows what is drawn on it: the heap with its element, and a number for the picture there
  viewer(c) { if (c._to) return c._to; if (!c._shows) return [-1, 0]; const el = c._shows, sf = drawing().surface(c.width, c.height); el._cx._sf = sf; contexts.push(new WeakRef(el)); viewers.set(sf.id, el); return [N.lane(), sf.id]; },
}));
const viewers = new Map();
for (const k of ["MessagePort", "MessageChannel", "BroadcastChannel", "Worker", "structuredClone"]) Object.defineProperty(G, k, { configurable: true, enumerable: false, get() { const c = mails().classes; for (const n in c) if (n !== "structuredClone" || k === n) def(G, n, c[n]); return c[k]; }, set(v) { def(G, k, v); } });
def(G, "scheduler", { postTask: (f, o) => new Promise((r, j) => timer(() => { try { r(f()); } catch (e) { j(e); } }, o && o.delay || 0, [], false)), yield: () => new Promise((r) => timer(r, 0, [], false)) });

// ---- the page around the document
let shown = "visible";
// How to go somewhere: 0 as a new step, 1 in a new tab, 2 in place of this page
const go = (u, how = 0) => { const a = u.split("#"), b = here[0].split("#"); if (how !== 1 && a[0] === b[0] && a.length > 1) { if (u !== here[0]) { const old = here[0]; step(null, u, how === 0); fire(G, new G.HashChangeEvent("hashchange", { oldURL: old, newURL: u })); } let id = a[1]; try { id = decodeURIComponent(id); } catch {} const t = document.getElementById(id); if (t) t.scrollIntoView(); else if (id === "" || id === "top") G.scrollTo(0, 0); } else N.navigate(u, null, how); };
const resolve = (u) => { const r = N.url(String(u), document.baseURI); return r ? r[0] : String(u); };
const UP = ["href", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash", "origin"];
class URL { constructor(u, b) { const r = N.url(String(u), b === undefined ? "" : String(b)); if (!r) throw new TypeError("Invalid URL: " + u); this._r2 = r; this._sp = null; } get searchParams() { return this._sp || (this._sp = Object.assign(new URLSearchParams(this.search), { _u: this })); } toString() { return this.href; } toJSON() { return this.href; } static canParse(u, b) { return !!N.url(String(u), b === undefined ? "" : String(b)); } static parse(u, b) { try { return new URL(u, b); } catch (_) { return null; } } static createObjectURL() { return "blob:null/" + Math.random().toString(36).slice(2); } static revokeObjectURL() {} }
UP.forEach((k, i) => Object.defineProperty(URL.prototype, k, { get() { return this._r2[i]; }, set: k === "origin" ? undefined : function (v) { const r = N.urlSet(this._r2[0], k, String(v)); if (r) this._r2 = r; if (this._sp && (k === "search" || k === "href")) this._sp._l2 = new URLSearchParams(this.search)._l2; }, enumerable: true, configurable: true }));
const enc = (s) => encodeURIComponent(s).replace(/%20/g, "+").replace(/[!'()~]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase()), dec = (s) => { s = s.replace(/\+/g, " "); try { return decodeURIComponent(s); } catch (_) { return s; } };
class URLSearchParams { constructor(i) { this._l2 = []; this._u = null; if (i == null) return; if (typeof i === "string") { for (const p of i.replace(/^\?/, "").split("&")) if (p) { const j = p.indexOf("="); this._l2.push(j < 0 ? [dec(p), ""] : [dec(p.slice(0, j)), dec(p.slice(j + 1))]); } } else if (i[Symbol.iterator]) for (const [k, v] of i) this._l2.push([String(k), String(v)]); else for (const k in i) this._l2.push([k, String(i[k])]); }
  _w2() { if (this._u) { const s = this.toString(), r = N.urlSet(this._u.href, "search", s); if (r) this._u._r2 = r; } } append(k, v) { this._l2.push([String(k), String(v)]); this._w2(); } delete(k) { this._l2 = this._l2.filter((x) => x[0] !== k); this._w2(); } get(k) { const x = this._l2.find((x) => x[0] === k); return x ? x[1] : null; } getAll(k) { return this._l2.filter((x) => x[0] === k).map((x) => x[1]); } has(k) { return this._l2.some((x) => x[0] === k); } set(k, v) { const i = this._l2.findIndex((x) => x[0] === k); if (i < 0) this._l2.push([k, String(v)]); else { this._l2[i][1] = String(v); this._l2 = this._l2.filter((x, j) => j <= i || x[0] !== k); } this._w2(); } sort() { this._l2.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); this._w2(); } get size() { return this._l2.length; } toString() { return this._l2.map(([k, v]) => enc(k) + "=" + enc(v)).join("&"); } forEach(f, t) { for (const [k, v] of this._l2) f.call(t, v, k, this); } entries() { return this._l2.map((x) => x.slice())[Symbol.iterator](); } keys() { return this._l2.map((x) => x[0])[Symbol.iterator](); } values() { return this._l2.map((x) => x[1])[Symbol.iterator](); } [Symbol.iterator]() { return this.entries(); } }
const blobs = new Map(); const originOf = (u) => { const r = N.url(u, ""); return r ? r[10] : "null"; };
def(URL, "createObjectURL", (b) => { if (!(b instanceof Blob) && !b?._mse) throw new TypeError("Not a Blob"); const u = "blob:" + here[10] + "/" + G.crypto.randomUUID(); blobs.set(u, b); if (sharesBlobs && b._b) N.blobPut(u, b.type, b._b); return u; }); def(URL, "revokeObjectURL", (u) => { u = String(u); blobs.delete(u); if (sharesBlobs) N.blobDrop(u); });
// A blob by its address, which another heap of this page may have
const blobAt = (u) => { u = u.split("#")[0]; const b = blobs.get(u); if (b || !sharesBlobs) return b; const s = N.blobGet(u); if (!s) return undefined; const c = new Blob([], { type: s[0] }); c._b = s[1]; return c; };
// The native side does not know blobs, so it gets their data
const plainUrl = (u) => { const b = blobAt(u); if (!b) return u; if (b._u) return b._u; let s = ""; for (let i = 0; i < b._b.length; i += 8192) s += String.fromCharCode.apply(null, b._b.subarray(i, i + 8192)); return b._u = "data:" + b.type + ";base64," + G.btoa(s); };
def(G, "URL", URL); def(G, "webkitURL", URL); def(G, "URLSearchParams", URLSearchParams);
let here = ["about:blank", "about:", "", "", "", "", "", "blank", "", "", "null"]; const setUrl = (u) => { here = N.url(u, "") || here; };
class Location { assign(u) { go(resolve(u)); } replace(u) { go(resolve(u), 2); } reload() { N.navigate(here[0], null, 2); } toString() { return here[0]; } } def(G, "Location", Location);
UP.forEach((k, i) => Object.defineProperty(Location.prototype, k, { get() { return here[i]; }, set: k === "origin" ? undefined : function (v) { if (k === "href") go(resolve(v)); else { const r = N.urlSet(here[0], k, String(v)); if (r) go(r[0]); } }, enumerable: true, configurable: true }));
const location = new Location(); Object.defineProperty(G, "location", { get: () => location, set(v) { location.href = v; }, enumerable: true, configurable: N.work });
// Every step this page made. The browser knows about them too, and says when to go to one
const past = [{ s: null, u: null }]; let pos = 0;
const travel = (d) => { const h = past[pos + d]; if (!h) return; const old = here[0]; pos += d; if (h.u) setUrl(h.u); timer(() => { fire(G, new G.PopStateEvent("popstate", { state: h.s })); if (old !== here[0] && old.split("#")[0] === here[0].split("#")[0]) fire(G, new G.HashChangeEvent("hashchange", { oldURL: old, newURL: here[0] })); }, 0, [], false); };
const step = (s, u, add) => { if (!past[pos].u) past[pos].u = here[0]; if (u != null) { const r = N.url(String(u), document.baseURI); if (!r || r[1] !== here[1] || r[4] !== here[4]) throw new DOMException("The address " + u + " belongs to another site", "SecurityError"); here = r; } if (add) { past.length = ++pos; past.push(null); } past[pos] = { s, u: here[0] }; N.moved(here[0], add); };
class History { get length() { return past.length; } get state() { return past[pos].s; } pushState(s, _, u) { step(G.structuredClone(s), u, true); } replaceState(s, _, u) { step(G.structuredClone(s), u, false); } back() { this.go(-1); } forward() { this.go(1); } go(d) { if (d) N.travel(d); else location.reload(); } } def(G, "History", History); G.history = new History(); G.history.scrollRestoration = "auto";
// Saved values live in a Map here, and every change also goes to the browser, which keeps them
const stores = new WeakMap(), full = 5 << 20;
const kept = (t) => { let m = stores.get(t); if (!m.map) { m.map = new Map(); m.size = 0; const a = N.items(m.session); for (let i = 0; i < a.length; i += 2) { m.map.set(a[i], a[i + 1]); m.size += a[i].length + a[i + 1].length; } } return m; };
const keep = (t, k, v) => { const m = kept(t), old = m.map.get(k); if (old === v) return; const size = m.size + v.length + (old === undefined ? k.length : -old.length); if (size > full) throw new DOMException("There is no room left for " + JSON.stringify(k), "QuotaExceededError"); m.size = size; m.map.set(k, v); N.store(m.session, k, v); };
const forget = (t, k) => { const m = kept(t), old = m.map.get(k); if (old === undefined) return; m.size -= k.length + old.length; m.map.delete(k); N.store(m.session, k, null); };
class Storage { getItem(k) { const v = kept(this).map.get(String(k)); return v === undefined ? null : v; } setItem(k, v) { keep(this, String(k), String(v)); } removeItem(k) { forget(this, String(k)); } clear() { const m = kept(this); if (m.map.size) { m.map.clear(); m.size = 0; N.store(m.session, null, null); } } key(i) { const k = [...kept(this).map.keys()][i]; return k === undefined ? null : k; } get length() { return kept(this).map.size; } } def(G, "Storage", Storage);
const storage = (session) => { const p = new Proxy(Object.create(Storage.prototype), {
  get: (t, k) => typeof k === "symbol" || k in t ? Reflect.get(t, k, p) : kept(p).map.get(k), set: (t, k, v) => { if (typeof k === "symbol") return Reflect.set(t, k, v); keep(p, k, String(v)); return true; },
  deleteProperty: (t, k) => { if (typeof k === "symbol") delete t[k]; else forget(p, k); return true; }, has: (t, k) => k in t || kept(p).map.has(k), ownKeys: () => [...kept(p).map.keys()],
  defineProperty: (t, k, d) => { keep(p, String(k), String(d.value)); return true; }, getOwnPropertyDescriptor: (t, k) => { const v = typeof k === "string" ? kept(p).map.get(k) : undefined; return v === undefined ? undefined : { value: v, writable: true, enumerable: true, configurable: true }; } }); stores.set(p, { session, map: null, size: 0 }); return p; };
G.localStorage = storage(false); G.sessionStorage = storage(true);
G.StorageEvent = class StorageEvent extends Event { constructor(t, o = {}) { super(t, o); this.key = o.key ?? null; this.oldValue = o.oldValue ?? null; this.newValue = o.newValue ?? null; this.url = o.url || ""; this.storageArea = o.storageArea || null; } }; def(G, "StorageEvent", G.StorageEvent);
class Navigator {} def(G, "Navigator", Navigator); G.navigator = Object.assign(new Navigator(), { userAgent: N.agent, appName: "Netscape", appVersion: N.agent.slice(8), appCodeName: "Mozilla", product: "Gecko", vendor: "", platform: "MacIntel", language: "en-US", languages: ["en-US", "en"], onLine: true, cookieEnabled: true, hardwareConcurrency: 4, maxTouchPoints: 0, doNotTrack: null, webdriver: false, plugins: [], mimeTypes: [], sendBeacon: () => true, clipboard: { writeText: (t) => { N.copy(String(t)); return Promise.resolve(); }, readText: () => Promise.resolve("") }, permissions: { query: () => Promise.resolve({ state: "denied", addEventListener() {} }) }, mediaCapabilities: { decodingInfo: () => Promise.resolve({ supported: true, smooth: true, powerEfficient: true }), encodingInfo: () => Promise.resolve({ supported: true, smooth: true, powerEfficient: true }) }, connection: { effectiveType: "4g", rtt: 50, downlink: 10, saveData: false, addEventListener() {}, removeEventListener() {} }, storage: { estimate: () => Promise.resolve({ usage: 0, quota: 1073741824 }), persisted: () => Promise.resolve(false), persist: () => Promise.resolve(false) }, mediaSession: { metadata: null, playbackState: "none", setActionHandler() {}, setPositionState() {} }, javaEnabled: () => false, vibrate: () => false });
const t0 = N.now(), t0Origin = Date.now() - t0, perfEntries = [];
class PerformanceEntry { constructor(n, t, s, d) { this.name = String(n); this.entryType = t; this.startTime = s; this.duration = d; } toJSON() { const o = {}; for (const k of Object.keys(this)) if (typeof this[k] !== "function") o[k] = this[k]; return o; } }
class PerformanceMark extends PerformanceEntry { constructor(n, o = {}) { super(n, "mark", o && o.startTime !== undefined ? +o.startTime : N.now(), 0); this.detail = o && o.detail !== undefined ? o.detail : null; } }
class PerformanceMeasure extends PerformanceEntry { constructor(n, s = 0, d = 0, det = null) { super(n, "measure", s, d); this.detail = det; } }
class PerformanceNavigationTiming extends PerformanceEntry {
  constructor() {
    super(location.href, "navigation", 0, N.now());
    Object.assign(this, { initiatorType: "navigation", type: "navigate", redirectCount: 0, unloadEventStart: 0, unloadEventEnd: 0, workerStart: 0, fetchStart: 0, domainLookupStart: 0, domainLookupEnd: 0, connectStart: 0, connectEnd: 0, secureConnectionStart: 0, requestStart: 1, responseStart: 2, responseEnd: 3, domInteractive: 4, domContentLoadedEventStart: 4, domContentLoadedEventEnd: 4, domComplete: 5, loadEventStart: 5, loadEventEnd: 5, transferSize: 0, encodedBodySize: 0, decodedBodySize: 0, serverTiming: [] });
  }
}
const markAt = (p, k, fb) => { if (k == null) return fb; if (typeof k === "number") return k; k = String(k); for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === "mark" && perfEntries[i].name === k) return perfEntries[i].startTime; return k in p.timing ? p.timing[k] - t0Origin : fb; };
class Performance extends EventTarget {
  constructor() { super(); this.timeOrigin = t0Origin; }
  now() { return N.now(); }
  get timing() { const o = t0Origin; return { navigationStart: o, unloadEventStart: 0, unloadEventEnd: 0, redirectStart: 0, redirectEnd: 0, fetchStart: o, domainLookupStart: o, domainLookupEnd: o, connectStart: o, connectEnd: o, secureConnectionStart: o, requestStart: o + 1, responseStart: o + 2, responseEnd: o + 3, domLoading: o + 3, domInteractive: o + 4, domContentLoadedEventStart: o + 4, domContentLoadedEventEnd: o + 4, domComplete: o + 5, loadEventStart: o + 5, loadEventEnd: o + 5 }; }
  get navigation() { return { type: 0, redirectCount: 0, TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 }; }
  mark(n, o) { const m = new PerformanceMark(n, o); perfEntries.push(m); if (perfEntries.length > 250) perfEntries.shift(); return m; }
  measure(n, a, b) {
    let s = 0, e = N.now(), det = null;
    if (a && typeof a === "object") { s = a.start !== undefined ? markAt(this, a.start, 0) : 0; e = a.end !== undefined ? markAt(this, a.end, e) : a.duration !== undefined ? s + (+a.duration || 0) : e; det = a.detail !== undefined ? a.detail : null; }
    else { s = markAt(this, a, 0); e = markAt(this, b, e); }
    const m = new PerformanceMeasure(n, s, e - s, det); perfEntries.push(m); if (perfEntries.length > 250) perfEntries.shift(); return m;
  }
  clearMarks(n) { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === "mark" && (n === undefined || perfEntries[i].name === String(n))) perfEntries.splice(i, 1); }
  clearMeasures(n) { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === "measure" && (n === undefined || perfEntries[i].name === String(n))) perfEntries.splice(i, 1); }
  clearResourceTimings() {} setResourceTimingBufferSize() {}
  getEntries() { return (N.work ? [] : [new PerformanceNavigationTiming()]).concat(perfEntries); }
  getEntriesByType(t) { t = String(t); return t === "navigation" && !N.work ? [new PerformanceNavigationTiming()] : perfEntries.filter((x) => x.entryType === t); }
  getEntriesByName(n, t) { n = String(n); const l = t === undefined ? this.getEntries() : this.getEntriesByType(t); return l.filter((x) => x.name === n); }
  toJSON() { return { timeOrigin: this.timeOrigin, timing: this.timing, navigation: this.navigation }; }
}
on(Performance.prototype, "resourcetimingbufferfull");
for (const [k, v] of Object.entries({ Performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceNavigationTiming })) def(G, k, v);
G.performance = new Performance();
const show = (v, d = 0, seen = []) => { if (typeof v === "string") return d ? JSON.stringify(v) : v; if (typeof v === "function") return "[Function: " + (v.name || "anonymous") + "]"; if (typeof v !== "object" || v === null) return typeof v === "bigint" ? v + "n" : String(v); if (v instanceof Error) return (v.name || "Error") + ": " + v.message + (v.stack ? "\n" + v.stack : ""); if (v._k === 1) return v.cloneNode(false).outerHTML; if (v._k) return v.nodeName; if (seen.includes(v)) return "[Circular]"; if (d > 2) return Array.isArray(v) ? "[Array]" : "[Object]"; const s = [...seen, v]; if (Array.isArray(v)) return "[ " + v.slice(0, 100).map((x) => show(x, d + 1, s)).join(", ") + (v.length > 100 ? ", …" : "") + " ]"; if (v instanceof Map) return "Map(" + v.size + ") { " + [...v].map(([a, b]) => show(a, d + 1, s) + " => " + show(b, d + 1, s)).join(", ") + " }"; if (v instanceof Set) return "Set(" + v.size + ") { " + [...v].map((x) => show(x, d + 1, s)).join(", ") + " }"; if (v instanceof Date || v instanceof RegExp) return String(v); const k = Object.keys(v), c = v.constructor && v.constructor !== Object ? v.constructor.name + " " : ""; return k.length ? c + "{ " + k.map((x) => x + ": " + show(v[x], d + 1, s)).join(", ") + " }" : c + "{}"; };
const say = (l) => (...a) => { if (typeof a[0] === "string" && /%[sdifoOc]/.test(a[0])) { let i = 1; const h = a[0].replace(/%([sdifoOc%])/g, (m, c) => c === "%" ? "%" : i >= a.length ? m : c === "c" ? (i++, "") : c === "d" || c === "i" ? String(parseInt(a[i++])) : show(a[i++], c === "s" ? 0 : 1)); a = [h, ...a.slice(i)]; } N.log(l, a.map((x) => show(x)).join(" ")); }; const counts = {}, times = {};
def(G, "console", { log: say(0), info: say(0), debug: say(0), warn: say(1), error: say(2), trace: say(0), dir: say(0), table: say(0), group: say(0), groupCollapsed: say(0), groupEnd() {}, assert(c, ...a) { if (!c) say(2)("Assertion failed:", ...a); }, count(l = "default") { say(0)(l + ": " + (counts[l] = (counts[l] || 0) + 1)); }, countReset(l = "default") { counts[l] = 0; }, time(l = "default") { times[l] = N.now(); }, timeEnd(l = "default") { say(0)(l + ": " + (N.now() - times[l]).toFixed(2) + "ms"); }, timeLog(l = "default") { say(0)(l + ": " + (N.now() - times[l]).toFixed(2) + "ms"); }, clear() {} });
const WIN_EXTRAS = "beforeunload hashchange message messageerror offline online pagehide pageshow popstate storage unhandledrejection rejectionhandled unload".split(" ");
class Window extends EventTarget {}
def(G, "Window", Window); onProps(Window.prototype); on(Window.prototype, ...WIN_EXTRAS);
try { Object.setPrototypeOf(G, Window.prototype); } catch (_) {}
G.window = G.self = G.top = G.parent = G.frames = G; G.document = document; G.closed = false; G.name = ""; G.length = 0; G.opener = null; G.frameElement = null; G.isSecureContext = true; G.crossOriginIsolated = false; G.origin = "null"; G.screenX = G.screenY = 0; G.event = undefined;
for (const e of EVENTS.concat(WIN_EXTRAS)) if (!Object.hasOwn(G, "on" + e)) G["on" + e] = null;
const vp = () => { N.view(box); return box; }; for (const [k, i] of [["innerWidth", 0], ["innerHeight", 1], ["outerWidth", 0], ["outerHeight", 1], ["devicePixelRatio", 2], ["scrollX", 3], ["scrollY", 4], ["pageXOffset", 3], ["pageYOffset", 4]]) Object.defineProperty(G, k, { get: () => vp()[i], set(v) { Object.defineProperty(G, k, { value: v, writable: true, configurable: true }); }, configurable: true, enumerable: true });
class VisualViewport extends EventTarget {
  get width() { return G.innerWidth; } get height() { return G.innerHeight; }
  get offsetLeft() { return 0; } get offsetTop() { return 0; }
  get pageLeft() { return G.scrollX; } get pageTop() { return G.scrollY; }
  get scale() { return 1; }
}
on(VisualViewport.prototype, "resize", "scroll", "scrollend"); def(G, "VisualViewport", VisualViewport); G.visualViewport = new VisualViewport();
G.screen = { get width() { return G.innerWidth; }, get height() { return G.innerHeight; }, get availWidth() { return G.innerWidth; }, get availHeight() { return G.innerHeight; }, colorDepth: 24, pixelDepth: 24, orientation: { type: "landscape-primary", angle: 0, addEventListener() {} } };
G.scrollTo = G.scroll = (x, y) => { if (typeof x === "object") { y = x.top; x = x.left; } flush(); N.scroll(0, x === undefined ? NaN : +x, y === undefined ? NaN : +y); }; G.scrollBy = (x, y) => { if (typeof x === "object") { y = x.top || 0; x = x.left || 0; } G.scrollTo(G.scrollX + x, G.scrollY + y); };
const remoteWins = new Map(), remoteSet = new WeakSet(), namedWins = new Map();
const remoteWin = (id) => {
  let w = remoteWins.get(id);
  if (!w) {
    let shut = false;
    w = {
      length: 0, opener: null, parent: null, top: null,
      get closed() { return shut; },
      get window() { return w; }, get self() { return w; }, get frames() { return w; },
      focus() {}, blur() {},
      close() { if (!shut) { shut = true; N.winClose(id); } },
      postMessage(d, to, t) {
        if (!arguments.length) throw new TypeError("postMessage: 1 argument required");
        const o = to !== null && typeof to === "object" ? to : { targetOrigin: to, transfer: t };
        let want = o.targetOrigin === undefined ? "/" : String(o.targetOrigin);
        if (want === "/") want = here[10];
        else if (want !== "*") { const r = N.url(want, ""); if (!r) throw new DOMException("Not an origin: " + want, "SyntaxError"); want = r[10]; }
        const m = mails(), after = [], p = m.packCross(d, m.listOf(o), after);
        if (!shut) { N.winPost(id, want, p.ports, JSON.stringify(p.tree), p.parts); for (const f of after) f(); }
      },
    };
    w.top = w.parent = w;
    Object.defineProperty(w, "_setClosed", { value(v) { shut = v; } });
    Object.defineProperty(w, "_id", { value: id });
    remoteSet.add(w);
    remoteWins.set(id, w);
  }
  return w;
};
G.getComputedStyle = (e) => new ComputedStyle(e); G.getSelection = () => document.getSelection(); G.alert = say(0); G.confirm = () => false; G.prompt = () => null; G.print = G.focus = G.blur = G.stop = () => {};
G.close = () => { G.closed = true; N.close(); };
G.open = (u, t, f) => {
  t = t === undefined ? "" : String(t);
  if (/^_(self|top|parent)$/i.test(t)) { if (u) go(resolve(u), 0); return G; }
  if (f !== undefined && /(?:^|[,\s])noopener(?:$|[=,\s])/i.test(String(f))) { N.navigate(u ? resolve(u) : "about:blank", null, 1); return null; }
  const key = t && t.toLowerCase() !== "_blank" ? t : "";
  let w = key && namedWins.get(key);
  if (!w || w.closed) { w = remoteWin(mails().randId()); w.opener = G; if (key) namedWins.set(key, w); }
  N.navigate(u ? resolve(u) : "about:blank", null, 1, w._id, key);
  return w;
};
G.postMessage = function postMessage(d, to, t) { if (!arguments.length) throw new TypeError("postMessage: 1 argument required"); const o = to !== null && typeof to === "object" ? to : { targetOrigin: to, transfer: t }; let want = o.targetOrigin === undefined ? "/" : String(o.targetOrigin); if (want !== "*" && want !== "/") { const r = N.url(want, ""); if (!r) throw new DOMException("Not an origin: " + want, "SyntaxError"); want = r[10]; } const m = mails(), p = m.pack(d, m.listOf(o)); if (want === "*" || want === "/" || want === here[10]) channelQueue.push([G, p, { source: G, origin: here[10] }]); };
const mediaLists = []; G.matchMedia = (q) => { const m = new EventTarget(); m.media = String(q); m.matches = N.media(m.media); m.onchange = null; m.addListener = (f) => m.addEventListener("change", f); m.removeListener = (f) => m.removeEventListener("change", f); mediaLists.push(new WeakRef(m)); return m; };
G.Image = function (w, h) { const i = make("img", 1); if (w !== undefined) i.width = w; if (h !== undefined) i.height = h; return i; }; G.Option = function (t, v, d, s) { const o = make("option", 1); if (t !== undefined) o.textContent = t; if (v !== undefined) o.value = v; if (s) o.selected = true; return o; }; G.Audio = function (s) { const a = make("audio", 1); if (s) a.src = s; return a; };

// ---- bytes, blobs, and requests
const b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
def(G, "btoa", (s) => { s = String(s); let o = ""; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); if (a > 255 || b > 255 || c > 255) throw new DOMException("Character out of range", "InvalidCharacterError"); o += b64[a >> 2] + b64[(a & 3) << 4 | b >> 4] + (i + 1 < s.length ? b64[(b & 15) << 2 | c >> 6] : "=") + (i + 2 < s.length ? b64[c & 63] : "="); } return o; });
def(G, "atob", (s) => { s = String(s).replace(/[\s=]/g, ""); let o = "", b = 0, n = 0; for (const c of s) { const v = b64.indexOf(c); if (v < 0) throw new DOMException("Bad base64", "InvalidCharacterError"); b = b << 6 | v; n += 6; if (n >= 8) { n -= 8; o += String.fromCharCode(b >> n & 255); } } return o; });
class TextEncoder { get encoding() { return "utf-8"; } encode(s = "") { return N.utf8(String(s)); } encodeInto(s, d) { const b = N.utf8(String(s)); let n = b.length, read = s.length; if (n > d.length) { n = d.length; while (n > 0 && (b[n] & 192) === 128) n--; read = N.fromUtf8(b.slice(0, n)).length; } d.set(b.subarray(0, n)); return { read, written: n }; } }
class TextDecoder {
  constructor(l = "utf-8", o) { this.encoding = String(l).trim().toLowerCase(); if (this.encoding === "utf8") this.encoding = "utf-8"; this.fatal = !!(o && o.fatal); this.ignoreBOM = !!(o && o.ignoreBOM); this._rest = null; this._begun = false; }
  decode(b, o) {
    let u = b === undefined ? new Uint8Array(0) : b instanceof ArrayBuffer ? new Uint8Array(b) : new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    if (this._rest) { const j = new Uint8Array(this._rest.length + u.length); j.set(this._rest); j.set(u, this._rest.length); u = j; this._rest = null; }
    const stream = !!(o && o.stream);
    if (stream && this.encoding === "utf-8") { // keep a character that is not complete yet
      let i = u.length - 1, k = 0; while (i >= 0 && k < 3 && (u[i] & 192) === 128) { i--; k++; }
      if (i >= 0 && u[i] >= 192 && k + 1 < (u[i] >= 240 ? 4 : u[i] >= 224 ? 3 : 2)) { this._rest = u.slice(i); u = u.subarray(0, i); }
    }
    let s = N.decode(u, this.encoding, this.fatal);
    if (s === null) throw new TypeError("The data is not valid " + this.encoding);
    if (!this._begun && !this.ignoreBOM && s.charCodeAt(0) === 0xfeff) s = s.slice(1);
    this._begun = stream && (this._begun || s !== ""); return s;
  }
}
def(G, "TextEncoder", TextEncoder); def(G, "TextDecoder", TextDecoder);
const bytesOf = (p) => { if (typeof p === "string") return N.utf8(p); if (p instanceof Blob) return p._b; if (p instanceof ArrayBuffer) return new Uint8Array(p); if (ArrayBuffer.isView(p)) return new Uint8Array(p.buffer, p.byteOffset, p.byteLength); return N.utf8(String(p)); };
const joined = (l) => { let n = 0; for (const b of l) n += b.length; const u = new Uint8Array(n); n = 0; for (const b of l) { u.set(b, n); n += b.length; } return u; };
const streamOf = (take) => new G.ReadableStream({ pull(c) { return take().then((b) => { if (b.length) c.enqueue(b.slice()); c.close(); }); } }, { highWaterMark: 0 });
class Blob {
  constructor(p, o) {
    if (p !== undefined && (p === null || typeof p !== "object" || typeof p[Symbol.iterator] !== "function")) throw new TypeError("The parts are not a list");
    if (o !== undefined && o !== null && typeof o !== "object" && typeof o !== "function") throw new TypeError("The options are not an object"); const ends = o && o.endings; if (ends !== undefined && ends !== null && ends !== "native" && ends !== "transparent") throw new TypeError("Not a kind of line end");
    const type = o && o.type !== undefined ? String(o.type) : ""; this._b = p === undefined ? new Uint8Array(0) : joined([...p].map((x) => bytesOf(ends === "native" && !(x instanceof Blob || x instanceof ArrayBuffer || ArrayBuffer.isView(x)) ? String(x).replace(/\r\n?/g, "\n") : x))); this._ty = /[^\x20-\x7e]/.test(type) ? "" : type.toLowerCase();
  }
  get size() { return this._b.length; } get type() { return this._ty; } text() { return Promise.resolve(N.fromUtf8(this._b).replace(/^\ufeff/, "")); } arrayBuffer() { return Promise.resolve(this._b.slice().buffer); } bytes() { return Promise.resolve(this._b.slice()); } stream() { return streamOf(() => Promise.resolve(this._b)); }
  slice(a, b, t) { const c = new Blob([], { type: t }); c._b = this._b.slice(a, b); return c; }
} def(G, "Blob", Blob);
def(G, "File", class File extends Blob { constructor(p, n, o) { if (arguments.length < 2) throw new TypeError("A file needs its parts and a name"); super(p, o); this.name = String(n); this.lastModified = o && o.lastModified !== undefined ? Math.trunc(+o.lastModified) || 0 : Date.now(); } get webkitRelativePath() { return ""; } });
class FileReader extends EventTarget {
  constructor() { super(); this.readyState = 0; this.result = null; this.error = null; this._turn = 0; }
  readAsText(b, as) { this._go(b, () => { const m = as || /charset=([^;]+)/i.exec(b.type)?.[1]; let s = null; try { s = new TextDecoder(m || "utf-8").decode(b._b); } catch (_) {} return s === null ? N.fromUtf8(b._b) : s; }); } readAsArrayBuffer(b) { this._go(b, () => b._b.slice().buffer); } readAsBinaryString(b) { this._go(b, () => latin(b._b)); } readAsDataURL(b) { this._go(b, () => "data:" + (b.type || "application/octet-stream") + ";base64," + G.btoa(latin(b._b))); }
  _go(b, f) { if (!(b instanceof Blob)) throw new TypeError("Not a Blob"); if (this.readyState === 1) throw new DOMException("Another file is being read", "InvalidStateError"); this.readyState = 1; this.result = this.error = null; const turn = ++this._turn, say = (t) => fire(this, new G.ProgressEvent(t, { lengthComputable: true, loaded: t === "loadstart" ? 0 : b.size, total: b.size }));
    timer(() => { if (turn !== this._turn) return; say("loadstart"); timer(() => { if (turn !== this._turn) return; if (b.size) say("progress"); this.result = f(); this.readyState = 2; say("load"); if (this.readyState === 2) say("loadend"); }, 0, [], false); }, 0, [], false); }
  abort() { if (this.readyState !== 1) { this.result = null; return; } this._turn++; this.readyState = 2; this.result = null; this.error = new DOMException("Reading was stopped", "AbortError"); fire(this, new G.ProgressEvent("abort")); if (this.readyState === 2) fire(this, new G.ProgressEvent("loadend")); }
} on(FileReader.prototype, "loadstart", "progress", "load", "abort", "error", "loadend"); for (const [i, k] of ["EMPTY", "LOADING", "DONE"].entries()) FileReader[k] = FileReader.prototype[k] = i; def(G, "FileReader", FileReader);
const latin = (b) => { let s = ""; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192)); return s; }, unlatin = (s) => { const b = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) b[i] = s.charCodeAt(i); return b; };
// What is pasted or dragged
class DataTransfer {
  constructor() { this._d = new Map(); this._f = []; this.dropEffect = "none"; this.effectAllowed = "none"; }
  _k(t) { t = String(t).toLowerCase(); return t === "text" ? "text/plain" : t === "url" ? "text/uri-list" : t; }
  getData(t) { return this._d.get(this._k(t)) || ""; } setData(t, v) { this._d.set(this._k(t), String(v)); } clearData(t) { if (t === undefined) this._d.clear(); else this._d.delete(this._k(t)); } setDragImage() {}
  get types() { return Object.freeze([...this._d.keys(), ...(this._f.length ? ["Files"] : [])]); } get files() { return Object.assign(list(this._f.slice()), { item(i) { return this[i] || null; } }); }
  get items() { const t = this, l = [...[...this._d].map(([type, v]) => ({ kind: "string", type, getAsString(f) { if (f) timer(f, 0, [v], false); }, getAsFile: () => null })), ...this._f.map((f) => ({ kind: "file", type: f.type, getAsString() {}, getAsFile: () => f }))]; return Object.assign(l, { add(v, type) { if (v instanceof Blob) t._f.push(v); else t.setData(type, v); return t.items[t.items.length - 1]; }, remove(i) { const x = l[i]; if (!x) return; if (x.kind === "string") t._d.delete(x.type); else t._f.splice(i - t._d.size, 1); }, clear() { t._d.clear(); t._f.length = 0; } }); }
} def(G, "DataTransfer", DataTransfer);
class FormData { constructor(f) { this._l2 = []; if (f) for (const e of f.elements) { if (!e.name || e.disabled || e._t === "button" || e._t === "fieldset" || /^(submit|button|reset|image|file)$/.test(e.type) || /^(checkbox|radio)$/.test(e.type) && !e.checked) continue; this._l2.push([e.name, e.value]); } } append(k, v) { this._l2.push([k, v instanceof Blob ? v : String(v)]); } } for (const k of ["delete", "get", "getAll", "has", "set", "forEach", "entries", "keys", "values", Symbol.iterator]) def(FormData.prototype, k, URLSearchParams.prototype[k]); def(FormData.prototype, "_w2", () => {}); def(G, "FormData", FormData);
const TOKEN = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/, headerName = (k) => { k = String(k); if (!TOKEN.test(k)) throw new TypeError("Not the name of a header: " + k); return k.toLowerCase(); }, headerValue = (v) => { v = String(v).replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, ""); if (/[\0\r\n]|[^\0-\xff]/.test(v)) throw new TypeError("Not a value for a header"); return v; };
const FORBIDDEN = /^(accept-charset|accept-encoding|access-control-request-(headers|method|private-network)|connection|content-length|cookie2?|date|dnt|expect|host|keep-alive|origin|referer|set-cookie|te|trailer|transfer-encoding|upgrade|via|proxy-.*|sec-.*)$/;
class Headers {
  constructor(i) { this._m2 = new Map(); this._guard = 0; if (i !== undefined) this._fill(i); }
  _fill(i) { if (i === null || typeof i !== "object" && typeof i !== "function") throw new TypeError("Not a list of headers"); if (typeof i[Symbol.iterator] === "function") for (const p of i) { const l = [...p]; if (l.length !== 2) throw new TypeError("A header is a name and a value"); this.append(l[0], l[1]); } else for (const k of Reflect.ownKeys(i)) { const d = Reflect.getOwnPropertyDescriptor(i, k); if (d && d.enumerable) { if (typeof k === "symbol") throw new TypeError("A symbol cannot be the name of a header"); this.append(k, i[k]); } } }
  _no(k) { if (this._guard === 2) throw new TypeError("These headers cannot be changed"); return this._guard === 1 && FORBIDDEN.test(k); }
  append(k, v) { need2(arguments, 2); k = headerName(k); v = headerValue(v); if (this._no(k)) return; if (k === "set-cookie") { (this._sc || (this._sc = [])).push(v); return; } const o = this._m2.get(k); this._m2.set(k, o === undefined ? v : o + (k === "cookie" ? "; " : ", ") + v); } set(k, v) { need2(arguments, 2); k = headerName(k); v = headerValue(v); if (this._no(k)) return; if (k === "set-cookie") this._sc = [v]; else this._m2.set(k, v); }
  get(k) { need2(arguments, 1); k = headerName(k); if (k === "set-cookie") return this._sc && this._sc.length ? this._sc.join(", ") : null; const v = this._m2.get(k); return v === undefined ? null : v; } has(k) { need2(arguments, 1); return this.get(k) !== null; } delete(k) { need2(arguments, 1); k = headerName(k); if (this._no(k)) return; if (k === "set-cookie") this._sc = []; else this._m2.delete(k); } getSetCookie() { return (this._sc || []).slice(); }
  forEach(f, t) { need2(arguments, 1); if (typeof f !== "function") throw new TypeError("Not a function"); for (const [k, v] of this) f.call(t, v, k, this); }
  _all() { return [...this._m2, ...(this._sc || []).map((v) => ["set-cookie", v])].sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); }
  *entries() { for (let i = 0; ; i++) { const l = this._all(); if (i >= l.length) return; yield l[i]; } } *keys() { for (const e of this.entries()) yield e[0]; } *values() { for (const e of this.entries()) yield e[1]; } [Symbol.iterator]() { return this.entries(); }
} def(G, "Headers", Headers); const need2 = (a, n) => { if (a.length < n) throw new TypeError("Too few arguments"); };
const formOf = (b, type) => {
  const f = new FormData(); if (/^application\/x-www-form-urlencoded\s*(;|$)/i.test(type)) { for (const [k, v] of new URLSearchParams(N.fromUtf8(b))) f.append(k, v); return f; }
  const m = /^multipart\/form-data\s*;.*boundary=(?:"([^"]+)"|([^;\s]+))/i.exec(type); if (!m) throw new TypeError("The body is not a form"); const text = latin(b), cut = "--" + (m[1] || m[2]); let i = text.indexOf(cut); if (i < 0) throw new TypeError("The form has no parts");
  for (;;) { i += cut.length; if (text.startsWith("--", i)) return f; if (!text.startsWith("\r\n", i)) throw new TypeError("The form is broken"); const h = text.indexOf("\r\n\r\n", i), end = text.indexOf("\r\n" + cut, i); if (h < 0 || end < 0) throw new TypeError("The form is broken"); const head = N.fromUtf8(unlatin(text.slice(i + 2, h))), part = (n) => { const x = new RegExp("[;\\s]" + n + '="([^"]*)"', "i").exec(head); return x ? x[1].replace(/%22/g, '"').replace(/%0D/gi, "\r").replace(/%0A/gi, "\n") : null; }, name = part("name"), file = part("filename"), kind = /^content-type:\s*(.*)$/im.exec(head); if (name === null) throw new TypeError("A part of the form has no name");
    const body = end > h + 4 ? b.slice(h + 4, end) : new Uint8Array(0); if (file !== null) f.append(name, new G.File([body], file, { type: kind ? kind[1].trim() : "text/plain" })); else f.append(name, N.fromUtf8(body)); i = end + 2; }
};
const bodyMixin = {
  get bodyUsed() { return !!this._used || !!(this._stream && this._stream._disturbed); }, get body() { if (this._stream) return this._stream; if (!this._b2) return null; if (this._used) return this._stream = streamOf(() => Promise.resolve(new Uint8Array(0))); return this._stream = this._own = streamOf(() => { this._used = true; return Promise.resolve(this._b2); }); },
  _take() {
    if (this._used || this._stream && this._stream.locked) return Promise.reject(new TypeError("The body was read already")); if (this._stop && this._stop.aborted) return Promise.reject(this._stop.reason); if (!this._b2 && !this._stream) return Promise.resolve(new Uint8Array(0)); this._used = true; if (this._b2) return Promise.resolve(this._b2);
    const r = this._stream.getReader(), p = []; return (async () => { for (;;) { const { value, done } = await r.read(); if (done) return joined(p); if (!(value instanceof Uint8Array)) throw new TypeError("The stream gives something other than bytes"); p.push(value); } })();
  },
  text() { return this._take().then((b) => N.fromUtf8(b).replace(/^\ufeff/, "")); }, json() { return this.text().then(JSON.parse); }, arrayBuffer() { return this._take().then((b) => b.slice().buffer); }, bytes() { return this._take().then((b) => b.slice()); }, blob() { return this._take().then((b) => new Blob([b], { type: this.headers.get("content-type") || "" })); }, formData() { return this._take().then((b) => formOf(b, this.headers.get("content-type") || "")); },
};
const setBody = (t, b) => {
  if (b == null) return; const kind = (s) => { if (!t.headers.has("content-type")) t.headers.set("content-type", s); };
  if (b instanceof G.ReadableStream || typeof b.getReader === "function") { if (b.locked) throw new TypeError("The stream is being read"); t._stream = b; return; }
  if (b instanceof URLSearchParams) { kind("application/x-www-form-urlencoded;charset=UTF-8"); b = b.toString(); }
  else if (b instanceof FormData) { const s = "----vein" + G.crypto.randomUUID().replace(/-/g, ""), quote = (x) => x.replace(/\r\n?|\n/g, "%0D%0A").replace(/"/g, "%22"), p = []; for (const [k, v] of b._l2) p.push("--" + s + '\r\nContent-Disposition: form-data; name="' + quote(k) + '"' + (v instanceof Blob ? '; filename="' + quote(v.name === undefined ? "blob" : v.name) + '"\r\nContent-Type: ' + (v.type || "application/octet-stream") : "") + "\r\n\r\n", v instanceof Blob ? v : v.replace(/\r\n?|\n/g, "\r\n"), "\r\n"); p.push("--" + s + "--\r\n"); kind("multipart/form-data; boundary=" + s); b = new Blob(p); }
  else if (b instanceof Blob) { if (b.type) kind(b.type); } else if (!(b instanceof ArrayBuffer) && !ArrayBuffer.isView(b)) { b = String(b); kind("text/plain;charset=UTF-8"); }
  t._b2 = b instanceof ArrayBuffer || ArrayBuffer.isView(b) ? bytesOf(b).slice() : bytesOf(b);
};
const twin = (from, to) => { if (from.bodyUsed || from._stream && from._stream.locked) throw new TypeError("The body was read already"); if (from._b2) to._b2 = from._b2; else if (from._stream) { const [a, b] = from._stream.tee(); from._stream = a; to._stream = b; } return to; };
const method = (m) => { m = String(m); if (!TOKEN.test(m) || /^(connect|trace|track)$/i.test(m)) throw new TypeError("Not a method a page may use: " + m); return /^(delete|get|head|options|post|put)$/i.test(m) ? m.toUpperCase() : m; };
const oneOf = (v, all, old) => { if (v === undefined) return old; v = String(v); if (!all.includes(v)) throw new TypeError("Not a value for this option: " + v); return v; };
class Request {
  constructor(u, o) {
    need2(arguments, 1); const r = u instanceof Request ? u : null; o = o || {}; if (r) this.url = r.url; else { const p = N.url(String(u), document.baseURI); if (!p) throw new TypeError("Not an address: " + u); if (p[2] || p[3]) throw new TypeError("An address for a request has no password"); this.url = p[0]; }
    this.method = o.method !== undefined ? method(o.method) : r ? r.method : "GET"; this.mode = oneOf(o.mode, ["cors", "no-cors", "same-origin"], r ? r.mode : "cors"); this.credentials = oneOf(o.credentials, ["omit", "same-origin", "include"], r ? r.credentials : "same-origin"); this.cache = oneOf(o.cache, ["default", "no-store", "reload", "no-cache", "force-cache", "only-if-cached"], r ? r.cache : "default"); this.redirect = oneOf(o.redirect, ["follow", "error", "manual"], r ? r.redirect : "follow"); if (this.cache === "only-if-cached" && this.mode !== "same-origin") throw new TypeError("only-if-cached needs the mode same-origin"); if (o.window !== undefined && o.window !== null) throw new TypeError("window can only be null");
    this.referrer = o.referrer !== undefined ? o.referrer === "" ? "" : resolve(o.referrer) : r ? r.referrer : "about:client"; this.referrerPolicy = oneOf(o.referrerPolicy, ["", "no-referrer", "no-referrer-when-downgrade", "same-origin", "origin", "strict-origin", "origin-when-cross-origin", "strict-origin-when-cross-origin", "unsafe-url"], r ? r.referrerPolicy : ""); this.integrity = o.integrity !== undefined ? String(o.integrity) : r ? r.integrity : ""; this.keepalive = o.keepalive !== undefined ? !!o.keepalive : r ? r.keepalive : false; this.destination = ""; this.isReloadNavigation = this.isHistoryNavigation = false; this.duplex = "half";
    if (o.signal !== undefined && o.signal !== null && !(o.signal instanceof AbortSignal)) throw new TypeError("Not a signal"); const from = o.signal !== undefined ? o.signal : r ? r.signal : null; this.signal = from ? AbortSignal.any([from]) : new AbortSignal();
    this.headers = new Headers(); this.headers._guard = 1; const h = o.headers !== undefined ? o.headers : r ? r.headers : undefined; if (h !== undefined) this.headers._fill(h);
    if (o.body != null) { if (this.method === "GET" || this.method === "HEAD") throw new TypeError("A " + this.method + " request has no body"); if (typeof o.body.getReader === "function" && o.duplex !== "half") throw new TypeError("A stream as the body needs duplex: \"half\""); setBody(this, o.body); }
    else if (r && (r._b2 || r._stream)) { if (r.bodyUsed || r._stream && r._stream.locked) throw new TypeError("The body was read already"); this._b2 = r._b2; if (!r._b2) this._stream = r._stream; r._used = true; }
  }
  clone() { if (this.bodyUsed || this._stream && this._stream.locked) throw new TypeError("The body was read already"); const b2 = this._b2, st = this._stream; this._b2 = this._stream = undefined; let q; try { q = new Request(this); } finally { this._b2 = b2; this._stream = st; } return twin(this, q); }
}
class Response {
  constructor(b, o) { o = o || {}; const st = o.status === undefined ? 200 : +o.status & 65535; if (st < 200 || st > 599) throw new RangeError("Not a status: " + o.status); const text = o.statusText === undefined ? "" : String(o.statusText); if (/[\r\n\0]|[^\0-\xff]/.test(text)) throw new TypeError("Not a text for a status"); for (const [k, v] of [["status", st], ["statusText", text], ["url", ""], ["redirected", false], ["type", "default"]]) this[k] = v; this.headers = new Headers(o.headers); if (b != null) { if (st === 204 || st === 205 || st === 304) throw new TypeError("A response with this status has no body"); setBody(this, b); } }
  get ok() { return this.status >= 200 && this.status < 300; } clone() { const r = answer(this.status, this.statusText, this.url, this.type, new Headers([...this.headers])); r.redirected = this.redirected; return twin(this, r); }
  static json(d, o) { const s = JSON.stringify(d); if (s === undefined) throw new TypeError("This has no JSON form"); const r = new Response(null, o); if (r.status === 204 || r.status === 205 || r.status === 304) throw new TypeError("A response with this status has no body"); if (!r.headers.has("content-type")) r.headers.set("content-type", "application/json"); r._b2 = N.utf8(s); return r; } static error() { const r = answer(0, "", "", "error", new Headers()); r.headers._guard = 2; return r; } static redirect(u, st = 302) { const p = N.url(String(u), document.baseURI); if (!p) throw new TypeError("Not an address: " + u); if (![301, 302, 303, 307, 308].includes(st)) throw new RangeError("Not a status for this: " + st); const r = answer(st, "", "", "default", new Headers({ location: p[0] })); r.headers._guard = 2; return r; }
} mix(Request, bodyMixin); mix(Response, bodyMixin); def(G, "Request", Request); def(G, "Response", Response);
const answer = (status, statusText, url, type, headers) => { const r = new Response(); r.status = status; r.statusText = statusText; r.url = url; r.type = type; r.headers = headers; return r; };
const STATUS = { 200: "OK", 201: "Created", 202: "Accepted", 204: "No Content", 206: "Partial Content", 301: "Moved Permanently", 302: "Found", 303: "See Other", 304: "Not Modified", 307: "Temporary Redirect", 308: "Permanent Redirect", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 409: "Conflict", 410: "Gone", 418: "I'm a teapot", 422: "Unprocessable Entity", 429: "Too Many Requests", 500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout" };
let reqId = 1; const inflight = new Map(); const load = (url, method, headers, body, done, cors = false, cred = cors ? 1 : 2) => { const id = reqId++; inflight.set(id, done); if (url.startsWith("blob:")) { const b = blobAt(url); timer(() => { if (inflight.delete(id)) { const all = b ? b._b : new Uint8Array(0); done(b ? 200 : 0, url, b ? "content-type: " + b.type : "", all.slice()); } }, 0, [], false); return id; } N.fetch(id, url, method, headers, body, cors, cred); return id; };
// The same, but the script waits for it
const loadNow = (url, method, headers, body, cors, cred = cors ? 1 : 2) => { if (url.startsWith("blob:")) { const b = blobAt(url); return b ? [200, url, "content-type: " + b.type, b._b.slice()] : [-1, url, "", new Uint8Array(0)]; } return N.fetchNow(url, method, headers, body, cors, cred); };
def(G, "fetch", function fetch(u, o) {
  return new Promise((ok, no) => {
    const r = new Request(u, o), s = r.signal; if (s.aborted) return no(s.reason); const away = originOf(r.url) !== here[10] && /^https?:/.test(r.url); if (r.mode === "same-origin" && away) return no(new TypeError("The address belongs to another site")); if (r.url.startsWith("blob:") && r.method !== "GET") return no(new TypeError("A blob can only be read"));
    let id = 0; s.addEventListener("abort", () => { if (id) { inflight.delete(id); no(s.reason); } });
    const cred = r.credentials === "omit" ? 0 : r.credentials === "include" ? 2 : 1;
    const send = (body) => { if (s.aborted) return no(s.reason); id = load(r.url, r.method, [...r.headers].map((h) => h.join(": ")).join("\n"), body, (st, url, hd, b) => {
      id = 0; if (st < 0 || st === 0) return no(new TypeError("Load failed: " + r.url)); const moved = url !== r.url.split("#")[0] && url !== r.url && !/^(data|blob):/.test(r.url);
      if (moved && r.redirect === "error") return no(new TypeError("The address moved to " + url)); if (moved && r.redirect === "manual") return ok(answer(0, "", r.url, "opaqueredirect", new Headers())); if (away && r.mode === "no-cors") return ok(answer(0, "", "", "opaque", new Headers()));
      const h = new Headers(); for (const l of hd.split("\n")) { const i = l.indexOf(":"); if (i > 0) try { h.append(l.slice(0, i), l.slice(i + 1)); } catch (_) {} } h._guard = 2; const p = answer(st, STATUS[st] || "", url.split("#")[0], away ? "cors" : "basic", h); p.redirected = moved; if (st !== 204 && st !== 205 && st !== 304 && r.method !== "HEAD") p._b2 = b; p._stop = s; ok(p);
    }, r.mode !== "no-cors", cred); };
    if (r._stream && !r._b2) r._take().then(send, no); else { const had = r._b2; send(had || null); if (u instanceof Request && had) u._used = true; }
  });
});
class XMLHttpRequestEventTarget extends EventTarget {} on(XMLHttpRequestEventTarget.prototype, "loadstart", "progress", "abort", "error", "load", "timeout", "loadend"); def(G, "XMLHttpRequestEventTarget", XMLHttpRequestEventTarget); class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {} def(G, "XMLHttpRequestUpload", XMLHttpRequestUpload);
class XMLHttpRequest extends XMLHttpRequestEventTarget {
  constructor() { super(); for (const [k, v] of Object.entries({ _state: 0, _send: false, _type: "", _wait: 0, _cred: false, _turn: 0, _hh: null, _up: new XMLHttpRequestUpload(), _mime: null })) def(this, k, v); this._reset(); }
  _reset() { def(this, "_st", 0); def(this, "_url", ""); def(this, "_rh", new Headers()); def(this, "_by", null); def(this, "_obj", undefined); }
  get readyState() { return this._state; } get status() { return this._st; } get statusText() { return STATUS[this._st] || ""; } get responseURL() { return this._url; } get upload() { return this._up; }
  get timeout() { return this._wait; } set timeout(v) { if (this._now) throw new DOMException("A request that waits has no time limit", "InvalidAccessError"); this._wait = v >>> 0; if (this._send && this._wait) this._clock(); }
  get withCredentials() { return this._cred; } set withCredentials(v) { if (this._state > 1 || this._send) throw new DOMException("The request was sent already", "InvalidStateError"); this._cred = !!v; }
  get responseType() { return this._type; } set responseType(v) { if (this._state > 2) throw new DOMException("The answer is here already", "InvalidStateError"); if (this._now) throw new DOMException("A request that waits only gives text", "InvalidAccessError"); if (["", "arraybuffer", "blob", "document", "json", "text"].includes(v)) this._type = v; }
  open(m, u, wait = true) {
    need2(arguments, 2); m = String(m); if (!TOKEN.test(m)) throw new DOMException("Not a method: " + m, "SyntaxError"); if (/^(connect|trace|track)$/i.test(m)) throw new DOMException("Not a method a page may use: " + m, "SecurityError"); const p = N.url(String(u), document.baseURI); if (!p) throw new DOMException("Not an address: " + u, "SyntaxError"); if (!wait && !N.work && (this._wait || this._type)) throw new DOMException("A request that waits has no time limit and only gives text", "InvalidAccessError");
    this._turn++; if (this._id) inflight.delete(this._id); this._id = 0; this._send = false; this._now = !wait; this._m3 = method(m); this._u3 = p[0].split("#")[0]; this._hh = new Headers(); this._hh._guard = 1; this._reset(); if (this._state !== 1) this._to(1);
  }
  setRequestHeader(k, v) { need2(arguments, 2); if (this._state !== 1 || this._send) throw new DOMException("The request is not open", "InvalidStateError"); try { headerName(k); headerValue(v); } catch (e) { throw new DOMException(e.message, "SyntaxError"); } this._hh.append(k, v); }
  _to(s) { this._state = s; fire(this, new Event("readystatechange")); } _ev(t, n = 0, all = 0, on = this) { fire(on, new G.ProgressEvent(t, { loaded: n, total: all, lengthComputable: all > 0 })); }
  _clock() { const turn = this._turn; timer(() => { if (turn === this._turn && this._send && this._state < 4) this._fail("timeout"); }, Math.max(0, this._began + this._wait - N.now()), [], false); }
  _fail(why) { const turn = ++this._turn; if (this._id) inflight.delete(this._id); this._id = 0; const up = this._upl; this._upl = false; this._reset(); this._send = false; this._state = 4; if (this._now) return; fire(this, new Event("readystatechange")); if (turn !== this._turn) return; if (up) { this._ev(why, 0, 0, this._up); this._ev("loadend", 0, 0, this._up); } this._ev(why); if (turn === this._turn) this._ev("loadend"); }
  send(b) {
    if (this._state !== 1 || this._send) throw new DOMException("The request is not open", "InvalidStateError"); const t = { headers: this._hh }; if (b != null && this._m3 !== "GET" && this._m3 !== "HEAD") { if (b instanceof Document) { b = "<!DOCTYPE html>" + inner(b); if (!this._hh.has("content-type")) this._hh.set("content-type", "text/html;charset=UTF-8"); } setBody(t, b); }
    this._send = true; const turn = ++this._turn, up = t._b2 ? t._b2.length : 0, ask = [this._u3, this._m3, [...this._hh].map((h) => h.join(": ")).join("\n"), t._b2 || null]; this._began = N.now();
    const got = (st, url, hd, by) => {
      if (turn !== this._turn) return; this._id = 0; if (st <= 0) { this._fail("error"); return; } if (this._upl) { this._upl = false; for (const k of ["progress", "load", "loadend"]) { this._ev(k, up, up, this._up); if (turn !== this._turn) return; } }
      this._st = st; this._url = url.split("#")[0]; const h = new Headers(); for (const l of hd.split("\n")) { const i = l.indexOf(":"); if (i > 0) try { h.append(l.slice(0, i), l.slice(i + 1)); } catch (_) {} } this._rh = h; if (this._now) { this._by = by; this._send = false; this._to(4); this._ev("load", by.length, by.length); this._ev("loadend", by.length, by.length); return; }
      this._to(2); if (turn !== this._turn) return; this._by = by; if (by.length) { this._to(3); if (turn !== this._turn) return; this._ev("progress", by.length, by.length); if (turn !== this._turn) return; } this._send = false; this._to(4); if (turn !== this._turn) return; this._ev("load", by.length, by.length); if (turn === this._turn) this._ev("loadend", by.length, by.length);
    };
    const cred = this._cred ? 2 : 1;
    if (this._now) { const r = loadNow(...ask, true, cred); got(...r); if (r[0] <= 0) throw new DOMException("Load failed: " + this._u3, "NetworkError"); return; }
    this._ev("loadstart"); if (turn !== this._turn) return; this._upl = up > 0; if (up) this._ev("loadstart", 0, up, this._up); if (turn !== this._turn) return; if (this._wait) this._clock(); this._id = load(...ask, got, true, cred);
  }
  abort() { if (this._send && this._state > 0 && this._state < 4) this._fail("abort"); if (this._state === 4) { this._state = 0; this._reset(); } }
  _kind() { return this._mime || this._rh.get("content-type") || ""; } overrideMimeType(t) { if (this._state > 2) throw new DOMException("The answer is here already", "InvalidStateError"); this._mime = String(t); }
  _text() { if (!this._by) return ""; if (this._obj === undefined) { const m = /charset=["']?([^;"'\s]+)/i.exec(this._kind()); let s = null; if (m) try { s = new TextDecoder(m[1]).decode(this._by); } catch (_) {} this._obj = s === null ? N.fromUtf8(this._by).replace(/^\ufeff/, "") : s; } return this._obj; }
  get responseText() { if (this._type !== "" && this._type !== "text") throw new DOMException("The answer is not text", "InvalidStateError"); return this._state < 3 ? "" : this._text(); }
  _page() { const k = this._kind(); if (!this._by || !/^(text\/html|text\/xml|application\/xml|[^;]*\+xml)/i.test(k) && k || this._type === "" && /^text\/html/i.test(k)) return null; if (this._doc === undefined || this._docOf !== this._by) { def(this, "_docOf", this._by); def(this, "_doc", new DOMParser().parseFromString(N.fromUtf8(this._by), "text/html")); } return this._doc; }
  get responseXML() { if (this._type !== "" && this._type !== "document") throw new DOMException("The answer is not a document", "InvalidStateError"); return this._state < 4 ? null : this._page(); }
  get response() { if (this._type === "" || this._type === "text") return this.responseText; if (this._state !== 4 || !this._by) return null; if (this._type === "document") return this._page(); if (this._obj === undefined) { const b = this._by; if (this._type === "json") try { this._obj = JSON.parse(N.fromUtf8(b).replace(/^\ufeff/, "")); } catch (_) { this._obj = null; } else this._obj = this._type === "blob" ? new Blob([b], { type: this._kind() }) : b.slice().buffer; } return this._obj; }
  getResponseHeader(k) { k = String(k); return TOKEN.test(k) && !/^set-cookie2?$/i.test(k) ? this._rh.get(k) : null; } getAllResponseHeaders() { return [...this._rh].map(([k, v]) => k + ": " + v + "\r\n").join(""); }
} on(XMLHttpRequest.prototype, "readystatechange"); for (const [i, k] of ["UNSENT", "OPENED", "HEADERS_RECEIVED", "LOADING", "DONE"].entries()) XMLHttpRequest[k] = XMLHttpRequest.prototype[k] = i; def(G, "XMLHttpRequest", XMLHttpRequest);
class AbortSignal extends EventTarget {
  constructor() { super(); def(this, "_on2", false); def(this, "_why", undefined); } get aborted() { return this._on2; } get reason() { return this._why; } throwIfAborted() { if (this._on2) throw this._why; }
  _go(r) { if (this._on2) return; this._on2 = true; this._why = r === undefined ? new DOMException("The operation was aborted", "AbortError") : r; const l = this._kids || []; for (const k of l) k._on2 || (k._on2 = true, k._why = this._why, k._later = true); fire(this, new Event("abort")); for (const k of l) if (k._later) { k._later = false; fire(k, new Event("abort")); for (const x of k._kids || []) x._go(this._why); } }
  static abort(r) { const s = new AbortSignal(); s._go(r); return s; } static timeout(ms) { const s = new AbortSignal(); timer(() => s._go(new DOMException("The operation timed out", "TimeoutError")), ms, [], false); return s; } static any(l) { const s = new AbortSignal(), all = [...l]; for (const x of all) if (x._on2) { s._go(x._why); return s; } for (const x of all) (x._kids || (def(x, "_kids", []), x._kids)).push(s); return s; }
} on(AbortSignal.prototype, "abort"); def(G, "AbortSignal", AbortSignal); def(G, "AbortController", class AbortController { constructor() { def(this, "_s", new AbortSignal()); } get signal() { return this._s; } abort(r) { this._s._go(r); } });
class Crypto {
  getRandomValues(a) { N.random(new Uint8Array(a.buffer, a.byteOffset, a.byteLength), a.byteOffset); return a; }
  randomUUID() { const b = this.getRandomValues(new Uint8Array(16)); b[6] = b[6] & 15 | 64; b[8] = b[8] & 63 | 128; const h = [...b].map((x) => x.toString(16).padStart(2, "0")).join(""); return h.slice(0, 8) + "-" + h.slice(8, 12) + "-" + h.slice(12, 16) + "-" + h.slice(16, 20) + "-" + h.slice(20); }
  get subtle() { if (/^http:$/.test(here[1]) && !/^(localhost|127\.\d+\.\d+\.\d+|\[::1\]|.*\.localhost)$/.test(here[5])) return undefined; const s = N.lib("crypto")(G, N); def(this, "subtle", s); return s; }
}
def(G, "Crypto", Crypto); G.crypto = new Crypto();
for (const k of ["CryptoKey", "SubtleCrypto"]) Object.defineProperty(G, k, { configurable: true, enumerable: false, get() { void G.crypto.subtle; return Object.getOwnPropertyDescriptor(G, k)?.value; }, set(v) { def(G, k, v); } });
const sockets = new Map(); let socketId = 1;
class WebSocket extends EventTarget { constructor(u, protocols = []) { super(); const r = N.url(String(u), document.baseURI); if (!r || !/^(wss?|https?):$/.test(r[1]) || r[9]) throw new DOMException("Not a WebSocket address: " + u, "SyntaxError"); const p = typeof protocols === "string" ? [protocols] : [...protocols].map(String); if (new Set(p).size !== p.length || p.some((x) => !/^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(x))) throw new DOMException("Not a list of protocols", "SyntaxError"); this._id = socketId++; this.url = r[0].replace(/^http/, "ws"); this.readyState = 0; this.protocol = ""; this.extensions = ""; this.bufferedAmount = 0; this.binaryType = "blob"; sockets.set(this._id, this); N.socketOpen(this._id, this.url, p.join(",")); }
  send(d) { if (this.readyState === 0) throw new DOMException("The connection is not open yet", "InvalidStateError"); if (this.readyState > 1) return; if (d instanceof G.Blob) { d.arrayBuffer().then((b) => N.socketSend(this._id, new Uint8Array(b), false)); return; } if (d instanceof ArrayBuffer) N.socketSend(this._id, new Uint8Array(d), false); else if (ArrayBuffer.isView(d)) N.socketSend(this._id, new Uint8Array(d.buffer, d.byteOffset, d.byteLength).slice(), false); else N.socketSend(this._id, String(d), true); }
  close(code, why = "") { if (code !== undefined && code !== 1000 && !(code >= 3000 && code < 5000)) throw new DOMException("Not a code a page may use: " + code, "InvalidAccessError"); if (N.utf8(String(why)).length > 123) throw new DOMException("The reason is too long", "SyntaxError"); if (this.readyState > 1) return; this.readyState = 2; N.socketClose(this._id, code === undefined ? why ? 1000 : null : code, String(why)); } }
for (const [i, k] of ["CONNECTING", "OPEN", "CLOSING", "CLOSED"].entries()) WebSocket[k] = WebSocket.prototype[k] = i; on(WebSocket.prototype, "open", "message", "error", "close"); def(G, "WebSocket", WebSocket);
def(G, "CloseEvent", class CloseEvent extends Event { constructor(t, o = {}) { super(t, o); this.code = o.code || 0; this.reason = o.reason || ""; this.wasClean = !!o.wasClean; } });

// Classes that few pages need run on first use
for (const k of ["ReadableStream", "ReadableStreamDefaultReader", "WritableStream", "WritableStreamDefaultWriter", "TransformStream", "CountQueuingStrategy", "ByteLengthQueuingStrategy", "TextEncoderStream", "TextDecoderStream", "CompressionStream", "DecompressionStream"]) Object.defineProperty(G, k, { configurable: true, enumerable: false, get() { const all = N.lib("streams")(G, N); for (const n in all) def(G, n, all[n]); return all[k]; }, set(v) { def(G, k, v); } });

// ---- scripts
const jsType = (t) => t === null || t === "" || /^(text|application)\/(x-)?(java|ecma)script/i.test(t);
// Every id is also a global name, unless the page has its own use for that name
const nameIds = () => { for (const k of freshIds.splice(0)) if (!(k in G) && /^[A-Za-z_$][\w$]*$/.test(k)) Object.defineProperty(G, k, { configurable: true, enumerable: false, get: () => document.getElementById(k) || undefined, set(v) { Object.defineProperty(G, k, { value: v, writable: true, configurable: true, enumerable: true }); } }); };
const perform = (s, code, url) => { nameIds(); const old = document.currentScript; document.currentScript = s; try { N.run(code, url); } catch (e) { report(e); } finally { document.currentScript = old; } };
const done = (s, ok) => fire(s, new Event(ok ? "load" : "error"));
const deferred = []; let parsing = false, blocking = 0;
function runScript(s) {
  if (s._ran) return; const type = s.getAttribute("type"), src = s.getAttribute("src"), mod = type !== null && type.toLowerCase() === "module";
  if (type !== null && type.toLowerCase() === "importmap") { s._ran = true; try { imports = { ...imports, ...JSON.parse(s.textContent).imports }; } catch (e) { report(e); } return; }
  if (!mod && !jsType(type) || src === null && !s._f) return; s._ran = true; if (!mod && s.hasAttribute("nomodule")) return;
  if (mod) { const url = src !== null ? resolve(src) : document.baseURI; blocking++; const job = (src !== null ? fetchModule(url) : prepare(url + "#inline" + modId++, s.textContent, url)).then((m) => ({ m }), (e) => ({ e })); const go2 = () => job.then((r) => { if (r.e) throw r.e; return evaluate(r.m); }).then(() => { if (src !== null) done(s, true); }, (e) => { report(e); if (src !== null) done(s, false); }).then(() => { blocking--; }); if (parsing && !s.hasAttribute("async")) deferred.push(go2); else go2(); return; }
  if (src === null) return perform(s, s.textContent, document.baseURI);
  const url = resolve(src), wait = parsing && s.hasAttribute("defer") && !s.hasAttribute("async"); blocking++; let code = null, ready = null;
  load(url, "GET", "", null, (st, u, h, b) => { code = st >= 200 && st < 300 ? b : false; if (ready) ready(); });
  const finish = () => new Promise((r) => { const f = () => { const srcCode = code; code = null; ready = null; if (srcCode === false) done(s, false); else { perform(s, srcCode, url); done(s, true); } blocking--; r(); }; if (code !== null) f(); else ready = f; });
  if (wait) deferred.push(finish); else return finish();
}
let modId = 1, imports = {}; const mods2 = new Map();
const specifier = (s, base) => { if (imports[s]) return N.url(imports[s], document.baseURI)[0]; for (const k in imports) if (k.endsWith("/") && s.startsWith(k)) return N.url(imports[k] + s.slice(k.length), document.baseURI)[0]; const bare = !/^(\.{0,2}\/|[a-z][a-z+.-]*:)/i.test(s), r = bare ? null : N.url(s, base); if (!r) throw new TypeError('Module "' + s + '" could not be resolved'); return r[0]; };
const fetchModule = (url) => { let m = mods2.get(url); if (!m) { m = new Promise((ok, no) => load(url, "GET", "", null, (st, u, h, b) => st >= 200 && st < 300 ? ok(prepare(url, b, u, /content-type:\s*application\/json/i.test(h))) : no(new TypeError("Failed to load module " + url)), true)); mods2.set(url, m); } return m; };
async function prepare(key, code, url, isJson) { const [body, deps] = N.module(code, !!isJson), m = { url, ns: Object.create(null), deps: [], state: 0, body, wait: null }; if (mods2.get(key) === undefined) mods2.set(key, Promise.resolve(m)); m.pending = (deps ? deps.split("\n") : []).map((d) => specifier(d, url)); m.links = m.pending.map((u) => fetchModule(u)); return m; }
async function linkAll(m, seen) { if (seen.has(m)) return; seen.add(m); if (m.links) { m.deps = await Promise.all(m.links); m.links = null; m.pending = null; } await Promise.all(m.deps.map((d) => linkAll(d, seen))); }
function evaluateOne(m) { if (m.state) return m.wait; m.state = 1; const w = m.deps.map(evaluateOne).filter(Boolean); const start = () => { nameIds(); let body = m.body; m.body = null; m.pending = null; m.links = null; const f = N.run(body, m.url, true); body = null; const meta = { url: m.url, resolve: (s) => specifier(s, m.url) }; return f(m.deps.map((d) => d.ns), m.ns, (s) => dynamic(s, m.url), meta); }; m.wait = w.length ? Promise.all(w).then(start) : start(); if (m.wait && m.wait.then) m.wait = m.wait.then(() => { m.wait = null; }); return m.wait; }
const evaluate = async (m) => { await linkAll(m, new Set()); await evaluateOne(m); return m.ns; };
const dynamic = async (s, base) => evaluate(await fetchModule(specifier(String(s), base))); def(G, "__import", (s) => dynamic(s, document.baseURI));

// ---- what the native side calls
N.hooks = {
  open(url, data, id, opener, name) { if (name) G.name = name; G.opener = opener ? remoteWin(opener) : null; setUrl(url); G.origin = here[10]; document._n = 1; nextId = build(document, data, 2); document._c = true; held = []; for (let k = document._f; k; k = k._r) connect(k); late = null; },
  winPost(from, origin, ports, text, parts) { channelQueue.push([G, { cross: true, tree: JSON.parse(text), parts, ports }, { source: remoteWin(from), origin }]); },
  winClosed(id) { const w = remoteWins.get(id); if (w) w._setClosed(true); },
  portBridge(id, ports, text, parts) { mails().bridgeMail(id, ports, text, parts); },
  async scripts() { parsing = true; const all = document.querySelectorAll("script"), jobs = new Map();
    // Ask for every classic script at once, then run them in order
    for (const s of all) { if (!s._c || s._ran) continue; const src = s.getAttribute("src"); if (src !== null && !s.hasAttribute("async") && !s.hasAttribute("defer") && jsType(s.getAttribute("type")) && !s.hasAttribute("nomodule")) jobs.set(s, new Promise((r) => load(resolve(src), "GET", "", null, (st, u, h, b) => r(st >= 200 && st < 300 ? b : null)))); }
    for (const s of all) { letGo(s); if (!s._c || s._ran) continue; if (jobs.has(s)) { const p = jobs.get(s); jobs.delete(s); const code = await p; if (!s._c) continue; s._ran = true; if (code === null) done(s, false); else { perform(s, code, resolve(s.getAttribute("src"))); done(s, true); } } else runScript(s); await null; }
    letGo(null); parsing = false; document.readyState = "interactive"; fire(document, new Event("readystatechange")); for (const f of deferred.splice(0)) await f();
    fire(document, new Event("DOMContentLoaded", { bubbles: true })); },
  loaded() { document.readyState = "complete"; fire(document, new Event("readystatechange")); fire(G, new Event("load")); fire(G, new Event("pageshow")); frameAsked = true; },
  canvases: showCanvases,
  // Messages from other heaps, and what a worker drew
  mail: (id, text, parts) => mails().mail(id, text, parts), shout(name, text, parts) { if (mailer) mailer.shout(name, text, parts); },
  drawing(id) { const el = viewers.get(id); if (el && el._n) { N.canvasShow(el._n, id); el._shown = el._n; frameWanted(); } },
  // This heap is a worker's
  work(url, code, name, module, port) { setUrl(url); document.readyState = "complete"; mails().begin(url, code, name, module, port, builtin); },
  // Runs what is due. Returns how long the page can sleep in ms, or -1 when nothing waits
  tick(now, frame) {
    frameRan = false;
    if (fontWaits && !N.busy() && !(parsing && document.readyState === "loading" && blocking)) { const l = fontWaits; fontWaits = null; for (const r of l) r(); if (fontSet) fire(fontSet, new Event("loadingdone")); return 0; }
    if (coming.size && (freshPictures || N.finished() !== seenNews) && lookAtPictures()) return 0;
    if ((sizeWatch.size || seeWatch.size) && N.finished() !== seenWatch) { seenWatch = N.finished(); frameAsked = true; }
    if (channelQueue.length) { const [t, m, more] = channelQueue.shift(); if (!t._shut) { const e = mails().open(m); for (const k in more) e[k] = more[k]; fire(t === G ? G : mails().target(t), e); } return 0; }
    const x = heap[0]; if (x && (x.f === null || x.t <= now)) { pop(); if (x.f) { if (x.every >= 0) { x.t = now + x.every; x.s = seq++; push(x); } else liveTimers.delete(x.id); try { x.f.apply(G, x.a); } catch (e) { report(e); } } return 0; }
    if (frame && frameAsked) {
      frameRan = true; frameAsked = false;
      if (moves && moves.frame(now)) frameAsked = true;
      const f = frames; frames = new Map();
      for (const g of f.values()) try { g(now); } catch (e) { report(e); }
      checkingObservers = true;
      try { for (const o of sizeWatch) o._check(); for (const o of seeWatch) o._check(); } finally { checkingObservers = false; }
      if (channelQueue.length || (coming.size && (freshPictures || N.finished() !== seenNews)) || (fontWaits && !N.busy() && !(parsing && document.readyState === "loading" && blocking))) return 0;
      return nextWait(N.now());
    }
    return nextWait(now);
  },
  flush, wants: () => frameAsked || docChanged, ready: () => document.readyState !== "loading", ranFrame: () => frameRan,
  active: (now) => { const t = nextTimer(now); return (t >= 0 && t <= 500) || channelQueue.length > 0 || (coming.size > 0 && (freshPictures || N.finished() !== seenNews)); },
  busy: () => blocking + inflight.size + (fontWaits ? 1 : 0) + (theater ? theater.loading() : 0), media: (id) => cinema().news(id),
  reply(id, st, url, hd, b) { const f = inflight.get(id); if (f) { inflight.delete(id); try { f(st, url, hd, b); } catch (e) { report(e); } } },
  input(type, id, o) { const t = byNative(id) || document.body; if (!t) return true; const C = /^key/.test(type) ? G.KeyboardEvent : /^pointer/.test(type) ? G.PointerEvent : type === "wheel" ? G.WheelEvent : MouseEvent, e = new C(type, { bubbles: true, cancelable: true, composed: true, view: G, ...o }); e.isTrusted = true;
    if (type === "mousemove") { let was = hovered; if (was !== t) { hovered = t; if (was) { fire(was, new MouseEvent("mouseout", { ...o, bubbles: true, relatedTarget: t })); for (let n = was; n && n._k === 1 && !contains(n, t); n = n._p) { n._hover = false; fire(n, new MouseEvent("mouseleave", o)); } } fire(t, new MouseEvent("mouseover", { ...o, bubbles: true, relatedTarget: was })); for (let n = t; n && n._k === 1 && !(was && contains(n, was)); n = n._p) { n._hover = true; fire(n, new MouseEvent("mouseenter", o)); } } }
    if (type === "mousedown" || type === "keydown") acted = true;
    if (type === "click") { e._native = true; return click(t, e); } const ok = fire(t, e); if (ok && t._m && (type === "mousedown" || type === "mousemove")) theater.press(t, type, e); if (type === "keydown" && ok && !e.isComposing) return keyDefault(t, e); if (type === "mousedown" && ok) focus(t.closest("input,textarea,select,button,a[href],[tabindex],[contenteditable]")); return ok; },
  // Events of style sheet animations and transitions, and of the clipboard
  told(type, id, o) { const t = byNative(id); if (!t) return true; const C = type.startsWith("anim") ? G.AnimationEvent : type.startsWith("trans") ? G.TransitionEvent : Event, e = new C(type, { bubbles: true, cancelable: type === "paste" || type === "copy" || type === "cut", ...o }); e.isTrusted = true; if (o.text !== undefined) { e.clipboardData = new G.DataTransfer(); e.clipboardData.setData("text/plain", o.text); } return fire(t, e); },
  typed(id, v) { const t = byNative(id); if (t) { t._v2 = v; t._changed = true; const e = new G.InputEvent("input", { bubbles: true }); e.isTrusted = true; fire(t, e); } },
  waitFor(v) { const o = { done: true, ok: true, value: v }; if (v && typeof v === "object" && typeof v.then === "function") { o.done = false; v.then((x) => { o.done = true; o.value = x; }, (e) => { o.done = true; o.ok = false; o.value = e; }); } return o; },
  travel, front(on) { const v = on ? "visible" : "hidden"; if (v === shown) return; shown = v; fire(document, new Event("visibilitychange", { bubbles: true })); },
  stored(key, v, url) { const m = stores.get(G.localStorage); let old = null; if (m.map) { if (key === null) { m.map.clear(); m.size = 0; } else { old = m.map.get(key) ?? null; m.size += (v === null ? -key.length : v.length + (old === null ? key.length : 0)) - (old === null ? 0 : old.length); if (v === null) m.map.delete(key); else m.map.set(key, v); } } fire(G, new G.StorageEvent("storage", { key, oldValue: old, newValue: v, url, storageArea: G.localStorage })); },
  socket(id, what, a, b) { const w = sockets.get(id); if (!w) return; if (what === 0) { w.readyState = 1; w.protocol = a; fire(w, new Event("open")); } else if (what === 1) fire(w, new G.MessageEvent("message", { data: typeof a === "string" ? a : w.binaryType === "arraybuffer" ? a.buffer : new G.Blob([a]), origin: N.url(w.url, "")[10] })); else { sockets.delete(id); w.readyState = 3; if (what === 3) fire(w, new Event("error")); fire(w, new G.CloseEvent("close", { code: a, reason: b, wasClean: what === 2 })); } },
  changed(what) { if (what === "resize") { fire(G, new Event("resize")); if (G.visualViewport) fire(G.visualViewport, new Event("resize")); for (let i = 0; i < mediaLists.length; ) { const m = mediaLists[i].deref(); if (!m) { mediaLists.splice(i, 1); continue; } i++; const v = N.media(m.media); if (v !== m.matches) { m.matches = v; const e = new Event("change"); e.matches = v; e.media = m.media; if (m.onchange) m.onchange(e); fire(m, e); } } frameWanted(); } else if (what === "scroll") { fire(document, new Event("scroll", { bubbles: true })); if (G.visualViewport) fire(G.visualViewport, new Event("scroll")); frameWanted(); } },
  rejected(p, e) { const ev = new G.PromiseRejectionEvent("unhandledrejection", { promise: p, reason: e, cancelable: true }); let stop = false; if (typeof G.onunhandledrejection === "function") try { stop = G.onunhandledrejection(ev) === false; } catch (x) { report(x); } if (fire(G, ev) && !stop) N.log(2, "Uncaught (in promise) " + (e && e.stack ? e.name + ": " + e.message + "\n" + e.stack : String(e))); },
  html: () => "<!DOCTYPE html>" + inner(document), title: () => document.title, show,
};
}
