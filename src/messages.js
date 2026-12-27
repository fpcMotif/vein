// Messages between heaps: structured clone, ports that move, workers and BroadcastChannel. It loads when a page first uses one of them.
(G, N, I) => {
"use strict";
const { fire, report, timer, on, blobs, make } = I, { Event, EventTarget, DOMException, MessageEvent, Blob, File } = I.classes;
const refuse = (what) => new DOMException(what + " could not be cloned", "DataCloneError");
const VIEWS = ["Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array", "Uint32Array", "Float16Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array", "DataView"];
const ERRORS = ["Error", "EvalError", "RangeError", "ReferenceError", "SyntaxError", "TypeError", "URIError"];
const kind = (x) => Object.prototype.toString.call(x).slice(8, -1);
const detached = (b) => b.detached === true;
const drawable = () => I.canvas();   // the classes of canvas.js, if it is loaded

// Writes a value as a tree of plain values. What JSON has no word for becomes a list that starts with a letter, and every object can be named again by its place.
// Bytes and pictures go into `parts`.
function pack(v, moved = [], cross = null) {
  const parts = [], seen = new Map(), D = drawable(), gone = new Map(); let n = 0;
  for (const t of moved) {
    if (typeof t !== "object" || t === null) throw new TypeError("Not a thing to transfer: " + t);
    if (gone.has(t)) throw refuse("A value that is transferred twice");
    if (t instanceof ArrayBuffer) { if (detached(t)) throw refuse("A detached ArrayBuffer"); }
    else if (t instanceof MessagePort) { if (t._shut || t._gone) throw refuse("A port that has moved on"); }
    else if (!cross && D && t instanceof D.ImageBitmap) { if (!t._sf) throw refuse("A closed ImageBitmap"); }
    else if (!cross && D && t instanceof D.OffscreenCanvas) { if (t._cx || t._gone) throw new DOMException("The canvas is in use", "InvalidStateError"); }
    else throw refuse("A value that cannot be transferred");
    gone.set(t, -1);
  }
  const bytes = (b, off, len) => parts.push(new Uint8Array(b, off, len)) - 1;
  const w = (x) => {
    switch (typeof x) {
      case "string": case "boolean": return x;
      case "number": return Number.isFinite(x) && !Object.is(x, -0) ? x : ["n", Object.is(x, -0) ? "-0" : String(x)];
      case "undefined": return ["u"];
      case "bigint": return ["b", String(x)];
      case "symbol": throw refuse("A symbol"); case "function": throw refuse("A function");
    }
    if (x === null) return null;
    const k = seen.get(x); if (k !== undefined) return ["r", k];
    seen.set(x, n++);
    if (Array.isArray(x)) {
      const l = x.length, keys = Object.keys(x);
      if (keys.length === l && (l === 0 || keys[l - 1] === String(l - 1))) { const o = new Array(l + 1); o[0] = "a"; for (let i = 0; i < l; i++) o[i + 1] = w(x[i]); return o; }
      const o = ["A", l]; for (const k of keys) if (Object.hasOwn(x, k)) o.push(k, w(x[k])); return o;
    }
    const p = Object.getPrototypeOf(x);
    if (p !== Object.prototype && p !== null) {
      if (gone.has(x)) {
        if (x instanceof ArrayBuffer) { const i = parts.push(null) - 1; gone.set(x, i); return ["B", i]; }
        if (x instanceof MessagePort) { const id = cross ? cross.id(x) : portId(x); gone.set(x, id); return ["P", id]; }
        if (x instanceof D.ImageBitmap) { gone.set(x, 0); return ["i", parts.push(x._sf) - 1, x._sf.tainted]; }
        gone.set(x, 0); return ["O", x.width, x.height, ...I.viewer(x)];
      }
      if (x instanceof MessagePort) throw refuse("A port that is not transferred");
      if (x instanceof ArrayBuffer) { if (detached(x)) throw refuse("A detached ArrayBuffer"); return ["B", bytes(x.slice(0))]; }
      if (ArrayBuffer.isView(x)) { const t = VIEWS.indexOf(kind(x)); if (detached(x.buffer)) throw refuse("A detached ArrayBuffer"); return ["V", t, w(x.buffer), x.byteOffset, t === 12 ? x.byteLength : x.length]; }
      if (x instanceof Map) { const o = ["m"]; for (const [a, b] of [...x]) o.push(w(a), w(b)); return o; }
      if (x instanceof Set) { const o = ["s"]; for (const a of [...x]) o.push(w(a)); return o; }
      if (x instanceof Blob) { const b = x._b, i = bytes(b.buffer, b.byteOffset, b.length); return x instanceof File ? ["F", i, x.type, x.name, x.lastModified] : ["L", i, x.type]; }
      if (x instanceof DOMException) return ["X", x.message, x.name, x.stack || ""];
      if (D && x instanceof D.ImageData) return ["I", bytes(x.data.buffer.slice(x.data.byteOffset, x.data.byteOffset + x.data.byteLength)), x.width, x.height];
      if (D && x instanceof D.ImageBitmap) { if (cross || !x._sf) throw refuse("A closed ImageBitmap"); return ["i", parts.push(x._sf) - 1, x._sf.tainted]; }
      if (D) for (const c of ["DOMMatrix", "DOMMatrixReadOnly"]) if (x instanceof D[c]) return ["M", c, x._m.map(w)];
      const g = I.shape(x); if (g) return ["g", g[0], ...g[1].map(w)];
      if (kind(x).startsWith("WebAssembly")) throw refuse("A " + kind(x));
      switch (kind(x)) {
        case "Date": return ["d", +x];
        case "RegExp": return ["x", x.source, x.flags];
        case "Boolean": case "Number": case "String": case "BigInt": if (typeof x.valueOf() !== "object") return ["w", w(x.valueOf())]; break;
        case "Symbol": case "Promise": case "WeakMap": case "WeakSet": case "WeakRef": case "Generator": case "AsyncGenerator": case "GeneratorFunction": case "FinalizationRegistry": case "Module": throw refuse("A " + kind(x));
        case "Error": { const m = Object.getOwnPropertyDescriptor(x, "message"), c = Object.getOwnPropertyDescriptor(x, "cause"), name = String(x.name); const o = ["E", ERRORS.includes(name) ? name : "Error", m && "value" in m ? String(m.value) : null, typeof x.stack === "string" ? x.stack : null]; if (c && "value" in c) o.push(w(c.value)); return o; }
      }
      if (x._k || x === G || x instanceof EventTarget || x instanceof Event || I.host(x)) throw refuse("An object of the page");
    }
    const o = ["o"]; for (const k of Object.keys(x)) if (Object.hasOwn(x, k)) o.push(k, w(x[k])); return o;
  };
  const tree = w(v);
  // Nothing may be taken away before everything could be written
  for (const [t, i] of gone) {
    if (t instanceof ArrayBuffer) { const b = t.transfer ? t.transfer() : t.slice(0); if (i >= 0) parts[i] = new Uint8Array(b); }
    else if (t instanceof MessagePort) { if (cross) { const id = i < 0 ? cross.id(t) : i; gone.set(t, id); cross.commit(t, id); } else sendOff(t); }
    else if (D && t instanceof D.ImageBitmap) t._sf = null;
    else { t._gone = true; t._w = t._h = 0; }
  }
  return { tree, parts, ports: moved.filter((t) => t instanceof MessagePort).map((t) => cross ? gone.get(t) : t._g) };
}

// Reads what `pack` wrote. A part is a Uint8Array of its own, or a picture.
function unpack({ tree, parts, ports }, portFn = claim) {
  const all = [], taken = new Map(), keep = (o) => { all.push(o); return o; };
  const port = (id) => { let p = taken.get(id); if (!p) taken.set(id, p = portFn(id)); return p; };
  const buffer = (i) => { const b = parts[i]; return b.byteOffset === 0 && b.byteLength === b.buffer.byteLength ? b.buffer : b.slice().buffer; };
  const r = (x) => {
    if (typeof x !== "object" || x === null) return x;
    switch (x[0]) {
      case "u": return undefined; case "n": return x[1] === "-0" ? -0 : Number(x[1]); case "b": return BigInt(x[1]); case "r": return all[x[1]];
      case "a": { const o = keep(new Array(x.length - 1)); for (let i = 1; i < x.length; i++) o[i - 1] = r(x[i]); return o; }
      case "A": { const o = keep(new Array(x[1])); for (let i = 2; i < x.length; i += 2) put(o, x[i], r(x[i + 1])); return o; }
      case "o": { const o = keep({}); for (let i = 1; i < x.length; i += 2) put(o, x[i], r(x[i + 1])); return o; }
      case "B": return keep(buffer(x[1]));
      case "V": { const at = all.push(null) - 1, b = r(x[2]); return all[at] = new G[VIEWS[x[1]]](b, x[3], x[4]); }
      case "m": { const o = keep(new Map()); for (let i = 1; i < x.length; i += 2) { const k = r(x[i]); o.set(k, r(x[i + 1])); } return o; }
      case "s": { const o = keep(new Set()); for (let i = 1; i < x.length; i++) o.add(r(x[i])); return o; }
      case "d": return keep(new Date(x[1] === null ? NaN : x[1])); case "x": return keep(new RegExp(x[1], x[2]));
      case "w": { const at = all.push(null) - 1; return all[at] = Object(r(x[1])); }
      case "E": { const o = keep(Object.create(G[x[1]].prototype)), e = new G[x[1]](x[2] === null ? undefined : x[2]); if (x[3] !== null) hide(e, "stack", x[3]); all[all.indexOf(o)] = e; if (x.length > 4) hide(e, "cause", r(x[4])); return e; }
      case "X": { const e = new DOMException(x[1], x[2]); if (x[3]) hide(e, "stack", x[3]); return keep(e); }
      case "L": { const b = Object.create(Blob.prototype); b._b = parts[x[1]]; b._ty = x[2]; return keep(b); }
      case "F": { const f = new File([], x[3], { type: x[2] }); f._b = parts[x[1]]; f.lastModified = x[4]; return keep(f); }
      case "P": return keep(port(x[1]));
      case "I": return keep(new G.ImageData(new Uint8ClampedArray(buffer(x[1])), x[2], x[3]));
      case "i": return keep(I.bitmap(parts[x[1]], x[2]));
      case "O": { const c = new G.OffscreenCanvas(x[1], x[2]); if (x[3] >= 0) c._to = [x[3], x[4]]; return keep(c); }
      case "M": { const m = new G[x[1]](); m._m = x[2].map(r); return keep(m); }
      case "g": { const at = all.push(null) - 1; return all[at] = I.reshape(x[1], x.slice(2).map(r)); }
    }
  };
  const data = r(tree); return { data, ports: Object.freeze((ports || []).map(port)) };
}
const put = (o, k, v) => { if (k === "__proto__") Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true }); else o[k] = v; };
const hide = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false });
const listOf = (t) => { if (t === undefined || t === null) return []; if (typeof t !== "object") throw new TypeError("Not a list of things to transfer"); if (typeof t[Symbol.iterator] === "function") return [...t]; return t.transfer === undefined ? [] : [...t.transfer]; };
const structuredClone = (v, o) => { if (typeof v !== "object" || v === null) { if (typeof v === "function" || typeof v === "symbol") throw refuse("A " + typeof v); if (!o) return v; } return unpack(pack(v, listOf(o))).data; };

// What goes to another heap: the tree as text. Pictures go by their number
const send = (m) => [JSON.stringify(m.ports.length ? [m.tree, m.ports] : [m.tree]), m.parts.map((p) => p.id === undefined ? p : p.id)];
const read = (text, parts) => { const [tree, ports] = JSON.parse(text); return { tree, ports, parts: parts.map((p) => Array.isArray(p) ? I.picture(p) : p) }; };

// ---- ports. A pair in one heap needs no native side. Once an end moves, both get a number, `_g`
const byId = new Map(), bridges = new Map();
const randId = () => { const a = new Uint32Array(2); G.crypto.getRandomValues(a); return 1000000 + ((a[0] & 0x1fffff) * 0x100000000 + a[1]) % 9000000000000000; };
const makeBridgePort = (bid) => { let p = bridges.get(bid); if (!p) { p = newPort(); hide(p, "_bid", bid); hide(p, "_bridge", (d, l) => bridgePost(bid, d, l)); bridges.set(bid, p); } return p; };
const packCross = (v, moved, after) => {
  const ids = new Map();
  return pack(v, moved, {
    id(p) { let id = ids.get(p); if (!id) ids.set(p, id = randId()); return id; },
    commit(p, bid) {
      if (bid < 0) bid = ids.get(p) || randId();
      if (p._o) {
        const peer = p._o, early = p._q.splice(0).concat(I.undelivered(p));
        p._gone = true; p._o = null; peer._o = null;
        hide(peer, "_bid", bid); hide(peer, "_bridge", (d, l) => bridgePost(bid, d, l));
        bridges.set(bid, peer);
        for (const m of early) after.push(() => N.portBridge(bid, [], JSON.stringify(m.tree), m.parts));
      } else if (p._bridge) {
        const old = p._bid; p._gone = true; p._bridge = null; bridges.delete(old);
        const r1 = newPort(), r2 = newPort();
        bridges.set(old, r1); r1.onmessage = (ev) => bridgePost(bid, ev.data, [...ev.ports]);
        bridges.set(bid, r2); r2.onmessage = (ev) => bridgePost(old, ev.data, [...ev.ports]);
      } else {
        p._gone = true;
      }
    },
  });
};
const bridgePost = (bid, d, l) => { const after = [], m = packCross(d, l, after); N.portBridge(bid, m.ports, JSON.stringify(m.tree), m.parts); for (const f of after) f(); };
class MessagePort extends EventTarget {
  constructor() { super(); throw new TypeError("Illegal constructor"); }
  postMessage(d, t) {
    if (!arguments.length) throw new TypeError("postMessage: 1 argument required");
    const l = listOf(t); if (l.includes(this)) throw refuse("The port itself");
    if (this._bridge) {
      if (this._shut || this._gone) return;
      this._bridge(d, l);
      return;
    }
    const m = pack(d, l);
    if (this._shut || this._gone) return;
    if (this._g !== undefined) N.portPost(this._g, ...send(m)); else if (this._o && !this._o._shut) arrive(this._o, m);
  }
  start() { if (this._live || this._gone) return; this._live = true; for (const m of this._q.splice(0)) I.deliver(this, m); }
  close() { if (this._shut || this._gone) return; this._shut = true; if (this._bridge) { bridges.delete(this._bid); this._bridge = null; } if (this._g !== undefined) { byId.delete(this._g); N.portClose(this._g); } }
}
// `new MessagePort` is not allowed, so ports are made around it. `_q` has what came before the port was started, and `_w` is the worker it speaks for
const newPort = () => { const p = Reflect.construct(EventTarget, [], MessagePort); for (const [k, v] of [["_q", []], ["_live", false], ["_shut", false], ["_gone", false], ["_g", undefined], ["_o", null], ["_w", null], ["_bridge", null], ["_bid", 0]]) hide(p, k, v); return p; };
on(MessagePort.prototype, "message", "messageerror", "close");
{ const d = Object.getOwnPropertyDescriptor(MessagePort.prototype, "onmessage"); Object.defineProperty(MessagePort.prototype, "onmessage", { ...d, set(f) { d.set.call(this, f); this.start(); } }); }
const arrive = (p, m) => { if (p._live) I.deliver(p, m); else p._q.push(m); };
class MessageChannel { constructor() { this.port1 = newPort(); this.port2 = newPort(); this.port1._o = this.port2; this.port2._o = this.port1; } }
const portId = (p) => { if (p._g === undefined) { const id = N.portPair(), q = p._o; p._g = id; byId.set(id, p); if (q) { q._g = id + 1; byId.set(id + 1, q); if (q._shut) N.portClose(id + 1); } } return p._g; };
const sendOff = (p) => { const id = portId(p); p._gone = true; byId.delete(id); N.portSend(id, p._q.concat(I.undelivered(p)).map(send)); p._q = []; };
const claim = (id) => { const p = newPort(); p._g = id; byId.set(id, p); N.portClaim(id); return p; };
const open = (m) => { try { const { data, ports } = unpack(m, m.cross ? makeBridgePort : claim); const e = new MessageEvent("message", { ports }); e.data = data; return e; } catch (e) { return new MessageEvent("messageerror"); } };

// ---- BroadcastChannel
const channels = new Set();
class BroadcastChannel extends EventTarget {
  constructor(name) { if (!arguments.length) throw new TypeError("BroadcastChannel: 1 argument required"); super(); hide(this, "_name", String(name)); hide(this, "_shut", false); channels.add(this); }
  get name() { return this._name; }
  postMessage(d) { if (this._shut) throw new DOMException("The channel is closed", "InvalidStateError"); const m = pack(d); for (const c of channels) if (c !== this && c._name === this._name) I.deliver(c, m); N.shout(this._name, ...send(m)); }
  close() { this._shut = true; channels.delete(this); }
}
on(BroadcastChannel.prototype, "message", "messageerror");

// ---- workers, from the outside
const workers = new Set(); let shared = false;
class Worker extends EventTarget {
  constructor(url, o = {}) {
    if (!arguments.length) throw new TypeError("Worker: 1 argument required"); super(); o = o || {}; const type = o.type === undefined ? "classic" : String(o.type); if (type !== "classic" && type !== "module") throw new TypeError("Not a type of worker: " + type);
    const u = I.resolveOr(String(url)); if (!u) throw new DOMException("Not an address: " + url, "SyntaxError"); const own = u.startsWith("data:") || I.originOf(u) === I.origin();
    // Workers can use the blobs of the page, so from now on both sides see them
    if (!shared) { shared = true; for (const [k, b] of blobs) N.blobPut(k, b.type, b._b); I.shareBlobs(); }
    const id = N.portPair(), p = newPort(); p._g = id; byId.set(id, p); p._w = this; p._live = true; N.portSend(id + 1, []); this._p = p; workers.add(this); this._id = 0;
    let code = null; if (u.startsWith("blob:")) { const b = I.blob(u); code = b ? N.fromUtf8(b._b) : undefined; }
    if (own && code !== undefined) this._id = N.worker(u, code, o.name === undefined ? "" : String(o.name), type === "module", id + 1);
    if (!this._id) timer(() => { this.terminate(); fire(this, new Event("error")); }, 0, [], false);
  }
  postMessage(d, t) { if (!arguments.length) throw new TypeError("postMessage: 1 argument required"); this._p.postMessage(d, t); }
  terminate() { if (!workers.delete(this)) return; if (this._id) N.workerStop(this._id); this._p.close(); I.forget(this); }
}
on(Worker.prototype, "message", "messageerror", "error");
// A worker says that something went wrong
const trouble = (w, e) => { const ev = e.message === undefined ? new Event("error", { cancelable: true }) : new G.ErrorEvent("error", { message: e.message, filename: e.file || "", lineno: e.line || 0, colno: e.column || 0, cancelable: true }); fire(w, ev); if (e.end) w.terminate(); };

// ---- workers, from the inside
const KEEP = "self postMessage close name onmessage onmessageerror onerror importScripts location navigator performance fetch Request Response Headers FormData Blob File FileReader FileReaderSync URL URLSearchParams TextEncoder TextDecoder Event EventTarget ErrorEvent MessageEvent CloseEvent ProgressEvent PromiseRejectionEvent CustomEvent AbortController AbortSignal DOMException XMLHttpRequest XMLHttpRequestUpload XMLHttpRequestEventTarget WebSocket Worker MessagePort MessageChannel BroadcastChannel setTimeout setInterval clearTimeout clearInterval requestAnimationFrame cancelAnimationFrame queueMicrotask structuredClone reportError atob btoa crypto Crypto CryptoKey SubtleCrypto console scheduler origin isSecureContext crossOriginIsolated createImageBitmap ImageBitmap ImageData OffscreenCanvas OffscreenCanvasRenderingContext2D CanvasGradient CanvasPattern TextMetrics Path2D DOMMatrix DOMMatrixReadOnly DOMPoint DOMPointReadOnly DOMRect DOMRectReadOnly DOMQuad FontFace FontFaceSet ReadableStream ReadableStreamDefaultReader ReadableStreamBYOBReader ReadableStreamDefaultController WritableStream WritableStreamDefaultWriter WritableStreamDefaultController TransformStream TransformStreamDefaultController CountQueuingStrategy ByteLengthQueuingStrategy TextEncoderStream TextDecoderStream CompressionStream DecompressionStream PerformanceObserver Performance PerformanceEntry PerformanceMark PerformanceMeasure addEventListener removeEventListener dispatchEvent __import".split(" ");
function begin(url, code, name, module, port, builtin) {
  const keep = new Set(KEEP); for (const k of Object.getOwnPropertyNames(G)) if (!builtin.has(k) && !keep.has(k)) delete G[k];
  shared = true; I.shareBlobs();
  class WorkerGlobalScope extends EventTarget { constructor() { super(); throw new TypeError("Illegal constructor"); } } class DedicatedWorkerGlobalScope extends WorkerGlobalScope {} class WorkerLocation {} class WorkerNavigator {}
  for (const [k, v] of Object.entries({ WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation, WorkerNavigator })) hide(G, k, v);
  try { Object.setPrototypeOf(G, DedicatedWorkerGlobalScope.prototype); } catch {} for (const C of [WorkerGlobalScope, DedicatedWorkerGlobalScope]) Object.defineProperty(C, Symbol.hasInstance, { value: (x) => x === G });
  const here = N.url(url, "") || [url], loc = new WorkerLocation(); ["href", "protocol", , , "host", "hostname", "port", "pathname", "search", "hash", "origin"].forEach((k, i) => Object.defineProperty(loc, k, { value: here[i], enumerable: true })); hide(loc, "toString", () => here[0]); Object.defineProperty(G, "location", { value: loc, enumerable: true, configurable: true });
  const nav = G.navigator; Object.defineProperty(G, "navigator", { value: Object.assign(new WorkerNavigator(), Object.fromEntries(["userAgent", "appName", "appVersion", "appCodeName", "product", "platform", "language", "languages", "onLine", "hardwareConcurrency"].map((k) => [k, nav[k]]))), configurable: true });
  Object.defineProperty(G, "self", { get: () => G, configurable: true, enumerable: true }); G.name = name; G.origin = here[10] ?? "null"; I.fonts(G);
  const p = claim(port); p._w = G; p._live = false;
  hide(G, "postMessage", function postMessage(d, t) { if (ended) return void pack(d, listOf(t)); if (!arguments.length) throw new TypeError("postMessage: 1 argument required"); p.postMessage(d, t); }); hide(G, "close", () => { ended = true; p._q = []; N.workerEnd(); });
  hide(G, "importScripts", (...l) => { if (module) throw new TypeError("A module worker uses import"); const all = l.map((u) => { const r = I.resolveOr(String(u)); if (!r) throw new DOMException("Not an address: " + u, "SyntaxError"); return r; }); for (const u of all) { const [st, at, , b] = I.loadNow(u); if (!(st >= 200 && st < 300)) throw new DOMException("Could not load " + u, "NetworkError"); N.run(N.fromUtf8(b), at || u); } });
  let ended = false; const say = (o) => N.portPost(p._g, "!" + JSON.stringify(o), []);
  // A script that cannot be read is a plain event, without a message
  const first = (text, at) => { let bad = null; try { N.run(text, at); } catch (e) { if (e instanceof SyntaxError && e.sourceURL === at) bad = e; else report(e); } if (bad) { N.log(2, "Uncaught " + bad); return lost(); } if (!ended) p.start(); };
  I.onTrouble((e) => say({ message: e instanceof Error || e instanceof DOMException ? (e.name || "Error") + ": " + e.message : "Uncaught " + String(e), file: e && e.sourceURL || url, line: e && e.line || 0, column: e && e.column || 0 }));
  const lost = () => { say({ end: true }); N.workerEnd(); };
  if (module) { (async () => { let m; try { m = await (code === null ? I.fetchModule(url) : I.prepare(url, code, url)); await I.link(m); } catch (e) { return e instanceof SyntaxError ? (say({ message: String(e), end: true }), N.workerEnd()) : lost(); } try { await I.evaluate(m); } catch (e) { report(e); } p.start(); })(); }
  else if (code !== null) first(code, url);
  else I.load(url, "GET", "", null, (st, u, h, b) => { if (st >= 200 && st < 300) first(N.fromUtf8(b), u); else lost(); }, false);
}

return {
  classes: { MessagePort, MessageChannel, BroadcastChannel, Worker, structuredClone }, begin, pack, packCross, randId, listOf, open,
  bridgeMail(bid, ports, text, parts) { const p = bridges.get(bid); if (p && !p._shut) arrive(p, { cross: true, tree: JSON.parse(text), parts, ports }); },
  // Says whether this heap still has the port
  mail(id, text, parts) { const p = byId.get(id); if (!p) return false; if (text[0] === "!") trouble(p._w, JSON.parse(text.slice(1))); else arrive(p, read(text, parts)); return true; },
  shout(name, text, parts) { const l = [...channels].filter((c) => c._name === name); if (l.length) { const m = read(text, parts); for (const c of l) I.deliver(c, m); } },
  // A worker's port speaks for the worker
  target: (p) => p._w || p,
};
}
