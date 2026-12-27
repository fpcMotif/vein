// Vein's Node.js runtime & built-in module library, compiled by JavaScriptCore alongside user programs.
// Heavy built-in modules and Web classes initialize lazily on first require(), import, or property read.
"use strict";
{
const G = globalThis, N = G.__vein_node || {}; delete G.__vein_node;

const def = (o, k, v) => {
  if (o === G && typeof v === "function" && v.prototype && !Object.hasOwn(v.prototype, Symbol.toStringTag)) {
    Object.defineProperty(v.prototype, Symbol.toStringTag, { value: k, configurable: true });
  }
  return Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false });
};
const lazy = (o, k, get, enumerable = false) => Object.defineProperty(o, k, {
  configurable: true, enumerable,
  get() { const v = get(); Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable }); return v; },
  set(v) { Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable }); },
});
const lazyGroup = (names, load) => {
  let cache = null;
  for (const k of names) lazy(G, k, () => (cache || (cache = load()))[k]);
};
const sysErr = (code, syscall, path, msg) => {
  const text = code + ": " + (msg || code) + (syscall ? ", " + syscall : "") + (path ? " '" + path + "'" : "");
  const e = new Error(text); e.code = code; if (syscall) e.syscall = syscall; if (path) e.path = path; return e;
};
const codeErr = (Cls, code, msg) => { const e = new Cls(msg); e.code = code; return e; };
const normErr = (e) => {
  if (!e || e instanceof Error) return e || null;
  if (typeof e === "string") { const m = /^([A-Z0-9_]+):\s*(.*)$/.exec(e); return m ? sysErr(m[1], "", "", m[2]) : new Error(e); }
  const out = new Error(e.message || e.code || "System error");
  for (const k of ["code", "errno", "syscall", "path", "dest"]) if (e[k] !== undefined) out[k] = e[k];
  return out;
};
const nowMs = () => N.now ? N.now() : Date.now() - tOrigin;
const tOrigin = N.timeOrigin !== undefined ? N.timeOrigin : Date.now();

// ---- UTF-8, Hex, Base64, Base64url, Latin1, CP1252 codecs
function jsUtf8Encode(s) {
  s = String(s);
  const len = s.length;
  let out = new Uint8Array(len * 3), at = 0;
  for (let i = 0; i < len; i++) {
    let c = s.charCodeAt(i);
    if (c < 0x80) { out[at++] = c; continue; }
    if (c < 0x800) { out[at++] = 0xc0 | (c >> 6); out[at++] = 0x80 | (c & 63); continue; }
    if (c >= 0xd800 && c <= 0xdbff) {
      if (i + 1 < len) {
        const c2 = s.charCodeAt(i + 1);
        if (c2 >= 0xdc00 && c2 <= 0xdfff) {
          c = 0x10000 + ((c - 0xd800) << 10) + (c2 - 0xdc00); i++;
          out[at++] = 0xf0 | (c >> 18); out[at++] = 0x80 | ((c >> 12) & 63); out[at++] = 0x80 | ((c >> 6) & 63); out[at++] = 0x80 | (c & 63);
          continue;
        }
      }
      c = 0xfffd;
    } else if (c >= 0xdc00 && c <= 0xdfff) c = 0xfffd;
    out[at++] = 0xe0 | (c >> 12); out[at++] = 0x80 | ((c >> 6) & 63); out[at++] = 0x80 | (c & 63);
  }
  return out.subarray(0, at);
}
function jsUtf8Decode(u, fatal = false) {
  let out = "", i = 0; const n = u.length;
  const bad = () => { if (fatal) throw new TypeError("The encoded data was not valid utf-8"); return "\ufffd"; };
  while (i < n) {
    const b0 = u[i++];
    if (b0 < 0x80) { out += String.fromCharCode(b0); continue; }
    if (b0 >= 0xc2 && b0 < 0xe0) {
      if (i >= n) { out += bad(); break; }
      const b1 = u[i]; if ((b1 & 0xc0) !== 0x80) { out += bad(); continue; }
      i++; out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f)); continue;
    }
    if (b0 >= 0xe0 && b0 < 0xf0) {
      if (i >= n) { out += bad(); break; }
      const b1 = u[i];
      if ((b1 & 0xc0) !== 0x80 || (b0 === 0xe0 && b1 < 0xa0) || (b0 === 0xed && b1 >= 0xa0)) { out += bad(); continue; }
      if (i + 1 >= n) { i++; out += bad(); break; }
      const b2 = u[i + 1]; if ((b2 & 0xc0) !== 0x80) { i++; out += bad(); continue; }
      i += 2; out += String.fromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f)); continue;
    }
    if (b0 >= 0xf0 && b0 <= 0xf4) {
      if (i >= n) { out += bad(); break; }
      const b1 = u[i];
      if ((b1 & 0xc0) !== 0x80 || (b0 === 0xf0 && b1 < 0x90) || (b0 === 0xf4 && b1 >= 0x90)) { out += bad(); continue; }
      if (i + 1 >= n) { i++; out += bad(); break; }
      const b2 = u[i + 1]; if ((b2 & 0xc0) !== 0x80) { i++; out += bad(); continue; }
      if (i + 2 >= n) { i += 2; out += bad(); break; }
      const b3 = u[i + 2]; if ((b3 & 0xc0) !== 0x80) { i += 2; out += bad(); continue; }
      i += 3;
      const cp = (((b0 & 7) << 18) | ((b1 & 63) << 12) | ((b2 & 63) << 6) | (b3 & 63)) - 0x10000;
      out += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff)); continue;
    }
    out += bad();
  }
  return out;
}
const utf8Enc = (s) => N.utf8 ? N.utf8(String(s)) : jsUtf8Encode(s);
const utf8Dec = (u) => N.fromUtf8 ? N.fromUtf8(u) : jsUtf8Decode(u, false);

const HEX_STR = "0123456789abcdef";
const HEX_LUT = new Array(256); for (let i = 0; i < 256; i++) HEX_LUT[i] = HEX_STR[i >> 4] + HEX_STR[i & 15];
const unhex = (c) => c >= 48 && c <= 57 ? c - 48 : c >= 97 && c <= 102 ? c - 87 : c >= 65 && c <= 70 ? c - 55 : -1;
const hexEncode = (u) => {
  if (N.hexEncode) return N.hexEncode(u);
  let s = ""; for (let i = 0; i < u.length; i++) s += HEX_LUT[u[i]]; return s;
};
const hexDecode = (s) => {
  s = String(s);
  if (N.hexDecode) return N.hexDecode(s);
  const max = s.length >>> 1, out = new Uint8Array(max); let at = 0;
  for (let i = 0; i < max; i++) {
    const hi = unhex(s.charCodeAt(i * 2)), lo = unhex(s.charCodeAt(i * 2 + 1));
    if (hi < 0 || lo < 0) break;
    out[at++] = (hi << 4) | lo;
  }
  return at === max ? out : out.subarray(0, at);
};

const B64_STD = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_URL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const B64_REV = new Int16Array(128).fill(-1);
for (let i = 0; i < 64; i++) { B64_REV[B64_STD.charCodeAt(i)] = i; B64_REV[B64_URL.charCodeAt(i)] = i; }
function b64Encode(u, urlSafe = false) {
  if (N.base64Encode) return N.base64Encode(u, urlSafe);
  const a = urlSafe ? B64_URL : B64_STD, n = u.length;
  let o = "", i = 0;
  for (; i + 2 < n; i += 3) {
    const v = (u[i] << 16) | (u[i + 1] << 8) | u[i + 2];
    o += a[(v >> 18) & 63] + a[(v >> 12) & 63] + a[(v >> 6) & 63] + a[v & 63];
  }
  if (i < n) {
    const b0 = u[i], b1 = i + 1 < n ? u[i + 1] : 0;
    o += a[b0 >> 2] + a[((b0 & 3) << 4) | (b1 >> 4)];
    if (i + 1 < n) o += a[(b1 & 15) << 2] + (urlSafe ? "" : "=");
    else if (!urlSafe) o += "==";
  }
  return o;
}
function b64Decode(s, strict = false) {
  s = String(s);
  if (!strict && N.base64Decode) return N.base64Decode(s, false);
  let clean = "";
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c === 32 || c === 9 || c === 10 || c === 13 || c === 12) continue;
    if (c === 61) { if (!strict) break; continue; }
    if (c < 128 && B64_REV[c] >= 0) clean += s[i];
    else if (strict) throw new DOMException("Invalid character in base64 string", "InvalidCharacterError");
  }
  if (strict && clean.length % 4 === 1) throw new DOMException("Invalid base64 length", "InvalidCharacterError");
  const validLen = clean.length % 4 === 1 ? clean.length - 1 : clean.length;
  const out = new Uint8Array(Math.floor(validLen * 3 / 4));
  let at = 0, bits = 0, acc = 0;
  for (let i = 0; i < validLen; i++) {
    acc = (acc << 6) | B64_REV[clean.charCodeAt(i)];
    bits += 6;
    if (bits >= 8) { bits -= 8; out[at++] = (acc >> bits) & 255; }
  }
  return at === out.length ? out : out.subarray(0, at);
}
const latin1Decode = (u) => {
  let s = ""; for (let i = 0; i < u.length; i += 8192) s += String.fromCharCode.apply(null, u.subarray(i, i + 8192)); return s;
};
const asciiDecode = (u) => {
  let s = "";
  for (let i = 0; i < u.length; i++) s += String.fromCharCode(u[i] & 0x7f);
  return s;
};
const utf16leDecode = (u) => {
  const n = u.length >>> 1; let s = "";
  for (let i = 0; i < n; i++) s += String.fromCharCode(u[i * 2] | (u[i * 2 + 1] << 8));
  return s;
};
const CP1252 = "\u20ac\x81\u201a\u0192\u201e\u2026\u2020\u2021\u02c6\u2030\u0160\u2039\u0152\x8d\u017d\x8f\x90\u2018\u2019\u201c\u201d\u2022\u2013\u2014\u02dc\u2122\u0161\u203a\u0153\x9d\u017e\u0178";

// ---- DOMException, Event, EventTarget, CustomEvent, AbortSignal, AbortController
const DOM_CODES = { IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NoModificationAllowedError: 7, NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11, SyntaxError: 12, InvalidModificationError: 13, NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18, NetworkError: 19, AbortError: 20, URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23, DataCloneError: 25 };
class DOMException extends Error {
  constructor(message = "", name = "Error") {
    super(String(message));
    this.name = String(name);
    this.code = DOM_CODES[this.name] || 0;
  }
}
for (const [k, v] of [["INDEX_SIZE_ERR", 1], ["HIERARCHY_REQUEST_ERR", 3], ["WRONG_DOCUMENT_ERR", 4], ["INVALID_CHARACTER_ERR", 5], ["NOT_FOUND_ERR", 8], ["NOT_SUPPORTED_ERR", 9], ["INVALID_STATE_ERR", 11], ["SYNTAX_ERR", 12], ["INVALID_MODIFICATION_ERR", 13], ["NAMESPACE_ERR", 14], ["INVALID_ACCESS_ERR", 15], ["SECURITY_ERR", 18], ["NETWORK_ERR", 19], ["ABORT_ERR", 20], ["URL_MISMATCH_ERR", 21], ["QUOTA_EXCEEDED_ERR", 22], ["TIMEOUT_ERR", 23], ["DATA_CLONE_ERR", 25]]) {
  DOMException[k] = DOMException.prototype[k] = v;
}
def(G, "DOMException", DOMException);

def(G, "btoa", function btoa(s) {
  s = String(s); const u = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); if (c > 255) throw new DOMException("Invalid character", "InvalidCharacterError"); u[i] = c; }
  return b64Encode(u, false);
});
def(G, "atob", function atob(s) {
  s = String(s).replace(/[\t\n\f\r ]+/g, "");
  if (s.length % 4 === 0) s = s.replace(/==?$/, "");
  if (s.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(s)) throw new DOMException("Invalid base64", "InvalidCharacterError");
  return latin1Decode(b64Decode(s, true));
});

class TextEncoder {
  get encoding() { return "utf-8"; }
  encode(s = "") { const u = utf8Enc(String(s)); return u.constructor === Uint8Array && u.byteOffset === 0 && u.byteLength === u.buffer.byteLength ? u : new Uint8Array(u); }
  encodeInto(s, dest) {
    if (!(dest instanceof Uint8Array)) throw new TypeError("dest must be a Uint8Array");
    s = String(s); const len = s.length, cap = dest.length;
    let read = 0, written = 0;
    while (read < len) {
      let c = s.charCodeAt(read);
      if (c < 0x80) { if (written + 1 > cap) break; dest[written++] = c; read++; continue; }
      if (c < 0x800) { if (written + 2 > cap) break; dest[written++] = 0xc0 | (c >> 6); dest[written++] = 0x80 | (c & 63); read++; continue; }
      if (c >= 0xd800 && c <= 0xdbff && read + 1 < len) {
        const c2 = s.charCodeAt(read + 1);
        if (c2 >= 0xdc00 && c2 <= 0xdfff) {
          if (written + 4 > cap) break;
          const cp = 0x10000 + ((c - 0xd800) << 10) + (c2 - 0xdc00);
          dest[written++] = 0xf0 | (cp >> 18); dest[written++] = 0x80 | ((cp >> 12) & 63); dest[written++] = 0x80 | ((cp >> 6) & 63); dest[written++] = 0x80 | (cp & 63);
          read += 2; continue;
        }
      }
      if (written + 3 > cap) break;
      if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
      dest[written++] = 0xe0 | (c >> 12); dest[written++] = 0x80 | ((c >> 6) & 63); dest[written++] = 0x80 | (c & 63); read++;
    }
    return { read, written };
  }
}
const ENC_LABELS = {
  "utf-8": "utf-8", utf8: "utf-8", "unicode-1-1-utf-8": "utf-8",
  "utf-16le": "utf-16le", utf16le: "utf-16le", "utf-16": "utf-16le", "ucs-2": "utf-16le", ucs2: "utf-16le",
  "utf-16be": "utf-16be",
  "windows-1252": "windows-1252", cp1252: "windows-1252", "iso-8859-1": "windows-1252", latin1: "windows-1252", ascii: "windows-1252", "us-ascii": "windows-1252",
};
class TextDecoder {
  constructor(label = "utf-8", opts) {
    const raw = String(label).trim().toLowerCase();
    const norm = N.encoding
      ? N.encoding(raw)
      : (ENC_LABELS[raw] || (N.decode && raw !== "replacement" && N.decode(new Uint8Array(0), raw, false) !== null ? raw : null));
    if (!norm) throw codeErr(RangeError, "ERR_ENCODING_NOT_SUPPORTED", 'The "' + label + '" encoding is not supported');
    this.encoding = norm;
    this.fatal = !!(opts && opts.fatal);
    this.ignoreBOM = !!(opts && opts.ignoreBOM);
    this._rest = null; this._begun = false;
  }
  decode(input, opts) {
    let u = input === undefined ? new Uint8Array(0) : isAnyAB(input) ? new Uint8Array(input) : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : (() => { throw new TypeError("Input must be BufferSource"); })();
    if (this._rest) { const j = new Uint8Array(this._rest.length + u.length); j.set(this._rest); j.set(u, this._rest.length); u = j; this._rest = null; }
    const stream = !!(opts && opts.stream);
    if (stream && this.encoding === "utf-8" && u.length) {
      let i = u.length - 1, k = 0;
      while (i >= 0 && k < 3 && (u[i] & 0xc0) === 0x80) { i--; k++; }
      if (i >= 0 && u[i] >= 0xc2 && u[i] <= 0xf4) {
        const need = u[i] >= 0xf0 ? 4 : u[i] >= 0xe0 ? 3 : 2;
        if (k + 1 < need) { this._rest = u.slice(i); u = u.subarray(0, i); }
      }
    } else if (stream && (this.encoding === "utf-16le" || this.encoding === "utf-16be") && (u.length & 1)) {
      this._rest = u.slice(u.length - 1); u = u.subarray(0, u.length - 1);
    }
    let s;
    if (N.decode) {
      s = N.decode(u, this.encoding, this.fatal);
      if (s === null) throw new TypeError("The encoded data was not valid " + this.encoding);
    } else if (this.encoding === "utf-8") {
      s = jsUtf8Decode(u, this.fatal);
    } else if (this.encoding === "utf-16le") {
      if (this.fatal && (u.length & 1)) throw new TypeError("Odd byte length for utf-16le");
      s = utf16leDecode(u);
    } else if (this.encoding === "utf-16be") {
      if (this.fatal && (u.length & 1)) throw new TypeError("Odd byte length for utf-16be");
      const n = u.length >>> 1; s = ""; for (let i = 0; i < n; i++) s += String.fromCharCode((u[i * 2] << 8) | u[i * 2 + 1]);
    } else {
      s = "";
      for (let i = 0; i < u.length; i++) { const b = u[i]; s += b >= 0x80 && b <= 0x9f ? CP1252[b - 0x80] : String.fromCharCode(b); }
    }
    if (!this._begun && !this.ignoreBOM && s.charCodeAt(0) === 0xfeff) s = s.slice(1);
    this._begun = stream && (this._begun || s !== "");
    return s;
  }
}
def(G, "TextEncoder", TextEncoder);
def(G, "TextDecoder", TextDecoder);

class Event {
  constructor(type, o) {
    if (!arguments.length) throw new TypeError("1 argument required");
    this.type = String(type); this.bubbles = !!(o && o.bubbles); this.cancelable = !!(o && o.cancelable); this.composed = !!(o && o.composed);
    this.target = null; this.currentTarget = null; this.eventPhase = 0; this.timeStamp = nowMs(); this.isTrusted = false;
    this._stop = 0; this.defaultPrevented = false; this._passive = false;
  }
  preventDefault() { if (this.cancelable && !this._passive) this.defaultPrevented = true; }
  stopPropagation() { this._stop |= 1; }
  stopImmediatePropagation() { this._stop |= 3; }
  composedPath() { return this.currentTarget ? [this.currentTarget] : []; }
  get srcElement() { return this.target; }
  get cancelBubble() { return !!(this._stop & 1); } set cancelBubble(v) { if (v) this._stop |= 1; }
  get returnValue() { return !this.defaultPrevented; } set returnValue(v) { if (!v) this.preventDefault(); }
}
for (const [i, k] of ["NONE", "CAPTURING_PHASE", "AT_TARGET", "BUBBLING_PHASE"].entries()) {
  Event[k] = Event.prototype[k] = i;
}
class CustomEvent extends Event {
  constructor(type, o) { super(type, o); this.detail = o && o.detail !== undefined ? o.detail : null; }
}
class MessageEvent extends Event {
  constructor(type, o = {}) { super(type, o); this.data = o.data !== undefined ? o.data : null; this.origin = o.origin || ""; this.lastEventId = o.lastEventId || ""; this.source = o.source || null; this.ports = o.ports || []; }
}
class CloseEvent extends Event {
  constructor(type, o = {}) { super(type, o); this.code = o.code || 0; this.reason = o.reason || ""; this.wasClean = !!o.wasClean; }
}
class ErrorEvent extends Event {
  constructor(type, o = {}) { super(type, o); this.message = o.message || ""; this.filename = o.filename || ""; this.lineno = o.lineno || 0; this.colno = o.colno || 0; this.error = o.error !== undefined ? o.error : null; }
}
class EventTarget {
  addEventListener(type, fn, o) {
    if (o && typeof o === "object" && o.signal !== undefined && !(o.signal instanceof AbortSignal)) throw new TypeError("signal must be an AbortSignal");
    if (fn == null) return;
    type = String(type);
    const capture = typeof o === "boolean" ? o : !!(o && o.capture);
    const h = this._et || (this._et = new Map());
    let list = h.get(type); if (!list) h.set(type, list = []);
    for (const e of list) if (!e.off && e.fn === fn && e.capture === capture) return;
    if (o && o.signal) { if (o.signal.aborted) return; o.signal.addEventListener("abort", () => this.removeEventListener(type, fn, o), { once: true }); }
    list.push({ fn, capture, once: !!(o && o.once), passive: !!(o && o.passive), off: false });
  }
  removeEventListener(type, fn, o) {
    const list = this._et && this._et.get(String(type)); if (!list) return;
    const capture = typeof o === "boolean" ? o : !!(o && o.capture);
    for (let i = 0; i < list.length; i++) {
      if (!list[i].off && list[i].fn === fn && list[i].capture === capture) { list[i].off = true; list.splice(i, 1); return; }
    }
  }
  dispatchEvent(ev) {
    if (!(ev instanceof Event)) throw new TypeError("Expected an Event");
    ev.target = this; ev.currentTarget = this; ev.eventPhase = 2;
    const list = this._et && this._et.get(ev.type);
    if (list && list.length) {
      for (const r of list.slice()) {
        if (r.off) continue;
        if (r.once) this.removeEventListener(ev.type, r.fn, r.capture);
        ev._passive = r.passive;
        try { if (typeof r.fn === "function") r.fn.call(this, ev); else if (r.fn && typeof r.fn.handleEvent === "function") r.fn.handleEvent(ev); }
        catch (e) { uncaught(e); }
        ev._passive = false;
        if (ev._stop & 2) break;
      }
    }
    const prop = this["on" + ev.type];
    if (!(ev._stop & 2) && typeof prop === "function") {
      try { if (prop.call(this, ev) === false) ev.preventDefault(); } catch (e) { uncaught(e); }
    }
    ev.currentTarget = null; ev.eventPhase = 0; ev._stop = 0;
    return !ev.defaultPrevented;
  }
}
class AbortSignal extends EventTarget {
  constructor() { super(); this._aborted = false; this._reason = undefined; this.onabort = null; }
  get aborted() { return this._aborted; }
  get reason() { return this._reason; }
  throwIfAborted() { if (this._aborted) throw this._reason; }
  _trigger(reason) {
    if (this._aborted) return;
    this._aborted = true;
    this._reason = reason === undefined ? new DOMException("This operation was aborted", "AbortError") : reason;
    const kids = this._kids; this._kids = null;
    this.dispatchEvent(new Event("abort"));
    if (kids) for (const k of kids) k._trigger(this._reason);
  }
  static abort(reason) { const s = new AbortSignal(); s._trigger(reason); return s; }
  static timeout(ms) {
    const s = new AbortSignal();
    setTimeout(() => s._trigger(new DOMException("The operation was aborted due to timeout", "TimeoutError")), ms).unref();
    return s;
  }
  static any(signals) {
    const s = new AbortSignal(), list = [...signals];
    for (const x of list) { if (!(x instanceof AbortSignal)) throw new TypeError("Expected AbortSignal"); if (x._aborted) { s._trigger(x._reason); return s; } }
    for (const x of list) (x._kids || (x._kids = [])).push(s);
    return s;
  }
}
class AbortController {
  constructor() { this._s = new AbortSignal(); }
  get signal() { return this._s; }
  abort(reason) { this._s._trigger(reason); }
}
for (const [k, v] of Object.entries({ Event, CustomEvent, MessageEvent, CloseEvent, ErrorEvent, EventTarget, AbortSignal, AbortController })) def(G, k, v);

// ---- EventEmitter (node:events)
const kRejection = Symbol.for("nodejs.rejection");
const kErrorMonitor = Symbol("events.errorMonitor");
let defaultMaxListeners = 10, globalCaptureRejections = false;

function EventEmitter(opts) {
  if (!(this instanceof EventEmitter)) return new EventEmitter(opts);
  this._events = Object.create(null);
  this._eventsCount = 0;
  this._maxListeners = undefined;
  this._captureRejections = opts && opts.captureRejections !== undefined ? !!opts.captureRejections : false;
}
EventEmitter.EventEmitter = EventEmitter;
EventEmitter.captureRejectionSymbol = kRejection;
EventEmitter.errorMonitor = kErrorMonitor;
Object.defineProperty(EventEmitter, "defaultMaxListeners", {
  enumerable: true, configurable: true,
  get: () => defaultMaxListeners,
  set(n) { if (typeof n !== "number" || n < 0 || Number.isNaN(n)) throw new RangeError("defaultMaxListeners must be a non-negative number"); defaultMaxListeners = n; },
});
Object.defineProperty(EventEmitter, "captureRejections", {
  enumerable: true, configurable: true,
  get: () => globalCaptureRejections,
  set(v) { globalCaptureRejections = !!v; },
});

function addListenerInternal(ee, type, fn, prepend) {
  if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "listener" argument must be of type function');
  let evs = ee._events;
  if (!evs) { evs = ee._events = Object.create(null); ee._eventsCount = 0; }
  if (evs.newListener !== undefined) ee.emit("newListener", type, fn.listener || fn);
  const existing = evs[type];
  if (existing === undefined) { evs[type] = fn; ee._eventsCount++; }
  else if (typeof existing === "function") evs[type] = prepend ? [fn, existing] : [existing, fn];
  else if (prepend) existing.unshift(fn); else existing.push(fn);
  return ee;
}
function wrapOnce(ee, type, fn) {
  let fired = false;
  function g(...args) { ee.removeListener(type, g); if (!fired) { fired = true; return fn.apply(ee, args); } }
  g.listener = fn;
  return g;
}
function handleCaptureRejection(ee, err, type, args) {
  const handler = ee[kRejection];
  if (typeof handler === "function") handler.call(ee, err, type, ...args);
  else {
    const prev = ee._captureRejections; ee._captureRejections = false;
    try { ee.emit("error", err); } finally { ee._captureRejections = prev; }
  }
}

EventEmitter.prototype.setMaxListeners = function setMaxListeners(n) {
  if (typeof n !== "number" || n < 0 || Number.isNaN(n)) throw new RangeError("n must be a non-negative number");
  this._maxListeners = n; return this;
};
EventEmitter.prototype.getMaxListeners = function getMaxListeners() {
  return this._maxListeners === undefined ? defaultMaxListeners : this._maxListeners;
};
EventEmitter.prototype.addListener = EventEmitter.prototype.on = function on(type, fn) { return addListenerInternal(this, type, fn, false); };
EventEmitter.prototype.prependListener = function prependListener(type, fn) { return addListenerInternal(this, type, fn, true); };
EventEmitter.prototype.once = function once(type, fn) {
  if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "listener" argument must be of type function');
  return addListenerInternal(this, type, wrapOnce(this, type, fn), false);
};
EventEmitter.prototype.prependOnceListener = function prependOnceListener(type, fn) {
  if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "listener" argument must be of type function');
  return addListenerInternal(this, type, wrapOnce(this, type, fn), true);
};
EventEmitter.prototype.removeListener = EventEmitter.prototype.off = function off(type, fn) {
  if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "listener" argument must be of type function');
  const evs = this._events; if (!evs) return this;
  const list = evs[type]; if (list === undefined) return this;
  let origFn = null;
  if (list === fn || list.listener === fn) {
    origFn = list.listener || list;
    if (--this._eventsCount === 0) this._events = Object.create(null); else delete evs[type];
    if (evs.removeListener) this.emit("removeListener", type, origFn);
  } else if (typeof list !== "function") {
    let pos = -1;
    for (let i = list.length - 1; i >= 0; i--) if (list[i] === fn || list[i].listener === fn) { pos = i; origFn = list[i].listener || list[i]; break; }
    if (pos < 0) return this;
    list.splice(pos, 1);
    if (list.length === 1) evs[type] = list[0];
    else if (list.length === 0) { delete evs[type]; this._eventsCount--; }
    if (evs.removeListener !== undefined) this.emit("removeListener", type, origFn);
  }
  return this;
};
EventEmitter.prototype.removeAllListeners = function removeAllListeners(type) {
  const evs = this._events; if (!evs) return this;
  if (!evs.removeListener) {
    if (arguments.length === 0) { this._events = Object.create(null); this._eventsCount = 0; }
    else if (evs[type] !== undefined) { if (--this._eventsCount === 0) this._events = Object.create(null); else delete evs[type]; }
    return this;
  }
  if (arguments.length === 0) {
    for (const k of Reflect.ownKeys(evs)) if (k !== "removeListener") this.removeAllListeners(k);
    this.removeAllListeners("removeListener");
    this._events = Object.create(null); this._eventsCount = 0;
    return this;
  }
  const listeners = evs[type];
  if (typeof listeners === "function") this.removeListener(type, listeners);
  else if (listeners !== undefined) for (let i = listeners.length - 1; i >= 0; i--) this.removeListener(type, listeners[i]);
  return this;
};
EventEmitter.prototype.emit = function emit(type, ...args) {
  let doError = type === "error";
  const evs = this._events;
  if (evs !== undefined) {
    if (doError && evs[kErrorMonitor] !== undefined) this.emit(kErrorMonitor, ...args);
    doError = doError && evs.error === undefined;
  } else if (!doError) return false;
  if (doError) {
    const er = args[0];
    if (er instanceof Error) throw er;
    throw codeErr(Error, "ERR_UNHANDLED_ERROR", "Unhandled error." + (er !== undefined ? " (" + String(er) + ")" : ""));
  }
  const handler = evs[type];
  if (handler === undefined) return false;
  const cap = this._captureRejections || globalCaptureRejections;
  if (typeof handler === "function") {
    const r = handler.apply(this, args);
    if (cap && r != null && typeof r.then === "function") r.then(undefined, (e) => handleCaptureRejection(this, e, type, args));
  } else {
    const copy = handler.slice();
    for (let i = 0; i < copy.length; i++) {
      const r = copy[i].apply(this, args);
      if (cap && r != null && typeof r.then === "function") r.then(undefined, (e) => handleCaptureRejection(this, e, type, args));
    }
  }
  return true;
};
EventEmitter.prototype.rawListeners = function rawListeners(type) {
  const evs = this._events; if (!evs) return [];
  const h = evs[type]; if (h === undefined) return [];
  return typeof h === "function" ? [h] : h.slice();
};
EventEmitter.prototype.listeners = function listeners(type) {
  const evs = this._events; if (!evs) return [];
  const h = evs[type]; if (h === undefined) return [];
  return typeof h === "function" ? [h.listener || h] : h.map((f) => f.listener || f);
};
EventEmitter.prototype.listenerCount = function listenerCount(type, fn) {
  const evs = this._events; if (!evs) return 0;
  const h = evs[type]; if (h === undefined) return 0;
  if (typeof h === "function") return fn ? (h === fn || h.listener === fn ? 1 : 0) : 1;
  if (!fn) return h.length;
  let c = 0; for (const x of h) if (x === fn || x.listener === fn) c++; return c;
};
EventEmitter.prototype.eventNames = function eventNames() {
  return this._eventsCount > 0 && this._events ? Reflect.ownKeys(this._events) : [];
};
EventEmitter.listenerCount = (ee, type) => typeof ee.listenerCount === "function" ? ee.listenerCount(type) : EventEmitter.prototype.listenerCount.call(ee, type);
EventEmitter.getEventListeners = (ee, type) => {
  if (typeof ee.listeners === "function") return ee.listeners(type);
  if (ee instanceof EventTarget) return ((ee._et && ee._et.get(String(type))) || []).map((x) => x.fn);
  throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "emitter must be an EventEmitter or EventTarget");
};
EventEmitter.setMaxListeners = (n = defaultMaxListeners, ...targets) => {
  if (typeof n !== "number" || n < 0 || Number.isNaN(n)) throw new RangeError("n must be a non-negative number");
  if (!targets.length) defaultMaxListeners = n;
  else for (const t of targets) if (t && typeof t.setMaxListeners === "function") t.setMaxListeners(n);
};
EventEmitter.once = function once(emitter, name, opts) {
  const sig = opts && opts.signal;
  if (sig) sig.throwIfAborted();
  return new Promise((resolve, reject) => {
    const isET = typeof emitter.addEventListener === "function" && typeof emitter.once !== "function";
    let onErr, onAbort;
    const clean = () => {
      if (onErr) emitter.removeListener("error", onErr);
      if (onAbort) sig.removeEventListener("abort", onAbort);
      if (isET) emitter.removeEventListener(name, onEv); else emitter.removeListener(name, onEv);
    };
    function onEv(...a) { clean(); resolve(a); }
    if (sig) { onAbort = () => { clean(); reject(sig.reason); }; sig.addEventListener("abort", onAbort, { once: true }); }
    if (isET) emitter.addEventListener(name, onEv, { once: true });
    else {
      emitter.once(name, onEv);
      if (name !== "error") { onErr = (err) => { clean(); reject(err); }; emitter.once("error", onErr); }
    }
  });
};
EventEmitter.on = function on(emitter, event, opts) {
  const sig = opts && opts.signal;
  if (sig) sig.throwIfAborted();
  const unconsumed = [], waiters = [];
  let error = null, finished = false;
  const isET = typeof emitter.addEventListener === "function" && typeof emitter.on !== "function";
  const handler = (...args) => { if (waiters.length) waiters.shift().resolve({ value: args, done: false }); else unconsumed.push(args); };
  const errHandler = (e) => {
    finished = true; error = e; clean();
    while (waiters.length) waiters.shift().reject(e);
  };
  const abortHandler = () => errHandler(sig.reason);
  const clean = () => {
    if (isET) emitter.removeEventListener(event, handler);
    else { emitter.removeListener(event, handler); if (event !== "error") emitter.removeListener("error", errHandler); }
    if (sig) sig.removeEventListener("abort", abortHandler);
  };
  if (isET) emitter.addEventListener(event, handler);
  else { emitter.on(event, handler); if (event !== "error") emitter.on("error", errHandler); }
  if (sig) sig.addEventListener("abort", abortHandler, { once: true });
  return {
    next() {
      if (unconsumed.length) return Promise.resolve({ value: unconsumed.shift(), done: false });
      if (error) { const e = error; error = null; return Promise.reject(e); }
      if (finished) return Promise.resolve({ value: undefined, done: true });
      return new Promise((resolve, reject) => waiters.push({ resolve, reject }));
    },
    return() {
      finished = true; clean();
      while (waiters.length) waiters.shift().resolve({ value: undefined, done: true });
      return Promise.resolve({ value: undefined, done: true });
    },
    throw(err) { finished = true; clean(); return Promise.reject(err); },
    [Symbol.asyncIterator]() { return this; },
  };
};

// ---- Event loop, process.nextTick, Timers, Immediates, Ref counting
let ntQ = [], ntHead = 0, drainingTicks = false;
let immQ = [], immHead = 0, refImmediates = 0;
const timerHeap = []; let timerSeq = 0, timerIdSeq = 1, refTimers = 0;
let refHandles = 0, beforeExitFired = false, exitEmitted = false;
const ioPending = new Map(); let nextReqId = 1;

function makeRef(initialRef = true) {
  let active = true, refed = !!initialRef;
  if (refed) refHandles++;
  return {
    ref() { if (active && !refed) { refed = true; refHandles++; } },
    unref() { if (active && refed) { refed = false; refHandles--; } },
    hasRef: () => active && refed,
    close() { if (active) { active = false; if (refed) { refed = false; refHandles--; } } },
    isActive: () => active,
  };
}
function registerIo(cb, ref = true) {
  const id = nextReqId++;
  if (ref) refHandles++;
  ioPending.set(id, { cb, ref });
  return id;
}

function formatErrStack(err, prefix = "Uncaught ") {
  if (!err || (typeof err !== "object" && typeof err !== "function")) return prefix + String(err);
  const name = err.name || "Error";
  const msg = err.message !== undefined && err.message !== "" ? String(err.message) : "";
  const head = msg ? name + ": " + msg : String(name);
  const st = typeof err.stack === "string" ? err.stack : "";
  if (!st) return head;
  return st.startsWith(head) ? st : head + "\n" + st;
}

function uncaught(err) {
  try {
    if (process.listenerCount("uncaughtExceptionMonitor") > 0) process.emit("uncaughtExceptionMonitor", err, "uncaughtException");
    if (process.listenerCount("uncaughtException") > 0) { process.emit("uncaughtException", err, "uncaughtException"); return; }
  } catch (e2) { err = e2; }
  const msg = formatErrStack(err, "Uncaught ");
  writeStderr(msg + "\n");
  process.exitCode = 1;
  emitExitOnce();
  if (N.exit) N.exit(1);
}

function nextTick(fn, ...args) {
  if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "callback" argument must be of type function');
  ntQ.push(fn, args);
}
function drainNextTicks() {
  if (drainingTicks) return;
  drainingTicks = true;
  try {
    while (ntHead < ntQ.length) {
      const fn = ntQ[ntHead], args = ntQ[ntHead + 1];
      ntQ[ntHead] = ntQ[ntHead + 1] = undefined;
      ntHead += 2;
      if (ntHead >= 2048 && ntHead * 2 >= ntQ.length) { ntQ = ntQ.slice(ntHead); ntHead = 0; }
      try { if (args.length === 0) fn(); else fn(...args); }
      catch (e) { uncaught(e); }
    }
    ntQ.length = 0; ntHead = 0;
  } finally { drainingTicks = false; }
}

const tLess = (a, b) => a._t < b._t || (a._t === b._t && a._seq < b._seq);
function pushTimer(x) {
  let i = timerHeap.push(x) - 1;
  while (i > 0) { const p = (i - 1) >> 1; if (!tLess(x, timerHeap[p])) break; timerHeap[i] = timerHeap[p]; i = p; }
  timerHeap[i] = x;
}
function popTimer() {
  const top = timerHeap[0], x = timerHeap.pop(), n = timerHeap.length;
  if (n) {
    let i = 0;
    for (;;) {
      let c = 2 * i + 1; if (c >= n) break;
      if (c + 1 < n && tLess(timerHeap[c + 1], timerHeap[c])) c++;
      if (!tLess(timerHeap[c], x)) break;
      timerHeap[i] = timerHeap[c]; i = c;
    }
    timerHeap[i] = x;
  }
  return top;
}
const timersById = new Map();
const TIMEOUT_MAX = 2147483647;
class Timeout {
  constructor(fn, ms, args, repeat) {
    this._id = timerIdSeq++;
    this._fn = typeof fn === "function" ? fn : new Function(String(fn));
    ms = +ms; if (!(ms >= 1 && ms <= TIMEOUT_MAX)) ms = 1; else ms = Math.trunc(ms);
    this._ms = ms;
    this._args = args;
    this._repeat = repeat;
    this._t = nowMs() + ms;
    this._seq = ++timerSeq;
    this._off = false;
    this._active = true;
    this._refed = true;
    refTimers++;
    timersById.set(this._id, this);
    pushTimer(this);
  }
  ref() { if (this._active && !this._refed) { this._refed = true; refTimers++; } return this; }
  unref() { if (this._active && this._refed) { this._refed = false; refTimers--; } return this; }
  hasRef() { return this._active && this._refed; }
  refresh() {
    if (!this._active) { this._active = true; if (this._refed) refTimers++; timersById.set(this._id, this); }
    this._off = false;
    this._t = nowMs() + this._ms;
    this._seq = ++timerSeq;
    pushTimer(this);
    return this;
  }
  _cancel() {
    if (!this._active) return;
    this._active = false; this._off = true;
    if (this._refed) refTimers--;
    timersById.delete(this._id);
  }
  [Symbol.toPrimitive]() { return this._id; }
}
if (Symbol.dispose) Timeout.prototype[Symbol.dispose] = function () { clearTimeout(this); };

class Immediate {
  constructor(fn, args) {
    if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "callback" argument must be of type function');
    this._fn = fn; this._args = args; this._off = false; this._active = true; this._refed = true;
    refImmediates++;
    immQ.push(this);
  }
  ref() { if (this._active && !this._refed) { this._refed = true; refImmediates++; } return this; }
  unref() { if (this._active && this._refed) { this._refed = false; refImmediates--; } return this; }
  hasRef() { return this._active && this._refed; }
  _cancel() { if (!this._active) return; this._active = false; this._off = true; if (this._refed) refImmediates--; }
}
if (Symbol.dispose) Immediate.prototype[Symbol.dispose] = function () { clearImmediate(this); };

function setTimeout(fn, ms, ...args) { return new Timeout(fn, ms, args, false); }
function setInterval(fn, ms, ...args) { return new Timeout(fn, ms, args, true); }
function clearTimeout(t) {
  if (t == null) return;
  if (t instanceof Timeout) t._cancel();
  else { const x = timersById.get(+t); if (x) x._cancel(); }
}
const clearInterval = clearTimeout;
function setImmediate(fn, ...args) { return new Immediate(fn, args); }
function clearImmediate(im) { if (im instanceof Immediate) im._cancel(); }

def(G, "setTimeout", setTimeout);
def(G, "setInterval", setInterval);
def(G, "clearTimeout", clearTimeout);
def(G, "clearInterval", clearInterval);
def(G, "setImmediate", setImmediate);
def(G, "clearImmediate", clearImmediate);
if (typeof G.queueMicrotask !== "function") {
  def(G, "queueMicrotask", function queueMicrotask(fn) {
    if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "callback must be a function");
    Promise.resolve().then(() => { try { fn(); } catch (e) { uncaught(e); } });
  });
}

const hasWork = () => ntHead < ntQ.length || immHead < immQ.length || refTimers > 0 || refImmediates > 0 || refHandles > 0;

// ---- Buffer (subclassing Uint8Array)
const kMaxLength = 0x7fffffff;
const POOL_SIZE = 8192;
let poolBuf = null, poolOff = 0;
function allocPool() { poolBuf = new ArrayBuffer(POOL_SIZE); poolOff = 0; }

function Buffer(arg, encOrOff, length) {
  return typeof arg === "number" ? Buffer.alloc(arg) : Buffer.from(arg, encOrOff, length);
}
Object.setPrototypeOf(Buffer.prototype, Uint8Array.prototype);
Object.setPrototypeOf(Buffer, Uint8Array);
Buffer.poolSize = POOL_SIZE;

const mkBuf = (ab, off, len) => off === undefined ? Reflect.construct(Uint8Array, [ab], Buffer) : len === undefined ? Reflect.construct(Uint8Array, [ab, off], Buffer) : Reflect.construct(Uint8Array, [ab, off, len], Buffer);
const adoptU8 = (u) => u instanceof Buffer ? u : Object.setPrototypeOf(u, Buffer.prototype);
const wrapU8 = (u) => u instanceof Buffer ? u : mkBuf(u.buffer, u.byteOffset, u.byteLength);

function normEnc(enc) {
  if (enc === undefined || enc === "") return "utf8";
  if (typeof enc !== "string") return null;
  switch (enc.length) {
    case 3: if (enc.toLowerCase() === "hex") return "hex"; break;
    case 4: { const l = enc.toLowerCase(); if (l === "utf8") return "utf8"; if (l === "ucs2") return "utf16le"; break; }
    case 5: { const l = enc.toLowerCase(); if (l === "utf-8") return "utf8"; if (l === "ascii") return "ascii"; if (l === "ucs-2") return "utf16le"; break; }
    case 6: { const l = enc.toLowerCase(); if (l === "base64") return "base64"; if (l === "latin1" || l === "binary") return "latin1"; break; }
    case 7: if (enc.toLowerCase() === "utf16le") return "utf16le"; break;
    case 8: if (enc.toLowerCase() === "utf-16le") return "utf16le"; break;
    case 9: if (enc.toLowerCase() === "base64url") return "base64url"; break;
  }
  return null;
}
function checkEnc(enc) {
  const n = normEnc(enc);
  if (!n) throw codeErr(TypeError, "ERR_UNKNOWN_ENCODING", "Unknown encoding: " + enc);
  return n;
}

Buffer.isBuffer = (b) => b instanceof Buffer;
Buffer.isEncoding = (enc) => typeof enc === "string" && enc.length > 0 && normEnc(enc) !== null;
Buffer.alloc = function alloc(size, fill, encoding) {
  if (typeof size !== "number") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "size" argument must be of type number');
  if (size < 0 || size > kMaxLength || !Number.isInteger(size)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "Invalid Buffer size: " + size);
  const b = mkBuf(size);
  if (fill !== undefined && size > 0) {
    if (typeof encoding === "string") b.fill(fill, 0, size, encoding);
    else b.fill(fill, 0, size);
  }
  return b;
};
Buffer.allocUnsafe = function allocUnsafe(size) {
  if (typeof size !== "number") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "size" argument must be of type number');
  if (size < 0 || size > kMaxLength || !Number.isInteger(size)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "Invalid Buffer size: " + size);
  if (size === 0) return mkBuf(0);
  if (size < (POOL_SIZE >>> 1)) {
    if (!poolBuf || poolOff + size > POOL_SIZE) allocPool();
    const b = mkBuf(poolBuf, poolOff, size);
    poolOff = (poolOff + size + 7) & ~7;
    return b;
  }
  return mkBuf(size);
};
Buffer.allocUnsafeSlow = function allocUnsafeSlow(size) {
  if (typeof size !== "number" || size < 0 || size > kMaxLength || !Number.isInteger(size)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "Invalid Buffer size");
  return mkBuf(size);
};
function fromString(str, enc) {
  const e = checkEnc(enc);
  if (str.length === 0) return mkBuf(0);
  if (e === "utf8") return adoptU8(utf8Enc(str));
  if (e === "hex") return adoptU8(hexDecode(str));
  if (e === "base64" || e === "base64url") return adoptU8(b64Decode(str, false));
  if (e === "latin1" || e === "ascii") {
    const b = Buffer.allocUnsafe(str.length);
    for (let i = 0; i < str.length; i++) b[i] = str.charCodeAt(i) & 255;
    return b;
  }
  // utf16le
  const b = Buffer.allocUnsafe(str.length * 2);
  for (let i = 0; i < str.length; i++) { const c = str.charCodeAt(i); b[i * 2] = c & 255; b[i * 2 + 1] = c >>> 8; }
  return b;
}
const isAnyAB = (v) => v instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && v instanceof SharedArrayBuffer) || /^\[object (?:Shared)?ArrayBuffer\]$/.test(Object.prototype.toString.call(v));
const isU8 = (v) => v instanceof Uint8Array || (ArrayBuffer.isView(v) && v.BYTES_PER_ELEMENT === 1 && Object.prototype.toString.call(v) !== "[object Int8Array]");
Buffer.from = function from(value, encOrOff, length) {
  if (typeof value === "string") return fromString(value, encOrOff);
  if (typeof value === "object" && value !== null) {
    if (isAnyAB(value)) {
      const off = encOrOff === undefined ? 0 : +encOrOff;
      const len = length === undefined ? value.byteLength - off : +length;
      if (off < 0 || value.byteLength < off || len < 0 || value.byteLength - off < len) throw codeErr(RangeError, "ERR_BUFFER_OUT_OF_BOUNDS", "Offset or length is outside buffer bounds");
      return mkBuf(value, off, len);
    }
    if (ArrayBuffer.isView(value)) {
      const u8 = isU8(value);
      const src = u8 ? value : new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      const b = Buffer.allocUnsafe(value.length !== undefined && Object.prototype.toString.call(value) !== "[object DataView]" ? value.length : src.length);
      if (u8) b.set(src);
      else for (let i = 0; i < b.length; i++) b[i] = value[i] & 255;
      return b;
    }
    if (value.type === "Buffer" && Array.isArray(value.data)) value = value.data;
    if (Array.isArray(value) || typeof value.length === "number" || typeof value[Symbol.iterator] === "function") {
      const arr = Array.isArray(value) || typeof value.length === "number" ? value : [...value];
      const len = arr.length >>> 0, b = Buffer.allocUnsafe(len);
      for (let i = 0; i < len; i++) b[i] = arr[i] & 255;
      return b;
    }
    const prim = typeof value[Symbol.toPrimitive] === "function" ? value[Symbol.toPrimitive]("string") : value.valueOf();
    if (prim !== value && (typeof prim === "string" || typeof prim === "object")) return Buffer.from(prim, encOrOff, length);
  }
  throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "First argument must be a string, Buffer, ArrayBuffer, Array, or array-like object");
};
Buffer.byteLength = function byteLength(string, encoding) {
  if (typeof string !== "string") {
    if (ArrayBuffer.isView(string) || isAnyAB(string)) return string.byteLength;
    throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "string" argument must be of type string or Buffer/ArrayBuffer');
  }
  const len = string.length; if (len === 0) return 0;
  const e = normEnc(encoding) || "utf8";
  if (e === "utf8") {
    let bytes = 0;
    for (let i = 0; i < len; i++) {
      const c = string.charCodeAt(i);
      if (c < 0x80) bytes += 1;
      else if (c < 0x800) bytes += 2;
      else if (c >= 0xd800 && c <= 0xdbff && i + 1 < len && string.charCodeAt(i + 1) >= 0xdc00 && string.charCodeAt(i + 1) <= 0xdfff) { bytes += 4; i++; }
      else bytes += 3;
    }
    return bytes;
  }
  if (e === "latin1" || e === "ascii") return len;
  if (e === "utf16le") return len * 2;
  if (e === "hex") return hexDecode(string).length;
  if (e === "base64" || e === "base64url") return b64Decode(string, false).length;
  return utf8Enc(string).length;
};
Buffer.concat = function concat(list, totalLength) {
  if (!Array.isArray(list)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "list" argument must be an Array');
  if (list.length === 0) return mkBuf(0);
  if (totalLength === undefined) {
    totalLength = 0;
    for (let i = 0; i < list.length; i++) {
      const x = list[i]; if (!isU8(x)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "list item must be Buffer or Uint8Array");
      totalLength += x.byteLength;
    }
  } else totalLength = Math.max(0, Math.trunc(+totalLength));
  const out = Buffer.allocUnsafe(totalLength);
  let pos = 0;
  for (let i = 0; i < list.length && pos < totalLength; i++) {
    const x = list[i]; if (!isU8(x)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "list item must be Buffer or Uint8Array");
    const take = Math.min(x.byteLength, totalLength - pos);
    out.set(take === x.byteLength ? x : x.subarray(0, take), pos);
    pos += take;
  }
  if (pos < totalLength) out.fill(0, pos);
  return out;
};
Buffer.compare = function compare(a, b) {
  if (!(a instanceof Uint8Array) || !(b instanceof Uint8Array)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "buf1", "buf2" arguments must be Buffer or Uint8Array');
  if (a === b) return 0;
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  return a.length < b.length ? -1 : a.length > b.length ? 1 : 0;
};

const BP = Buffer.prototype;
BP._isBuffer = true;
BP.subarray = function subarray(start, end) {
  const len = this.length;
  start = start === undefined ? 0 : Math.trunc(+start) || 0;
  end = end === undefined ? len : Math.trunc(+end) || 0;
  if (start < 0) start = Math.max(len + start, 0); else if (start > len) start = len;
  if (end < 0) end = Math.max(len + end, 0); else if (end > len) end = len;
  if (end < start) end = start;
  return mkBuf(this.buffer, this.byteOffset + start, end - start);
};
BP.slice = function slice(start, end) { return this.subarray(start, end); };
BP.toString = function toString(encoding, start, end) {
  const len = this.length; if (len === 0) return "";
  let enc;
  if (arguments.length === 0) { enc = "utf8"; start = 0; end = len; }
  else {
    enc = checkEnc(encoding);
    start = start === undefined ? 0 : Math.max(0, Math.trunc(+start) || 0);
    end = end === undefined || end > len ? len : Math.max(0, Math.trunc(+end) || 0);
  }
  if (end <= start) return "";
  const sub = start === 0 && end === len ? this : new Uint8Array(this.buffer, this.byteOffset + start, end - start);
  if (enc === "utf8") return utf8Dec(sub);
  if (enc === "hex") return hexEncode(sub);
  if (enc === "base64") return b64Encode(sub, false);
  if (enc === "base64url") return b64Encode(sub, true);
  if (enc === "latin1") return latin1Decode(sub);
  if (enc === "ascii") return asciiDecode(sub);
  return utf16leDecode(sub);
};
BP.write = function write(string, offset, length, encoding) {
  if (typeof string !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "argument must be a string");
  if (offset === undefined) { encoding = "utf8"; length = this.length; offset = 0; }
  else if (length === undefined && typeof offset === "string") { encoding = offset; length = this.length; offset = 0; }
  else if (Number.isFinite(offset)) {
    offset = offset >>> 0;
    if (Number.isFinite(length)) { length = length >>> 0; if (encoding === undefined) encoding = "utf8"; }
    else { encoding = length; length = undefined; }
  } else throw new Error("Buffer.write(string, encoding, offset[, length]) is no longer supported");
  const rem = this.length - offset;
  if (offset > this.length) throw codeErr(RangeError, "ERR_BUFFER_OUT_OF_BOUNDS", '"offset" is outside of buffer bounds');
  if (length === undefined || length > rem) length = rem;
  if (length === 0 || string.length === 0) return 0;
  const e = checkEnc(encoding);
  if (e === "utf8") {
    const dest = new Uint8Array(this.buffer, this.byteOffset + offset, length);
    return new TextEncoder().encodeInto(string, dest).written;
  }
  if (e === "utf16le") {
    const units = Math.min(string.length, length >>> 1);
    for (let i = 0; i < units; i++) { const c = string.charCodeAt(i); this[offset + i * 2] = c & 255; this[offset + i * 2 + 1] = c >>> 8; }
    return units * 2;
  }
  const src = fromString(string, e), n = Math.min(src.length, length);
  this.set(n === src.length ? src : src.subarray(0, n), offset);
  return n;
};
BP.copy = function copy(target, targetStart = 0, sourceStart = 0, sourceEnd = this.length) {
  if (!(target instanceof Uint8Array)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "target" argument must be a Buffer or Uint8Array');
  targetStart = Math.max(0, Math.trunc(+targetStart) || 0);
  sourceStart = Math.max(0, Math.trunc(+sourceStart) || 0);
  sourceEnd = sourceEnd === undefined ? this.length : Math.min(this.length, Math.max(0, Math.trunc(+sourceEnd) || 0));
  if (sourceEnd <= sourceStart || targetStart >= target.length) return 0;
  const len = Math.min(sourceEnd - sourceStart, target.length - targetStart);
  target.set(this.subarray(sourceStart, sourceStart + len), targetStart);
  return len;
};
BP.equals = function equals(other) {
  if (!(other instanceof Uint8Array)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "otherBuffer" argument must be a Buffer or Uint8Array');
  if (this === other) return true;
  if (this.length !== other.length) return false;
  for (let i = 0; i < this.length; i++) if (this[i] !== other[i]) return false;
  return true;
};
BP.compare = function compare(target, tStart = 0, tEnd = target ? target.length : 0, sStart = 0, sEnd = this.length) {
  if (!(target instanceof Uint8Array)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "target" argument must be a Buffer or Uint8Array');
  return Buffer.compare(this.subarray(sStart, sEnd), target.subarray(tStart, tEnd));
};
BP.fill = function fill(val, offset = 0, end = this.length, encoding = "utf8") {
  if (typeof offset === "string") { encoding = offset; offset = 0; end = this.length; }
  else if (typeof end === "string") { encoding = end; end = this.length; }
  offset = Math.trunc(+offset) || 0; end = Math.trunc(+end) || 0;
  if (offset < 0 || end > this.length || offset > end) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "fill offset/end out of range");
  if (offset === end) return this;
  if (typeof val === "number") { Uint8Array.prototype.fill.call(this, val & 255, offset, end); return this; }
  const pat = typeof val === "string" ? fromString(val, encoding) : val instanceof Uint8Array ? val : Uint8Array.of(+val & 255);
  if (pat.length === 0) { Uint8Array.prototype.fill.call(this, 0, offset, end); return this; }
  for (let i = offset; i < end; i += pat.length) {
    const take = Math.min(pat.length, end - i);
    this.set(take === pat.length ? pat : pat.subarray(0, take), i);
  }
  return this;
};
function bufSearch(buf, val, byteOffset, encoding, dir) {
  if (typeof byteOffset === "string") { encoding = byteOffset; byteOffset = undefined; }
  const len = buf.length;
  if (len === 0) return typeof val === "string" && val.length === 0 ? 0 : -1;
  let off;
  if (byteOffset === undefined) off = dir > 0 ? 0 : len - 1;
  else {
    off = Math.trunc(+byteOffset) || 0;
    if (off < 0) off = len + off;
    if (dir > 0) { if (off < 0) off = 0; if (off >= len) return typeof val === "string" && val.length === 0 ? len : -1; }
    else { if (off >= len) off = len - 1; if (off < 0) return -1; }
  }
  if (typeof val === "number") {
    const b = val & 255;
    if (dir > 0) { for (let i = off; i < len; i++) if (buf[i] === b) return i; }
    else { for (let i = off; i >= 0; i--) if (buf[i] === b) return i; }
    return -1;
  }
  const needle = typeof val === "string" ? fromString(val, encoding) : val instanceof Uint8Array ? val : null;
  if (!needle) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "value" argument must be string, number, Buffer, or Uint8Array');
  const m = needle.length;
  if (m === 0) return Math.min(Math.max(0, off), len);
  if (m > len) return -1;
  if (dir > 0) {
    for (let i = off; i <= len - m; i++) {
      let ok = true;
      for (let j = 0; j < m; j++) if (buf[i + j] !== needle[j]) { ok = false; break; }
      if (ok) return i;
    }
  } else {
    for (let i = Math.min(off, len - m); i >= 0; i--) {
      let ok = true;
      for (let j = 0; j < m; j++) if (buf[i + j] !== needle[j]) { ok = false; break; }
      if (ok) return i;
    }
  }
  return -1;
}
BP.indexOf = function indexOf(val, byteOffset, encoding) { return bufSearch(this, val, byteOffset, encoding, 1); };
BP.lastIndexOf = function lastIndexOf(val, byteOffset, encoding) { return bufSearch(this, val, byteOffset, encoding, -1); };
BP.includes = function includes(val, byteOffset, encoding) { return this.indexOf(val, byteOffset, encoding) !== -1; };
BP.swap16 = function swap16() {
  const n = this.length; if (n & 1) throw codeErr(RangeError, "ERR_INVALID_BUFFER_SIZE", "Buffer size must be a multiple of 16-bits");
  for (let i = 0; i < n; i += 2) { const t = this[i]; this[i] = this[i + 1]; this[i + 1] = t; }
  return this;
};
BP.swap32 = function swap32() {
  const n = this.length; if (n & 3) throw codeErr(RangeError, "ERR_INVALID_BUFFER_SIZE", "Buffer size must be a multiple of 32-bits");
  for (let i = 0; i < n; i += 4) { const a = this[i], b = this[i + 1]; this[i] = this[i + 3]; this[i + 1] = this[i + 2]; this[i + 2] = b; this[i + 3] = a; }
  return this;
};
BP.swap64 = function swap64() {
  const n = this.length; if (n & 7) throw codeErr(RangeError, "ERR_INVALID_BUFFER_SIZE", "Buffer size must be a multiple of 64-bits");
  for (let i = 0; i < n; i += 8) {
    for (let j = 0; j < 4; j++) { const t = this[i + j]; this[i + j] = this[i + 7 - j]; this[i + 7 - j] = t; }
  }
  return this;
};
BP.toJSON = function toJSON() { const a = new Array(this.length); for (let i = 0; i < this.length; i++) a[i] = this[i]; return { type: "Buffer", data: a }; };

const chkBounds = (b, off, w) => {
  if (typeof off !== "number") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "offset" argument must be of type number');
  if (off < 0 || off + w > b.length || !Number.isInteger(off)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "Offset is out of bounds");
};
const fScratch = new ArrayBuffer(8), fU8 = new Uint8Array(fScratch), fView = new DataView(fScratch);

BP.readUInt8 = function readUInt8(offset = 0) { chkBounds(this, offset, 1); return this[offset]; };
BP.readInt8 = function readInt8(offset = 0) { chkBounds(this, offset, 1); const v = this[offset]; return v & 0x80 ? v - 0x100 : v; };
BP.readUInt16LE = function readUInt16LE(offset = 0) { chkBounds(this, offset, 2); return this[offset] | (this[offset + 1] << 8); };
BP.readUInt16BE = function readUInt16BE(offset = 0) { chkBounds(this, offset, 2); return (this[offset] << 8) | this[offset + 1]; };
BP.readInt16LE = function readInt16LE(offset = 0) { chkBounds(this, offset, 2); const v = this[offset] | (this[offset + 1] << 8); return v & 0x8000 ? v | 0xffff0000 : v; };
BP.readInt16BE = function readInt16BE(offset = 0) { chkBounds(this, offset, 2); const v = (this[offset] << 8) | this[offset + 1]; return v & 0x8000 ? v | 0xffff0000 : v; };
BP.readUInt32LE = function readUInt32LE(offset = 0) { chkBounds(this, offset, 4); return (this[offset] | (this[offset + 1] << 8) | (this[offset + 2] << 16)) + this[offset + 3] * 0x1000000; };
BP.readUInt32BE = function readUInt32BE(offset = 0) { chkBounds(this, offset, 4); return this[offset] * 0x1000000 + ((this[offset + 1] << 16) | (this[offset + 2] << 8) | this[offset + 3]); };
BP.readInt32LE = function readInt32LE(offset = 0) { chkBounds(this, offset, 4); return this[offset] | (this[offset + 1] << 8) | (this[offset + 2] << 16) | (this[offset + 3] << 24); };
BP.readInt32BE = function readInt32BE(offset = 0) { chkBounds(this, offset, 4); return (this[offset] << 24) | (this[offset + 1] << 16) | (this[offset + 2] << 8) | this[offset + 3]; };
BP.readUIntLE = function readUIntLE(offset, byteLength) {
  if (byteLength < 1 || byteLength > 6 || !Number.isInteger(byteLength)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "byteLength must be 1..6");
  chkBounds(this, offset, byteLength);
  let val = this[offset], mul = 1;
  for (let i = 1; i < byteLength; i++) { mul *= 0x100; val += this[offset + i] * mul; }
  return val;
};
BP.readUIntBE = function readUIntBE(offset, byteLength) {
  if (byteLength < 1 || byteLength > 6 || !Number.isInteger(byteLength)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "byteLength must be 1..6");
  chkBounds(this, offset, byteLength);
  let val = this[offset + byteLength - 1], mul = 1;
  for (let i = byteLength - 2; i >= 0; i--) { mul *= 0x100; val += this[offset + i] * mul; }
  return val;
};
BP.readIntLE = function readIntLE(offset, byteLength) {
  const val = this.readUIntLE(offset, byteLength), limit = Math.pow(2, 8 * byteLength - 1);
  return val >= limit ? val - limit * 2 : val;
};
BP.readIntBE = function readIntBE(offset, byteLength) {
  const val = this.readUIntBE(offset, byteLength), limit = Math.pow(2, 8 * byteLength - 1);
  return val >= limit ? val - limit * 2 : val;
};
BP.readBigUInt64LE = function readBigUInt64LE(offset = 0) {
  chkBounds(this, offset, 8);
  const lo = BigInt(this.readUInt32LE(offset)), hi = BigInt(this.readUInt32LE(offset + 4));
  return lo + (hi << 32n);
};
BP.readBigUInt64BE = function readBigUInt64BE(offset = 0) {
  chkBounds(this, offset, 8);
  const hi = BigInt(this.readUInt32BE(offset)), lo = BigInt(this.readUInt32BE(offset + 4));
  return (hi << 32n) + lo;
};
BP.readBigInt64LE = function readBigInt64LE(offset = 0) {
  chkBounds(this, offset, 8);
  const lo = BigInt(this.readUInt32LE(offset)), hi = BigInt(this.readInt32LE(offset + 4));
  return lo + (hi << 32n);
};
BP.readBigInt64BE = function readBigInt64BE(offset = 0) {
  chkBounds(this, offset, 8);
  const hi = BigInt(this.readInt32BE(offset)), lo = BigInt(this.readUInt32BE(offset + 4));
  return (hi << 32n) + lo;
};
BP.readFloatLE = function readFloatLE(offset = 0) { chkBounds(this, offset, 4); for (let i = 0; i < 4; i++) fU8[i] = this[offset + i]; return fView.getFloat32(0, true); };
BP.readFloatBE = function readFloatBE(offset = 0) { chkBounds(this, offset, 4); for (let i = 0; i < 4; i++) fU8[i] = this[offset + i]; return fView.getFloat32(0, false); };
BP.readDoubleLE = function readDoubleLE(offset = 0) { chkBounds(this, offset, 8); for (let i = 0; i < 8; i++) fU8[i] = this[offset + i]; return fView.getFloat64(0, true); };
BP.readDoubleBE = function readDoubleBE(offset = 0) { chkBounds(this, offset, 8); for (let i = 0; i < 8; i++) fU8[i] = this[offset + i]; return fView.getFloat64(0, false); };

const chkInt = (v, min, max) => {
  if (typeof v !== "number") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "value" argument must be of type number');
  if (v < min || v > max || !Number.isFinite(v)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "Value out of range: " + v);
};
BP.writeUInt8 = function writeUInt8(value, offset = 0) { chkInt(value, 0, 0xff); chkBounds(this, offset, 1); this[offset] = value & 0xff; return offset + 1; };
BP.writeInt8 = function writeInt8(value, offset = 0) { chkInt(value, -0x80, 0x7f); chkBounds(this, offset, 1); this[offset] = value & 0xff; return offset + 1; };
BP.writeUInt16LE = function writeUInt16LE(value, offset = 0) { chkInt(value, 0, 0xffff); chkBounds(this, offset, 2); this[offset] = value & 0xff; this[offset + 1] = value >>> 8; return offset + 2; };
BP.writeUInt16BE = function writeUInt16BE(value, offset = 0) { chkInt(value, 0, 0xffff); chkBounds(this, offset, 2); this[offset] = value >>> 8; this[offset + 1] = value & 0xff; return offset + 2; };
BP.writeInt16LE = function writeInt16LE(value, offset = 0) { chkInt(value, -0x8000, 0x7fff); chkBounds(this, offset, 2); this[offset] = value & 0xff; this[offset + 1] = (value >>> 8) & 0xff; return offset + 2; };
BP.writeInt16BE = function writeInt16BE(value, offset = 0) { chkInt(value, -0x8000, 0x7fff); chkBounds(this, offset, 2); this[offset] = (value >>> 8) & 0xff; this[offset + 1] = value & 0xff; return offset + 2; };
BP.writeUInt32LE = function writeUInt32LE(value, offset = 0) { chkInt(value, 0, 0xffffffff); chkBounds(this, offset, 4); this[offset] = value & 0xff; this[offset + 1] = (value >>> 8) & 0xff; this[offset + 2] = (value >>> 16) & 0xff; this[offset + 3] = value >>> 24; return offset + 4; };
BP.writeUInt32BE = function writeUInt32BE(value, offset = 0) { chkInt(value, 0, 0xffffffff); chkBounds(this, offset, 4); this[offset] = value >>> 24; this[offset + 1] = (value >>> 16) & 0xff; this[offset + 2] = (value >>> 8) & 0xff; this[offset + 3] = value & 0xff; return offset + 4; };
BP.writeInt32LE = function writeInt32LE(value, offset = 0) { chkInt(value, -0x80000000, 0x7fffffff); chkBounds(this, offset, 4); this[offset] = value & 0xff; this[offset + 1] = (value >>> 8) & 0xff; this[offset + 2] = (value >>> 16) & 0xff; this[offset + 3] = (value >>> 24) & 0xff; return offset + 4; };
BP.writeInt32BE = function writeInt32BE(value, offset = 0) { chkInt(value, -0x80000000, 0x7fffffff); chkBounds(this, offset, 4); this[offset] = (value >>> 24) & 0xff; this[offset + 1] = (value >>> 16) & 0xff; this[offset + 2] = (value >>> 8) & 0xff; this[offset + 3] = value & 0xff; return offset + 4; };
BP.writeUIntLE = function writeUIntLE(value, offset, byteLength) {
  if (byteLength < 1 || byteLength > 6 || !Number.isInteger(byteLength)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "byteLength must be 1..6");
  chkInt(value, 0, Math.pow(2, 8 * byteLength) - 1); chkBounds(this, offset, byteLength);
  let v = Math.floor(value);
  for (let i = 0; i < byteLength; i++) { this[offset + i] = v & 0xff; v = Math.floor(v / 256); }
  return offset + byteLength;
};
BP.writeUIntBE = function writeUIntBE(value, offset, byteLength) {
  if (byteLength < 1 || byteLength > 6 || !Number.isInteger(byteLength)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "byteLength must be 1..6");
  chkInt(value, 0, Math.pow(2, 8 * byteLength) - 1); chkBounds(this, offset, byteLength);
  let v = Math.floor(value);
  for (let i = byteLength - 1; i >= 0; i--) { this[offset + i] = v & 0xff; v = Math.floor(v / 256); }
  return offset + byteLength;
};
BP.writeIntLE = function writeIntLE(value, offset, byteLength) {
  if (byteLength < 1 || byteLength > 6 || !Number.isInteger(byteLength)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "byteLength must be 1..6");
  const lim = Math.pow(2, 8 * byteLength - 1); chkInt(value, -lim, lim - 1); chkBounds(this, offset, byteLength);
  let v = value < 0 ? value + lim * 2 : value;
  for (let i = 0; i < byteLength; i++) { this[offset + i] = v & 0xff; v = Math.floor(v / 256); }
  return offset + byteLength;
};
BP.writeIntBE = function writeIntBE(value, offset, byteLength) {
  if (byteLength < 1 || byteLength > 6 || !Number.isInteger(byteLength)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "byteLength must be 1..6");
  const lim = Math.pow(2, 8 * byteLength - 1); chkInt(value, -lim, lim - 1); chkBounds(this, offset, byteLength);
  let v = value < 0 ? value + lim * 2 : value;
  for (let i = byteLength - 1; i >= 0; i--) { this[offset + i] = v & 0xff; v = Math.floor(v / 256); }
  return offset + byteLength;
};
const writeBig64 = (buf, value, offset, min, max, le) => {
  if (typeof value !== "bigint") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "value" argument must be of type bigint');
  if (value < min || value > max) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "BigInt out of range");
  chkBounds(buf, offset, 8);
  let v = BigInt.asUintN(64, value);
  for (let i = 0; i < 8; i++) { buf[offset + (le ? i : 7 - i)] = Number(v & 0xffn); v >>= 8n; }
  return offset + 8;
};
BP.writeBigUInt64LE = function writeBigUInt64LE(v, off = 0) { return writeBig64(this, v, off, 0n, 0xffffffffffffffffn, true); };
BP.writeBigUInt64BE = function writeBigUInt64BE(v, off = 0) { return writeBig64(this, v, off, 0n, 0xffffffffffffffffn, false); };
BP.writeBigInt64LE = function writeBigInt64LE(v, off = 0) { return writeBig64(this, v, off, -0x8000000000000000n, 0x7fffffffffffffffn, true); };
BP.writeBigInt64BE = function writeBigInt64BE(v, off = 0) { return writeBig64(this, v, off, -0x8000000000000000n, 0x7fffffffffffffffn, false); };
BP.writeFloatLE = function writeFloatLE(value, offset = 0) { chkBounds(this, offset, 4); fView.setFloat32(0, +value, true); for (let i = 0; i < 4; i++) this[offset + i] = fU8[i]; return offset + 4; };
BP.writeFloatBE = function writeFloatBE(value, offset = 0) { chkBounds(this, offset, 4); fView.setFloat32(0, +value, false); for (let i = 0; i < 4; i++) this[offset + i] = fU8[i]; return offset + 4; };
BP.writeDoubleLE = function writeDoubleLE(value, offset = 0) { chkBounds(this, offset, 8); fView.setFloat64(0, +value, true); for (let i = 0; i < 8; i++) this[offset + i] = fU8[i]; return offset + 8; };
BP.writeDoubleBE = function writeDoubleBE(value, offset = 0) { chkBounds(this, offset, 8); fView.setFloat64(0, +value, false); for (let i = 0; i < 8; i++) this[offset + i] = fU8[i]; return offset + 8; };

for (const k of Object.getOwnPropertyNames(BP)) {
  if (k.includes("UInt")) BP[k.replace("UInt", "Uint")] = BP[k];
}
def(G, "Buffer", Buffer);

// ---- util.inspect & util.format (shared by console, util, assert, -p)
const kInspectCustom = Symbol.for("nodejs.util.inspect.custom");
function quoteSingle(s) {
  let out = "'";
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c === 39) out += "\\'";
    else if (c === 92) out += "\\\\";
    else if (c === 10) out += "\\n";
    else if (c === 13) out += "\\r";
    else if (c === 9) out += "\\t";
    else if (c < 32 || c === 127) out += "\\x" + HEX_LUT[c];
    else out += s[i];
  }
  return out + "'";
}
const fmtKey = (k) => typeof k === "symbol" ? "[" + String(k) + "]" : /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(k) ? k : quoteSingle(k);

function inspectValue(v, opts = {}, depth = 0, seen = new Map()) {
  if (v === null) return "null";
  switch (typeof v) {
    case "undefined": return "undefined";
    case "boolean": return v ? "true" : "false";
    case "number": return Object.is(v, -0) ? "-0" : String(v);
    case "bigint": return v.toString() + "n";
    case "string": return quoteSingle(v);
    case "symbol": return v.toString();
    case "function": {
      const tag = v.constructor && v.constructor.name === "AsyncFunction" ? "AsyncFunction" : v.constructor && v.constructor.name === "GeneratorFunction" ? "GeneratorFunction" : "Function";
      return "[" + tag + (v.name ? ": " + v.name : " (anonymous)") + "]";
    }
  }
  if (opts.customInspect !== false && typeof v[kInspectCustom] === "function") {
    try { const r = v[kInspectCustom](opts.depth === undefined ? 2 : opts.depth - depth, opts, inspect); if (typeof r === "string") return r; return inspectValue(r, opts, depth, seen); } catch {}
  }
  if (v instanceof Buffer) {
    if (v.length === 0) return "<Buffer >";
    const max = opts.maxArrayLength === undefined ? 50 : opts.maxArrayLength;
    const take = Math.min(v.length, max);
    const parts = new Array(take);
    for (let i = 0; i < take; i++) parts[i] = HEX_LUT[v[i]];
    return "<Buffer " + parts.join(" ") + (v.length > take ? " ... " + (v.length - take) + " more byte" + (v.length - take === 1 ? "" : "s") : "") + ">";
  }
  if (v instanceof Date) return Number.isNaN(v.getTime()) ? "Invalid Date" : v.toISOString();
  if (v instanceof RegExp) return v.toString();
  if (v instanceof Error) return formatErrStack(v, "");
  if (seen.has(v)) return "[Circular *" + seen.get(v) + "]";
  const maxDepth = opts.depth === null ? Infinity : opts.depth === undefined ? 2 : opts.depth;
  if (depth > maxDepth) {
    if (Array.isArray(v)) return "[Array]";
    const cname = v.constructor && v.constructor.name ? v.constructor.name : "Object";
    return "[" + cname + "]";
  }
  const nextSeen = new Map(seen); nextSeen.set(v, nextSeen.size + 1);
  const indent = "  ".repeat(depth + 1), closeIndent = "  ".repeat(depth);
  if (Array.isArray(v)) {
    if (v.length === 0) return "[]";
    const max = opts.maxArrayLength === null ? Infinity : opts.maxArrayLength === undefined ? 100 : opts.maxArrayLength;
    const items = []; const lim = Math.min(v.length, max);
    for (let i = 0; i < lim; i++) items.push(i in v ? inspectValue(v[i], opts, depth + 1, nextSeen) : "<empty item>");
    if (v.length > lim) items.push("... " + (v.length - lim) + " more item" + (v.length - lim === 1 ? "" : "s"));
    const flat = "[ " + items.join(", ") + " ]";
    return flat.length <= 72 && !flat.includes("\n") ? flat : "[\n" + items.map((x) => indent + x).join(",\n") + "\n" + closeIndent + "]";
  }
  if (ArrayBuffer.isView(v)) {
    const cname = v.constructor ? v.constructor.name : "TypedArray";
    if (v instanceof DataView) return "DataView {\n" + indent + "byteLength: " + v.byteLength + ",\n" + indent + "byteOffset: " + v.byteOffset + "\n" + closeIndent + "}";
    const len = v.length;
    if (len === 0) return cname + "(0) []";
    const lim = Math.min(len, 100), items = [];
    for (let i = 0; i < lim; i++) items.push(typeof v[i] === "bigint" ? v[i] + "n" : String(v[i]));
    if (len > lim) items.push("... " + (len - lim) + " more items");
    return cname + "(" + len + ") [ " + items.join(", ") + " ]";
  }
  if (v instanceof Map) {
    if (v.size === 0) return "Map(0) {}";
    const items = [];
    for (const [mk, mv] of v) items.push(inspectValue(mk, opts, depth + 1, nextSeen) + " => " + inspectValue(mv, opts, depth + 1, nextSeen));
    return "Map(" + v.size + ") { " + items.join(", ") + " }";
  }
  if (v instanceof Set) {
    if (v.size === 0) return "Set(0) {}";
    const items = [];
    for (const sv of v) items.push(inspectValue(sv, opts, depth + 1, nextSeen));
    return "Set(" + v.size + ") { " + items.join(", ") + " }";
  }
  if (v instanceof Promise) return "Promise { <pending> }";
  const proto = Object.getPrototypeOf(v);
  const prefix = proto === null ? "[Object: null prototype] " : proto !== Object.prototype && v.constructor && v.constructor.name && v.constructor.name !== "Object" ? v.constructor.name + " " : "";
  const keys = opts.showHidden ? Reflect.ownKeys(v) : [...Object.keys(v), ...Object.getOwnPropertySymbols(v).filter((s) => Object.prototype.propertyIsEnumerable.call(v, s))];
  if (keys.length === 0) return prefix + "{}";
  const entries = keys.map((k) => {
    const desc = Object.getOwnPropertyDescriptor(v, k);
    if (desc && (desc.get || desc.set)) return fmtKey(k) + ": " + (desc.get && desc.set ? "[Getter/Setter]" : desc.get ? "[Getter]" : "[Setter]");
    return fmtKey(k) + ": " + inspectValue(v[k], opts, depth + 1, nextSeen);
  });
  const flat = prefix + "{ " + entries.join(", ") + " }";
  if (flat.length <= 72 && !flat.includes("\n")) return flat;
  return prefix + "{\n" + entries.map((x) => indent + x).join(",\n") + "\n" + closeIndent + "}";
}
function inspect(v, opts, depth, colors) {
  if (typeof opts === "boolean") opts = { showHidden: opts, depth, colors };
  return inspectValue(v, opts || {}, 0, new Map());
}
inspect.custom = kInspectCustom;
inspect.defaultOptions = { showHidden: false, depth: 2, colors: false, customInspect: true, maxArrayLength: 100, breakLength: 80, compact: 3 };
inspect.colors = {}; inspect.styles = {};

function safeJson(v) {
  const seen = new WeakSet();
  try {
    return JSON.stringify(v, (_, x) => {
      if (typeof x === "bigint") throw new TypeError("Do not know how to serialize a BigInt");
      if (typeof x === "object" && x !== null) { if (seen.has(x)) return "[Circular]"; seen.add(x); }
      return x;
    });
  } catch { return "[Circular]"; }
}
function formatWithOptions(inspectOpts, ...args) {
  if (args.length === 0) return "";
  const first = args[0];
  if (typeof first !== "string") return args.map((a) => inspect(a, inspectOpts)).join(" ");
  if (args.length === 1) return first;
  let i = 1, out = "", last = 0;
  for (let p = 0; p < first.length - 1; p++) {
    if (first.charCodeAt(p) !== 37) continue;
    const next = first.charCodeAt(p + 1);
    if (next === 37) { out += first.slice(last, p) + "%"; p++; last = p + 1; continue; }
    if (i >= args.length) continue;
    let rep = null;
    switch (next) {
      case 115: { const x = args[i++]; rep = typeof x === "object" && x !== null ? inspect(x, { ...inspectOpts, depth: 0 }) : typeof x === "bigint" ? x + "n" : String(x); break; }
      case 100: { const x = args[i++]; rep = typeof x === "bigint" ? x + "n" : typeof x === "symbol" ? "NaN" : String(Number(x)); break; }
      case 105: { const x = args[i++]; rep = typeof x === "bigint" ? x + "n" : typeof x === "symbol" ? "NaN" : String(parseInt(x, 10)); break; }
      case 102: { const x = args[i++]; rep = typeof x === "symbol" ? "NaN" : String(parseFloat(x)); break; }
      case 106: rep = safeJson(args[i++]); break;
      case 111: rep = inspect(args[i++], { ...inspectOpts, showHidden: true, depth: 4 }); break;
      case 79: rep = inspect(args[i++], inspectOpts); break;
      case 99: i++; rep = ""; break;
    }
    if (rep !== null) { out += first.slice(last, p) + rep; p++; last = p + 1; }
  }
  out += first.slice(last);
  while (i < args.length) {
    const a = args[i++];
    out += " " + (typeof a === "string" ? a : inspect(a, inspectOpts));
  }
  return out;
}
function format(...args) { return formatWithOptions({}, ...args); }

// ---- Stdio low-level output & Console & Performance & Process
function writeFdRaw(fd, chunk) {
  const bytes = chunk instanceof Uint8Array ? chunk : utf8Enc(String(chunk));
  if (N.writeFd) { N.writeFd(fd, bytes); return true; }
  if (N.log) { N.log(fd === 2 ? 2 : 0, utf8Dec(bytes).replace(/\n$/, "")); return true; }
  return true;
}
const writeStdout = (s) => writeFdRaw(1, s);
const writeStderr = (s) => writeFdRaw(2, s);

function makeConsole(stdout, stderr) {
  const timers = new Map(), counts = new Map();
  let indentLevel = 0;
  const pad = () => indentLevel > 0 ? "  ".repeat(indentLevel) : "";
  const out = (stream, ...a) => stream.write(pad() + format(...a) + "\n");
  return {
    log: (...a) => out(stdout, ...a),
    info: (...a) => out(stdout, ...a),
    debug: (...a) => out(stdout, ...a),
    warn: (...a) => out(stderr, ...a),
    error: (...a) => out(stderr, ...a),
    dir: (obj, opts) => stdout.write(pad() + inspect(obj, opts) + "\n"),
    trace(...a) { const e = new Error(); e.name = "Trace"; e.message = format(...a); stderr.write(pad() + (e.stack || e.name + ": " + e.message) + "\n"); },
    assert(cond, ...a) { if (!cond) out(stderr, a.length ? "Assertion failed: " + format(...a) : "Assertion failed"); },
    clear() {},
    count(label = "default") { label = String(label); const c = (counts.get(label) || 0) + 1; counts.set(label, c); out(stdout, label + ": " + c); },
    countReset(label = "default") { counts.delete(String(label)); },
    time(label = "default") { timers.set(String(label), nowMs()); },
    timeEnd(label = "default") { label = String(label); const t = timers.get(label); if (t !== undefined) { timers.delete(label); out(stdout, label + ": " + (nowMs() - t).toFixed(3) + "ms"); } },
    timeLog(label = "default", ...a) { label = String(label); const t = timers.get(label); if (t !== undefined) out(stdout, label + ": " + (nowMs() - t).toFixed(3) + "ms", ...a); },
    group(...a) { if (a.length) out(stdout, ...a); indentLevel++; },
    groupCollapsed(...a) { if (a.length) out(stdout, ...a); indentLevel++; },
    groupEnd() { if (indentLevel > 0) indentLevel--; },
    table(data) { out(stdout, data); },
  };
}
class Console {
  constructor(stdout, stderr) {
    if (stdout && typeof stdout.write !== "function" && stdout.stdout) { stderr = stdout.stderr; stdout = stdout.stdout; }
    Object.assign(this, makeConsole(stdout || process.stdout, stderr || stdout || process.stderr));
  }
}

class PerformanceEntry {
  constructor(name, entryType, startTime, duration, detail) {
    this.name = String(name); this.entryType = entryType; this.startTime = startTime; this.duration = duration;
    if (detail !== undefined) this.detail = detail;
  }
  toJSON() { return { name: this.name, entryType: this.entryType, startTime: this.startTime, duration: this.duration }; }
}
class PerformanceMark extends PerformanceEntry {
  constructor(name, o) { super(name, "mark", o && o.startTime !== undefined ? +o.startTime : nowMs(), 0, o && o.detail !== undefined ? o.detail : null); }
}
class PerformanceMeasure extends PerformanceEntry {
  constructor(name, start, duration, detail) { super(name, "measure", start, duration, detail); }
}
class PerformanceObserver {
  constructor(cb) { this._cb = cb; }
  observe() {} disconnect() {} takeRecords() { return []; }
  static get supportedEntryTypes() { return ["mark", "measure", "function", "resource"]; }
}
const perfEntries = [];
const performance = Object.assign(new EventTarget(), {
  timeOrigin: tOrigin,
  now: nowMs,
  mark(name, o) { const m = new PerformanceMark(name, o); perfEntries.push(m); return m; },
  measure(name, startOrOpts, endMark) {
    let start = 0, end = nowMs(), detail = null;
    const findMark = (n) => { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === "mark" && perfEntries[i].name === n) return perfEntries[i].startTime; throw new DOMException('Mark "' + n + '" does not exist', "SyntaxError"); };
    if (startOrOpts && typeof startOrOpts === "object") {
      if (startOrOpts.detail !== undefined) detail = startOrOpts.detail;
      if (startOrOpts.start !== undefined) start = typeof startOrOpts.start === "number" ? startOrOpts.start : findMark(startOrOpts.start);
      if (startOrOpts.end !== undefined) end = typeof startOrOpts.end === "number" ? startOrOpts.end : findMark(startOrOpts.end);
      else if (startOrOpts.duration !== undefined) end = start + startOrOpts.duration;
    } else {
      if (startOrOpts !== undefined) start = findMark(String(startOrOpts));
      if (endMark !== undefined) end = findMark(String(endMark));
    }
    const m = new PerformanceMeasure(name, start, end - start, detail); perfEntries.push(m); return m;
  },
  clearMarks(name) { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === "mark" && (name === undefined || perfEntries[i].name === name)) perfEntries.splice(i, 1); },
  clearMeasures(name) { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === "measure" && (name === undefined || perfEntries[i].name === name)) perfEntries.splice(i, 1); },
  getEntries: () => perfEntries.slice(),
  getEntriesByType: (t) => perfEntries.filter((e) => e.entryType === t),
  getEntriesByName: (n, t) => perfEntries.filter((e) => e.name === n && (t === undefined || e.entryType === t)),
  eventLoopUtilization: () => ({ idle: 0, active: nowMs(), utilization: 1 }),
  toJSON() { return { timeOrigin: this.timeOrigin }; },
});
for (const [k, v] of Object.entries({ PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceObserver, performance })) def(G, k, v);

// ---- process global
const localEnv = new Map(Object.entries(N.initialEnv || {}));
const envProxy = new Proxy(Object.create(null), {
  get(_, k) {
    if (typeof k === "symbol") return k === Symbol.toStringTag ? "env" : k === kInspectCustom ? undefined : undefined;
    return N.envGet ? N.envGet(k) : localEnv.get(k);
  },
  set(_, k, v) {
    if (typeof k === "symbol") return false;
    const s = String(v);
    if (N.envSet) N.envSet(k, s); else localEnv.set(k, s);
    return true;
  },
  has(_, k) {
    if (typeof k === "symbol") return false;
    return (N.envGet ? N.envGet(k) : localEnv.get(k)) !== undefined;
  },
  deleteProperty(_, k) {
    if (typeof k !== "symbol") { if (N.envDel) N.envDel(k); else localEnv.delete(k); }
    return true;
  },
  ownKeys() { return N.envKeys ? N.envKeys() : [...localEnv.keys()]; },
  getOwnPropertyDescriptor(_, k) {
    if (typeof k === "symbol") return undefined;
    const v = N.envGet ? N.envGet(k) : localEnv.get(k);
    return v === undefined ? undefined : { value: v, writable: true, enumerable: true, configurable: true };
  },
  defineProperty(_, k, desc) {
    if (typeof k === "symbol") return false;
    if ("value" in desc) { const s = String(desc.value); if (N.envSet) N.envSet(k, s); else localEnv.set(k, s); }
    return true;
  },
});

const hrBuf = new Uint32Array(3);
function readHrPair() {
  if (N.hrtime) { N.hrtime(hrBuf); return [hrBuf[1] * 0x100000000 + hrBuf[0], hrBuf[2]]; }
  const ms = nowMs(), sec = Math.floor(ms / 1000), nsec = Math.floor((ms - sec * 1000) * 1e6);
  return [sec, nsec];
}
function hrtime(prev) {
  let [sec, nsec] = readHrPair();
  if (prev !== undefined) {
    if (!Array.isArray(prev) || prev.length !== 2) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "hrtime prev must be [sec, nsec]");
    sec -= prev[0]; nsec -= prev[1];
    if (nsec < 0) { sec -= 1; nsec += 1e9; }
  }
  return [sec, nsec];
}
hrtime.bigint = function bigint() {
  if (N.hrtime) { N.hrtime(hrBuf); return ((BigInt(hrBuf[1]) << 32n) | BigInt(hrBuf[0])) * 1000000000n + BigInt(hrBuf[2]); }
  return BigInt(Math.round(nowMs() * 1e6));
};

const memBuf = new Float64Array(5);
function memoryUsage() {
  if (N.memoryUsage) { N.memoryUsage(memBuf); return { rss: memBuf[0], heapTotal: memBuf[1], heapUsed: memBuf[2], external: memBuf[3], arrayBuffers: memBuf[4] }; }
  return { rss: 32 * 1024 * 1024, heapTotal: 16 * 1024 * 1024, heapUsed: 8 * 1024 * 1024, external: 0, arrayBuffers: 0 };
}
memoryUsage.rss = () => { if (N.memoryUsage) { N.memoryUsage(memBuf); return memBuf[0]; } return 32 * 1024 * 1024; };

const SIG_NUMS = { SIGHUP: 1, SIGINT: 2, SIGQUIT: 3, SIGILL: 4, SIGTRAP: 5, SIGABRT: 6, SIGBUS: 7, SIGFPE: 8, SIGKILL: 9, SIGUSR1: 10, SIGSEGV: 11, SIGUSR2: 12, SIGPIPE: 13, SIGALRM: 14, SIGTERM: 15, SIGCHLD: 17, SIGCONT: 18, SIGSTOP: 19, SIGTSTP: 20 };

function makeStdOutStream(fd, isTTY) {
  const s = new EventEmitter();
  s.fd = fd; s.isTTY = !!isTTY; s.writable = true; s.readable = false;
  if (s.isTTY) { s.columns = 80; s.rows = 24; s.getColorDepth = () => 8; s.hasColors = () => true; }
  s.write = function write(chunk, enc, cb) {
    if (typeof enc === "function") { cb = enc; enc = undefined; }
    const bytes = chunk instanceof Uint8Array ? chunk : fromString(String(chunk), enc || "utf8");
    writeFdRaw(fd, bytes);
    if (typeof cb === "function") nextTick(cb, null);
    return true;
  };
  s.end = function end(chunk, enc, cb) {
    if (typeof chunk === "function") { cb = chunk; chunk = undefined; }
    else if (typeof enc === "function") { cb = enc; enc = undefined; }
    if (chunk !== undefined) s.write(chunk, enc);
    if (typeof cb === "function") nextTick(cb);
    return s;
  };
  s.cork = () => {}; s.uncork = () => {}; s.destroy = () => s;
  return s;
}
function makeStdInStream(isTTY) {
  const { Readable } = getBuiltin("stream");
  const r = new Readable({
    read(size) {
      if (!N.readFd) { this.push(null); return; }
      const b = Buffer.allocUnsafe(Math.min(size || 16384, 65536));
      const n = N.readFd(0, b, -1);
      if (n > 0) this.push(b.subarray(0, n));
      else this.push(null);
    },
  });
  r.fd = 0; r.isTTY = !!isTTY;
  return r;
}

let mockCwd = N.cwd ? null : "/workspace";
const process = new EventEmitter();
const ttyFlags = Array.isArray(N.isTTY) ? N.isTTY : [false, false, false];
let stdoutInst = null, stderrInst = null, stdinInst = null;

Object.assign(process, {
  version: "v22.0.0",
  versions: { node: "22.0.0", vein: "0.1.0", v8: "12.4.254.14-node.11", uv: "1.48.0", zlib: "1.3.0.1", modules: "127", openssl: "3.0.13" },
  release: { name: "node", sourceUrl: "" },
  arch: N.arch || "x64",
  platform: N.platform || "linux",
  pid: N.pid || 1,
  ppid: N.ppid || 0,
  execPath: N.execPath || "/usr/bin/vein",
  execArgv: Array.isArray(N.execArgv) ? N.execArgv.slice() : [],
  argv: Array.isArray(N.argv) ? N.argv.slice() : [N.execPath || "/usr/bin/vein"],
  argv0: N.argv0 || N.execPath || "vein",
  env: envProxy,
  exitCode: undefined,
  title: "vein",
  features: { inspector: false, debug: false, uv: true, ipv6: true, tls_alpn: true, tls_sni: true, tls_ocsp: true, tls: true, require_module: true },
  cwd: () => N.cwd ? N.cwd() : mockCwd,
  chdir(dir) {
    if (typeof dir !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "directory" argument must be of type string');
    if (N.chdir) { const err = N.chdir(dir); if (typeof err === "string") throw normErr(err); }
    else mockCwd = posixPath.resolve(mockCwd, dir);
  },
  hrtime,
  nextTick,
  memoryUsage,
  cpuUsage: (prev) => ({ user: prev ? 0 : 1000, system: prev ? 0 : 200 }),
  uptime: () => nowMs() / 1000,
  exit(code) {
    if (code !== undefined) process.exitCode = +code | 0;
    const finalCode = (process.exitCode || 0) | 0;
    emitExitOnce();
    if (N.exit) N.exit(finalCode);
  },
  kill(pid, sig = "SIGTERM") {
    pid = +pid; if (Number.isNaN(pid)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "pid must be a number");
    const num = typeof sig === "number" ? sig : SIG_NUMS[sig];
    if (num === undefined) throw codeErr(TypeError, "ERR_UNKNOWN_SIGNAL", "Unknown signal: " + sig);
    if (N.kill) { const err = N.kill(pid, num); if (typeof err === "string") throw normErr(err); }
    return true;
  },
  emitWarning(warning, type, code) {
    if (type && typeof type === "object") { code = type.code; type = type.type; }
    const w = warning instanceof Error ? warning : new Error(String(warning));
    if (type) w.name = String(type); else if (w.name === "Error") w.name = "Warning";
    if (code) w.code = code;
    process.emit("warning", w);
  },
  umask: () => 0o022,
  getuid: () => 1000, geteuid: () => 1000, getgid: () => 1000, getegid: () => 1000,
  binding: () => ({}),
});
Object.defineProperties(process, {
  stdout: { enumerable: true, configurable: true, get: () => stdoutInst || (stdoutInst = makeStdOutStream(1, ttyFlags[1])) },
  stderr: { enumerable: true, configurable: true, get: () => stderrInst || (stderrInst = makeStdOutStream(2, ttyFlags[2])) },
  stdin: { enumerable: true, configurable: true, get: () => stdinInst || (stdinInst = makeStdInStream(ttyFlags[0])) },
});
function emitExitOnce() {
  if (exitEmitted) return (process.exitCode || 0) | 0;
  exitEmitted = true;
  const code = (process.exitCode || 0) | 0;
  try { process.emit("exit", code); } catch (e) { writeStderr(formatErrStack(e, "Uncaught ") + "\n"); process.exitCode = 1; }
  return (process.exitCode || 0) | 0;
}

const globalConsole = Object.assign(makeConsole({ write: writeStdout }, { write: writeStderr }), { Console });
def(G, "console", globalConsole);
def(G, "process", process);
def(G, "global", G);

// ---- path (posix & win32)
function chkPath(p) { if (typeof p !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "path" argument must be of type string. Received ' + typeof p); }
function normalizeString(path, allowAboveRoot, sep, isSep) {
  let res = "", lastSegmentLength = 0, lastSlash = -1, dots = 0, code = 0;
  for (let i = 0; i <= path.length; ++i) {
    if (i < path.length) code = path.charCodeAt(i);
    else if (isSep(code)) break;
    else code = 47;
    if (isSep(code)) {
      if (lastSlash === i - 1 || dots === 1) { /* noop */ }
      else if (dots === 2) {
        if (res.length < 2 || lastSegmentLength !== 2 || res.charCodeAt(res.length - 1) !== 46 || res.charCodeAt(res.length - 2) !== 46) {
          if (res.length > 2) {
            const lastSlashIndex = res.lastIndexOf(sep);
            if (lastSlashIndex === -1) { res = ""; lastSegmentLength = 0; }
            else { res = res.slice(0, lastSlashIndex); lastSegmentLength = res.length - 1 - res.lastIndexOf(sep); }
            lastSlash = i; dots = 0; continue;
          } else if (res.length !== 0) { res = ""; lastSegmentLength = 0; lastSlash = i; dots = 0; continue; }
        }
        if (allowAboveRoot) { res += res.length > 0 ? sep + ".." : ".."; lastSegmentLength = 2; }
      } else {
        if (res.length > 0) res += sep + path.slice(lastSlash + 1, i);
        else res = path.slice(lastSlash + 1, i);
        lastSegmentLength = i - lastSlash - 1;
      }
      lastSlash = i; dots = 0;
    } else if (code === 46 && dots !== -1) ++dots;
    else dots = -1;
  }
  return res;
}
function formatPath(sep, pathObject) {
  if (pathObject === null || typeof pathObject !== "object") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "pathObject" argument must be of type Object');
  const dir = pathObject.dir || pathObject.root, base = pathObject.base || ((pathObject.name || "") + (pathObject.ext && !pathObject.ext.startsWith(".") ? "." + pathObject.ext : pathObject.ext || ""));
  if (!dir) return base;
  return dir === pathObject.root ? dir + base : dir + sep + base;
}

const isPosixSep = (c) => c === 47;
const posixPath = {
  sep: "/", delimiter: ":",
  resolve(...args) {
    let resolvedPath = "", resolvedAbsolute = false;
    for (let i = args.length - 1; i >= -1 && !resolvedAbsolute; i--) {
      const path = i >= 0 ? args[i] : process.cwd();
      chkPath(path);
      if (path.length === 0) continue;
      resolvedPath = path + "/" + resolvedPath;
      resolvedAbsolute = path.charCodeAt(0) === 47;
    }
    resolvedPath = normalizeString(resolvedPath, !resolvedAbsolute, "/", isPosixSep);
    return resolvedAbsolute ? "/" + resolvedPath : resolvedPath.length > 0 ? resolvedPath : ".";
  },
  normalize(path) {
    chkPath(path);
    if (path.length === 0) return ".";
    const isAbsolute = path.charCodeAt(0) === 47, trailingSeparator = path.charCodeAt(path.length - 1) === 47;
    path = normalizeString(path, !isAbsolute, "/", isPosixSep);
    if (path.length === 0) return isAbsolute ? "/" : trailingSeparator ? "./" : ".";
    if (trailingSeparator) path += "/";
    return isAbsolute ? "/" + path : path;
  },
  isAbsolute(path) { chkPath(path); return path.length > 0 && path.charCodeAt(0) === 47; },
  join(...args) {
    if (args.length === 0) return ".";
    let joined;
    for (let i = 0; i < args.length; ++i) {
      const arg = args[i]; chkPath(arg);
      if (arg.length > 0) joined = joined === undefined ? arg : joined + "/" + arg;
    }
    return joined === undefined ? "." : posixPath.normalize(joined);
  },
  relative(from, to) {
    chkPath(from); chkPath(to);
    if (from === to) return "";
    from = posixPath.resolve(from); to = posixPath.resolve(to);
    if (from === to) return "";
    const fromParts = from.split("/").filter(Boolean), toParts = to.split("/").filter(Boolean);
    let common = 0; const len = Math.min(fromParts.length, toParts.length);
    while (common < len && fromParts[common] === toParts[common]) common++;
    const out = [];
    for (let i = common; i < fromParts.length; i++) out.push("..");
    for (let i = common; i < toParts.length; i++) out.push(toParts[i]);
    return out.join("/");
  },
  toNamespacedPath(path) { return path; },
  dirname(path) {
    chkPath(path); if (path.length === 0) return ".";
    const hasRoot = path.charCodeAt(0) === 47;
    let end = -1, matchedSlash = true;
    for (let i = path.length - 1; i >= 1; --i) {
      if (path.charCodeAt(i) === 47) { if (!matchedSlash) { end = i; break; } }
      else matchedSlash = false;
    }
    if (end === -1) return hasRoot ? "/" : ".";
    if (hasRoot && end === 1) return "//";
    return path.slice(0, end);
  },
  basename(path, suffix) {
    if (suffix !== undefined) chkPath(suffix);
    chkPath(path);
    let start = 0, end = -1, matchedSlash = true;
    for (let i = path.length - 1; i >= 0; --i) {
      if (path.charCodeAt(i) === 47) { if (!matchedSlash) { start = i + 1; break; } }
      else if (end === -1) { matchedSlash = false; end = i + 1; }
    }
    if (end === -1) return "";
    const base = path.slice(start, end);
    return suffix && base.endsWith(suffix) ? base.slice(0, base.length - suffix.length) : base;
  },
  extname(path) {
    chkPath(path);
    const base = posixPath.basename(path);
    const idx = base.lastIndexOf(".");
    return idx <= 0 ? "" : base.slice(idx);
  },
  format(pathObject) { return formatPath("/", pathObject); },
  parse(path) {
    chkPath(path);
    const ret = { root: "", dir: "", base: "", ext: "", name: "" };
    if (path.length === 0) return ret;
    if (path.charCodeAt(0) === 47) ret.root = "/";
    ret.base = posixPath.basename(path);
    ret.ext = posixPath.extname(path);
    ret.name = ret.ext ? ret.base.slice(0, ret.base.length - ret.ext.length) : ret.base;
    const d = posixPath.dirname(path);
    ret.dir = d === "." && ret.root === "" && !path.includes("/") ? "" : d;
    return ret;
  },
};

const isWinSep = (c) => c === 47 || c === 92;
const isWinDrive = (c) => (c >= 65 && c <= 90) || (c >= 97 && c <= 122);
function splitWinRoot(p) {
  const len = p.length;
  if (len >= 2 && p.charCodeAt(1) === 58 && isWinDrive(p.charCodeAt(0))) {
    return len >= 3 && isWinSep(p.charCodeAt(2)) ? [p.slice(0, 2) + "\\", p.slice(3), true] : [p.slice(0, 2), p.slice(2), false];
  }
  if (len >= 2 && isWinSep(p.charCodeAt(0)) && isWinSep(p.charCodeAt(1))) {
    let j = 2; while (j < len && isWinSep(p.charCodeAt(j))) j++;
    const hEnd = p.slice(j).search(/[\\/]/);
    if (hEnd > 0) {
      let k = j + hEnd + 1; while (k < len && isWinSep(p.charCodeAt(k))) k++;
      const sEnd = p.slice(k).search(/[\\/]/);
      const cut = sEnd < 0 ? len : k + sEnd + 1;
      return ["\\\\" + p.slice(j, j + hEnd) + "\\" + p.slice(k, sEnd < 0 ? len : k + sEnd) + (sEnd < 0 ? "" : "\\"), p.slice(cut), true];
    }
  }
  if (len >= 1 && isWinSep(p.charCodeAt(0))) return ["\\", p.slice(1), true];
  return ["", p, false];
}
const win32Path = {
  sep: "\\", delimiter: ";",
  normalize(path) {
    chkPath(path); if (path.length === 0) return ".";
    const [root, rest, abs] = splitWinRoot(path);
    const trail = isWinSep(path.charCodeAt(path.length - 1));
    let norm = normalizeString(rest, !abs, "\\", isWinSep);
    if (norm.length === 0 && !abs) norm = ".";
    if (norm.length > 0 && trail) norm += "\\";
    return root + norm;
  },
  isAbsolute(path) { chkPath(path); return splitWinRoot(path)[2]; },
  join(...args) {
    if (args.length === 0) return ".";
    let joined;
    for (const a of args) { chkPath(a); if (a.length > 0) joined = joined === undefined ? a : joined + "\\" + a; }
    return joined === undefined ? "." : win32Path.normalize(joined);
  },
  resolve(...args) {
    let resolvedDrive = "", resolvedTail = "", resolvedAbs = false;
    for (let i = args.length - 1; i >= -1; i--) {
      const p = i >= 0 ? args[i] : process.cwd().replace(/\//g, "\\");
      chkPath(p); if (!p) continue;
      const [root, tail, abs] = splitWinRoot(p);
      const drive = root.length >= 2 && root[1] === ":" ? root.slice(0, 2) : root.startsWith("\\\\") ? root.replace(/\\$/, "") : "";
      if (drive && resolvedDrive && drive.toLowerCase() !== resolvedDrive.toLowerCase()) continue;
      if (drive && !resolvedDrive) resolvedDrive = drive;
      if (!resolvedAbs) { resolvedTail = tail + "\\" + resolvedTail; resolvedAbs = abs; }
      if (resolvedDrive && resolvedAbs) break;
    }
    const norm = normalizeString(resolvedTail, !resolvedAbs, "\\", isWinSep);
    return resolvedAbs ? resolvedDrive + "\\" + norm : (resolvedDrive + norm) || ".";
  },
  relative(from, to) {
    chkPath(from); chkPath(to);
    const f = win32Path.resolve(from), t = win32Path.resolve(to);
    if (f.toLowerCase() === t.toLowerCase()) return "";
    const [fr, ft] = splitWinRoot(f), [tr, tt] = splitWinRoot(t);
    if (fr.toLowerCase() !== tr.toLowerCase()) return t;
    const fp = ft.split("\\").filter(Boolean), tp = tt.split("\\").filter(Boolean);
    let c = 0; while (c < fp.length && c < tp.length && fp[c].toLowerCase() === tp[c].toLowerCase()) c++;
    return [...new Array(fp.length - c).fill(".."), ...tp.slice(c)].join("\\");
  },
  dirname(path) {
    chkPath(path); if (!path) return ".";
    const [root, tail] = splitWinRoot(path);
    const trimmed = tail.replace(/[\\/]+$/, "");
    const idx = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
    if (idx < 0) return root || ".";
    return root + trimmed.slice(0, idx);
  },
  basename(path, suffix) {
    if (suffix !== undefined) chkPath(suffix);
    chkPath(path);
    const [, tail] = splitWinRoot(path);
    const trimmed = tail.replace(/[\\/]+$/, "");
    const idx = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
    const base = idx < 0 ? trimmed : trimmed.slice(idx + 1);
    return suffix && base.endsWith(suffix) ? base.slice(0, base.length - suffix.length) : base;
  },
  extname(path) { chkPath(path); const b = win32Path.basename(path), i = b.lastIndexOf("."); return i <= 0 ? "" : b.slice(i); },
  format(o) { return formatPath("\\", o); },
  parse(path) {
    chkPath(path);
    if (!path) return { root: "", dir: "", base: "", ext: "", name: "" };
    const [root] = splitWinRoot(path);
    const base = win32Path.basename(path), ext = win32Path.extname(path);
    const name = ext ? base.slice(0, base.length - ext.length) : base;
    const d = win32Path.dirname(path);
    return { root, dir: d === "." && !root && !/[\\/]/.test(path) ? "" : d, base, ext, name };
  },
  toNamespacedPath(p) { if (typeof p !== "string" || !p) return p; const r = win32Path.resolve(p); return r.startsWith("\\\\") ? "\\\\?\\UNC\\" + r.slice(2) : /^[A-Za-z]:\\/.test(r) ? "\\\\?\\" + r : p; },
};
posixPath.posix = win32Path.posix = posixPath;
posixPath.win32 = win32Path.win32 = win32Path;
const activePath = process.platform === "win32" ? win32Path : posixPath;

// ---- WHATWG URL, URLSearchParams & node:url
const DEFAULT_PORTS = { "http:": "80", "https:": "443", "ws:": "80", "wss:": "443", "ftp:": "21" };
const SPECIAL_SCHEMES = new Set(["http:", "https:", "ws:", "wss:", "ftp:", "file:"]);

function jsParseUrl(input, baseStr) {
  input = String(input).trim();
  let base = null;
  if (baseStr) { base = jsParseUrl(baseStr, ""); if (!base) return null; }
  const sm = /^([A-Za-z][A-Za-z0-9+.-]*):(.*)$/s.exec(input);
  let protocol, rest;
  if (sm && (!base || sm[1].toLowerCase() + ":" !== base[1] || sm[2].startsWith("//") || !SPECIAL_SCHEMES.has(sm[1].toLowerCase() + ":"))) {
    protocol = sm[1].toLowerCase() + ":";
    rest = sm[2];
  } else if (base) {
    protocol = base[1];
    rest = sm ? sm[2] : input;
  } else return null;

  const special = SPECIAL_SCHEMES.has(protocol);
  if (special) rest = rest.replace(/\\/g, "/");
  let hash = "", search = "";
  const hi = rest.indexOf("#"); if (hi >= 0) { hash = rest.slice(hi); rest = rest.slice(0, hi); }
  const qi = rest.indexOf("?"); if (qi >= 0) { search = rest.slice(qi); rest = rest.slice(0, qi); }

  let username = "", password = "", hostname = "", port = "", pathname = "";
  if (rest.startsWith("//") || (protocol === "file:" && !sm && base && rest.startsWith("//"))) {
    rest = rest.slice(2);
    const slash = rest.indexOf("/");
    const authHost = slash >= 0 ? rest.slice(0, slash) : rest;
    pathname = slash >= 0 ? rest.slice(slash) : special ? "/" : "";
    const at = authHost.lastIndexOf("@");
    let hostPort = authHost;
    if (at >= 0) {
      const userInfo = authHost.slice(0, at);
      hostPort = authHost.slice(at + 1);
      const col = userInfo.indexOf(":");
      if (col >= 0) { username = encodeURI(decodeURIComponentSafe(userInfo.slice(0, col))); password = encodeURI(decodeURIComponentSafe(userInfo.slice(col + 1))); }
      else username = encodeURI(decodeURIComponentSafe(userInfo));
    }
    if (hostPort.startsWith("[")) {
      const close = hostPort.indexOf("]");
      if (close < 0) return null;
      hostname = hostPort.slice(0, close + 1).toLowerCase();
      const tail = hostPort.slice(close + 1);
      if (tail.startsWith(":")) port = tail.slice(1); else if (tail !== "") return null;
    } else {
      const col = hostPort.indexOf(":");
      if (col >= 0) { hostname = hostPort.slice(0, col).toLowerCase(); port = hostPort.slice(col + 1); }
      else hostname = hostPort.toLowerCase();
    }
    if (port !== "") { if (!/^\d+$/.test(port) || +port > 65535) return null; port = String(+port); if (DEFAULT_PORTS[protocol] === port) port = ""; }
    if (protocol !== "file:" && special && !hostname) return null;
  } else if (sm && !special) {
    pathname = rest;
  } else if (base) {
    username = base[2]; password = base[3]; hostname = base[5]; port = base[6];
    if (rest === "") {
      pathname = base[7];
      if (!search && qi < 0) { search = base[8]; if (!hash && hi < 0) hash = base[9]; }
    } else if (rest.startsWith("/")) {
      pathname = rest;
    } else {
      const bp = base[7], cut = bp.lastIndexOf("/");
      pathname = (cut >= 0 ? bp.slice(0, cut + 1) : "/") + rest;
    }
  } else return null;

  if (special || pathname.startsWith("/")) {
    const segs = pathname.split("/"), stack = [];
    for (let i = 0; i < segs.length; i++) {
      const seg = segs[i];
      if (seg === "." && i > 0) { if (i === segs.length - 1) stack.push(""); }
      else if (seg === "..") { if (stack.length > 1) stack.pop(); if (i === segs.length - 1) stack.push(""); }
      else stack.push(seg.replace(/[\0-\x20"<>`?{}|\x7f-\udfff]|[\ud800-\udbff][\udc00-\udfff]|[^\x21-\x7e]/g, encodeURIComponent));
    }
    pathname = stack.join("/");
    if (!pathname.startsWith("/")) pathname = "/" + pathname;
  }
  if (search === "?") search = "";
  if (hash === "#") hash = "";
  const host = port ? hostname + ":" + port : hostname;
  const hasSlashes = special || sm && input.slice(protocol.length).startsWith("//");
  const auth = username || password ? username + (password ? ":" + password : "") + "@" : "";
  const href = protocol + (hasSlashes ? "//" + auth + host : "") + pathname + search + hash;
  const origin = protocol === "http:" || protocol === "https:" || protocol === "ws:" || protocol === "wss:" || protocol === "ftp:" ? protocol + "//" + host : "null";
  return [href, protocol, username, password, host, hostname, port, pathname, search, hash, origin];
}
function decodeURIComponentSafe(s) { try { return decodeURIComponent(s); } catch { return s; } }
function jsUrlSet(href, k, v) {
  const p = jsParseUrl(href, ""); if (!p) return null;
  let [, protocol, username, password, , hostname, port, pathname, search, hash] = p;
  if (k === "href") return jsParseUrl(v, "");
  if (k === "protocol") protocol = v.replace(/:.*$/, "").toLowerCase() + ":";
  else if (k === "username") username = encodeURIComponent(v);
  else if (k === "password") password = encodeURIComponent(v);
  else if (k === "host") { const c = v.lastIndexOf(":"); if (c > 0 && !v.endsWith("]")) { hostname = v.slice(0, c).toLowerCase(); port = v.slice(c + 1); } else hostname = v.toLowerCase(); }
  else if (k === "hostname") hostname = v.toLowerCase();
  else if (k === "port") port = v === "" ? "" : String(+v);
  else if (k === "pathname") pathname = v.startsWith("/") ? v : "/" + v;
  else if (k === "search") { const t = v.replace(/^\?/, ""); search = t ? "?" + t : ""; }
  else if (k === "hash") { const t = v.replace(/^#/, ""); hash = t ? "#" + t : ""; }
  if (DEFAULT_PORTS[protocol] === port) port = "";
  const host = port ? hostname + ":" + port : hostname;
  const auth = username || password ? username + (password ? ":" + password : "") + "@" : "";
  return jsParseUrl(protocol + (SPECIAL_SCHEMES.has(protocol) || host ? "//" + auth + host : "") + pathname + search + hash, "");
}
const parseUrlNative = (u, b) => N.url ? N.url(u, b) : jsParseUrl(u, b);
const setUrlNative = (h, k, v) => N.urlSet ? N.urlSet(h, k, v) : jsUrlSet(h, k, v);

const URL_PROPS = ["href", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash", "origin"];
const spEnc = (s) => encodeURIComponent(s).replace(/%20/g, "+").replace(/[!'()~]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
const spDec = (s) => decodeURIComponentSafe(s.replace(/\+/g, " "));

class URLSearchParams {
  constructor(init) {
    this._list = []; this._url = null;
    if (init == null) return;
    if (typeof init === "string") {
      const q = init.startsWith("?") ? init.slice(1) : init;
      if (q) for (const part of q.split("&")) if (part) {
        const eq = part.indexOf("=");
        this._list.push(eq < 0 ? [spDec(part), ""] : [spDec(part.slice(0, eq)), spDec(part.slice(eq + 1))]);
      }
    } else if (typeof init === "object" && typeof init[Symbol.iterator] === "function") {
      for (const pair of init) {
        if (pair == null || typeof pair !== "object" || typeof pair[Symbol.iterator] !== "function") throw new TypeError("Sequence element must be a pair");
        const arr = [...pair]; if (arr.length !== 2) throw new TypeError("Tuple must have 2 elements");
        this._list.push([String(arr[0]), String(arr[1])]);
      }
    } else if (typeof init === "object") {
      for (const k of Object.keys(init)) this._list.push([k, String(init[k])]);
    }
  }
  _sync() { if (this._url) { const r = setUrlNative(this._url.href, "search", this.toString()); if (r) this._url._r = r; } }
  append(k, v) { this._list.push([String(k), String(v)]); this._sync(); }
  delete(k, v) { k = String(k); this._list = v === undefined ? this._list.filter((x) => x[0] !== k) : this._list.filter((x) => !(x[0] === k && x[1] === String(v))); this._sync(); }
  get(k) { k = String(k); const f = this._list.find((x) => x[0] === k); return f ? f[1] : null; }
  getAll(k) { k = String(k); return this._list.filter((x) => x[0] === k).map((x) => x[1]); }
  has(k, v) { k = String(k); return v === undefined ? this._list.some((x) => x[0] === k) : this._list.some((x) => x[0] === k && x[1] === String(v)); }
  set(k, v) {
    k = String(k); v = String(v);
    const i = this._list.findIndex((x) => x[0] === k);
    if (i < 0) this._list.push([k, v]);
    else { this._list[i][1] = v; this._list = this._list.filter((x, j) => j <= i || x[0] !== k); }
    this._sync();
  }
  sort() { this._list.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); this._sync(); }
  get size() { return this._list.length; }
  toString() { return this._list.map(([k, v]) => spEnc(k) + "=" + spEnc(v)).join("&"); }
  forEach(fn, thisArg) { for (const [k, v] of this._list.slice()) fn.call(thisArg, v, k, this); }
  *entries() { for (const [k, v] of this._list) yield [k, v]; }
  *keys() { for (const [k] of this._list) yield k; }
  *values() { for (const [, v] of this._list) yield v; }
  [Symbol.iterator]() { return this.entries(); }
}

const blobUrlStore = new Map();
class URL {
  constructor(input, base) {
    if (!arguments.length) throw new TypeError("1 argument required");
    const r = parseUrlNative(String(input), base === undefined ? "" : String(base));
    if (!r) throw codeErr(TypeError, "ERR_INVALID_URL", "Invalid URL: " + input);
    this._r = r; this._sp = null;
  }
  get searchParams() {
    if (!this._sp) { this._sp = new URLSearchParams(this.search); this._sp._url = this; }
    return this._sp;
  }
  toString() { return this._r[0]; }
  toJSON() { return this._r[0]; }
  static canParse(input, base) { return !!parseUrlNative(String(input), base === undefined ? "" : String(base)); }
  static parse(input, base) { try { return new URL(input, base); } catch { return null; } }
  static createObjectURL(blob) {
    const id = "blob:nodedata:" + G.crypto.randomUUID();
    blobUrlStore.set(id, blob);
    return id;
  }
  static revokeObjectURL(id) { blobUrlStore.delete(String(id)); }
}
URL_PROPS.forEach((k, idx) => Object.defineProperty(URL.prototype, k, {
  enumerable: true, configurable: true,
  get() { return this._r[idx]; },
  set: k === "origin" ? undefined : function (v) {
    const r = setUrlNative(this._r[0], k, String(v));
    if (r) { this._r = r; if (this._sp && (k === "search" || k === "href")) this._sp._list = new URLSearchParams(this.search)._list; }
  },
}));
def(G, "URL", URL);
def(G, "URLSearchParams", URLSearchParams);

function pathToFileURL(filepath) {
  chkPath(filepath);
  let resolved = activePath.resolve(filepath);
  if (filepath.length > 0 && (filepath.endsWith("/") || (process.platform === "win32" && filepath.endsWith("\\"))) && !resolved.endsWith(activePath.sep)) resolved += activePath.sep;
  if (process.platform === "win32") resolved = "/" + resolved.replace(/\\/g, "/");
  const encoded = resolved.replace(/%/g, "%25").replace(/#/g, "%23").replace(/\?/g, "%3F").replace(/\n/g, "%0A").replace(/\r/g, "%0D").replace(/\t/g, "%09").replace(/ /g, "%20");
  return new URL("file://" + encoded);
}
function fileURLToPath(u) {
  if (typeof u === "string") u = new URL(u);
  else if (!(u instanceof URL)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "path" argument must be of type string or an instance of URL');
  if (u.protocol !== "file:") throw codeErr(TypeError, "ERR_INVALID_URL_SCHEME", "The URL must be of scheme file");
  if (process.platform !== "win32" && u.hostname !== "" && u.hostname !== "localhost") throw codeErr(TypeError, "ERR_INVALID_FILE_URL_HOST", "File URL host must be \"localhost\" or empty");
  const pathname = u.pathname;
  if (/%2f|%00/i.test(pathname)) throw codeErr(TypeError, "ERR_INVALID_FILE_URL_PATH", "File URL path must not include encoded / or null characters");
  const decoded = decodeURIComponent(pathname);
  if (process.platform === "win32") {
    if (!/^\/[A-Za-z]:/.test(decoded)) throw codeErr(TypeError, "ERR_INVALID_FILE_URL_PATH", "File URL path must be absolute");
    return decoded.slice(1).replace(/\//g, "\\");
  }
  return decoded;
}

// Pure-JS Punycode (RFC 3492) fallback for domainToASCII / domainToUnicode when N.domainToASCII is not wired
function punyEncode(input) {
  const cp = [...input].map((c) => c.codePointAt(0));
  if (cp.every((c) => c < 0x80)) return input;
  let out = cp.filter((c) => c < 0x80).map((c) => String.fromCharCode(c)).join("");
  const basicLen = out.length; if (basicLen > 0) out += "-";
  let n = 128, delta = 0, bias = 72, h = basicLen;
  const adapt = (d, numPoints, first) => {
    d = first ? Math.floor(d / 700) : d >> 1; d += Math.floor(d / numPoints);
    let k = 0; while (d > 455) { d = Math.floor(d / 35); k += 36; }
    return k + Math.floor((36 * d) / (d + 38));
  };
  const digit = (d) => String.fromCharCode(d + 22 + 75 * (d < 26 ? 1 : 0));
  while (h < cp.length) {
    let m = 0x7fffffff; for (const c of cp) if (c >= n && c < m) m = c;
    delta += (m - n) * (h + 1); n = m;
    for (const c of cp) {
      if (c < n) delta++;
      if (c === n) {
        let q = delta;
        for (let k = 36; ; k += 36) {
          const t = k <= bias ? 1 : k >= bias + 26 ? 26 : k - bias;
          if (q < t) break;
          out += digit(t + ((q - t) % (36 - t)));
          q = Math.floor((q - t) / (36 - t));
        }
        out += digit(q);
        bias = adapt(delta, h + 1, h === basicLen);
        delta = 0; h++;
      }
    }
    delta++; n++;
  }
  return "xn--" + out;
}
function punyDecode(input) {
  if (!input.toLowerCase().startsWith("xn--")) return input;
  const s = input.slice(4).toLowerCase();
  const delim = s.lastIndexOf("-");
  const out = delim > 0 ? [...s.slice(0, delim)].map((c) => c.charCodeAt(0)) : [];
  let n = 128, i = 0, bias = 72;
  const adapt = (d, numPoints, first) => {
    d = first ? Math.floor(d / 700) : d >> 1; d += Math.floor(d / numPoints);
    let k = 0; while (d > 455) { d = Math.floor(d / 35); k += 36; }
    return k + Math.floor((36 * d) / (d + 38));
  };
  for (let idx = delim > 0 ? delim + 1 : 0; idx < s.length; ) {
    const oldi = i; let w = 1;
    for (let k = 36; ; k += 36) {
      if (idx >= s.length) return "";
      const code = s.charCodeAt(idx++);
      const d = code - 48 < 10 ? code - 22 : code - 97 < 26 ? code - 97 : 36;
      if (d >= 36) return "";
      i += d * w;
      const t = k <= bias ? 1 : k >= bias + 26 ? 26 : k - bias;
      if (d < t) break;
      w *= 36 - t;
    }
    bias = adapt(i - oldi, out.length + 1, oldi === 0);
    n += Math.floor(i / (out.length + 1));
    i %= out.length + 1;
    out.splice(i++, 0, n);
  }
  return String.fromCodePoint(...out);
}
function domainToASCII(domain) {
  domain = String(domain); if (!domain) return "";
  if (N.domainToASCII) return N.domainToASCII(domain);
  try { return domain.replace(/[\u3002\uff0e\uff61]/g, ".").toLowerCase().split(".").map(punyEncode).join("."); } catch { return ""; }
}
function domainToUnicode(domain) {
  domain = String(domain); if (!domain) return "";
  if (N.domainToUnicode) return N.domainToUnicode(domain);
  try { return domain.replace(/[\u3002\uff0e\uff61]/g, ".").split(".").map(punyDecode).join("."); } catch { return ""; }
}

// ---- Dual CommonJS + ES Module Loader (node:module)
const BUILTINS = Object.create(null);
const LAZY_BUILTINS = Object.create(null);
const NODE_ONLY_BUILTINS = new Set(["node:sqlite", "node:test", "node:sea", "node:wasi"]);

const BARE_BUILTIN_NAMES = [
  "assert", "assert/strict", "async_hooks", "buffer", "child_process", "console", "constants",
  "crypto", "diagnostics_channel", "dns", "dns/promises", "events", "fs", "fs/promises",
  "http", "https", "module", "net", "os", "path", "path/posix", "path/win32", "perf_hooks",
  "process", "punycode", "querystring", "readline", "readline/promises", "stream",
  "stream/consumers", "stream/promises", "stream/web", "string_decoder", "timers",
  "timers/promises", "tls", "tty", "url", "util", "util/types", "v8", "vm", "worker_threads", "zlib",
];
const BARE_BUILTIN_SET = new Set(BARE_BUILTIN_NAMES);
const ALL_BUILTIN_MODULES = [...BARE_BUILTIN_NAMES, ...NODE_ONLY_BUILTINS];

function normalizeBuiltinId(id) {
  if (typeof id !== "string") return null;
  if (NODE_ONLY_BUILTINS.has(id)) return id;
  if (id.startsWith("node:")) {
    const bare = id.slice(5);
    return BARE_BUILTIN_SET.has(bare) ? bare : null;
  }
  return BARE_BUILTIN_SET.has(id) ? id : null;
}
function getBuiltin(id) {
  const key = normalizeBuiltinId(id);
  if (!key) return undefined;
  if (key in BUILTINS) return BUILTINS[key];
  const factory = LAZY_BUILTINS[key];
  if (!factory) return undefined;
  const mod = BUILTINS[key] = factory();
  if (key === "http" && N.patchHttp) N.patchHttp(N.hooks);
  return mod;
}

// Pure-JS Node resolution fallback (used when N.resolve is not provided, e.g. mock or pure-JS mode)
const statScratch = new Float64Array(16);
function fsIsFile(p) {
  if (!N.fsStat) return false;
  try { return N.fsStat(p, false, statScratch, false) && statScratch[14] === 1; } catch { return false; }
}
function fsIsDir(p) {
  if (!N.fsStat) return false;
  try { return N.fsStat(p, false, statScratch, false) && statScratch[14] === 2; } catch { return false; }
}
function readJsonSafe(p) {
  try { return JSON.parse(utf8Dec(N.fsReadFile(p)).replace(/^\ufeff/, "")); } catch { return null; }
}
function findNearestPkg(dir) {
  let cur = dir;
  for (;;) {
    const pj = activePath.join(cur, "package.json");
    if (fsIsFile(pj)) return { dir: cur, pkg: readJsonSafe(pj) || {} };
    const parent = activePath.dirname(cur);
    if (parent === cur) return null;
    cur = parent;
  }
}
function detectFileFormat(absPath) {
  if (absPath.endsWith(".mjs")) return "esm";
  if (absPath.endsWith(".cjs")) return "cjs";
  if (absPath.endsWith(".json")) return "json";
  const near = findNearestPkg(activePath.dirname(absPath));
  return near && near.pkg.type === "module" ? "esm" : "cjs";
}
function matchExportTarget(target, star, conds) {
  if (typeof target === "string") return star !== null ? target.replace(/\*/g, star) : target;
  if (Array.isArray(target)) {
    for (const item of target) { const r = matchExportTarget(item, star, conds); if (r) return r; }
    return null;
  }
  if (target && typeof target === "object") {
    for (const k of Object.keys(target)) {
      if (conds.has(k) || k === "default") {
        const r = matchExportTarget(target[k], star, conds);
        if (r) return r;
      }
    }
  }
  return null;
}
function resolvePkgExports(pkgDir, exportsField, subpath, isEsm) {
  const conds = new Set([isEsm ? "import" : "require", "node", "default"]);
  if (typeof exportsField === "string" || Array.isArray(exportsField)) {
    return subpath === "." ? matchExportTarget(exportsField, null, conds) : null;
  }
  if (!exportsField || typeof exportsField !== "object") return null;
  const keys = Object.keys(exportsField);
  const isSubpathMap = keys.some((k) => k.startsWith(".") || k.startsWith("#"));
  if (!isSubpathMap) return subpath === "." ? matchExportTarget(exportsField, null, conds) : null;
  if (Object.hasOwn(exportsField, subpath)) return matchExportTarget(exportsField[subpath], null, conds);
  let bestKey = "", bestStar = "";
  for (const k of keys) {
    const idx = k.indexOf("*");
    if (idx < 0) continue;
    const pre = k.slice(0, idx), post = k.slice(idx + 1);
    if (subpath.startsWith(pre) && subpath.endsWith(post) && subpath.length >= pre.length + post.length && pre.length >= bestKey.length) {
      bestKey = k; bestStar = subpath.slice(pre.length, subpath.length - post.length);
    }
  }
  return bestKey ? matchExportTarget(exportsField[bestKey], bestStar, conds) : null;
}
function probeFileOrDir(candidate, isEsm) {
  if (fsIsFile(candidate)) return candidate;
  if (!isEsm) {
    for (const ext of [".js", ".cjs", ".json"]) if (fsIsFile(candidate + ext)) return candidate + ext;
    if (fsIsDir(candidate)) {
      const pj = activePath.join(candidate, "package.json");
      if (fsIsFile(pj)) {
        const pkg = readJsonSafe(pj);
        if (pkg && pkg.exports) {
          const t = resolvePkgExports(candidate, pkg.exports, ".", false);
          if (t) { const p = activePath.resolve(candidate, t); if (fsIsFile(p)) return p; }
        }
        if (pkg && typeof pkg.main === "string") {
          const m = activePath.resolve(candidate, pkg.main);
          if (fsIsFile(m)) return m;
          for (const ext of [".js", ".cjs", ".json"]) if (fsIsFile(m + ext)) return m + ext;
          for (const idx of ["index.js", "index.cjs", "index.json"]) if (fsIsFile(activePath.join(m, idx))) return activePath.join(m, idx);
        }
      }
      for (const idx of ["index.js", "index.cjs", "index.json"]) {
        const p = activePath.join(candidate, idx);
        if (fsIsFile(p)) return p;
      }
    }
  }
  return null;
}
function jsResolveModule(spec, importer, isEsm) {
  const bKey = normalizeBuiltinId(spec);
  if (bKey) return ["builtin", bKey, "builtin"];
  if (spec.startsWith("node:")) return null;
  if (spec.startsWith("file://")) {
    const p = fileURLToPath(spec), found = probeFileOrDir(p, isEsm);
    return found ? ["file", found, detectFileFormat(found)] : null;
  }
  const baseDir = importer ? (fsIsDir(importer) ? importer : activePath.dirname(importer)) : process.cwd();
  if (spec.startsWith("#")) {
    const near = findNearestPkg(baseDir);
    if (near && near.pkg.imports) {
      const t = resolvePkgExports(near.dir, near.pkg.imports, spec, isEsm);
      if (t) return jsResolveModule(t.startsWith(".") ? activePath.resolve(near.dir, t) : t, near.dir + "/package.json", isEsm);
    }
    return null;
  }
  if (spec.startsWith("./") || spec.startsWith("../") || activePath.isAbsolute(spec)) {
    const cand = activePath.resolve(baseDir, spec), found = probeFileOrDir(cand, isEsm);
    return found ? ["file", found, detectFileFormat(found)] : null;
  }
  // Parse bare package name (@scope/pkg/sub or pkg/sub)
  let pkgName, subpath;
  if (spec.startsWith("@")) {
    const parts = spec.split("/"); if (parts.length < 2) return null;
    pkgName = parts[0] + "/" + parts[1];
    subpath = parts.length > 2 ? "./" + parts.slice(2).join("/") : ".";
  } else {
    const slash = spec.indexOf("/");
    pkgName = slash < 0 ? spec : spec.slice(0, slash);
    subpath = slash < 0 ? "." : "./" + spec.slice(slash + 1);
  }
  const selfPkg = findNearestPkg(baseDir);
  if (selfPkg && selfPkg.pkg.name === pkgName && selfPkg.pkg.exports) {
    const t = resolvePkgExports(selfPkg.dir, selfPkg.pkg.exports, subpath, isEsm);
    if (t) { const p = activePath.resolve(selfPkg.dir, t); if (fsIsFile(p)) return ["file", p, detectFileFormat(p)]; }
  }
  let cur = baseDir;
  for (;;) {
    if (activePath.basename(cur) !== "node_modules") {
      const pkgDir = activePath.join(cur, "node_modules", pkgName);
      if (fsIsDir(pkgDir)) {
        const pj = readJsonSafe(activePath.join(pkgDir, "package.json"));
        if (pj && pj.exports !== undefined) {
          const t = resolvePkgExports(pkgDir, pj.exports, subpath, isEsm);
          if (!t) return null;
          const p = activePath.resolve(pkgDir, t);
          return fsIsFile(p) ? ["file", p, detectFileFormat(p)] : null;
        }
        if (subpath === ".") {
          if (pj && typeof pj.main === "string") {
            const found = probeFileOrDir(activePath.resolve(pkgDir, pj.main), false);
            if (found) return ["file", found, detectFileFormat(found)];
          }
          const idx = probeFileOrDir(activePath.join(pkgDir, "index.js"), false) || probeFileOrDir(pkgDir, false);
          if (idx) return ["file", idx, detectFileFormat(idx)];
        } else {
          const found = probeFileOrDir(activePath.resolve(pkgDir, subpath), isEsm);
          if (found) return ["file", found, detectFileFormat(found)];
        }
      }
    }
    const parent = activePath.dirname(cur);
    if (parent === cur) break;
    cur = parent;
  }
  return null;
}
function resolveSpec(spec, importer, isEsm) {
  spec = String(spec);
  const bKey = normalizeBuiltinId(spec);
  if (bKey) return ["builtin", bKey, "builtin"];
  if (spec.startsWith("node:")) {
    throw codeErr(Error, isEsm ? "ERR_UNKNOWN_BUILTIN_MODULE" : "MODULE_NOT_FOUND", "No such built-in module: " + spec);
  }
  const r = N.resolve ? N.resolve(spec, importer || process.cwd(), !!isEsm) : jsResolveModule(spec, importer, !!isEsm);
  if (!r || r[0] === "not_found" || r[0] === "error") {
    throw codeErr(Error, isEsm ? "ERR_MODULE_NOT_FOUND" : "MODULE_NOT_FOUND", (r && r[1]) || "Cannot find module '" + spec + "'" + (importer ? " imported from " + importer : ""));
  }
  return r;
}

function Module(id = "", parent = null) {
  this.id = id;
  this.path = activePath.dirname(id);
  this.exports = {};
  this.filename = id || null;
  this.loaded = false;
  this.children = [];
  this.paths = [];
  this.parent = parent;
  if (parent && Array.isArray(parent.children)) parent.children.push(this);
}
Module._cache = Object.create(null);
Module._extensions = Object.create(null);
Module.builtinModules = ALL_BUILTIN_MODULES.slice();
Module.isBuiltin = (id) => normalizeBuiltinId(id) !== null;

let mainModule = null;
const stripHashbang = (code) => code.startsWith("#!") ? code.replace(/^#![^\r\n]*/, "") : code;
const stripBom = (code) => code.charCodeAt(0) === 0xfeff ? code.slice(1) : code;

function evalCjsSource(mod, code, filename) {
  const dirname = activePath.dirname(filename);
  const clean = stripHashbang(stripBom(code));
  const wrapped = "(function(exports,require,module,__filename,__dirname,__import){" + clean + "\n})";
  const fn = N.run ? N.run(wrapped, filename) : (0, eval)(wrapped + "\n//# sourceURL=" + filename);
  const req = makeRequireFor(mod, filename);
  fn.call(mod.exports, mod.exports, req, mod, filename, dirname, (s) => importModule(s, filename));
}

function loadCjsFile(absPath, format, parent) {
  const cached = Module._cache[absPath];
  if (cached) return cached.exports;
  if (format === "esm") {
    const rec = prepareEsmFile(absPath, absPath === (mainModule && mainModule.filename));
    const p = evalEsmSyncOrAsync(rec);
    if (p && typeof p.then === "function") throw codeErr(Error, "ERR_REQUIRE_ASYNC_MODULE", "require() cannot be used on an ESM graph with top-level await: " + absPath);
    return rec.ns;
  }
  const mod = new Module(absPath, parent);
  Module._cache[absPath] = mod;
  let ok = false;
  try {
    const raw = utf8Dec(N.fsReadFile(absPath));
    if (format === "json" || absPath.endsWith(".json")) {
      mod.exports = JSON.parse(stripBom(raw));
    } else {
      evalCjsSource(mod, raw, absPath);
    }
    mod.loaded = true;
    ok = true;
    return mod.exports;
  } finally {
    if (!ok) delete Module._cache[absPath];
  }
}

Module._resolveFilename = function _resolveFilename(request, parent) {
  const from = parent && parent.filename ? parent.filename : process.cwd() + "/[eval]";
  const [kind, resolved] = resolveSpec(request, from, false);
  return kind === "builtin" ? request : resolved;
};
Module._load = function _load(request, parent, isMain) {
  const from = parent && parent.filename ? parent.filename : process.cwd() + "/[eval]";
  const [kind, resolved, format] = resolveSpec(request, from, false);
  if (kind === "builtin") return getBuiltin(resolved);
  if (isMain) {
    const mod = new Module(resolved, null);
    mod.id = ".";
    mainModule = process.mainModule = mod;
    Module._cache[resolved] = mod;
    let ok = false;
    try {
      const raw = utf8Dec(N.fsReadFile(resolved));
      if (format === "json" || resolved.endsWith(".json")) mod.exports = JSON.parse(stripBom(raw));
      else evalCjsSource(mod, raw, resolved);
      mod.loaded = true; ok = true;
      return mod.exports;
    } finally { if (!ok) delete Module._cache[resolved]; }
  }
  return loadCjsFile(resolved, format, parent);
};

function makeRequireFor(parentMod, anchorFile) {
  function require(id) {
    if (typeof id !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "id" argument must be of type string');
    if (id === "") throw codeErr(TypeError, "ERR_INVALID_ARG_VALUE", "The argument 'id' must be a non-empty string");
    return Module._load(id, parentMod, false);
  }
  require.resolve = function resolve(request, opts) {
    if (opts && Array.isArray(opts.paths)) {
      for (const p of opts.paths) {
        try { return Module._resolveFilename(request, { filename: activePath.resolve(p, "__noop__.js") }); } catch {}
      }
      throw codeErr(Error, "MODULE_NOT_FOUND", "Cannot find module '" + request + "'");
    }
    return Module._resolveFilename(request, parentMod || { filename: anchorFile });
  };
  require.resolve.paths = function paths(request) {
    if (normalizeBuiltinId(request)) return null;
    const out = []; let cur = activePath.dirname(anchorFile);
    for (;;) {
      if (activePath.basename(cur) !== "node_modules") out.push(activePath.join(cur, "node_modules"));
      const p = activePath.dirname(cur); if (p === cur) break; cur = p;
    }
    return out;
  };
  require.cache = Module._cache;
  require.extensions = Module._extensions;
  Object.defineProperty(require, "main", { get: () => mainModule, enumerable: true, configurable: true });
  return require;
}
Module.createRequire = function createRequire(filename) {
  let filepath;
  if (filename instanceof URL || (typeof filename === "string" && filename.startsWith("file://"))) filepath = fileURLToPath(filename);
  else if (typeof filename === "string") filepath = activePath.resolve(filename);
  else throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "filename must be a file URL, URL object, or path string");
  const dummy = new Module(filepath, null);
  return makeRequireFor(dummy, filepath);
};
Module.Module = Module;

// ES Module Graph Loader
const esmRecords = new Map();
function makeNamespace(getDefault, objSource) {
  const ns = Object.create(null);
  Object.defineProperty(ns, Symbol.toStringTag, { value: "Module" });
  Object.defineProperty(ns, "default", { get: getDefault, enumerable: true, configurable: true });
  if (objSource && (typeof objSource === "object" || typeof objSource === "function")) {
    for (const k of Object.keys(objSource)) {
      if (k === "default") continue;
      Object.defineProperty(ns, k, { get: () => getDefault()[k], enumerable: true, configurable: true });
    }
  }
  return ns;
}

function prepareEsmTarget(kind, resolved, format, isMain = false) {
  const cacheKey = kind === "builtin" ? (resolved.startsWith("node:") ? resolved : "node:" + resolved) : resolved;
  let rec = esmRecords.get(cacheKey);
  if (rec) return rec;
  if (kind === "builtin") {
    const exp = getBuiltin(resolved);
    rec = { key: cacheKey, kind: "synthetic", state: 2, wait: null, ns: makeNamespace(() => exp, exp) };
    esmRecords.set(cacheKey, rec);
    return rec;
  }
  if (format === "cjs" || format === "json") {
    const ns = Object.create(null);
    Object.defineProperty(ns, Symbol.toStringTag, { value: "Module" });
    rec = {
      key: cacheKey, kind: "cjs", absPath: resolved, format, state: 0, wait: null, ns,
      init() {
        const exp = loadCjsFile(resolved, format, null);
        Object.defineProperty(ns, "default", { get: () => Module._cache[resolved] ? Module._cache[resolved].exports : exp, enumerable: true, configurable: true });
        if (exp && (typeof exp === "object" || typeof exp === "function")) {
          for (const k of Object.keys(exp)) {
            if (k === "default") continue;
            Object.defineProperty(ns, k, { get: () => (Module._cache[resolved] ? Module._cache[resolved].exports : exp)[k], enumerable: true, configurable: true });
          }
        }
      },
    };
    esmRecords.set(cacheKey, rec);
    return rec;
  }
  return prepareEsmFile(resolved, isMain);
}

function prepareEsmFile(absPath, isMain = false, inlineCode = null) {
  let rec = esmRecords.get(absPath);
  if (rec) return rec;
  const raw = inlineCode !== null ? inlineCode : utf8Dec(N.fsReadFile(absPath));
  const clean = stripHashbang(stripBom(raw));
  if (!N.module) throw new Error("ESM transform N.module is not available");
  const [body, depsStr] = N.module(clean, absPath);
  const ns = Object.create(null);
  Object.defineProperty(ns, Symbol.toStringTag, { value: "Module" });
  rec = { key: absPath, kind: "esm", absPath, isMain, body, deps: [], state: 0, wait: null, ns };
  esmRecords.set(absPath, rec);
  const depSpecs = depsStr ? depsStr.split("\n").filter(Boolean) : [];
  for (const d of depSpecs) {
    const [dk, dr, df] = resolveSpec(d, absPath, true);
    rec.deps.push(prepareEsmTarget(dk, dr, df, false));
  }
  return rec;
}

function makeImportMeta(absPath, isMain) {
  const url = pathToFileURL(absPath).href;
  return {
    dirname: activePath.dirname(absPath),
    filename: absPath,
    main: !!isMain,
    resolve(spec) {
      const [k, r] = resolveSpec(spec, absPath, true);
      return k === "builtin" ? (r.startsWith("node:") ? r : "node:" + r) : pathToFileURL(r).href;
    },
    url,
  };
}

function evalEsmSyncOrAsync(rec) {
  if (rec.state === 2) return null;
  if (rec.state === 1) return rec.wait;
  rec.state = 1;
  if (rec.kind === "cjs") { rec.init(); rec.state = 2; return null; }
  const asyncDeps = [];
  for (const d of rec.deps) {
    const w = evalEsmSyncOrAsync(d);
    if (w) asyncDeps.push(w);
  }
  const runSelf = () => {
    const fn = N.run ? N.run(rec.body, rec.absPath) : (0, eval)(rec.body + "\n//# sourceURL=" + rec.absPath);
    const meta = makeImportMeta(rec.absPath, rec.isMain);
    const r = fn(rec.deps.map((d) => d.ns), rec.ns, (s) => importModule(s, rec.absPath), meta);
    if (r && typeof r.then === "function") return r.then(() => { rec.state = 2; rec.wait = null; });
    rec.state = 2; rec.wait = null;
    return null;
  };
  if (asyncDeps.length) {
    rec.wait = Promise.all(asyncDeps).then(runSelf);
    return rec.wait;
  }
  rec.wait = runSelf();
  return rec.wait;
}

async function importModule(specifier, importer) {
  if (typeof specifier === "string" && specifier.startsWith("data:")) {
    const m = /^data:text\/javascript(?:;base64)?,(.*)$/s.exec(specifier);
    if (!m) throw codeErr(TypeError, "ERR_INVALID_MODULE_SPECIFIER", "Unsupported data URL: " + specifier);
    const code = specifier.includes(";base64,") ? utf8Dec(b64Decode(m[1], false)) : decodeURIComponent(m[1]);
    const key = process.cwd() + "/[data_" + (nextReqId++) + ".mjs]";
    const rec = prepareEsmFile(key, false, code);
    await evalEsmSyncOrAsync(rec);
    return rec.ns;
  }
  const [kind, resolved, format] = resolveSpec(specifier, importer || process.cwd() + "/[eval]", true);
  const rec = prepareEsmTarget(kind, resolved, format, false);
  await evalEsmSyncOrAsync(rec);
  return rec.ns;
}
def(G, "__import", (s) => importModule(s, process.cwd() + "/[eval]"));

// Register core eager builtins
BUILTINS.events = EventEmitter;
BUILTINS.path = activePath;
BUILTINS["path/posix"] = posixPath;
BUILTINS["path/win32"] = win32Path;
BUILTINS.process = process;
BUILTINS.console = globalConsole;
BUILTINS.module = Module;

// ---- Web Streams (lazy on globalThis & stream/web)
let webStreamsCache = null;
function loadWebStreams() {
  if (webStreamsCache) return webStreamsCache;
  const later = () => { let ok, no; const p = new Promise((a, b) => { ok = a; no = b; }); p.catch(() => {}); return { p, ok, no }; };
  const sizeOf = (s, c) => s && s.size ? s.size(c) : 1;
  const hwmOf = (s, defVal = 1) => s && s.highWaterMark !== undefined ? +s.highWaterMark : defVal;

  class ReadableStream {
    constructor(src = {}, strategy) {
      this._q = []; this._size = 0; this._state = "readable"; this._error = undefined; this._reads = []; this._reader = null; this._asking = false; this._again = false; this._end = false;
      this._src = src; this._hwm = hwmOf(strategy, src.type === "bytes" ? 0 : 1); this._strategy = strategy; this._up = false; this._disturbed = false;
      const s = this;
      this._c = {
        get desiredSize() { return s._state === "errored" ? null : s._state === "closed" ? 0 : s._hwm - s._size; },
        byobRequest: null,
        enqueue(chunk) {
          if (s._end || s._state !== "readable") throw new TypeError("The stream is closed");
          if (s._reads.length) s._reads.shift().ok({ value: chunk, done: false });
          else { const n = sizeOf(s._strategy, chunk); s._q.push([chunk, n]); s._size += n; }
          s._pull();
        },
        close() { if (s._end || s._state !== "readable") throw new TypeError("The stream is closed"); s._end = true; if (!s._q.length) s._close(); },
        error(e) { s._fail(e); },
      };
      let r; try { r = src.start ? src.start(this._c) : undefined; } catch (e) { this._fail(e); return; }
      Promise.resolve(r).then(() => { this._up = true; this._pull(); }, (e) => this._fail(e));
    }
    _close() { if (this._state !== "readable") return; this._state = "closed"; for (const r of this._reads.splice(0)) r.ok({ value: undefined, done: true }); if (this._reader) this._reader._closed.ok(); }
    _fail(e) { if (this._state !== "readable") return; this._state = "errored"; this._error = e; this._q = []; this._size = 0; for (const r of this._reads.splice(0)) r.no(e); if (this._reader) this._reader._closed.no(e); }
    _pull() {
      if (!this._up || this._end || this._state !== "readable" || !this._src.pull || !(this._reads.length || this._size < this._hwm)) return;
      if (this._asking) { this._again = true; return; }
      this._asking = true;
      let r; try { r = this._src.pull(this._c); } catch (e) { this._fail(e); return; }
      Promise.resolve(r).then(() => { this._asking = false; if (this._again) { this._again = false; this._pull(); } }, (e) => this._fail(e));
    }
    _read() {
      this._disturbed = true;
      if (this._q.length) { const [value, n] = this._q.shift(); this._size -= n; if (this._end && !this._q.length) this._close(); else this._pull(); return Promise.resolve({ value, done: false }); }
      if (this._state === "closed") return Promise.resolve({ value: undefined, done: true });
      if (this._state === "errored") return Promise.reject(this._error);
      const l = later(); this._reads.push(l); this._pull(); return l.p;
    }
    _cancel(why) {
      this._disturbed = true;
      if (this._state === "closed") return Promise.resolve();
      if (this._state === "errored") return Promise.reject(this._error);
      this._q = []; this._size = 0; this._close();
      try { return Promise.resolve(this._src.cancel ? this._src.cancel(why) : undefined).then(() => undefined); } catch (e) { return Promise.reject(e); }
    }
    get locked() { return this._reader !== null; }
    getReader() { return new ReadableStreamDefaultReader(this); }
    cancel(why) { return this.locked ? Promise.reject(new TypeError("The stream is locked")) : this._cancel(why); }
    tee() {
      const r = this.getReader(), c = []; let busy = false, off = 0; const gone = [false, false], stop = later();
      const pull = () => { if (busy) return; busy = true; return r.read().then(({ value, done }) => { busy = false; c.forEach((x, i) => { if (!gone[i]) done ? x.close() : x.enqueue(value); }); if (done) stop.ok(); }, (e) => c.forEach((x) => x.error(e))); };
      return [0, 1].map((i) => new ReadableStream({ start(x) { c[i] = x; }, pull, cancel(why) { gone[i] = true; if (++off === 2) stop.ok(r.cancel(why)); return stop.p; } }));
    }
    pipeThrough(t, o) { this.pipeTo(t.writable, o).catch(() => {}); return t.readable; }
    async pipeTo(dest, o = {}) {
      const r = this.getReader(), w = dest.getWriter(), sig = o.signal; let stop = null;
      if (sig) { stop = () => { r.cancel(sig.reason).catch(() => {}); w.abort(sig.reason).catch(() => {}); }; if (sig.aborted) { stop(); throw sig.reason; } sig.addEventListener("abort", stop, { once: true }); }
      try {
        for (;;) {
          await w.ready;
          let x; try { x = await r.read(); } catch (e) { if (!o.preventAbort) await w.abort(e).catch(() => {}); throw e; }
          if (sig && sig.aborted) throw sig.reason;
          if (x.done) break;
          w.write(x.value).catch(() => {});
          if (dest._state === "errored") { if (!o.preventCancel) await r.cancel(dest._error).catch(() => {}); throw dest._error; }
        }
        if (!o.preventClose) await w.close();
      } finally { if (stop) sig.removeEventListener("abort", stop); r.releaseLock(); w.releaseLock(); }
    }
    values(o) {
      const r = this.getReader(), keep = o && o.preventCancel;
      return {
        next: async () => { const x = await r.read(); if (x.done) r.releaseLock(); return x; },
        return: async (value) => { if (!keep) await r.cancel(value); r.releaseLock(); return { value, done: true }; },
        [Symbol.asyncIterator]() { return this; },
      };
    }
    [Symbol.asyncIterator](o) { return this.values(o); }
    static from(it) {
      const i = it[Symbol.asyncIterator] ? it[Symbol.asyncIterator]() : it[Symbol.iterator]();
      return new ReadableStream({ async pull(c) { const { value, done } = await i.next(); if (done) c.close(); else c.enqueue(await value); }, cancel(w) { return i.return && i.return(w); } }, { highWaterMark: 0 });
    }
  }
  class ReadableStreamDefaultReader {
    constructor(s) { if (s._reader) throw new TypeError("The stream is locked"); this._s = s; s._reader = this; this._closed = later(); if (s._state === "closed") this._closed.ok(); else if (s._state === "errored") this._closed.no(s._error); }
    get closed() { return this._closed.p; }
    read() { return this._s ? this._s._read() : Promise.reject(new TypeError("The reader has no stream")); }
    cancel(why) { return this._s ? this._s._cancel(why) : Promise.reject(new TypeError("The reader has no stream")); }
    releaseLock() { const s = this._s; if (!s) return; const e = new TypeError("The reader was released"); for (const r of s._reads.splice(0)) r.no(e); this._closed.no(e); s._reader = null; this._s = null; }
  }
  class WritableStream {
    constructor(sink = {}, strategy) {
      this._sink = sink; this._strategy = strategy; this._hwm = hwmOf(strategy, 1); this._q = []; this._size = 0; this._state = "writable"; this._error = undefined; this._writer = null; this._busy = false; this._ending = null; this._abort = new AbortController();
      this._ready = later(); this._closed = later(); this._roomy();
      this._ctl = { error: (e) => this._fail(e), signal: this._abort.signal };
      let r; try { r = sink.start ? sink.start(this._ctl) : undefined; } catch (e) { this._fail(e); return; }
      this._busy = true; Promise.resolve(r).then(() => { this._busy = false; this._next(); }, (e) => { this._busy = false; this._fail(e); });
    }
    _roomy() { if (this._size < this._hwm) this._ready.ok(); }
    _fail(e) { if (this._state !== "writable") return; this._state = "errored"; this._error = e; for (const x of this._q.splice(0)) x.l.no(e); if (this._ending) this._ending.no(e); this._ready.no(e); this._ready = later(); this._ready.no(e); this._closed.no(e); }
    _next() {
      if (this._busy || this._state !== "writable") return;
      const x = this._q[0];
      if (!x) {
        if (!this._ending) return;
        this._busy = true; let r; try { r = this._sink.close ? this._sink.close() : undefined; } catch (e) { r = Promise.reject(e); }
        Promise.resolve(r).then(() => { this._busy = false; this._state = "closed"; this._ending.ok(); this._closed.ok(); }, (e) => { this._busy = false; this._fail(e); });
        return;
      }
      this._busy = true; let r; try { r = this._sink.write ? this._sink.write(x.chunk, this._ctl) : undefined; } catch (e) { r = Promise.reject(e); }
      Promise.resolve(r).then(() => { this._busy = false; if (this._state !== "writable") return; this._q.shift(); this._size -= x.n; x.l.ok(); this._roomy(); this._next(); }, (e) => { this._busy = false; this._fail(e); });
    }
    _write(chunk) { if (this._state === "errored") return Promise.reject(this._error); if (this._state === "closed" || this._ending) return Promise.reject(new TypeError("The stream is closed")); const l = later(), n = sizeOf(this._strategy, chunk); this._q.push({ chunk, n, l }); this._size += n; if (this._size >= this._hwm) this._ready = later(); this._next(); return l.p; }
    _close() { if (this._state === "errored") return Promise.reject(this._error); if (this._state === "closed" || this._ending) return Promise.reject(new TypeError("The stream is closed")); this._ending = later(); this._next(); return this._ending.p; }
    _stop(why) { if (this._state !== "writable") return Promise.resolve(); this._abort.abort(why); this._fail(why); try { return Promise.resolve(this._sink.abort ? this._sink.abort(why) : undefined).then(() => undefined); } catch (e) { return Promise.reject(e); } }
    get locked() { return this._writer !== null; }
    getWriter() { return new WritableStreamDefaultWriter(this); }
    abort(why) { return this.locked ? Promise.reject(new TypeError("The stream is locked")) : this._stop(why); }
    close() { return this.locked ? Promise.reject(new TypeError("The stream is locked")) : this._close(); }
  }
  class WritableStreamDefaultWriter {
    constructor(s) { if (s._writer) throw new TypeError("The stream is locked"); this._s = s; s._writer = this; }
    _of(f) { return this._s ? f(this._s) : Promise.reject(new TypeError("The writer has no stream")); }
    get ready() { return this._of((s) => s._ready.p); }
    get closed() { return this._of((s) => s._closed.p); }
    get desiredSize() { const s = this._s; return s._state === "errored" ? null : s._state === "closed" ? 0 : s._hwm - s._size; }
    write(c) { return this._of((s) => s._write(c)); }
    close() { return this._of((s) => s._close()); }
    abort(why) { return this._of((s) => s._stop(why)); }
    releaseLock() { if (this._s) { this._s._writer = null; this._s = null; } }
  }
  class TransformStream {
    constructor(t = {}, ws, rs) {
      let c, room = later(); const me = this;
      this.readable = new ReadableStream({ start(x) { c = x; }, pull() { room.ok(); room = later(); }, cancel(why) { me.writable._stop(why); return t.cancel && t.cancel(why); } }, rs || { highWaterMark: 0 });
      const ctl = { enqueue: (x) => c.enqueue(x), error: (e) => { c.error(e); this.writable._fail(e); }, terminate: () => { c.close(); this.writable._fail(new TypeError("The stream was ended")); }, get desiredSize() { return c.desiredSize; } };
      this.writable = new WritableStream({
        start() { return t.start ? t.start(ctl) : undefined; },
        async write(x) { if (c.desiredSize <= 0 && !me.readable._reads.length) await room.p; try { if (t.transform) await t.transform(x, ctl); else ctl.enqueue(x); } catch (e) { c.error(e); throw e; } },
        async close() { try { if (t.flush) await t.flush(ctl); if (me.readable._state === "readable" && !me.readable._end) c.close(); } catch (e) { c.error(e); throw e; } },
        abort(e) { c.error(e); },
      }, ws);
    }
  }
  class CountQueuingStrategy { constructor(o) { this.highWaterMark = o.highWaterMark; } size() { return 1; } }
  class ByteLengthQueuingStrategy { constructor(o) { this.highWaterMark = o.highWaterMark; } size(c) { return c.byteLength; } }
  class TextEncoderStream extends TransformStream {
    constructor() {
      const e = new TextEncoder(); let high = "";
      super({
        transform(s, c) { s = high + String(s); high = ""; if (/[\ud800-\udbff]$/.test(s)) { high = s.slice(-1); s = s.slice(0, -1); } if (s) c.enqueue(e.encode(s)); },
        flush(c) { if (high) c.enqueue(e.encode(high)); },
      });
      this.encoding = "utf-8";
    }
  }
  class TextDecoderStream extends TransformStream {
    constructor(l, o) {
      const d = new TextDecoder(l, o);
      super({
        transform(b, c) { const s = d.decode(b, { stream: true }); if (s) c.enqueue(s); },
        flush(c) { const s = d.decode(); if (s) c.enqueue(s); },
      });
      this.encoding = d.encoding; this.fatal = d.fatal; this.ignoreBOM = d.ignoreBOM;
    }
  }
  const COMP_FORMATS = { gzip: 1, deflate: 2, "deflate-raw": 3, brotli: 4 };
  function makeZlibStream(format, compress) {
    const fmt = COMP_FORMATS[String(format).toLowerCase()];
    if (!fmt) throw new TypeError("Unsupported compression format: " + format);
    const chunks = [];
    return new TransformStream({
      transform(chunk) {
        const u = chunk instanceof ArrayBuffer ? new Uint8Array(chunk) : ArrayBuffer.isView(chunk) ? new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength) : (() => { throw new TypeError("Expected BufferSource"); })();
        chunks.push(u.slice());
      },
      flush(ctl) {
        const all = Buffer.concat(chunks);
        const out = N.zlib(fmt, compress, all, -1);
        if (out.length) ctl.enqueue(new Uint8Array(out.buffer, out.byteOffset, out.byteLength));
      },
    });
  }
  class CompressionStream { constructor(format) { const t = makeZlibStream(format, true); this.readable = t.readable; this.writable = t.writable; } }
  class DecompressionStream { constructor(format) { const t = makeZlibStream(format, false); this.readable = t.readable; this.writable = t.writable; } }

  return webStreamsCache = { ReadableStream, ReadableStreamDefaultReader, WritableStream, WritableStreamDefaultWriter, TransformStream, CountQueuingStrategy, ByteLengthQueuingStrategy, TextEncoderStream, TextDecoderStream, CompressionStream, DecompressionStream };
}
lazyGroup(["ReadableStream", "ReadableStreamDefaultReader", "WritableStream", "WritableStreamDefaultWriter", "TransformStream", "CountQueuingStrategy", "ByteLengthQueuingStrategy", "TextEncoderStream", "TextDecoderStream", "CompressionStream", "DecompressionStream"], loadWebStreams);

// ---- Blob, File, FormData, Headers, Request, Response, fetch, WebSocket (lazy)
let fetchGlobalsCache = null;
const fetchInflight = new Map();
const wsActive = new Map(); let wsNextId = 1;

function loadFetchGlobals() {
  if (fetchGlobalsCache) return fetchGlobalsCache;
  const { ReadableStream } = loadWebStreams();
  const toBytes = (p) => {
    if (typeof p === "string") return utf8Enc(p);
    if (p instanceof Blob) return p._b;
    if (p instanceof ArrayBuffer) return new Uint8Array(p);
    if (ArrayBuffer.isView(p)) return new Uint8Array(p.buffer, p.byteOffset, p.byteLength);
    return utf8Enc(String(p));
  };
  const joinBytes = (list) => { let n = 0; for (const b of list) n += b.length; const u = new Uint8Array(n); n = 0; for (const b of list) { u.set(b, n); n += b.length; } return u; };
  class Blob {
    constructor(parts, opts) {
      if (parts !== undefined && (parts === null || typeof parts !== "object" || typeof parts[Symbol.iterator] !== "function")) throw new TypeError("Blob parts must be iterable");
      const ends = opts && opts.endings;
      const type = opts && opts.type !== undefined ? String(opts.type) : "";
      this._b = parts === undefined ? new Uint8Array(0) : joinBytes([...parts].map((x) => toBytes(ends === "native" && !(x instanceof Blob || x instanceof ArrayBuffer || ArrayBuffer.isView(x)) ? String(x).replace(/\r\n?/g, "\n") : x)));
      this._type = /[^\x20-\x7e]/.test(type) ? "" : type.toLowerCase();
    }
    get size() { return this._b.length; }
    get type() { return this._type; }
    text() { return Promise.resolve(utf8Dec(this._b).replace(/^\ufeff/, "")); }
    arrayBuffer() { return Promise.resolve(this._b.slice().buffer); }
    bytes() { return Promise.resolve(this._b.slice()); }
    stream() { const b = this._b; return new ReadableStream({ start(c) { if (b.length) c.enqueue(b.slice()); c.close(); } }); }
    slice(start, end, contentType) { const b = new Blob([], { type: contentType }); b._b = this._b.slice(start, end); return b; }
  }
  class File extends Blob {
    constructor(parts, name, opts) {
      if (arguments.length < 2) throw new TypeError("File requires parts and name");
      super(parts, opts);
      this.name = String(name);
      this.lastModified = opts && opts.lastModified !== undefined ? Math.trunc(+opts.lastModified) || 0 : Date.now();
    }
    get webkitRelativePath() { return ""; }
  }
  class FormData {
    constructor() { this._list = []; }
    append(k, v, filename) {
      k = String(k);
      if (v instanceof Blob) { if (!(v instanceof File) || filename !== undefined) v = new File([v], filename !== undefined ? String(filename) : v.name || "blob", { type: v.type, lastModified: v.lastModified }); }
      else v = String(v);
      this._list.push([k, v]);
    }
    delete(k) { k = String(k); this._list = this._list.filter((x) => x[0] !== k); }
    get(k) { k = String(k); const f = this._list.find((x) => x[0] === k); return f ? f[1] : null; }
    getAll(k) { k = String(k); return this._list.filter((x) => x[0] === k).map((x) => x[1]); }
    has(k) { k = String(k); return this._list.some((x) => x[0] === k); }
    set(k, v, filename) {
      k = String(k);
      if (v instanceof Blob) { if (!(v instanceof File) || filename !== undefined) v = new File([v], filename !== undefined ? String(filename) : v.name || "blob", { type: v.type }); }
      else v = String(v);
      const i = this._list.findIndex((x) => x[0] === k);
      if (i < 0) this._list.push([k, v]);
      else { this._list[i][1] = v; this._list = this._list.filter((x, j) => j <= i || x[0] !== k); }
    }
    forEach(fn, thisArg) { for (const [k, v] of this._list.slice()) fn.call(thisArg, v, k, this); }
    *entries() { for (const [k, v] of this._list) yield [k, v]; }
    *keys() { for (const [k] of this._list) yield k; }
    *values() { for (const [, v] of this._list) yield v; }
    [Symbol.iterator]() { return this.entries(); }
  }
  const TOKEN_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
  const hName = (k) => { k = String(k); if (!TOKEN_RE.test(k)) throw new TypeError("Invalid header name: " + k); return k.toLowerCase(); };
  const hVal = (v) => { v = String(v).replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, ""); if (/[\0\r\n]|[^\0-\xff]/.test(v)) throw new TypeError("Invalid header value"); return v; };
  class Headers {
    constructor(init) {
      this._m = new Map(); this._sc = [];
      if (init !== undefined) {
        if (init === null || typeof init !== "object") throw new TypeError("Invalid Headers init");
        if (typeof init[Symbol.iterator] === "function") {
          for (const p of init) { const a = [...p]; if (a.length !== 2) throw new TypeError("Header entry must be [name, value]"); this.append(a[0], a[1]); }
        } else {
          for (const k of Object.keys(init)) this.append(k, init[k]);
        }
      }
    }
    append(k, v) { k = hName(k); v = hVal(v); if (k === "set-cookie") { this._sc.push(v); return; } const cur = this._m.get(k); this._m.set(k, cur === undefined ? v : cur + (k === "cookie" ? "; " : ", ") + v); }
    set(k, v) { k = hName(k); v = hVal(v); if (k === "set-cookie") this._sc = [v]; else this._m.set(k, v); }
    get(k) { k = hName(k); if (k === "set-cookie") return this._sc.length ? this._sc.join(", ") : null; const v = this._m.get(k); return v === undefined ? null : v; }
    has(k) { k = hName(k); return k === "set-cookie" ? this._sc.length > 0 : this._m.has(k); }
    delete(k) { k = hName(k); if (k === "set-cookie") this._sc = []; else this._m.delete(k); }
    getSetCookie() { return this._sc.slice(); }
    _all() { return [...this._m, ...this._sc.map((v) => ["set-cookie", v])].sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); }
    forEach(fn, thisArg) { for (const [k, v] of this._all()) fn.call(thisArg, v, k, this); }
    *entries() { for (const e of this._all()) yield e; }
    *keys() { for (const [k] of this._all()) yield k; }
    *values() { for (const [, v] of this._all()) yield v; }
    [Symbol.iterator]() { return this.entries(); }
  }
  const parseFormBody = (b, ct) => {
    const f = new FormData();
    if (/^application\/x-www-form-urlencoded\b/i.test(ct)) { for (const [k, v] of new URLSearchParams(utf8Dec(b))) f.append(k, v); return f; }
    const m = /boundary=(?:"([^"]+)"|([^;\s]+))/i.exec(ct); if (!m) throw new TypeError("Unsupported FormData content-type");
    const raw = latin1Decode(b), cut = "--" + (m[1] || m[2]); let i = raw.indexOf(cut);
    while (i >= 0) {
      i += cut.length; if (raw.startsWith("--", i)) break;
      const hEnd = raw.indexOf("\r\n\r\n", i), next = raw.indexOf("\r\n" + cut, i);
      if (hEnd < 0 || next < 0) break;
      const head = utf8Dec(fromString(raw.slice(i + 2, hEnd), "latin1"));
      const nm = /;\s*name="([^"]*)"/i.exec(head), fnm = /;\s*filename="([^"]*)"/i.exec(head), ctm = /^content-type:\s*(.+)$/im.exec(head);
      const partBytes = b.slice(hEnd + 4, next);
      if (nm) { if (fnm) f.append(nm[1], new File([partBytes], fnm[1], { type: ctm ? ctm[1].trim() : "application/octet-stream" })); else f.append(nm[1], utf8Dec(partBytes)); }
      i = next + 2;
    }
    return f;
  };
  class BodyBase {
    constructor() { this._bytes = null; this._stream = null; this._used = false; }
    _initBody(b) {
      if (b == null) return;
      const setCt = (t) => { if (!this.headers.has("content-type")) this.headers.set("content-type", t); };
      if (b instanceof ReadableStream || (typeof b === "object" && typeof b.getReader === "function")) { if (b.locked) throw new TypeError("Stream is locked"); this._stream = b; return; }
      if (b instanceof URLSearchParams) { setCt("application/x-www-form-urlencoded;charset=UTF-8"); this._bytes = utf8Enc(b.toString()); return; }
      if (b instanceof FormData) {
        const boundary = "----vein" + G.crypto.randomUUID().replace(/-/g, ""), parts = [];
        for (const [k, v] of b._list) {
          parts.push("--" + boundary + '\r\nContent-Disposition: form-data; name="' + k.replace(/"/g, "%22") + '"' + (v instanceof Blob ? '; filename="' + (v.name || "blob") + '"\r\nContent-Type: ' + (v.type || "application/octet-stream") : "") + "\r\n\r\n", v instanceof Blob ? v._b : String(v), "\r\n");
        }
        parts.push("--" + boundary + "--\r\n");
        setCt("multipart/form-data; boundary=" + boundary);
        this._bytes = new Blob(parts)._b; return;
      }
      if (b instanceof Blob) { if (b.type) setCt(b.type); this._bytes = b._b.slice(); return; }
      if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) { this._bytes = toBytes(b).slice(); return; }
      setCt("text/plain;charset=UTF-8");
      this._bytes = utf8Enc(String(b));
    }
    get bodyUsed() { return this._used || !!(this._stream && this._stream._disturbed); }
    get body() {
      if (this._stream) return this._stream;
      if (!this._bytes) return null;
      const me = this, bytes = this._bytes;
      return this._stream = new ReadableStream({ pull(c) { me._used = true; if (bytes.length) c.enqueue(bytes.slice()); c.close(); } }, { highWaterMark: 0 });
    }
    async _consume() {
      if (this.bodyUsed || (this._stream && this._stream.locked)) throw new TypeError("Body already read");
      this._used = true;
      if (this._bytes) return this._bytes;
      if (!this._stream) return new Uint8Array(0);
      const r = this._stream.getReader(), chunks = [];
      for (;;) { const { value, done } = await r.read(); if (done) return joinBytes(chunks); chunks.push(value instanceof Uint8Array ? value : toBytes(value)); }
    }
    text() { return this._consume().then((b) => utf8Dec(b).replace(/^\ufeff/, "")); }
    json() { return this.text().then(JSON.parse); }
    arrayBuffer() { return this._consume().then((b) => b.slice().buffer); }
    bytes() { return this._consume().then((b) => b.slice()); }
    blob() { return this._consume().then((b) => new Blob([b], { type: this.headers.get("content-type") || "" })); }
    formData() { return this._consume().then((b) => parseFormBody(b, this.headers.get("content-type") || "")); }
  }
  class Request extends BodyBase {
    constructor(input, init = {}) {
      super();
      const fromReq = input instanceof Request ? input : null;
      this.url = fromReq ? fromReq.url : new URL(String(input)).href;
      const m = init.method !== undefined ? String(init.method) : fromReq ? fromReq.method : "GET";
      this.method = /^(delete|get|head|options|post|put|patch)$/i.test(m) ? m.toUpperCase() : m;
      this.headers = new Headers(init.headers !== undefined ? init.headers : fromReq ? fromReq.headers : undefined);
      this.redirect = init.redirect || (fromReq ? fromReq.redirect : "follow");
      this.signal = init.signal !== undefined && init.signal !== null ? init.signal : fromReq ? fromReq.signal : new AbortSignal();
      this.duplex = init.duplex || "half";
      if (init.body != null) {
        if (this.method === "GET" || this.method === "HEAD") throw new TypeError(this.method + " request cannot have body");
        this._initBody(init.body);
      } else if (fromReq && (fromReq._bytes || fromReq._stream)) {
        if (fromReq.bodyUsed) throw new TypeError("Body already read");
        this._bytes = fromReq._bytes; this._stream = fromReq._stream; fromReq._used = true;
      }
    }
    clone() {
      if (this.bodyUsed || (this._stream && this._stream.locked)) throw new TypeError("Body already read");
      const q = new Request(this.url, { method: this.method, headers: this.headers, redirect: this.redirect, signal: this.signal });
      if (this._bytes) q._bytes = this._bytes.slice();
      else if (this._stream) { const [a, b] = this._stream.tee(); this._stream = a; q._stream = b; }
      return q;
    }
  }
  class Response extends BodyBase {
    constructor(body = null, init = {}) {
      super();
      const st = init.status === undefined ? 200 : +init.status;
      if (st < 200 || st > 599 || !Number.isInteger(st)) throw new RangeError("Invalid status code: " + init.status);
      this.status = st;
      this.statusText = init.statusText === undefined ? "" : String(init.statusText);
      this.headers = new Headers(init.headers);
      this.url = ""; this.redirected = false; this.type = "default";
      if (body != null) {
        if (st === 204 || st === 205 || st === 304) throw new TypeError("Response with null-body status cannot have body");
        this._initBody(body);
      }
    }
    get ok() { return this.status >= 200 && this.status < 300; }
    clone() {
      if (this.bodyUsed || (this._stream && this._stream.locked)) throw new TypeError("Body already read");
      const r = new Response(null, { status: this.status, statusText: this.statusText, headers: this.headers });
      r.url = this.url; r.redirected = this.redirected; r.type = this.type;
      if (this._bytes) r._bytes = this._bytes.slice();
      else if (this._stream) { const [a, b] = this._stream.tee(); this._stream = a; r._stream = b; }
      return r;
    }
    static json(data, init) {
      const s = JSON.stringify(data); if (s === undefined) throw new TypeError("Value is not JSON serializable");
      const r = new Response(s, init);
      if (!init || !init.headers || !new Headers(init.headers).has("content-type")) r.headers.set("content-type", "application/json");
      return r;
    }
    static redirect(url, status = 302) {
      if (![301, 302, 303, 307, 308].includes(status)) throw new RangeError("Invalid redirect status: " + status);
      return new Response(null, { status, headers: { location: new URL(String(url)).href } });
    }
    static error() { const r = new Response(); r.status = 0; r.type = "error"; return r; }
  }
  async function fetch(input, init) {
    const req = new Request(input, init);
    if (req.signal && req.signal.aborted) throw req.signal.reason;
    if (req.url.startsWith("data:")) {
      const m = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(req.url);
      if (!m) throw new TypeError("Invalid data URL");
      const bytes = m[2] ? b64Decode(m[3], false) : utf8Enc(decodeURIComponent(m[3]));
      return new Response(bytes, { status: 200, headers: { "content-type": m[1] || "text/plain;charset=US-ASCII" } });
    }
    if (req.url.startsWith("blob:")) {
      const b = blobUrlStore.get(req.url);
      if (!b) throw new TypeError("Blob URL not found");
      return new Response(b._b.slice(), { status: 200, headers: b.type ? { "content-type": b.type } : {} });
    }
    const bodyBytes = req._bytes || req._stream ? await req._consume() : null;
    if (!N.fetch) {
      // Fallback via node:http / node:https over N.tcpConnect if N.fetch is not wired
      const u = new URL(req.url), httpMod = getBuiltin(u.protocol === "https:" ? "https" : "http");
      return new Promise((resolve, reject) => {
        const hReq = httpMod.request(u, { method: req.method, headers: Object.fromEntries(req.headers) }, (res) => {
          const chunks = [];
          res.on("data", (c) => chunks.push(c));
          res.on("end", () => {
            const resp = new Response(res.statusCode === 204 || res.statusCode === 304 ? null : Buffer.concat(chunks), { status: res.statusCode, statusText: res.statusMessage, headers: res.headers });
            resp.url = req.url;
            resolve(resp);
          });
        });
        hReq.on("error", reject);
        if (req.signal) req.signal.addEventListener("abort", () => { hReq.destroy(); reject(req.signal.reason); }, { once: true });
        if (bodyBytes && bodyBytes.length) hReq.write(bodyBytes);
        hReq.end();
      });
    }
    return new Promise((resolve, reject) => {
      const id = nextReqId++;
      refHandles++;
      const finish = () => { if (fetchInflight.delete(id)) refHandles--; };
      fetchInflight.set(id, (status, finalUrl, hdStr, bytes, errMsg) => {
        finish();
        if (errMsg || status <= 0) return reject(new TypeError(errMsg || "fetch failed: " + req.url));
        const headers = new Headers();
        for (const line of String(hdStr).split(/\r?\n/)) { const c = line.indexOf(":"); if (c > 0) try { headers.append(line.slice(0, c), line.slice(c + 1)); } catch {} }
        const resp = new Response(status === 204 || status === 205 || status === 304 || req.method === "HEAD" ? null : bytes, { status, headers });
        resp.url = finalUrl || req.url; resp.redirected = resp.url !== req.url;
        resolve(resp);
      });
      if (req.signal) req.signal.addEventListener("abort", () => { finish(); reject(req.signal.reason); }, { once: true });
      N.fetch(id, req.url, req.method, [...req.headers].map(([k, v]) => k + ": " + v).join("\n"), bodyBytes);
    });
  }
  class WebSocket extends EventTarget {
    constructor(url, protocols = []) {
      super();
      const u = new URL(String(url));
      if (!/^(wss?|https?):$/.test(u.protocol) || u.hash) throw new DOMException("Invalid WebSocket URL: " + url, "SyntaxError");
      const plist = typeof protocols === "string" ? [protocols] : [...protocols].map(String);
      this._id = wsNextId++;
      this._ref = makeRef(true);
      this.url = u.href.replace(/^http/, "ws");
      this.readyState = 0; this.protocol = ""; this.extensions = ""; this.bufferedAmount = 0; this.binaryType = "blob";
      this.onopen = this.onmessage = this.onerror = this.onclose = null;
      wsActive.set(this._id, this);
      if (N.wsOpen) N.wsOpen(this._id, this.url, plist.join(","));
    }
    send(data) {
      if (this.readyState === 0) throw new DOMException("WebSocket is still CONNECTING", "InvalidStateError");
      if (this.readyState > 1) return;
      if (data instanceof Blob) { data.arrayBuffer().then((ab) => N.wsSend && N.wsSend(this._id, new Uint8Array(ab), false)); return; }
      if (data instanceof ArrayBuffer) N.wsSend && N.wsSend(this._id, new Uint8Array(data), false);
      else if (ArrayBuffer.isView(data)) N.wsSend && N.wsSend(this._id, new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice(), false);
      else N.wsSend && N.wsSend(this._id, String(data), true);
    }
    close(code, reason = "") {
      if (code !== undefined && code !== 1000 && !(code >= 3000 && code < 5000)) throw new DOMException("Invalid WebSocket close code", "InvalidAccessError");
      if (utf8Enc(String(reason)).length > 123) throw new DOMException("Close reason too long", "SyntaxError");
      if (this.readyState > 1) return;
      this.readyState = 2;
      if (N.wsClose) N.wsClose(this._id, code === undefined ? null : code, String(reason));
    }
  }
  for (const [i, k] of ["CONNECTING", "OPEN", "CLOSING", "CLOSED"].entries()) WebSocket[k] = WebSocket.prototype[k] = i;

  return fetchGlobalsCache = { Blob, File, FormData, Headers, Request, Response, fetch, WebSocket };
}
lazyGroup(["Blob", "File", "FormData", "Headers", "Request", "Response", "fetch", "WebSocket"], loadFetchGlobals);

// ---- structuredClone, MessagePort, MessageChannel, BroadcastChannel (lazy)
let msgGlobalsCache = null;
function loadMsgGlobals() {
  if (msgGlobalsCache) return msgGlobalsCache;
  const { Blob, File } = loadFetchGlobals();
  const VIEWS = ["Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array", "Uint32Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array", "DataView"];
  const ERRORS = ["Error", "EvalError", "RangeError", "ReferenceError", "SyntaxError", "TypeError", "URIError"];
  const kindOf = (x) => Object.prototype.toString.call(x).slice(8, -1);

  function structuredClone(value, options) {
    const transferList = options && options.transfer ? [...options.transfer] : [];
    const transferSet = new Set();
    for (const t of transferList) {
      if (!(t instanceof ArrayBuffer) && !(t instanceof MessagePort)) throw new DOMException("Object cannot be transferred", "DataCloneError");
      if (t instanceof ArrayBuffer && t.detached) throw new DOMException("ArrayBuffer is already detached", "DataCloneError");
      if (transferSet.has(t)) throw new DOMException("Duplicate transfer object", "DataCloneError");
      transferSet.add(t);
    }
    const seen = new Map();
    const walk = (x) => {
      if (x === null || typeof x !== "object") {
        if (typeof x === "function" || typeof x === "symbol") throw new DOMException(typeof x + " cannot be cloned", "DataCloneError");
        return x;
      }
      if (seen.has(x)) return seen.get(x);
      if (x instanceof Date) return new Date(x.getTime());
      if (x instanceof RegExp) return new RegExp(x.source, x.flags);
      if (x instanceof ArrayBuffer) {
        if (x.detached) throw new DOMException("Detached ArrayBuffer", "DataCloneError");
        const c = transferSet.has(x) && x.transfer ? x.transfer() : x.slice(0);
        seen.set(x, c); return c;
      }
      if (ArrayBuffer.isView(x)) {
        const ab = walk(x.buffer);
        const Ctor = x instanceof Buffer ? Uint8Array : G[kindOf(x)];
        if (!Ctor) throw new DOMException("Unsupported view", "DataCloneError");
        const c = x instanceof DataView ? new DataView(ab, x.byteOffset, x.byteLength) : new Ctor(ab, x.byteOffset, x.length);
        seen.set(x, c); return c;
      }
      if (Array.isArray(x)) {
        const a = new Array(x.length); seen.set(x, a);
        for (const k of Object.keys(x)) a[k] = walk(x[k]);
        return a;
      }
      if (x instanceof Map) { const m = new Map(); seen.set(x, m); for (const [k, v] of x) m.set(walk(k), walk(v)); return m; }
      if (x instanceof Set) { const s = new Set(); seen.set(x, s); for (const v of x) s.add(walk(v)); return s; }
      if (x instanceof File) { const f = new File([x._b.slice()], x.name, { type: x.type, lastModified: x.lastModified }); seen.set(x, f); return f; }
      if (x instanceof Blob) { const b = new Blob([x._b.slice()], { type: x.type }); seen.set(x, b); return b; }
      if (x instanceof DOMException) return new DOMException(x.message, x.name);
      if (x instanceof Error) {
        const Ctor = ERRORS.includes(x.name) ? G[x.name] : Error;
        const e = new Ctor(x.message); e.stack = x.stack; if ("cause" in x) e.cause = walk(x.cause);
        seen.set(x, e); return e;
      }
      const tag = kindOf(x);
      if (["Boolean", "Number", "String", "BigInt"].includes(tag)) return Object(x.valueOf());
      if (["Promise", "WeakMap", "WeakSet", "WeakRef", "FinalizationRegistry"].includes(tag) || x instanceof EventTarget) {
        throw new DOMException(tag + " cannot be cloned", "DataCloneError");
      }
      const o = {}; seen.set(x, o);
      for (const k of Object.keys(x)) {
        if (k === "__proto__") Object.defineProperty(o, k, { value: walk(x[k]), writable: true, enumerable: true, configurable: true });
        else o[k] = walk(x[k]);
      }
      return o;
    };
    const res = walk(value);
    for (const t of transferSet) if (t instanceof ArrayBuffer && !t.detached && t.transfer) t.transfer();
    return res;
  }

  let makingPort = false;
  class MessagePort extends EventTarget {
    constructor() { super(); if (!makingPort) throw new TypeError("Illegal constructor"); this._peer = null; this._q = []; this._started = false; this._closed = false; this._ref = null; this._onmessage = null; }
    get onmessage() { return this._onmessage; }
    set onmessage(fn) { this._onmessage = typeof fn === "function" ? fn : null; this.start(); }
    addEventListener(type, fn, o) { super.addEventListener(type, fn, o); if (type === "message") this.start(); }
    on(type, fn) { this.addEventListener(type, type === "message" ? (e) => fn(e.data) : fn); return this; }
    once(type, fn) { this.addEventListener(type, type === "message" ? (e) => fn(e.data) : fn, { once: true }); return this; }
    postMessage(value, transfer) {
      if (this._closed || !this._peer || this._peer._closed) return;
      const cloned = structuredClone(value, Array.isArray(transfer) ? { transfer } : transfer);
      const peer = this._peer;
      peer._q.push(cloned);
      if (peer._started) peer._flush();
    }
    _flush() {
      if (this._flushing) return;
      this._flushing = true;
      setImmediate(() => {
        this._flushing = false;
        while (this._started && !this._closed && this._q.length) {
          const data = this._q.shift();
          this.dispatchEvent(new MessageEvent("message", { data }));
        }
      }).unref();
    }
    start() {
      if (this._started || this._closed) return;
      this._started = true;
      if (!this._ref) this._ref = makeRef(true);
      if (this._q.length) this._flush();
    }
    close() {
      if (this._closed) return;
      this._closed = true; this._q.length = 0;
      if (this._ref) this._ref.close();
      this.dispatchEvent(new Event("close"));
    }
    ref() { if (!this._ref && !this._closed) this._ref = makeRef(true); else if (this._ref) this._ref.ref(); return this; }
    unref() { if (this._ref) this._ref.unref(); return this; }
    hasRef() { return !!(this._ref && this._ref.hasRef()); }
  }
  class MessageChannel {
    constructor() {
      makingPort = true;
      this.port1 = new MessagePort(); this.port2 = new MessagePort();
      makingPort = false;
      this.port1._peer = this.port2; this.port2._peer = this.port1;
    }
  }
  const bcSet = new Set();
  class BroadcastChannel extends EventTarget {
    constructor(name) {
      if (!arguments.length) throw new TypeError("1 argument required");
      super();
      this.name = String(name); this._closed = false; this._ref = makeRef(false);
      this.onmessage = this.onmessageerror = null;
      bcSet.add(this);
    }
    postMessage(msg) {
      if (this._closed) throw new DOMException("BroadcastChannel is closed", "InvalidStateError");
      for (const c of bcSet) {
        if (c !== this && !c._closed && c.name === this.name) {
          const copy = structuredClone(msg);
          setImmediate(() => { if (!c._closed) c.dispatchEvent(new MessageEvent("message", { data: copy })); }).unref();
        }
      }
    }
    close() { this._closed = true; bcSet.delete(this); this._ref.close(); }
    ref() { this._ref.ref(); return this; }
    unref() { this._ref.unref(); return this; }
  }
  return msgGlobalsCache = { structuredClone, MessagePort, MessageChannel, BroadcastChannel };
}
lazyGroup(["structuredClone", "MessagePort", "MessageChannel", "BroadcastChannel"], loadMsgGlobals);

// ---- Global WebCrypto (G.crypto & crypto.subtle with SHA, HMAC, AES-GCM, PBKDF2, HKDF, Ed25519, X25519)
function fillRandom(u8) {
  if (N.random) { N.random(u8); return; }
  for (let i = 0; i < u8.length; i++) u8[i] = (Math.random() * 256) | 0;
}
function randomUUID() {
  const b = new Uint8Array(16); fillRandom(b);
  b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
  const h = hexEncode(b);
  return h.slice(0, 8) + "-" + h.slice(8, 12) + "-" + h.slice(12, 16) + "-" + h.slice(16, 20) + "-" + h.slice(20);
}
const ED25519_SPKI_PREFIX = Uint8Array.of(0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00);
const ED25519_PKCS8_PREFIX = Uint8Array.of(0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20);
const X25519_SPKI_PREFIX = Uint8Array.of(0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00);
const X25519_PKCS8_PREFIX = Uint8Array.of(0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04, 0x20);
const hasPrefix = (u, pre) => u.length >= pre.length && pre.every((b, i) => u[i] === b);

let subtleCache = null;
const cryptoKeyRaws = new WeakMap();
function loadSubtle() {
  if (subtleCache) return subtleCache;
  const HASH = { "SHA-1": 1, "SHA-256": 2, "SHA-384": 3, "SHA-512": 4 }, HSIZE = [0, 20, 32, 48, 64], HBLOCK = [0, 64, 64, 128, 128];
  const USES = ["encrypt", "decrypt", "sign", "verify", "deriveKey", "deriveBits", "wrapKey", "unwrapKey"];
  const MAY = { HMAC: ["sign", "verify"], "AES-GCM": ["encrypt", "decrypt", "wrapKey", "unwrapKey"], PBKDF2: ["deriveKey", "deriveBits"], HKDF: ["deriveKey", "deriveBits"], ED25519: ["sign", "verify"], X25519: ["deriveKey", "deriveBits"] };
  const wrong = (name, text) => new DOMException(text, name), unknown = (n) => wrong("NotSupportedError", "Unsupported algorithm: " + n);
  const ownAb = (u) => new Uint8Array(u).buffer;
  const toBytes = (b) => {
    if (isAnyAB(b)) return b.detached ? new Uint8Array(0) : new Uint8Array(b.slice(0));
    if (ArrayBuffer.isView(b)) return b.buffer.detached ? new Uint8Array(0) : new Uint8Array(b.buffer, b.byteOffset, b.byteLength).slice();
    throw new TypeError("Expected BufferSource");
  };
  const normAlg = (a) => {
    const o = typeof a === "string" ? { name: a } : a;
    if (!o || typeof o !== "object" || o.name === undefined) throw new TypeError("Algorithm missing name");
    const up = String(o.name).toUpperCase();
    return { o, up, canon: up === "ED25519" ? "Ed25519" : up };
  };
  const getHash = (a) => { if (a === undefined) throw new TypeError("Missing hash"); const { up } = normAlg(a); if (!HASH[up]) throw unknown(up); return up; };
  let making = false;
  class CryptoKey { constructor() { if (!making) throw new TypeError("Illegal constructor"); } }
  const makeKey = (raw, type, algorithm, extractable, usages) => {
    making = true; const k = new CryptoKey(); making = false;
    for (const [n, v] of Object.entries({ type, extractable: !!extractable, algorithm, usages })) Object.defineProperty(k, n, { value: v, enumerable: true });
    cryptoKeyRaws.set(k, raw); return k;
  };
  const checkUses = (list, up, allowed) => {
    const u = [...list].map(String);
    for (const x of u) { if (!USES.includes(x)) throw new TypeError("Invalid key usage: " + x); if (!allowed.includes(x)) throw wrong("SyntaxError", up + " key cannot " + x); }
    return USES.filter((x) => u.includes(x));
  };
  const openKey = (k, up, use) => {
    if (!cryptoKeyRaws.has(k)) throw new TypeError("Expected CryptoKey");
    if (k.algorithm.name.toUpperCase() !== up || !k.usages.includes(use)) throw wrong("InvalidAccessError", "Key is not valid for this operation");
    return cryptoKeyRaws.get(k);
  };
  const ctSame = (a, b) => {
    if (a.length !== b.length) return false;
    if (N.timingSafeEqual) return N.timingSafeEqual(a, b);
    let d = 0; for (let i = 0; i < a.length; i++) d |= a[i] ^ b[i]; return d === 0;
  };
  const runAead = (seal, keyBytes, iv, aad, data) => {
    if (N.aead) return N.aead(1, seal, keyBytes, iv, aad, data);
    if (N.seal) return N.seal(seal, keyBytes, iv, aad, data);
    throw unknown("AES-GCM");
  };
  const gcmOp = (seal, a, k, use, data) => {
    const { o, up } = normAlg(a); if (up !== "AES-GCM") throw unknown(up);
    const iv = toBytes(o.iv), aad = o.additionalData === undefined ? new Uint8Array(0) : toBytes(o.additionalData);
    const tag = o.tagLength === undefined ? 128 : +o.tagLength;
    if (tag !== 128) throw wrong("NotSupportedError", "Unsupported tagLength: " + tag);
    if (iv.length !== 12) throw wrong("NotSupportedError", "AES-GCM IV must be 12 bytes");
    const r = runAead(seal, openKey(k, up, use), iv, aad, toBytes(data));
    if (!r) throw wrong("OperationError", seal ? "Encryption failed" : "Authentication failed");
    return ownAb(r);
  };
  const deriveRaw = (a, k, bits, use) => {
    const { o, up } = normAlg(a);
    if (up === "X25519") {
      if (!o.public || !cryptoKeyRaws.has(o.public) || o.public.type !== "public" || o.public.algorithm.name !== "X25519") throw new TypeError("Invalid X25519 public key");
      const priv = openKey(k, "X25519", use), pub = cryptoKeyRaws.get(o.public);
      const shared = N.x25519Shared(priv, pub);
      if (!shared) throw wrong("OperationError", "X25519 shared secret derivation failed");
      const nb = bits == null ? 32 : bits / 8;
      if (bits !== null && (bits % 8 !== 0 || nb > 32)) throw wrong("OperationError", "Invalid X25519 bit length");
      return shared.subarray(0, nb);
    }
    if (up !== "PBKDF2" && up !== "HKDF") throw unknown(up);
    const raw = openKey(k, up, use), h = HASH[getHash(o.hash)], salt = toBytes(o.salt), info = up === "HKDF" ? toBytes(o.info) : new Uint8Array(0), turns = up === "PBKDF2" ? +o.iterations : 0;
    if (bits == null || bits % 8) throw wrong("OperationError", "Length must be whole bytes");
    if (up === "PBKDF2" && !(turns >= 1 && turns <= 0xffffffff)) throw wrong("OperationError", "Invalid iterations");
    if (up === "HKDF" && bits / 8 > 255 * HSIZE[h]) throw wrong("OperationError", "HKDF output too long");
    if (bits === 0) return new Uint8Array(0);
    const r = N.derive(h, raw, salt, info, turns, bits / 8);
    if (!r) throw wrong("OperationError", "Key derivation failed");
    return r;
  };
  const importKeySync = (format, data, a, extractable, usages) => {
    const { o, up, canon } = normAlg(a); if (!MAY[up]) throw unknown(up);
    if (!["raw", "jwk", "pkcs8", "spki"].includes(format)) throw new TypeError("Invalid key format: " + format);
    if (up === "ED25519" || up === "X25519") {
      const isEd = up === "ED25519", spkiPre = isEd ? ED25519_SPKI_PREFIX : X25519_SPKI_PREFIX, pkcsPre = isEd ? ED25519_PKCS8_PREFIX : X25519_PKCS8_PREFIX;
      if (format === "raw" || format === "spki") {
        const b = toBytes(data);
        const raw = format === "raw" ? b : (b.length === 44 && hasPrefix(b, spkiPre) ? b.slice(12) : null);
        if (!raw || raw.length !== 32) throw wrong("DataError", "Invalid " + canon + " public key");
        const u = checkUses(usages, up, isEd ? ["verify"] : []);
        return makeKey(raw, "public", { name: canon }, extractable, u);
      }
      if (format === "pkcs8") {
        const b = toBytes(data);
        if (b.length !== 48 || !hasPrefix(b, pkcsPre)) throw wrong("DataError", "Invalid " + canon + " PKCS#8 key");
        const u = checkUses(usages, up, isEd ? ["sign"] : ["deriveKey", "deriveBits"]);
        if (!u.length) throw wrong("SyntaxError", "Private key must have usages");
        return makeKey(b.slice(16), "private", { name: canon }, extractable, u);
      }
      if (data === null || typeof data !== "object" || data.kty !== "OKP" || data.crv !== (isEd ? "Ed25519" : "X25519")) throw wrong("DataError", "Invalid OKP JWK");
      if (data.d !== undefined) {
        const priv = b64Decode(data.d, true); if (priv.length !== 32) throw wrong("DataError", "Invalid JWK d");
        const u = checkUses(usages, up, isEd ? ["sign"] : ["deriveKey", "deriveBits"]);
        return makeKey(priv, "private", { name: canon }, extractable, u);
      }
      const pub = b64Decode(data.x, true); if (pub.length !== 32) throw wrong("DataError", "Invalid JWK x");
      const u = checkUses(usages, up, isEd ? ["verify"] : []);
      return makeKey(pub, "public", { name: canon }, extractable, u);
    }
    const u = checkUses(usages, up, MAY[up]);
    let raw;
    if (format === "raw") raw = toBytes(data);
    else if (format === "jwk" && (up === "HMAC" || up === "AES-GCM")) {
      if (!data || typeof data !== "object" || data.kty !== "oct" || (data.ext === false && extractable)) throw wrong("DataError", "Invalid JWK");
      raw = b64Decode(data.k, true);
    } else throw unknown(format + " for " + up);
    if (up === "AES-GCM") {
      if (raw.length !== 16 && raw.length !== 32) throw wrong("DataError", "AES-GCM key must be 16 or 32 bytes");
      if (!u.length) throw wrong("SyntaxError", "Key has no usages");
      return makeKey(raw, "secret", { name: "AES-GCM", length: raw.length * 8 }, extractable, u);
    }
    if (up === "HMAC") {
      const h = getHash(o.hash); if (!raw.length || !u.length) throw wrong(raw.length ? "SyntaxError" : "DataError", "Invalid HMAC key");
      return makeKey(raw, "secret", { name: "HMAC", length: raw.length * 8, hash: { name: h } }, extractable, u);
    }
    if (extractable) throw wrong("SyntaxError", up + " key cannot be extractable");
    if (!u.length) throw wrong("SyntaxError", "Key has no usages");
    return makeKey(raw, "secret", { name: up }, false, u);
  };
  const exportKeySync = (format, k) => {
    if (!cryptoKeyRaws.has(k)) throw new TypeError("Expected CryptoKey");
    if (!k.extractable) throw wrong("InvalidAccessError", "Key is not extractable");
    const raw = cryptoKeyRaws.get(k), up = k.algorithm.name.toUpperCase();
    if (up === "ED25519" || up === "X25519") {
      const isEd = up === "ED25519";
      if (format === "raw" && k.type === "public") return raw.slice().buffer;
      if (format === "spki" && k.type === "public") { const b = new Uint8Array(44); b.set(isEd ? ED25519_SPKI_PREFIX : X25519_SPKI_PREFIX); b.set(raw, 12); return b.buffer; }
      if (format === "pkcs8" && k.type === "private") { const b = new Uint8Array(48); b.set(isEd ? ED25519_PKCS8_PREFIX : X25519_PKCS8_PREFIX); b.set(raw, 16); return b.buffer; }
      if (format === "jwk") {
        const pub = k.type === "public" ? raw : (isEd ? N.ed25519Pub(raw) : N.x25519Pub(raw));
        const jwk = { kty: "OKP", crv: isEd ? "Ed25519" : "X25519", x: b64Encode(pub, true), ext: true, key_ops: [...k.usages] };
        if (k.type === "private") jwk.d = b64Encode(raw, true);
        return jwk;
      }
      throw unknown(format + " for " + k.algorithm.name);
    }
    if (up !== "HMAC" && up !== "AES-GCM") throw unknown(up);
    if (format === "raw") return raw.slice().buffer;
    if (format === "jwk") return { kty: "oct", k: b64Encode(raw, true), alg: up === "HMAC" ? "HS" + k.algorithm.hash.name.slice(4) : "A" + raw.length * 8 + "GCM", key_ops: [...k.usages], ext: true };
    throw unknown(format);
  };
  class SubtleCrypto {
    constructor() { if (!making) throw new TypeError("Illegal constructor"); }
    async digest(a, d) { const h = HASH[getHash(a)]; return ownAb(N.digest(h, toBytes(d))); }
    async sign(a, k, d) {
      const { up } = normAlg(a), msg = toBytes(d);
      if (up === "ED25519") return ownAb(N.ed25519Sign(openKey(k, "ED25519", "sign"), msg));
      if (up !== "HMAC") throw unknown(up);
      return ownAb(N.hmac(HASH[k.algorithm.hash.name], openKey(k, "HMAC", "sign"), msg));
    }
    async verify(a, k, sig, d) {
      const { up } = normAlg(a), s = toBytes(sig), msg = toBytes(d);
      if (up === "ED25519") return s.length === 64 && !!N.ed25519Verify(openKey(k, "ED25519", "verify"), msg, s);
      if (up !== "HMAC") throw unknown(up);
      return ctSame(s, N.hmac(HASH[k.algorithm.hash.name], openKey(k, "HMAC", "verify"), msg));
    }
    async encrypt(a, k, d) { return gcmOp(true, a, k, "encrypt", d); }
    async decrypt(a, k, d) { return gcmOp(false, a, k, "decrypt", d); }
    async generateKey(a, extractable, usages) {
      const { o, up, canon } = normAlg(a);
      if (up === "ED25519" || up === "X25519") {
        const isEd = up === "ED25519", u = checkUses(usages, up, MAY[up]);
        const privU = u.filter((x) => isEd ? x === "sign" : (x === "deriveKey" || x === "deriveBits"));
        const pubU = u.filter((x) => isEd ? x === "verify" : false);
        if (!privU.length) throw wrong("SyntaxError", canon + " private key must have usages");
        const seed = new Uint8Array(32); fillRandom(seed);
        const pub = isEd ? N.ed25519Pub(seed) : N.x25519Pub(seed);
        return { publicKey: makeKey(pub, "public", { name: canon }, true, pubU), privateKey: makeKey(seed, "private", { name: canon }, extractable, privU) };
      }
      if (up !== "HMAC" && up !== "AES-GCM") throw unknown(up);
      const u = checkUses(usages, up, MAY[up]); if (!u.length) throw wrong("SyntaxError", "Key has no usages");
      if (up === "AES-GCM") {
        const len = +o.length; if (len !== 128 && len !== 256) throw wrong("OperationError", "AES-GCM length must be 128 or 256");
        const raw = new Uint8Array(len / 8); fillRandom(raw);
        return makeKey(raw, "secret", { name: "AES-GCM", length: len }, extractable, u);
      }
      const h = getHash(o.hash), bits = o.length === undefined ? HBLOCK[HASH[h]] * 8 : +o.length;
      if (!bits || bits % 8) throw wrong("OperationError", "Invalid HMAC length");
      const raw = new Uint8Array(bits / 8); fillRandom(raw);
      return makeKey(raw, "secret", { name: "HMAC", length: bits, hash: { name: h } }, extractable, u);
    }
    async importKey(f, d, a, e, u) { return importKeySync(String(f), d, a, e, u); }
    async exportKey(f, k) { return exportKeySync(String(f), k); }
    async deriveBits(a, k, n) { return deriveRaw(a, k, n, "deriveBits").slice().buffer; }
    async deriveKey(a, k, to, e, u) {
      const { o, up } = normAlg(to);
      const bits = up === "HMAC" ? (o.length === undefined ? HBLOCK[HASH[getHash(o.hash)]] * 8 : +o.length) : up === "AES-GCM" ? +o.length : 256;
      return importKeySync("raw", deriveRaw(a, k, bits, "deriveKey"), to, e, u);
    }
    async wrapKey(f, k, w, a) { const exp = exportKeySync(String(f), k); return gcmOp(true, a, w, "wrapKey", f === "jwk" ? utf8Enc(JSON.stringify(exp)) : new Uint8Array(exp)); }
    async unwrapKey(f, d, w, a, to, e, u) { const dec = new Uint8Array(gcmOp(false, a, w, "unwrapKey", d)); return importKeySync(String(f), f === "jwk" ? JSON.parse(utf8Dec(dec)) : dec, to, e, u); }
  }
  def(G, "CryptoKey", CryptoKey); def(G, "SubtleCrypto", SubtleCrypto);
  making = true; const inst = new SubtleCrypto(); making = false;
  return subtleCache = inst;
}
const webcryptoObj = {
  getRandomValues(arr) {
    if (!ArrayBuffer.isView(arr) || arr instanceof DataView || arr instanceof Float32Array || arr instanceof Float64Array) throw new TypeError("Expected integer TypedArray");
    if (arr.byteLength > 65536) throw new DOMException("QuotaExceededError: max 65536 bytes", "QuotaExceededError");
    fillRandom(new Uint8Array(arr.buffer, arr.byteOffset, arr.byteLength));
    return arr;
  },
  randomUUID,
  get subtle() { return loadSubtle(); },
};
Object.defineProperty(G, "crypto", { value: webcryptoObj, writable: false, enumerable: false, configurable: true });

// ============================================================================
// LAZY BUILT-IN NODE MODULES
// ============================================================================

// ---- Deep Equality Engine (shared by node:assert & util.isDeepStrictEqual)
function isDeepEqual(a, b, strict, pairs = null) {
  if (Object.is(a, b)) return true;
  if (!strict && a == b && (typeof a !== "object" || a === null) && (typeof b !== "object" || b === null)) return true;
  if (!strict && typeof a === "number" && typeof b === "number" && Number.isNaN(a) && Number.isNaN(b)) return true;
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return false;
  if (strict && Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) return false;

  const isArrA = Array.isArray(a), isArrB = Array.isArray(b);
  if (isArrA !== isArrB) return false;
  if (a instanceof Date || b instanceof Date) return a instanceof Date && b instanceof Date && Object.is(a.getTime(), b.getTime());
  if (a instanceof RegExp || b instanceof RegExp) return a instanceof RegExp && b instanceof RegExp && a.source === b.source && a.flags === b.flags && a.lastIndex === b.lastIndex;
  if (a instanceof Error || b instanceof Error) {
    if (!(a instanceof Error && b instanceof Error)) return false;
    if (a.name !== b.name || a.message !== b.message) return false;
  }
  if (ArrayBuffer.isView(a) || ArrayBuffer.isView(b)) {
    if (!ArrayBuffer.isView(a) || !ArrayBuffer.isView(b)) return false;
    if (strict && a.constructor !== b.constructor) return false;
    if (a.byteLength !== b.byteLength) return false;
    const ua = new Uint8Array(a.buffer, a.byteOffset, a.byteLength), ub = new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    for (let i = 0; i < ua.length; i++) if (ua[i] !== ub[i]) return false;
    return true;
  }
  if (a instanceof ArrayBuffer || b instanceof ArrayBuffer) {
    if (!(a instanceof ArrayBuffer && b instanceof ArrayBuffer) || a.byteLength !== b.byteLength) return false;
    const ua = new Uint8Array(a), ub = new Uint8Array(b);
    for (let i = 0; i < ua.length; i++) if (ua[i] !== ub[i]) return false;
    return true;
  }
  for (const Ctor of [Number, String, Boolean, BigInt, Symbol]) {
    if (a instanceof Ctor || b instanceof Ctor) {
      if (!(a instanceof Ctor && b instanceof Ctor)) return false;
      if (!Object.is(Ctor.prototype.valueOf.call(a), Ctor.prototype.valueOf.call(b))) return false;
    }
  }

  if (!pairs) pairs = new Map();
  let seenB = pairs.get(a);
  if (seenB) { if (seenB.has(b)) return true; seenB.add(b); }
  else pairs.set(a, new Set([b]));

  if (isArrA) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (strict && (i in a) !== (i in b)) return false;
      if (!isDeepEqual(a[i], b[i], strict, pairs)) return false;
    }
  } else if (a instanceof Set || b instanceof Set) {
    if (!(a instanceof Set && b instanceof Set) || a.size !== b.size) return false;
    const rem = [...b];
    for (const x of a) {
      if (rem.includes(x) && (!strict || !Object.is(x, -0) || rem.some((y) => Object.is(y, -0)))) {
        const idx = rem.findIndex((y) => strict ? Object.is(x, y) : x === y || (Number.isNaN(x) && Number.isNaN(y)));
        if (idx >= 0) { rem.splice(idx, 1); continue; }
      }
      const idx = rem.findIndex((y) => isDeepEqual(x, y, strict, pairs));
      if (idx < 0) return false;
      rem.splice(idx, 1);
    }
  } else if (a instanceof Map || b instanceof Map) {
    if (!(a instanceof Map && b instanceof Map) || a.size !== b.size) return false;
    const rem = [...b.entries()];
    for (const [ka, va] of a) {
      const idx = rem.findIndex(([kb, vb]) => isDeepEqual(ka, kb, strict, pairs) && isDeepEqual(va, vb, strict, pairs));
      if (idx < 0) return false;
      rem.splice(idx, 1);
    }
  }

  const keysA = Object.keys(a), keysB = Object.keys(b);
  if (keysA.length !== keysB.length) return false;
  if (strict) {
    const symA = Object.getOwnPropertySymbols(a).filter((s) => Object.prototype.propertyIsEnumerable.call(a, s));
    const symB = Object.getOwnPropertySymbols(b).filter((s) => Object.prototype.propertyIsEnumerable.call(b, s));
    if (symA.length !== symB.length) return false;
    for (const s of symA) if (!Object.prototype.propertyIsEnumerable.call(b, s) || !isDeepEqual(a[s], b[s], true, pairs)) return false;
  }
  for (let i = 0; i < keysA.length; i++) {
    const k = keysA[i];
    if (!Object.prototype.propertyIsEnumerable.call(b, k) || !isDeepEqual(a[k], b[k], strict, pairs)) return false;
  }
  return true;
}

// ---- node:util & node:util/types
LAZY_BUILTINS["util/types"] = () => {
  const tag = (v) => Object.prototype.toString.call(v).slice(8, -1);
  const AsyncFn = (async () => {}).constructor, GenFn = (function* () {}).constructor, GenProto = Object.getPrototypeOf((function* () {})());
  return {
    isAnyArrayBuffer: (v) => v instanceof ArrayBuffer || (typeof SharedArrayBuffer !== "undefined" && v instanceof SharedArrayBuffer),
    isArrayBuffer: (v) => v instanceof ArrayBuffer,
    isSharedArrayBuffer: (v) => typeof SharedArrayBuffer !== "undefined" && v instanceof SharedArrayBuffer,
    isArrayBufferView: (v) => ArrayBuffer.isView(v),
    isTypedArray: (v) => ArrayBuffer.isView(v) && !(v instanceof DataView),
    isUint8Array: (v) => v instanceof Uint8Array,
    isUint8ClampedArray: (v) => v instanceof Uint8ClampedArray,
    isUint16Array: (v) => v instanceof Uint16Array,
    isUint32Array: (v) => v instanceof Uint32Array,
    isInt8Array: (v) => v instanceof Int8Array,
    isInt16Array: (v) => v instanceof Int16Array,
    isInt32Array: (v) => v instanceof Int32Array,
    isFloat32Array: (v) => v instanceof Float32Array,
    isFloat64Array: (v) => v instanceof Float64Array,
    isBigInt64Array: (v) => v instanceof BigInt64Array,
    isBigUint64Array: (v) => v instanceof BigUint64Array,
    isDataView: (v) => v instanceof DataView,
    isDate: (v) => v instanceof Date,
    isRegExp: (v) => v instanceof RegExp,
    isMap: (v) => v instanceof Map,
    isSet: (v) => v instanceof Set,
    isWeakMap: (v) => v instanceof WeakMap,
    isWeakSet: (v) => v instanceof WeakSet,
    isPromise: (v) => v instanceof Promise,
    isAsyncFunction: (v) => typeof v === "function" && v instanceof AsyncFn,
    isGeneratorFunction: (v) => typeof v === "function" && v instanceof GenFn,
    isGeneratorObject: (v) => typeof v === "object" && v !== null && GenProto.isPrototypeOf(v),
    isNativeError: (v) => v instanceof Error,
    isBooleanObject: (v) => typeof v === "object" && v !== null && tag(v) === "Boolean",
    isNumberObject: (v) => typeof v === "object" && v !== null && tag(v) === "Number",
    isStringObject: (v) => typeof v === "object" && v !== null && tag(v) === "String",
    isSymbolObject: (v) => typeof v === "object" && v !== null && tag(v) === "Symbol",
    isBigIntObject: (v) => typeof v === "object" && v !== null && tag(v) === "BigInt",
    isBoxedPrimitive: (v) => typeof v === "object" && v !== null && ["Boolean", "Number", "String", "Symbol", "BigInt"].includes(tag(v)),
    isCryptoKey: (v) => cryptoKeyRaws.has(v),
    isProxy: () => false,
  };
};

const kPromisifyCustom = Symbol.for("nodejs.util.promisify.custom");
const kCustomPromisifiedArgs = Symbol("customPromisifyArgs");
function promisify(original) {
  if (typeof original !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "original" argument must be of type Function');
  if (original[kPromisifyCustom]) {
    const fn = original[kPromisifyCustom];
    if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "util.promisify.custom" property must be of type Function');
    Object.defineProperty(fn, kPromisifyCustom, { value: fn, enumerable: false, writable: false, configurable: true });
    return fn;
  }
  const argNames = original[kCustomPromisifiedArgs];
  function fn(...args) {
    return new Promise((resolve, reject) => {
      original.call(this, ...args, (err, ...values) => {
        if (err) return reject(err);
        if (argNames !== undefined && values.length > 1) {
          const obj = {};
          for (let i = 0; i < argNames.length; i++) obj[argNames[i]] = values[i];
          resolve(obj);
        } else resolve(values[0]);
      });
    });
  }
  Object.setPrototypeOf(fn, Object.getPrototypeOf(original));
  Object.defineProperty(fn, kPromisifyCustom, { value: fn, enumerable: false, writable: false, configurable: true });
  return fn;
}
promisify.custom = kPromisifyCustom;

LAZY_BUILTINS.util = () => {
  const types = getBuiltin("util/types");
  function callbackify(original) {
    if (typeof original !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "original" argument must be of type Function');
    return function callbackified(...args) {
      const cb = args.pop();
      if (typeof cb !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "The last argument must be of type Function");
      Promise.resolve().then(() => original.apply(this, args)).then(
        (ret) => nextTick(cb, null, ret),
        (rej) => { if (!rej) { const e = codeErr(Error, "ERR_FALSY_VALUE_REJECTION", "Promise was rejected with falsy value"); e.reason = rej; rej = e; } nextTick(cb, rej); }
      );
    };
  }
  const warnedCodes = new Set();
  function deprecate(fn, msg, code) {
    let warned = false;
    function deprecated(...args) {
      if (!warned && (!code || !warnedCodes.has(code))) {
        warned = true; if (code) warnedCodes.add(code);
        process.emitWarning(msg, "DeprecationWarning", code);
      }
      return new.target ? Reflect.construct(fn, args, new.target) : fn.apply(this, args);
    }
    Object.setPrototypeOf(deprecated, fn);
    if (fn.prototype) deprecated.prototype = fn.prototype;
    return deprecated;
  }
  function inherits(ctor, superCtor) {
    if (typeof ctor !== "function" || typeof superCtor !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "ctor and superCtor must be functions");
    ctor.super_ = superCtor;
    Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
  }
  const VT_REGEX = /[\u001b\u009b][[\]()#;?]*(?:(?:(?:(?:;[-a-zA-Z\d/#&.:=?%@~_]+)*|[a-zA-Z\d]+(?:;[-a-zA-Z\d/#&.:=?%@~_]*)*)?\u0007)|(?:(?:\d{1,4}(?:;\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]))/g;
  const stripVTControlCharacters = (str) => { if (typeof str !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "str must be a string"); return str.replace(VT_REGEX, ""); };

  function parseArgs(config = {}) {
    const args = config.args !== undefined ? [...config.args] : process.argv.slice(2);
    const options = config.options || {};
    const strict = config.strict !== false;
    const allowPositionals = config.allowPositionals !== undefined ? !!config.allowPositionals : !strict;
    const allowNegative = !!config.allowNegative;
    const wantTokens = !!config.tokens;
    const shortMap = new Map();
    for (const [longName, desc] of Object.entries(options)) {
      if (desc && typeof desc.short === "string" && desc.short.length === 1) shortMap.set(desc.short, longName);
    }
    const values = Object.create(null), positionals = [], tokens = [];
    const storeOpt = (name, val, rawName, index, inlineValue) => {
      const desc = options[name];
      if (!desc) {
        if (strict) throw codeErr(TypeError, "ERR_PARSE_ARGS_UNKNOWN_OPTION", "Unknown option '" + rawName + "'");
        values[name] = val === undefined ? true : val;
        return;
      }
      if (desc.type === "boolean" && val !== undefined && typeof val !== "boolean") {
        if (strict) throw codeErr(TypeError, "ERR_PARSE_ARGS_INVALID_OPTION_VALUE", "Option '--" + name + "' does not take an argument");
      }
      const actual = desc.type === "boolean" ? (val === false ? false : true) : val;
      if (desc.type === "string" && typeof actual !== "string") {
        if (strict) throw codeErr(TypeError, "ERR_PARSE_ARGS_INVALID_OPTION_VALUE", "Option '" + rawName + "' argument is ambiguous or missing");
      }
      if (desc.multiple) { if (!values[name]) values[name] = []; values[name].push(actual); }
      else values[name] = actual;
      if (wantTokens) tokens.push({ kind: "option", name, rawName, index, value: desc.type === "string" ? actual : undefined, inlineValue });
    };
    for (let i = 0; i < args.length; i++) {
      const arg = String(args[i]);
      if (arg === "--") {
        if (wantTokens) tokens.push({ kind: "option-terminator", index: i });
        for (let j = i + 1; j < args.length; j++) {
          if (!allowPositionals && strict) throw codeErr(TypeError, "ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL", "Unexpected argument '" + args[j] + "'");
          positionals.push(String(args[j]));
          if (wantTokens) tokens.push({ kind: "positional", index: j, value: String(args[j]) });
        }
        break;
      }
      if (arg.startsWith("--") && arg.length > 2) {
        const eq = arg.indexOf("=");
        let rawOpt = eq >= 0 ? arg.slice(2, eq) : arg.slice(2);
        let inlineVal = eq >= 0 ? arg.slice(eq + 1) : undefined;
        if (allowNegative && rawOpt.startsWith("no-") && options[rawOpt.slice(3)] && options[rawOpt.slice(3)].type === "boolean") {
          if (inlineVal !== undefined && strict) throw codeErr(TypeError, "ERR_PARSE_ARGS_INVALID_OPTION_VALUE", "Negative boolean option cannot take value");
          storeOpt(rawOpt.slice(3), false, arg.slice(0, eq >= 0 ? eq : arg.length), i, false);
          continue;
        }
        const desc = options[rawOpt];
        if (inlineVal === undefined && desc && desc.type === "string") {
          if (i + 1 >= args.length) throw codeErr(TypeError, "ERR_PARSE_ARGS_INVALID_OPTION_VALUE", "Option '--" + rawOpt + "' requires an argument");
          storeOpt(rawOpt, String(args[++i]), "--" + rawOpt, i - 1, false);
        } else {
          storeOpt(rawOpt, inlineVal, "--" + rawOpt, i, eq >= 0 ? true : undefined);
        }
        continue;
      }
      if (arg.startsWith("-") && arg.length > 1 && arg !== "-") {
        const shorts = arg.slice(1);
        for (let c = 0; c < shorts.length; c++) {
          const ch = shorts[c];
          if (ch === "=") break;
          const longName = shortMap.get(ch) || ch;
          const desc = options[longName];
          if (desc && desc.type === "string") {
            if (c + 1 < shorts.length) {
              const v = shorts[c + 1] === "=" ? shorts.slice(c + 2) : shorts.slice(c + 1);
              storeOpt(longName, v, "-" + ch, i, true);
            } else {
              if (i + 1 >= args.length) throw codeErr(TypeError, "ERR_PARSE_ARGS_INVALID_OPTION_VALUE", "Option '-" + ch + "' requires an argument");
              storeOpt(longName, String(args[++i]), "-" + ch, i - 1, false);
            }
            break;
          }
          storeOpt(longName, undefined, "-" + ch, i, undefined);
        }
        continue;
      }
      if (!allowPositionals && strict) throw codeErr(TypeError, "ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL", "Unexpected argument '" + arg + "'");
      positionals.push(arg);
      if (wantTokens) tokens.push({ kind: "positional", index: i, value: arg });
    }
    for (const [name, desc] of Object.entries(options)) {
      if (desc && desc.default !== undefined && values[name] === undefined) values[name] = desc.default;
    }
    return wantTokens ? { values, positionals, tokens } : { values, positionals };
  }

  return {
    format, formatWithOptions, inspect, promisify, callbackify, deprecate, inherits,
    isDeepStrictEqual: (a, b) => isDeepEqual(a, b, true),
    stripVTControlCharacters, parseArgs, types, TextEncoder, TextDecoder,
    toUSVString: (s) => String(s).toWellFormed ? String(s).toWellFormed() : String(s),
    styleText: (_fmt, text) => String(text),
    debuglog: () => () => {},
    debug: () => () => {},
  };
};

// ---- node:assert & node:assert/strict
let SharedAssertionError = null;
function getAssertionError() {
  if (SharedAssertionError) return SharedAssertionError;
  return SharedAssertionError = class AssertionError extends Error {
    constructor(opts = {}) {
      const { actual, expected, operator = "", message } = opts;
      const gen = message === undefined;
      super(gen ? inspect(actual) + " " + operator + " " + inspect(expected) : String(message));
      this.name = "AssertionError";
      this.code = "ERR_ASSERTION";
      this.actual = actual;
      this.expected = expected;
      this.operator = operator;
      this.generatedMessage = gen;
    }
  };
}
function buildAssert(strictMode) {
  const AssertionError = getAssertionError();
  const failErr = (actual, expected, message, operator) => {
    if (message instanceof Error) throw message;
    throw new AssertionError({ actual, expected, message, operator });
  };
  function ok(value, message) { if (!value) failErr(value, true, message, "=="); }
  function assert(value, message) { ok(value, message); }
  assert.AssertionError = AssertionError;
  assert.ok = ok;
  assert.fail = function fail(actual, expected, message, operator) {
    if (arguments.length <= 1) { if (actual instanceof Error) throw actual; throw new AssertionError({ message: actual === undefined ? "Failed" : actual, operator: "fail" }); }
    failErr(actual, expected, message, operator || "!=");
  };
  assert.strictEqual = function strictEqual(actual, expected, message) { if (!Object.is(actual, expected)) failErr(actual, expected, message, "strictEqual"); };
  assert.notStrictEqual = function notStrictEqual(actual, expected, message) { if (Object.is(actual, expected)) failErr(actual, expected, message, "notStrictEqual"); };
  assert.deepStrictEqual = function deepStrictEqual(actual, expected, message) { if (!isDeepEqual(actual, expected, true)) failErr(actual, expected, message, "deepStrictEqual"); };
  assert.notDeepStrictEqual = function notDeepStrictEqual(actual, expected, message) { if (isDeepEqual(actual, expected, true)) failErr(actual, expected, message, "notDeepStrictEqual"); };
  assert.equal = strictMode ? assert.strictEqual : function equal(actual, expected, message) { if (actual != expected && !(Number.isNaN(actual) && Number.isNaN(expected))) failErr(actual, expected, message, "=="); };
  assert.notEqual = strictMode ? assert.notStrictEqual : function notEqual(actual, expected, message) { if (actual == expected || (Number.isNaN(actual) && Number.isNaN(expected))) failErr(actual, expected, message, "!="); };
  assert.deepEqual = strictMode ? assert.deepStrictEqual : function deepEqual(actual, expected, message) { if (!isDeepEqual(actual, expected, false)) failErr(actual, expected, message, "deepEqual"); };
  assert.notDeepEqual = strictMode ? assert.notDeepStrictEqual : function notDeepEqual(actual, expected, message) { if (isDeepEqual(actual, expected, false)) failErr(actual, expected, message, "notDeepEqual"); };

  function matchesExpectedError(actual, expected, message) {
    if (expected === undefined) return true;
    if (typeof expected === "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "second argument to throws/rejects must not be a string");
    if (expected instanceof RegExp) return expected.test(String(actual));
    if (typeof expected === "function") {
      if (expected.prototype !== undefined && actual instanceof expected) return true;
      if (Error.isPrototypeOf(expected)) return false;
      return expected.call({}, actual) === true;
    }
    if (typeof expected === "object" && expected !== null) {
      if (typeof actual !== "object" || actual === null) return false;
      for (const k of Reflect.ownKeys(expected)) {
        const expVal = expected[k], actVal = actual[k];
        if (expVal instanceof RegExp) { if (!expVal.test(String(actVal))) failErr(actual, expected, message, "throws"); }
        else if (!isDeepEqual(actVal, expVal, true)) failErr(actual, expected, message, "throws");
      }
      return true;
    }
    return false;
  }
  assert.throws = function throws(fn, error, message) {
    if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "fn" argument must be of type function');
    if (typeof error === "string" && message === undefined) { message = error; error = undefined; }
    let threw = false, caught;
    try { fn(); } catch (e) { threw = true; caught = e; }
    if (!threw) failErr(undefined, error, message || "Missing expected exception.", "throws");
    if (!matchesExpectedError(caught, error, message)) throw caught;
  };
  assert.doesNotThrow = function doesNotThrow(fn, error, message) {
    if (typeof fn !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "fn" argument must be of type function');
    if (typeof error === "string" && message === undefined) { message = error; error = undefined; }
    try { fn(); } catch (e) {
      if (error && matchesExpectedError(e, error)) failErr(e, error, message || "Got unwanted exception.", "doesNotThrow");
      throw e;
    }
  };
  assert.rejects = async function rejects(asyncFn, error, message) {
    if (typeof error === "string" && message === undefined) { message = error; error = undefined; }
    let p;
    if (typeof asyncFn === "function") { p = asyncFn(); if (!p || typeof p.then !== "function") throw codeErr(TypeError, "ERR_INVALID_RETURN_VALUE", "asyncFn must return a Promise"); }
    else if (asyncFn && typeof asyncFn.then === "function") p = asyncFn;
    else throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "asyncFn must be a function or Promise");
    let rejected = false, caught;
    try { await p; } catch (e) { rejected = true; caught = e; }
    if (!rejected) failErr(undefined, error, message || "Missing expected rejection.", "rejects");
    if (!matchesExpectedError(caught, error, message)) throw caught;
  };
  assert.doesNotReject = async function doesNotReject(asyncFn, error, message) {
    if (typeof error === "string" && message === undefined) { message = error; error = undefined; }
    const p = typeof asyncFn === "function" ? asyncFn() : asyncFn;
    try { await p; } catch (e) {
      if (error && matchesExpectedError(e, error)) failErr(e, error, message || "Got unwanted rejection.", "doesNotReject");
      failErr(e, undefined, message || "Got unwanted rejection: " + (e && e.message || e), "doesNotReject");
    }
  };
  assert.match = function match(string, regexp, message) {
    if (!(regexp instanceof RegExp)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "regexp" argument must be an instance of RegExp');
    if (typeof string !== "string" || !regexp.test(string)) failErr(string, regexp, message, "match");
  };
  assert.doesNotMatch = function doesNotMatch(string, regexp, message) {
    if (!(regexp instanceof RegExp)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "regexp" argument must be an instance of RegExp');
    if (typeof string !== "string" || regexp.test(string)) failErr(string, regexp, message, "doesNotMatch");
  };
  assert.ifError = function ifError(err) {
    if (err !== null && err !== undefined) {
      const msg = "ifError got unwanted exception: " + (err instanceof Error && err.message ? err.message : inspect(err));
      const ae = new AssertionError({ actual: err, expected: null, operator: "ifError", message: msg });
      throw ae;
    }
  };
  return assert;
}
LAZY_BUILTINS["assert/strict"] = () => { const s = buildAssert(true); s.strict = s; return s; };
LAZY_BUILTINS.assert = () => { const a = buildAssert(false); a.strict = getBuiltin("assert/strict"); return a; };

// ---- node:url, node:querystring, node:string_decoder, node:buffer, node:punycode
LAZY_BUILTINS.url = () => ({
  URL, URLSearchParams, pathToFileURL, fileURLToPath, domainToASCII, domainToUnicode,
  urlToHttpOptions(u) {
    const o = { protocol: u.protocol, hostname: u.hostname.startsWith("[") ? u.hostname.slice(1, -1) : u.hostname, hash: u.hash, search: u.search, pathname: u.pathname, path: u.pathname + u.search, href: u.href };
    if (u.port !== "") o.port = Number(u.port);
    if (u.username || u.password) o.auth = decodeURIComponentSafe(u.username) + ":" + decodeURIComponentSafe(u.password);
    return o;
  },
  parse(urlStr, parseQueryString = false) {
    urlStr = String(urlStr);
    const qs = getBuiltin("querystring");
    const r = parseUrlNative(urlStr, "");
    if (r) {
      const search = r[8], queryStr = search.startsWith("?") ? search.slice(1) : "";
      const auth = r[2] || r[3] ? decodeURIComponentSafe(r[2]) + (r[3] ? ":" + decodeURIComponentSafe(r[3]) : "") : null;
      return { protocol: r[1], slashes: urlStr.slice(r[1].length).startsWith("//"), auth, host: r[4] || null, port: r[6] || null, hostname: (r[5].startsWith("[") ? r[5].slice(1, -1) : r[5]) || null, hash: r[9] || null, search: search || null, query: parseQueryString ? qs.parse(queryStr) : (search ? queryStr : null), pathname: r[7] || null, path: (r[7] || "") + (search || ""), href: r[0] };
    }
    const hi = urlStr.indexOf("#"), hash = hi >= 0 ? urlStr.slice(hi) : null, noHash = hi >= 0 ? urlStr.slice(0, hi) : urlStr;
    const qi = noHash.indexOf("?"), search = qi >= 0 ? noHash.slice(qi) : null, pathname = qi >= 0 ? noHash.slice(0, qi) : noHash;
    const queryStr = search ? search.slice(1) : "";
    return { protocol: null, slashes: null, auth: null, host: null, port: null, hostname: null, hash, search, query: parseQueryString ? qs.parse(queryStr) : (search ? queryStr : null), pathname: pathname || null, path: (pathname || "") + (search || ""), href: urlStr };
  },
  format(urlObj, options) {
    if (typeof urlObj === "string") urlObj = getBuiltin("url").parse(urlObj);
    if (urlObj instanceof URL) {
      if (!options) return urlObj.href;
      let u = new URL(urlObj.href);
      if (options.auth === false) { u.username = ""; u.password = ""; }
      if (options.fragment === false) u.hash = "";
      if (options.search === false) u.search = "";
      return u.href;
    }
    let proto = urlObj.protocol || ""; if (proto && !proto.endsWith(":")) proto += ":";
    const host = urlObj.host || (urlObj.hostname ? (urlObj.hostname.includes(":") && !urlObj.hostname.startsWith("[") ? "[" + urlObj.hostname + "]" : urlObj.hostname) + (urlObj.port ? ":" + urlObj.port : "") : "");
    const slashes = urlObj.slashes || SPECIAL_SCHEMES.has(proto) || !!host;
    const auth = urlObj.auth && host ? encodeURI(urlObj.auth) + "@" : "";
    let search = urlObj.search || "";
    if (!search && urlObj.query && typeof urlObj.query === "object") { const q = getBuiltin("querystring").stringify(urlObj.query); if (q) search = "?" + q; }
    else if (search && !search.startsWith("?")) search = "?" + search;
    let hash = urlObj.hash || ""; if (hash && !hash.startsWith("#")) hash = "#" + hash;
    let pathname = urlObj.pathname || ""; if (host && pathname && !pathname.startsWith("/")) pathname = "/" + pathname;
    return proto + (slashes ? "//" + auth + host : "") + pathname + search + hash;
  },
  resolve(from, to) { return new URL(to, new URL(from, "resolve://")).href.replace(/^resolve:\/\//, ""); },
});

LAZY_BUILTINS.querystring = () => {
  function unescapeBuffer(s, decodeSpaces) {
    const out = new Uint8Array(s.length * 3); let at = 0;
    for (let i = 0; i < s.length; i++) {
      const c = s.charCodeAt(i);
      if (c === 43 && decodeSpaces) { out[at++] = 32; continue; }
      if (c === 37 && i + 2 < s.length) {
        const hi = unhex(s.charCodeAt(i + 1)), lo = unhex(s.charCodeAt(i + 2));
        if (hi >= 0 && lo >= 0) { out[at++] = (hi << 4) | lo; i += 2; continue; }
      }
      if (c < 0x80) out[at++] = c;
      else { const u = utf8Enc(s[i]); out.set(u, at); at += u.length; }
    }
    return out.subarray(0, at);
  }
  const unescape = (str, decodeSpaces = true) => {
    str = String(str);
    try { return decodeURIComponent(decodeSpaces ? str.replace(/\+/g, " ") : str); }
    catch { return utf8Dec(unescapeBuffer(str, decodeSpaces)); }
  };
  const escape = (str) => encodeURIComponent(String(str)).replace(/[!'()*]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
  function parse(str, sep = "&", eq = "=", options) {
    const obj = Object.create(null);
    if (typeof str !== "string" || str.length === 0) return obj;
    sep = sep || "&"; eq = eq || "=";
    const dec = options && typeof options.decodeURIComponent === "function" ? options.decodeURIComponent : unescape;
    let maxKeys = 1000; if (options && typeof options.maxKeys === "number") maxKeys = options.maxKeys;
    const parts = str.split(sep);
    const len = maxKeys > 0 ? Math.min(maxKeys, parts.length) : parts.length;
    for (let i = 0; i < len; i++) {
      const p = parts[i]; if (!p) continue;
      const idx = p.indexOf(eq);
      const rawK = idx >= 0 ? p.slice(0, idx) : p, rawV = idx >= 0 ? p.slice(idx + eq.length) : "";
      const k = rawK.includes("%") || rawK.includes("+") ? dec(rawK) : rawK;
      const v = rawV.includes("%") || rawV.includes("+") ? dec(rawV) : rawV;
      if (obj[k] === undefined) obj[k] = v;
      else if (Array.isArray(obj[k])) obj[k].push(v);
      else obj[k] = [obj[k], v];
    }
    return obj;
  }
  const stringifyPrim = (v) => {
    switch (typeof v) {
      case "string": return v;
      case "number": return Number.isFinite(v) ? String(v) : "";
      case "bigint": return v.toString();
      case "boolean": return v ? "true" : "false";
      default: return "";
    }
  };
  function stringify(obj, sep = "&", eq = "=", options) {
    if (obj === null || typeof obj !== "object") return "";
    sep = sep || "&"; eq = eq || "=";
    const enc = options && typeof options.encodeURIComponent === "function" ? options.encodeURIComponent : escape;
    const fields = [];
    for (const k of Object.keys(obj)) {
      const ks = enc(stringifyPrim(k)) + eq, v = obj[k];
      if (Array.isArray(v)) {
        for (let i = 0; i < v.length; i++) fields.push(ks + enc(stringifyPrim(v[i])));
      } else fields.push(ks + enc(stringifyPrim(v)));
    }
    return fields.join(sep);
  }
  return { unescapeBuffer, unescape, escape, stringify, encode: stringify, parse, decode: parse };
};

LAZY_BUILTINS.string_decoder = () => {
  class StringDecoder {
    constructor(encoding) {
      this.encoding = checkEnc(encoding);
      if (this.encoding === "utf8") this._td = new TextDecoder("utf-8");
      else this._rem = new Uint8Array(0);
    }
    write(buf) {
      if (typeof buf === "string") return buf;
      if (!ArrayBuffer.isView(buf)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Expected Buffer, TypedArray, or DataView");
      let u = new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
      if (u.length === 0) return "";
      if (this.encoding === "utf8") return this._td.decode(u, { stream: true });
      if (this._rem.length) { const j = new Uint8Array(this._rem.length + u.length); j.set(this._rem); j.set(u, this._rem.length); u = j; this._rem = new Uint8Array(0); }
      if (this.encoding === "utf16le") {
        let remBytes = u.length & 1;
        let evenLen = u.length - remBytes;
        if (evenLen >= 2) {
          const lastUnit = u[evenLen - 2] | (u[evenLen - 1] << 8);
          if (lastUnit >= 0xd800 && lastUnit <= 0xdbff) { remBytes += 2; evenLen -= 2; }
        }
        if (remBytes) { this._rem = u.slice(evenLen); u = u.subarray(0, evenLen); }
        return utf16leDecode(u);
      }
      if (this.encoding === "base64" || this.encoding === "base64url") {
        const remBytes = u.length % 3;
        if (remBytes) { this._rem = u.slice(u.length - remBytes); u = u.subarray(0, u.length - remBytes); }
        return u.length ? b64Encode(u, this.encoding === "base64url") : "";
      }
      if (this.encoding === "hex") return hexEncode(u);
      if (this.encoding === "ascii") return asciiDecode(u);
      return latin1Decode(u);
    }
    end(buf) {
      let res = buf !== undefined ? this.write(buf) : "";
      if (this.encoding === "utf8") { res += this._td.decode(); return res; }
      if (this._rem.length) {
        const rem = this._rem; this._rem = new Uint8Array(0);
        if (this.encoding === "base64" || this.encoding === "base64url") res += b64Encode(rem, this.encoding === "base64url");
        else if (this.encoding === "utf16le") res += wrapU8(rem).toString("utf16le");
      }
      return res;
    }
  }
  return { StringDecoder };
};

LAZY_BUILTINS.buffer = () => {
  const { Blob, File } = loadFetchGlobals();
  const isAscii = (input) => {
    const u = input instanceof ArrayBuffer ? new Uint8Array(input) : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : (() => { throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Expected Buffer or ArrayBuffer"); })();
    for (let i = 0; i < u.length; i++) if (u[i] > 0x7f) return false;
    return true;
  };
  const isUtf8 = (input) => {
    const u = input instanceof ArrayBuffer ? new Uint8Array(input) : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : (() => { throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Expected Buffer or ArrayBuffer"); })();
    try { new TextDecoder("utf-8", { fatal: true }).decode(u); return true; } catch { return false; }
  };
  return {
    Buffer, SlowBuffer: Buffer, Blob, File, atob: G.atob, btoa: G.btoa,
    isAscii, isUtf8, kMaxLength, kStringMaxLength: 0x1fffffe8,
    INSPECT_MAX_BYTES: 50,
    constants: { MAX_LENGTH: kMaxLength, MAX_STRING_LENGTH: 0x1fffffe8 },
    transcode: (src, fromEnc, toEnc) => Buffer.from(wrapU8(src).toString(fromEnc), toEnc),
  };
};

LAZY_BUILTINS.punycode = () => ({
  encode: (s) => punyEncode(s).replace(/^xn--/, ""),
  decode: (s) => punyDecode("xn--" + s),
  toASCII: domainToASCII,
  toUnicode: domainToUnicode,
  ucs2: { decode: (s) => [...s].map((c) => c.codePointAt(0)), encode: (arr) => String.fromCodePoint(...arr) },
  version: "2.1.0",
});

// ---- node:stream, node:stream/promises, node:stream/web, node:stream/consumers
LAZY_BUILTINS["stream/web"] = () => loadWebStreams();

LAZY_BUILTINS.stream = () => {
  const { StringDecoder } = getBuiltin("string_decoder");

  class Stream extends EventEmitter {
    constructor(opts) { super(opts); }
    pipe(dest, pipeOpts) {
      const src = this;
      const doEnd = !pipeOpts || pipeOpts.end !== false;
      const onData = (chunk) => {
        if (dest.writable !== false && dest.write(chunk) === false && typeof src.pause === "function") src.pause();
      };
      const onDrain = () => { if (typeof src.resume === "function") src.resume(); };
      let didEnd = false;
      const onEnd = () => { if (didEnd) return; didEnd = true; if (doEnd && dest !== process.stdout && dest !== process.stderr) dest.end(); cleanup(); };
      const onClose = () => { cleanup(); };
      const cleanup = () => {
        src.removeListener("data", onData);
        dest.removeListener("drain", onDrain);
        src.removeListener("end", onEnd);
        src.removeListener("close", onClose);
        dest.removeListener("close", onClose);
      };
      src.on("data", onData);
      dest.on("drain", onDrain);
      if (!src._readableState || !src._readableState.endEmitted) src.once("end", onEnd);
      else nextTick(onEnd);
      src.once("close", onClose);
      dest.once("close", onClose);
      dest.emit("pipe", src);
      if (typeof src.resume === "function") src.resume();
      return dest;
    }
  }
  Stream.Stream = Stream;

  function chunkSize(objMode, chunk) {
    return objMode ? 1 : (typeof chunk === "string" ? Buffer.byteLength(chunk) : chunk ? chunk.byteLength || chunk.length || 0 : 0);
  }

  class Readable extends Stream {
    constructor(opts = {}) {
      super(opts);
      const objectMode = !!(opts.objectMode || opts.readableObjectMode);
      this._readableState = {
        objectMode,
        highWaterMark: opts.highWaterMark !== undefined ? opts.highWaterMark : (objectMode ? 16 : 16384),
        buffer: [],
        length: 0,
        flowing: null,
        ended: false,
        endEmitted: false,
        reading: false,
        sync: true,
        needReadable: false,
        emittedReadable: false,
        decoder: opts.encoding ? new StringDecoder(opts.encoding) : null,
        encoding: opts.encoding || null,
        destroyed: false,
        errored: null,
        closeEmitted: false,
        autoDestroy: opts.autoDestroy !== false,
        pipes: [],
        constructed: typeof opts.construct !== "function" && typeof this._construct !== "function",
      };
      this.readable = true;
      if (typeof opts.read === "function") this._read = opts.read;
      if (typeof opts.destroy === "function") this._destroy = opts.destroy;
      if (typeof opts.construct === "function") this._construct = opts.construct;
      if (!this._readableState.constructed) {
        nextTick(() => {
          this._construct((err) => {
            this._readableState.constructed = true;
            if (err) this.destroy(err);
            else if (this._readableState.flowing) this._maybeRead();
          });
        });
      }
      this._readableState.sync = false;
    }
    get readableObjectMode() { return this._readableState.objectMode; }
    get readableHighWaterMark() { return this._readableState.highWaterMark; }
    get readableLength() { return this._readableState.length; }
    get readableFlowing() { return this._readableState.flowing; }
    get readableEnded() { return this._readableState.ended; }
    get readableEncoding() { return this._readableState.encoding; }
    get destroyed() { return this._readableState.destroyed; }
    set destroyed(v) { this._readableState.destroyed = !!v; }
    get closed() { return this._readableState.closeEmitted; }
    get errored() { return this._readableState.errored; }

    _read() {}
    setEncoding(enc) {
      const st = this._readableState;
      st.decoder = new StringDecoder(enc);
      st.encoding = st.decoder.encoding;
      if (st.buffer.length) {
        let s = "";
        for (const c of st.buffer) s += typeof c === "string" ? c : st.decoder.write(c);
        st.buffer = s ? [s] : [];
        st.length = s.length;
      }
      return this;
    }
    push(chunk, encoding) {
      const st = this._readableState;
      if (st.destroyed) return false;
      if (chunk === null) {
        if (!st.ended) {
          st.ended = true;
          if (st.decoder) { const rem = st.decoder.end(); if (rem) { st.buffer.push(rem); st.length += rem.length; } }
          this._flow();
        }
        return false;
      }
      if (st.ended) { this.destroy(codeErr(Error, "ERR_STREAM_PUSH_AFTER_EOF", "stream.push() after EOF")); return false; }
      if (!st.objectMode) {
        if (typeof chunk === "string") chunk = Buffer.from(chunk, encoding || "utf8");
        else if (chunk instanceof Uint8Array && !(chunk instanceof Buffer)) chunk = wrapU8(chunk);
        if (st.decoder) chunk = st.decoder.write(chunk);
        if (chunk.length === 0) { this._maybeRead(); return st.length < st.highWaterMark; }
      }
      st.reading = false;
      if (st.flowing && st.length === 0) {
        this.emit("data", chunk);
      } else {
        st.buffer.push(chunk);
        st.length += st.objectMode ? 1 : chunk.length;
        if (this.listenerCount("readable") > 0) nextTick(() => this.emit("readable"));
      }
      this._flow();
      return st.length < st.highWaterMark;
    }
    unshift(chunk, encoding) {
      const st = this._readableState;
      if (chunk === null || st.destroyed) return false;
      if (!st.objectMode) {
        if (typeof chunk === "string") chunk = Buffer.from(chunk, encoding || st.encoding || "utf8");
        else if (chunk instanceof Uint8Array && !(chunk instanceof Buffer)) chunk = wrapU8(chunk);
      }
      st.buffer.unshift(chunk);
      st.length += st.objectMode ? 1 : chunk.length;
      return st.length < st.highWaterMark;
    }
    _maybeRead() {
      const st = this._readableState;
      if (!st.constructed || st.destroyed || st.reading || st.ended || st.length >= st.highWaterMark) return;
      st.reading = true;
      try { this._read(st.highWaterMark); } catch (e) { this.destroy(e); }
    }
    _flow() {
      const st = this._readableState;
      if (st.flowing) {
        while (st.flowing && st.buffer.length > 0 && !st.destroyed) {
          const chunk = st.buffer.shift();
          st.length -= st.objectMode ? 1 : chunk.length;
          this.emit("data", chunk);
        }
        if (!st.ended && st.flowing && st.length < st.highWaterMark) this._maybeRead();
      }
      if (st.ended && st.length === 0 && !st.endEmitted && !st.endScheduled && !st.destroyed) {
        if (st.flowing !== false || this.listenerCount("end") > 0 || this.listenerCount("readable") > 0) {
          st.endScheduled = true;
          nextTick(() => {
            if (!st.destroyed && !st.endEmitted) {
              st.endEmitted = true;
              this.readable = false;
              this.emit("end");
              if (st.autoDestroy && (!this._writableState || this._writableState.finished)) this.destroy();
            }
          });
        }
      }
    }
    read(n) {
      const st = this._readableState;
      if (st.destroyed) return null;
      if (n === 0) { this._maybeRead(); return null; }
      if (st.length === 0) {
        if (st.ended) { this._flow(); return null; }
        this._maybeRead();
        if (st.length === 0) return null;
      }
      let ret;
      if (st.objectMode || n === undefined || n >= st.length || st.encoding) {
        if (st.objectMode || st.buffer.length === 1) {
          ret = st.buffer.shift();
          st.length -= st.objectMode ? 1 : ret.length;
        } else if (st.encoding) {
          ret = st.buffer.join(""); st.buffer = []; st.length = 0;
        } else {
          ret = Buffer.concat(st.buffer, st.length); st.buffer = []; st.length = 0;
        }
      } else {
        const first = st.buffer[0];
        if (n < first.length) {
          ret = first.subarray(0, n);
          st.buffer[0] = first.subarray(n);
          st.length -= n;
        } else if (n === first.length) {
          ret = st.buffer.shift(); st.length -= n;
        } else {
          ret = Buffer.allocUnsafe(n);
          let copied = 0;
          while (copied < n && st.buffer.length) {
            const head = st.buffer[0], take = Math.min(head.length, n - copied);
            ret.set(take === head.length ? head : head.subarray(0, take), copied);
            copied += take;
            if (take === head.length) st.buffer.shift(); else st.buffer[0] = head.subarray(take);
          }
          st.length -= copied;
        }
      }
      if (st.length < st.highWaterMark && !st.ended) this._maybeRead();
      if (st.length === 0 && st.ended) this._flow();
      return ret;
    }
    on(ev, fn) {
      const res = super.on(ev, fn);
      if (ev === "data") {
        if (this._readableState.flowing !== false) this.resume();
      } else if (ev === "readable") {
        if (!this._readableState.ended && !this._readableState.reading) nextTick(() => { this._maybeRead(); if (this._readableState.length > 0) this.emit("readable"); });
      } else if (ev === "end" && this._readableState.ended && this._readableState.length === 0) {
        this._flow();
      }
      return res;
    }
    pause() {
      if (this._readableState.flowing !== false) { this._readableState.flowing = false; this.emit("pause"); }
      return this;
    }
    resume() {
      const st = this._readableState;
      if (!st.flowing) {
        st.flowing = true;
        nextTick(() => { if (st.flowing && !st.destroyed) { this.emit("resume"); this._flow(); this._maybeRead(); } });
      }
      return this;
    }
    isPaused() { return this._readableState.flowing === false; }
    unpipe() { this.pause(); return this; }
    wrap(stream) {
      stream.on("data", (chunk) => { if (!this.push(chunk) && stream.pause) stream.pause(); });
      stream.on("end", () => this.push(null));
      stream.on("error", (e) => this.destroy(e));
      this._read = () => { if (stream.resume) stream.resume(); };
      return this;
    }
    _destroy(err, cb) { cb(err); }
    destroy(err) {
      const st = this._readableState;
      if (st.destroyed) return this;
      st.destroyed = true;
      if (this._writableState) this._writableState.destroyed = true;
      this.readable = false; if (this._writableState) this.writable = false;
      this._destroy(err || null, (e) => {
        const finalErr = e || err;
        nextTick(() => {
          if (finalErr) { st.errored = finalErr; if (this._writableState) this._writableState.errored = finalErr; this.emit("error", finalErr); }
          if (!st.closeEmitted) { st.closeEmitted = true; if (this._writableState) this._writableState.closeEmitted = true; this.emit("close"); }
        });
      });
      return this;
    }
    iterator(opts) {
      const destroyOnReturn = !opts || opts.destroyOnReturn !== false;
      const stream = this;
      const queue = [], waiters = [];
      let done = stream._readableState.endEmitted, err = stream._readableState.errored;
      const wasPaused = stream.isPaused();
      const onData = (c) => { if (waiters.length) waiters.shift().resolve({ value: c, done: false }); else queue.push(c); };
      const onEnd = () => { done = true; cleanup(); while (waiters.length) waiters.shift().resolve({ value: undefined, done: true }); };
      const onErr = (e) => { err = e; done = true; cleanup(); while (waiters.length) waiters.shift().reject(e); };
      const onClose = () => { if (!done) onEnd(); };
      const cleanup = () => {
        stream.removeListener("data", onData);
        stream.removeListener("end", onEnd);
        stream.removeListener("error", onErr);
        stream.removeListener("close", onClose);
      };
      if (!done && !err) {
        stream.on("data", onData);
        stream.once("end", onEnd);
        stream.once("error", onErr);
        stream.once("close", onClose);
        if (wasPaused) stream.resume();
      }
      return {
        next() {
          if (queue.length) return Promise.resolve({ value: queue.shift(), done: false });
          if (err) { const e = err; err = null; return Promise.reject(e); }
          if (done) return Promise.resolve({ value: undefined, done: true });
          return new Promise((resolve, reject) => waiters.push({ resolve, reject }));
        },
        return(v) {
          done = true; cleanup();
          if (destroyOnReturn && !stream.destroyed) stream.destroy();
          while (waiters.length) waiters.shift().resolve({ value: undefined, done: true });
          return Promise.resolve({ value: v, done: true });
        },
        [Symbol.asyncIterator]() { return this; },
      };
    }
    [Symbol.asyncIterator]() { return this.iterator(); }

    static from(iterable, opts) {
      if (iterable == null) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "iterable must not be null or undefined");
      const objectMode = opts && opts.objectMode !== undefined ? !!opts.objectMode : true;
      const it = typeof iterable[Symbol.asyncIterator] === "function" ? iterable[Symbol.asyncIterator]() : typeof iterable[Symbol.iterator] === "function" ? iterable[Symbol.iterator]() : (() => { throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "argument is not iterable"); })();
      let reading = false;
      return new Readable({
        ...opts, objectMode,
        async read() {
          if (reading) return;
          reading = true;
          try {
            for (;;) {
              const { value, done } = await it.next();
              if (done) { this.push(null); break; }
              const val = await value;
              if (val === null && !objectMode) { this.push(null); break; }
              if (!this.push(val)) break;
            }
          } catch (e) { this.destroy(e); }
          finally { reading = false; }
        },
        destroy(err, cb) {
          if (typeof it.return === "function") Promise.resolve(it.return()).then(() => cb(err), (e) => cb(err || e));
          else cb(err);
        },
      });
    }
    static toWeb(streamReadable) {
      const { ReadableStream } = loadWebStreams();
      const objectMode = streamReadable.readableObjectMode;
      return new ReadableStream({
        start(ctl) {
          streamReadable.pause();
          streamReadable.on("data", (chunk) => {
            ctl.enqueue(objectMode || typeof chunk === "string" ? chunk : new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength));
            if (ctl.desiredSize !== null && ctl.desiredSize <= 0) streamReadable.pause();
          });
          streamReadable.once("end", () => { try { ctl.close(); } catch {} });
          streamReadable.once("error", (e) => ctl.error(e));
        },
        pull() { streamReadable.resume(); },
        cancel() { streamReadable.destroy(); },
      }, { highWaterMark: objectMode ? 1 : 16384, size: objectMode ? () => 1 : (c) => c.byteLength || 1 });
    }
    static fromWeb(readableStream, opts = {}) {
      const reader = readableStream.getReader();
      let reading = false;
      return new Readable({
        ...opts,
        async read() {
          if (reading) return;
          reading = true;
          try {
            for (;;) {
              const { value, done } = await reader.read();
              if (done) { reader.releaseLock(); this.push(null); break; }
              const chunk = opts.objectMode || typeof value === "string" ? value : Buffer.from(value.buffer, value.byteOffset, value.byteLength);
              if (!this.push(chunk)) break;
            }
          } catch (e) { this.destroy(e); }
          finally { reading = false; }
        },
        destroy(err, cb) {
          reader.cancel(err).then(() => cb(err), () => cb(err));
        },
      });
    }
    static isDisturbed(s) { return !!(s && (s.readableDidRead || (s._readableState && (s._readableState.ended || s._readableState.destroyed)))); }
  }

  function initWritableState(self, opts = {}) {
    const objectMode = !!(opts.objectMode || opts.writableObjectMode);
    self._writableState = {
      objectMode,
      highWaterMark: opts.highWaterMark !== undefined ? opts.highWaterMark : (objectMode ? 16 : 16384),
      decodeStrings: opts.decodeStrings !== false,
      defaultEncoding: opts.defaultEncoding || "utf8",
      length: 0,
      writing: false,
      corked: 0,
      ended: false,
      ending: false,
      finished: false,
      needDrain: false,
      destroyed: false,
      errored: null,
      closeEmitted: false,
      autoDestroy: opts.autoDestroy !== false,
      queue: [],
      endCbs: [],
      constructed: typeof opts.construct !== "function" && typeof self._construct !== "function",
    };
    self.writable = true;
    if (typeof opts.write === "function") self._write = opts.write;
    if (typeof opts.writev === "function") self._writev = opts.writev;
    if (typeof opts.final === "function") self._final = opts.final;
    if (typeof opts.destroy === "function") self._destroy = opts.destroy;
  }

  const writableMethods = {
    get writableObjectMode() { return this._writableState.objectMode; },
    get writableHighWaterMark() { return this._writableState.highWaterMark; },
    get writableLength() { return this._writableState.length; },
    get writableEnded() { return this._writableState.ending; },
    get writableFinished() { return this._writableState.finished; },
    get writableNeedDrain() { return this._writableState.needDrain; },
    get writableCorked() { return this._writableState.corked; },

    setDefaultEncoding(enc) { this._writableState.defaultEncoding = checkEnc(enc); return this; },
    cork() { this._writableState.corked++; },
    uncork() { const st = this._writableState; if (st.corked > 0 && --st.corked === 0) this._drainWriteQueue(); },
    _write(_chunk, _enc, cb) { cb(codeErr(Error, "ERR_METHOD_NOT_IMPLEMENTED", "The _write() method is not implemented")); },
    write(chunk, encoding, cb) {
      const st = this._writableState;
      if (typeof encoding === "function") { cb = encoding; encoding = st.defaultEncoding; }
      if (!encoding) encoding = st.defaultEncoding;
      if (st.destroyed) { const e = codeErr(Error, "ERR_STREAM_DESTROYED", "Cannot call write after a stream was destroyed"); if (cb) nextTick(cb, e); else nextTick(() => this.emit("error", e)); return false; }
      if (st.ending) { const e = codeErr(Error, "ERR_STREAM_WRITE_AFTER_END", "write after end"); if (cb) nextTick(cb, e); else nextTick(() => this.emit("error", e)); return false; }
      if (chunk === null) throw codeErr(TypeError, "ERR_STREAM_NULL_VALUES", "May not write null values to stream");
      if (!st.objectMode) {
        if (typeof chunk === "string" && st.decodeStrings) { chunk = Buffer.from(chunk, encoding); encoding = "buffer"; }
        else if (chunk instanceof Uint8Array && !(chunk instanceof Buffer)) chunk = wrapU8(chunk);
      }
      const len = chunkSize(st.objectMode, chunk);
      st.length += len;
      const ret = st.length < st.highWaterMark;
      if (!ret) st.needDrain = true;
      st.queue.push({ chunk, encoding, len, cb });
      this._drainWriteQueue();
      return ret;
    },
    _drainWriteQueue() {
      const st = this._writableState;
      if (!st.constructed || st.destroyed || st.writing || st.corked > 0) return;
      if (st.queue.length === 0) {
        if (st.needDrain && !st.ending) { st.needDrain = false; this.emit("drain"); }
        if (st.ending && !st.finished) this._finishWritable();
        return;
      }
      const item = st.queue.shift();
      st.writing = true;
      let sync = true, called = false;
      const onWriteDone = (err) => {
        if (called) return;
        called = true;
        st.writing = false;
        st.length -= item.len;
        if (err) {
          if (item.cb) item.cb(err);
          this.destroy(err);
          return;
        }
        if (item.cb) item.cb(null);
        if (sync) nextTick(() => this._drainWriteQueue());
        else this._drainWriteQueue();
      };
      try { this._write(item.chunk, item.encoding, onWriteDone); }
      catch (e) { onWriteDone(e); }
      sync = false;
    },
    _finishWritable() {
      const st = this._writableState;
      if (st.finished || st.writing || st.queue.length > 0) return;
      const complete = (err) => {
        if (err) { this.destroy(err); return; }
        if (st.finished) return;
        st.finished = true;
        this.writable = false;
        for (const fn of st.endCbs.splice(0)) fn();
        this.emit("finish");
        if (st.autoDestroy && (!this._readableState || this._readableState.endEmitted)) this.destroy();
      };
      if (typeof this._final === "function" && !st._finalCalled) {
        st._finalCalled = true;
        try { this._final(complete); } catch (e) { complete(e); }
      } else nextTick(complete, null);
    },
    end(chunk, encoding, cb) {
      const st = this._writableState;
      if (typeof chunk === "function") { cb = chunk; chunk = undefined; encoding = undefined; }
      else if (typeof encoding === "function") { cb = encoding; encoding = undefined; }
      if (chunk !== undefined && chunk !== null) this.write(chunk, encoding);
      if (st.corked > 0) { st.corked = 1; this.uncork(); }
      if (cb) { if (st.finished) nextTick(cb); else st.endCbs.push(cb); }
      if (!st.ending) { st.ending = true; st.ended = true; this._drainWriteQueue(); }
      return this;
    },
  };

  class Writable extends Stream {
    constructor(opts = {}) {
      super(opts);
      initWritableState(this, opts);
      if (typeof opts.construct === "function") this._construct = opts.construct;
      if (!this._writableState.constructed) {
        nextTick(() => {
          this._construct((err) => {
            this._writableState.constructed = true;
            if (err) this.destroy(err); else this._drainWriteQueue();
          });
        });
      }
    }
    get destroyed() { return this._writableState.destroyed; }
    set destroyed(v) { this._writableState.destroyed = !!v; }
    get closed() { return this._writableState.closeEmitted; }
    get errored() { return this._writableState.errored; }
    _destroy(err, cb) { cb(err); }
    destroy(err) {
      const st = this._writableState;
      if (st.destroyed) return this;
      st.destroyed = true; this.writable = false;
      this._destroy(err || null, (e) => {
        const finalErr = e || err;
        nextTick(() => {
          if (finalErr) { st.errored = finalErr; this.emit("error", finalErr); }
          if (!st.closeEmitted) { st.closeEmitted = true; this.emit("close"); }
        });
      });
      return this;
    }
    static toWeb(streamWritable) {
      const { WritableStream } = loadWebStreams();
      return new WritableStream({
        write(chunk) {
          return new Promise((resolve, reject) => {
            const ok = streamWritable.write(chunk, (err) => { if (err) reject(err); else if (ok) resolve(); });
            if (!ok) streamWritable.once("drain", resolve);
          });
        },
        close() { return new Promise((resolve, reject) => { streamWritable.once("error", reject); streamWritable.end(resolve); }); },
        abort(reason) { streamWritable.destroy(reason instanceof Error ? reason : new Error(String(reason))); },
      });
    }
    static fromWeb(writableStream, opts = {}) {
      const writer = writableStream.getWriter();
      return new Writable({
        ...opts,
        write(chunk, _enc, cb) { writer.write(chunk).then(() => cb(null), cb); },
        final(cb) { writer.close().then(() => { writer.releaseLock(); cb(null); }, cb); },
        destroy(err, cb) { writer.abort(err).then(() => cb(err), () => cb(err)); },
      });
    }
  }
  Object.defineProperties(Writable.prototype, Object.getOwnPropertyDescriptors(writableMethods));

  class Duplex extends Readable {
    constructor(opts = {}) {
      super({ ...opts, highWaterMark: opts.readableHighWaterMark !== undefined ? opts.readableHighWaterMark : opts.highWaterMark });
      initWritableState(this, { ...opts, highWaterMark: opts.writableHighWaterMark !== undefined ? opts.writableHighWaterMark : opts.highWaterMark });
      this.allowHalfOpen = opts.allowHalfOpen !== false;
    }
    static from(src) {
      if (src && typeof src.writable === "object" && typeof src.readable === "object") return Duplex.fromWeb(src);
      return Readable.from(src);
    }
    static toWeb(duplex) { return { readable: Readable.toWeb(duplex), writable: Writable.toWeb(duplex) }; }
    static fromWeb(pair, opts = {}) {
      const r = Readable.fromWeb(pair.readable, opts), w = Writable.fromWeb(pair.writable, opts);
      const d = new Duplex({
        ...opts,
        read() { r.resume(); },
        write(chunk, enc, cb) { w.write(chunk, enc, cb); },
        final(cb) { w.end(cb); },
        destroy(err, cb) { r.destroy(); w.destroy(); cb(err); },
      });
      r.on("data", (c) => { if (!d.push(c)) r.pause(); });
      r.on("end", () => d.push(null));
      r.on("error", (e) => d.destroy(e));
      return d;
    }
  }
  for (const [k, desc] of Object.entries(Object.getOwnPropertyDescriptors(writableMethods))) {
    if (!Object.hasOwn(Duplex.prototype, k)) Object.defineProperty(Duplex.prototype, k, desc);
  }
  Object.defineProperty(Writable, Symbol.hasInstance, {
    value(inst) { return Function.prototype[Symbol.hasInstance].call(this, inst) || inst instanceof Duplex; },
  });

  class Transform extends Duplex {
    constructor(opts = {}) {
      super(opts);
      if (typeof opts.transform === "function") this._transform = opts.transform;
      if (typeof opts.flush === "function") this._flush = opts.flush;
    }
    _transform(_chunk, _enc, cb) { cb(codeErr(Error, "ERR_METHOD_NOT_IMPLEMENTED", "_transform() is not implemented")); }
    _write(chunk, encoding, cb) {
      this._transform(chunk, encoding, (err, data) => {
        if (err) return cb(err);
        if (data !== undefined && data !== null) this.push(data);
        cb(null);
      });
    }
    _final(cb) {
      if (typeof this._flush === "function") {
        this._flush((err, data) => {
          if (err) return cb(err);
          if (data !== undefined && data !== null) this.push(data);
          this.push(null);
          cb(null);
        });
      } else { this.push(null); cb(null); }
    }
  }

  class PassThrough extends Transform {
    _transform(chunk, _enc, cb) { cb(null, chunk); }
  }

  function finished(stream, opts, cb) {
    if (typeof opts === "function") { cb = opts; opts = {}; }
    opts = opts || {};
    let done = false;
    const sig = opts.signal;
    const cleanup = () => {
      stream.removeListener("end", onEnd);
      stream.removeListener("finish", onFinish);
      stream.removeListener("error", onErr);
      stream.removeListener("close", onClose);
      if (sig && onAbort) sig.removeEventListener("abort", onAbort);
    };
    const fire = (err) => { if (done) return; done = true; cleanup(); cb(err || null); };
    let rDone = opts.readable === false || !stream.readable && !(stream._readableState && !stream._readableState.endEmitted);
    let wDone = opts.writable === false || !stream.writable && !(stream._writableState && !stream._writableState.finished);
    const onEnd = () => { rDone = true; if (wDone) fire(null); };
    const onFinish = () => { wDone = true; if (rDone) fire(null); };
    const onErr = (e) => fire(e);
    const onClose = () => {
      if (!rDone || !wDone) fire(codeErr(Error, "ERR_STREAM_PREMATURE_CLOSE", "Premature close"));
      else fire(null);
    };
    const onAbort = sig ? () => fire(sig.reason) : null;
    if (sig) { if (sig.aborted) { nextTick(fire, sig.reason); return cleanup; } sig.addEventListener("abort", onAbort, { once: true }); }
    if (stream._readableState && stream._readableState.errored) { nextTick(fire, stream._readableState.errored); return cleanup; }
    if (stream._writableState && stream._writableState.errored) { nextTick(fire, stream._writableState.errored); return cleanup; }
    if (rDone && wDone) { nextTick(fire, null); return cleanup; }
    stream.on("end", onEnd);
    stream.on("finish", onFinish);
    stream.on("error", onErr);
    stream.on("close", onClose);
    return cleanup;
  }
  finished[kPromisifyCustom] = (stream, opts) => new Promise((resolve, reject) => finished(stream, opts, (err) => err ? reject(err) : resolve()));

  function pipelinePromise(...streams) {
    let opts = {};
    if (streams.length === 1 && Array.isArray(streams[0])) streams = streams[0].slice();
    if (streams.length > 1 && streams[streams.length - 1] && typeof streams[streams.length - 1] === "object" && typeof streams[streams.length - 1].pipe !== "function" && typeof streams[streams.length - 1][Symbol.asyncIterator] !== "function" && typeof streams[streams.length - 1][Symbol.iterator] !== "function" && typeof streams[streams.length - 1] !== "function") {
      opts = streams.pop();
    }
    if (streams.length < 2) return Promise.reject(codeErr(TypeError, "ERR_MISSING_ARGS", "pipeline requires at least 2 streams"));
    return new Promise((resolve, reject) => {
      const sig = opts.signal;
      if (sig && sig.aborted) return reject(sig.reason);
      const active = [];
      let settled = false, finalValue;
      const fail = (err) => {
        if (settled) return;
        settled = true;
        for (const s of active) if (s && typeof s.destroy === "function" && !s.destroyed) s.destroy(err);
        reject(err);
      };
      if (sig) sig.addEventListener("abort", () => fail(sig.reason), { once: true });

      let current = streams[0];
      if (typeof current === "function") current = current();
      if (current && typeof current.pipe !== "function" && (typeof current[Symbol.asyncIterator] === "function" || typeof current[Symbol.iterator] === "function")) {
        current = Readable.from(current);
      }
      active.push(current);

      for (let i = 1; i < streams.length; i++) {
        let next = streams[i];
        if (typeof next === "function") {
          const out = next(current);
          if (out && (typeof out[Symbol.asyncIterator] === "function" || typeof out[Symbol.iterator] === "function")) {
            if (i === streams.length - 1) {
              // Async consumer returning final value or consuming iterable
              (async () => { for await (const _ of out) {} })().then(() => { if (!settled) { settled = true; resolve(); } }, fail);
              return;
            }
            next = Readable.from(out);
          } else if (out && typeof out.then === "function") {
            out.then((v) => { finalValue = v; if (!settled) { settled = true; resolve(v); } }, fail);
            return;
          } else next = out;
        } else {
          current.pipe(next);
        }
        active.push(next);
        current.on("error", fail);
        current = next;
      }
      const last = active[active.length - 1];
      finished(last, { readable: last instanceof Transform || (last.readable && !last.writable), writable: last.writable !== false }, (err) => {
        if (err) fail(err);
        else if (!settled) { settled = true; resolve(finalValue); }
      });
    });
  }
  function pipeline(...args) {
    let cb = typeof args[args.length - 1] === "function" ? args.pop() : null;
    if (!cb && args.length === 2 && Array.isArray(args[0]) && typeof args[1] === "function") { cb = args[1]; args = args[0]; }
    if (!cb) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "pipeline requires a callback function");
    pipelinePromise(...args).then((v) => cb(null, v), (e) => cb(e));
    return args[args.length - 1];
  }
  pipeline[kPromisifyCustom] = pipelinePromise;

  function addAbortSignal(signal, stream) {
    if (!(signal instanceof AbortSignal)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "signal must be an AbortSignal");
    if (signal.aborted) stream.destroy(signal.reason);
    else signal.addEventListener("abort", () => stream.destroy(signal.reason), { once: true });
    return stream;
  }

  Object.assign(Stream, { Readable, Writable, Duplex, Transform, PassThrough, pipeline, finished, addAbortSignal, promises: null });
  Object.defineProperty(Stream, "promises", { get: () => getBuiltin("stream/promises"), enumerable: true, configurable: true });
  return Stream;
};

LAZY_BUILTINS["stream/promises"] = () => {
  const s = getBuiltin("stream");
  return { pipeline: s.pipeline[kPromisifyCustom], finished: s.finished[kPromisifyCustom] };
};

LAZY_BUILTINS["stream/consumers"] = () => {
  async function buffer(stream) {
    const chunks = [];
    for await (const chunk of stream) chunks.push(typeof chunk === "string" ? Buffer.from(chunk) : Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
    return Buffer.concat(chunks);
  }
  async function text(stream) { return (await buffer(stream)).toString("utf8"); }
  async function arrayBuffer(stream) { const b = await buffer(stream); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
  async function blob(stream) { const { Blob } = loadFetchGlobals(); return new Blob([await buffer(stream)]); }
  async function json(stream) { return JSON.parse(await text(stream)); }
  return { buffer, text, arrayBuffer, blob, json };
};

// ---- node:fs & node:fs/promises
LAZY_BUILTINS.fs = () => {
  const S_IFMT = 0o170000, S_IFREG = 0o100000, S_IFDIR = 0o040000, S_IFCHR = 0o020000, S_IFBLK = 0o060000, S_IFIFO = 0o010000, S_IFLNK = 0o120000, S_IFSOCK = 0o140000;
  const O_RDONLY = 0, O_WRONLY = 1, O_RDWR = 2, O_CREAT = 64, O_EXCL = 128, O_TRUNC = 512, O_APPEND = 1024, O_SYNC = 1052672;
  const constants = {
    F_OK: 0, R_OK: 4, W_OK: 2, X_OK: 1,
    COPYFILE_EXCL: 1, COPYFILE_FICLONE: 2, COPYFILE_FICLONE_FORCE: 4,
    O_RDONLY, O_WRONLY, O_RDWR, O_CREAT, O_EXCL, O_TRUNC, O_APPEND, O_SYNC,
    S_IFMT, S_IFREG, S_IFDIR, S_IFCHR, S_IFBLK, S_IFIFO, S_IFLNK, S_IFSOCK,
    S_IRWXU: 0o700, S_IRUSR: 0o400, S_IWUSR: 0o200, S_IXUSR: 0o100,
    S_IRWXG: 0o070, S_IRGRP: 0o040, S_IWGRP: 0o020, S_IXGRP: 0o010,
    S_IRWXO: 0o007, S_IROTH: 0o004, S_IWOTH: 0o002, S_IXOTH: 0o001,
  };
  const toPathStr = (p) => {
    if (typeof p === "string") return p;
    if (p instanceof Buffer || p instanceof Uint8Array) return utf8Dec(p);
    if (p instanceof URL) return fileURLToPath(p);
    throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "path" argument must be of type string, Buffer, or URL');
  };
  const parseFlags = (flags) => {
    if (typeof flags === "number") return flags;
    switch (flags || "r") {
      case "r": case "rs": case "sr": return O_RDONLY;
      case "r+": case "rs+": case "sr+": return O_RDWR;
      case "w": return O_WRONLY | O_CREAT | O_TRUNC;
      case "wx": case "xw": return O_WRONLY | O_CREAT | O_EXCL;
      case "w+": return O_RDWR | O_CREAT | O_TRUNC;
      case "wx+": case "xw+": return O_RDWR | O_CREAT | O_EXCL;
      case "a": return O_WRONLY | O_APPEND | O_CREAT;
      case "ax": case "xa": return O_WRONLY | O_APPEND | O_CREAT | O_EXCL;
      case "a+": return O_RDWR | O_APPEND | O_CREAT;
      case "ax+": case "xa+": return O_RDWR | O_APPEND | O_CREAT | O_EXCL;
      default: throw codeErr(Error, "ERR_INVALID_OPT_VALUE", "Unknown file open flag: " + flags);
    }
  };
  const writeFlagCode = (flag) => {
    switch (flag || "w") {
      case "w": case "w+": return 0;
      case "a": case "a+": return 1;
      case "wx": case "wx+": case "xw": case "xw+": return 2;
      case "ax": case "ax+": case "xa": case "xa+": return 3;
      default: return 0;
    }
  };

  class Stats {
    constructor(arr, bigint = false) {
      const conv = bigint ? (x) => BigInt(Math.trunc(x)) : (x) => x;
      this.dev = conv(arr[0]); this.ino = conv(arr[1]); this.mode = conv(arr[2]); this.nlink = conv(arr[3]);
      this.uid = conv(arr[4]); this.gid = conv(arr[5]); this.rdev = conv(arr[6]); this.size = conv(arr[7]);
      this.blksize = conv(arr[8]); this.blocks = conv(arr[9]);
      this.atimeMs = bigint ? BigInt(Math.trunc(arr[10])) : arr[10];
      this.mtimeMs = bigint ? BigInt(Math.trunc(arr[11])) : arr[11];
      this.ctimeMs = bigint ? BigInt(Math.trunc(arr[12])) : arr[12];
      this.birthtimeMs = bigint ? BigInt(Math.trunc(arr[13])) : arr[13];
      this._kind = arr[14] | 0;
      this._modeNum = arr[2] | 0;
    }
    get atime() { return new Date(Number(this.atimeMs)); }
    get mtime() { return new Date(Number(this.mtimeMs)); }
    get ctime() { return new Date(Number(this.ctimeMs)); }
    get birthtime() { return new Date(Number(this.birthtimeMs)); }
    isFile() { return this._kind ? this._kind === 1 : (this._modeNum & S_IFMT) === S_IFREG; }
    isDirectory() { return this._kind ? this._kind === 2 : (this._modeNum & S_IFMT) === S_IFDIR; }
    isSymbolicLink() { return this._kind ? this._kind === 3 : (this._modeNum & S_IFMT) === S_IFLNK; }
    isFIFO() { return this._kind ? this._kind === 4 : (this._modeNum & S_IFMT) === S_IFIFO; }
    isSocket() { return this._kind ? this._kind === 5 : (this._modeNum & S_IFMT) === S_IFSOCK; }
    isCharacterDevice() { return this._kind ? this._kind === 6 : (this._modeNum & S_IFMT) === S_IFCHR; }
    isBlockDevice() { return this._kind ? this._kind === 7 : (this._modeNum & S_IFMT) === S_IFBLK; }
  }

  class Dirent {
    constructor(name, kind, parentPath = "") {
      this.name = name; this._kind = kind; this.parentPath = parentPath; this.path = parentPath;
    }
    isFile() { return this._kind === 1; }
    isDirectory() { return this._kind === 2; }
    isSymbolicLink() { return this._kind === 3; }
    isFIFO() { return this._kind === 4; }
    isSocket() { return this._kind === 5; }
    isCharacterDevice() { return this._kind === 6; }
    isBlockDevice() { return this._kind === 7; }
  }

  const sBox = new Float64Array(16);
  const existsSync = (p) => { try { const s = toPathStr(p); return N.fsExists ? !!N.fsExists(s) : !!N.fsStat(s, false, sBox, false); } catch { return false; } };
  const statSync = (p, opts) => {
    const throwNo = !opts || opts.throwIfNoEntry !== false;
    const ok = N.fsStat(toPathStr(p), false, sBox, throwNo);
    return ok ? new Stats(sBox, !!(opts && opts.bigint)) : undefined;
  };
  const lstatSync = (p, opts) => {
    const throwNo = !opts || opts.throwIfNoEntry !== false;
    const ok = N.fsStat(toPathStr(p), true, sBox, throwNo);
    return ok ? new Stats(sBox, !!(opts && opts.bigint)) : undefined;
  };
  const fstatSync = (fd, opts) => { N.fsStat(+fd, false, sBox, true); return new Stats(sBox, !!(opts && opts.bigint)); };

  function readFileSync(pathOrFd, opts) {
    const enc = typeof opts === "string" ? opts : opts && opts.encoding;
    const target = typeof pathOrFd === "number" ? pathOrFd : toPathStr(pathOrFd);
    const u = N.fsReadFile(target);
    const b = Buffer.from(u.buffer, u.byteOffset, u.byteLength);
    return enc ? b.toString(enc) : b;
  }
  function writeFileSync(pathOrFd, data, opts) {
    const o = typeof opts === "string" ? { encoding: opts } : (opts || {});
    const target = typeof pathOrFd === "number" ? pathOrFd : toPathStr(pathOrFd);
    const bytes = typeof data === "string" ? fromString(data, o.encoding || "utf8") : data instanceof Uint8Array ? data : ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : (() => { throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "data must be string or Buffer/TypedArray"); })();
    N.fsWriteFile(target, bytes, writeFlagCode(o.flag), o.mode !== undefined ? o.mode : 0o666);
  }
  function appendFileSync(pathOrFd, data, opts) {
    const o = typeof opts === "string" ? { encoding: opts } : (opts || {});
    writeFileSync(pathOrFd, data, { ...o, flag: o.flag || "a" });
  }
  function openSync(p, flags = "r", mode = 0o666) {
    if (typeof mode === "string") mode = parseInt(mode, 8);
    return N.fsOpen(toPathStr(p), parseFlags(flags), mode);
  }
  function closeSync(fd) { N.fsClose(+fd); }
  function readSync(fd, buffer, offset, length, position) {
    if (offset && typeof offset === "object") ({ offset = 0, length = buffer.byteLength - offset, position = null } = offset);
    if (offset === undefined) offset = 0;
    if (length === undefined) length = buffer.byteLength - offset;
    const u = buffer instanceof Uint8Array ? buffer : new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength);
    return N.fsRead(+fd, u, offset, length, position == null ? -1 : Number(position));
  }
  function writeSync(fd, bufOrStr, offOrPos, lenOrEnc, pos) {
    if (typeof bufOrStr === "string") {
      const enc = typeof lenOrEnc === "string" ? lenOrEnc : "utf8";
      const b = fromString(bufOrStr, enc);
      const p = typeof offOrPos === "number" ? offOrPos : -1;
      return N.fsWrite(+fd, b, 0, b.length, p);
    }
    const u = bufOrStr instanceof Uint8Array ? bufOrStr : new Uint8Array(bufOrStr.buffer, bufOrStr.byteOffset, bufOrStr.byteLength);
    if (offOrPos && typeof offOrPos === "object") {
      const o = offOrPos;
      return N.fsWrite(+fd, u, o.offset || 0, o.length !== undefined ? o.length : u.length - (o.offset || 0), o.position == null ? -1 : Number(o.position));
    }
    const off = offOrPos === undefined ? 0 : +offOrPos;
    const len = lenOrEnc === undefined || lenOrEnc === null ? u.length - off : +lenOrEnc;
    return N.fsWrite(+fd, u, off, len, pos == null ? -1 : Number(pos));
  }
  function mkdirSync(p, opts) {
    const recursive = typeof opts === "object" && opts !== null ? !!opts.recursive : false;
    const mode = typeof opts === "number" ? opts : (opts && opts.mode !== undefined ? opts.mode : 0o777);
    return N.fsMkdir(toPathStr(p), recursive, mode);
  }
  function readdirSync(p, opts) {
    const o = typeof opts === "string" ? { encoding: opts } : (opts || {});
    const dir = toPathStr(p), withTypes = !!o.withFileTypes, recursive = !!o.recursive;
    const raw = N.fsReaddir(dir, withTypes, recursive);
    if (withTypes) {
      const out = [];
      for (let i = 0; i < raw.length; i += 3) out.push(new Dirent(raw[i], raw[i + 2], raw[i + 1] || dir));
      return out;
    }
    if (o.encoding === "buffer") return [...raw].map((s) => Buffer.from(s));
    return [...raw];
  }
  const unlinkSync = (p) => { N.fsRm(toPathStr(p), false, false, false); };
  const rmdirSync = (p, opts) => { N.fsRm(toPathStr(p), !!(opts && opts.recursive), false, true); };
  const rmSync = (p, opts) => { N.fsRm(toPathStr(p), !!(opts && opts.recursive), !!(opts && opts.force), false); };
  const renameSync = (a, b) => { N.fsRename(toPathStr(a), toPathStr(b)); };
  const copyFileSync = (src, dest, mode = 0) => { N.fsCopyFile(toPathStr(src), toPathStr(dest), !!(mode & constants.COPYFILE_EXCL)); };
  function cpSync(src, dest, opts = {}) {
    const s = toPathStr(src), d = toPathStr(dest);
    const st = lstatSync(s);
    if (st.isDirectory()) {
      if (!opts.recursive) throw sysErr("EISDIR", "cp", s, "cannot copy directory without recursive: true");
      mkdirSync(d, { recursive: true });
      for (const ent of readdirSync(s, { withFileTypes: true })) cpSync(activePath.join(s, ent.name), activePath.join(d, ent.name), opts);
    } else if (st.isSymbolicLink()) {
      symlinkSync(readlinkSync(s), d);
    } else {
      mkdirSync(activePath.dirname(d), { recursive: true });
      copyFileSync(s, d, opts.force === false && opts.errorOnExist ? constants.COPYFILE_EXCL : 0);
    }
  }
  function realpathSync(p, opts) {
    const enc = typeof opts === "string" ? opts : opts && opts.encoding;
    const r = N.fsRealpath(toPathStr(p));
    return enc === "buffer" ? Buffer.from(r) : r;
  }
  realpathSync.native = realpathSync;
  function mkdtempSync(prefix, opts) {
    const enc = typeof opts === "string" ? opts : opts && opts.encoding;
    const r = N.fsMkdtemp(String(prefix));
    return enc === "buffer" ? Buffer.from(r) : r;
  }
  const symlinkSync = (target, p) => { N.fsSymlink(toPathStr(target), toPathStr(p)); };
  const readlinkSync = (p, opts) => {
    const enc = typeof opts === "string" ? opts : opts && opts.encoding;
    const r = N.fsReadlink(toPathStr(p));
    return enc === "buffer" ? Buffer.from(r) : r;
  };
  const linkSync = (a, b) => { N.fsLink(toPathStr(a), toPathStr(b)); };
  const chmodSync = (p, mode) => { N.fsChmod(toPathStr(p), typeof mode === "string" ? parseInt(mode, 8) : mode); };
  const chownSync = () => {};
  const truncateSync = (p, len = 0) => { N.fsTruncate(toPathStr(p), len); };
  const ftruncateSync = (fd, len = 0) => { N.fsTruncate(+fd, len); };
  const utimesSync = (p, atime, mtime) => {
    const toSec = (t) => t instanceof Date ? t.getTime() / 1000 : typeof t === "string" ? Number(t) : t;
    N.fsUtimes(toPathStr(p), toSec(atime), toSec(mtime));
  };
  const accessSync = (p, mode = 0) => { if (N.fsAccess) N.fsAccess(toPathStr(p), mode); else statSync(p); };
  const fsyncSync = (fd) => { if (N.fsFsync) N.fsFsync(+fd); };

  // Async execution helper: uses N.fsAsync when native threadpool offload is available, else schedules async tick
  function runAsync(syncFn, args, cb) {
    const id = registerIo((err, res) => cb(err, res), true);
    setImmediate(() => {
      let err = null, res;
      try { res = syncFn(...args); } catch (e) { err = e; }
      N.hooks.io(id, err, res);
    }).unref();
  }
  const wrapCb = (syncFn, minArgs) => function (...args) {
    const cb = args.pop();
    if (typeof cb !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Callback must be a function");
    while (args.length < minArgs) args.push(undefined);
    runAsync(syncFn, args, cb);
  };

  const readFile = wrapCb(readFileSync, 1);
  const writeFile = wrapCb(writeFileSync, 2);
  const appendFile = wrapCb(appendFileSync, 2);
  const stat = wrapCb(statSync, 1);
  const lstat = wrapCb(lstatSync, 1);
  const fstat = wrapCb(fstatSync, 1);
  const open = wrapCb(openSync, 1);
  const close = (fd, cb = () => {}) => runAsync(closeSync, [fd], cb);
  const mkdir = wrapCb(mkdirSync, 1);
  const readdir = wrapCb(readdirSync, 1);
  const unlink = wrapCb(unlinkSync, 1);
  const rmdir = wrapCb(rmdirSync, 1);
  const rm = wrapCb(rmSync, 1);
  const rename = wrapCb(renameSync, 2);
  const copyFile = wrapCb(copyFileSync, 2);
  const cp = wrapCb(cpSync, 2);
  const realpath = Object.assign(wrapCb(realpathSync, 1), { native: wrapCb(realpathSync, 1) });
  const mkdtemp = wrapCb(mkdtempSync, 1);
  const symlink = wrapCb(symlinkSync, 2);
  const readlink = wrapCb(readlinkSync, 1);
  const link = wrapCb(linkSync, 2);
  const chmod = wrapCb(chmodSync, 2);
  const chown = wrapCb(chownSync, 3);
  const truncate = wrapCb(truncateSync, 1);
  const ftruncate = wrapCb(ftruncateSync, 1);
  const utimes = wrapCb(utimesSync, 3);
  const access = wrapCb(accessSync, 1);
  const fsync = wrapCb(fsyncSync, 1);
  const exists = (p, cb) => runAsync(existsSync, [p], (_, ok) => cb(!!ok));
  exists[kPromisifyCustom] = (p) => new Promise((r) => exists(p, r));

  function read(fd, buffer, offset, length, position, cb) {
    if (typeof buffer === "function") { cb = buffer; buffer = Buffer.alloc(16384); offset = 0; length = 16384; position = null; }
    else if (typeof offset === "function") {
      cb = offset;
      if (buffer && typeof buffer === "object" && !(buffer instanceof Uint8Array)) {
        ({ buffer = Buffer.alloc(16384), offset = 0, length = buffer.byteLength, position = null } = buffer);
      } else { offset = 0; length = buffer.byteLength; position = null; }
    } else if (typeof position === "function") { cb = position; position = null; }
    runAsync(() => readSync(fd, buffer, offset, length, position), [], (err, bytesRead) => cb(err, bytesRead || 0, buffer));
  }
  read[kCustomPromisifiedArgs] = ["bytesRead", "buffer"];

  function write(fd, buffer, offOrPos, lenOrEnc, pos, cb) {
    const args = [fd, buffer, offOrPos, lenOrEnc, pos];
    if (typeof cb !== "function") {
      for (let i = args.length - 1; i >= 2; i--) if (typeof args[i] === "function") { cb = args[i]; args.length = i; break; }
    }
    runAsync(() => writeSync(...args), [], (err, bytesWritten) => cb(err, bytesWritten || 0, buffer));
  }
  write[kCustomPromisifiedArgs] = ["bytesWritten", "buffer"];

  // ReadStream & WriteStream
  const { Readable, Writable } = getBuiltin("stream");
  class ReadStream extends Readable {
    constructor(p, opts = {}) {
      if (typeof opts === "string") opts = { encoding: opts };
      super({ ...opts, highWaterMark: opts.highWaterMark || 65536 });
      this.path = p !== null && p !== undefined ? toPathStr(p) : null;
      this.fd = opts.fd !== undefined ? opts.fd : null;
      this.flags = opts.flags || "r";
      this.mode = opts.mode || 0o666;
      this.start = opts.start;
      this.end = opts.end === undefined ? Infinity : opts.end;
      this.pos = this.start !== undefined ? this.start : undefined;
      this.bytesRead = 0;
      this.autoClose = opts.autoClose !== false;
    }
    _construct(cb) {
      if (typeof this.fd === "number") return cb(null);
      open(this.path, this.flags, this.mode, (err, fd) => {
        if (err) return cb(err);
        this.fd = fd; this.emit("open", fd); this.emit("ready"); cb(null);
      });
    }
    _read(n) {
      if (this.pos !== undefined && this.pos > this.end) { this.push(null); return; }
      const toRead = this.pos !== undefined && this.end !== Infinity ? Math.min(n, this.end - this.pos + 1) : n;
      if (toRead <= 0) { this.push(null); return; }
      const buf = Buffer.allocUnsafe(toRead);
      read(this.fd, buf, 0, toRead, this.pos !== undefined ? this.pos : null, (err, bytesRead) => {
        if (err) { this.destroy(err); return; }
        if (bytesRead > 0) {
          this.bytesRead += bytesRead;
          if (this.pos !== undefined) this.pos += bytesRead;
          this.push(buf.subarray(0, bytesRead));
        } else this.push(null);
      });
    }
    _destroy(err, cb) {
      if (typeof this.fd === "number" && this.autoClose) {
        const fd = this.fd; this.fd = null;
        close(fd, (er) => cb(err || er));
      } else cb(err);
    }
  }

  class WriteStream extends Writable {
    constructor(p, opts = {}) {
      if (typeof opts === "string") opts = { encoding: opts };
      super(opts);
      this.path = p !== null && p !== undefined ? toPathStr(p) : null;
      this.fd = opts.fd !== undefined ? opts.fd : null;
      this.flags = opts.flags || "w";
      this.mode = opts.mode || 0o666;
      this.start = opts.start;
      this.pos = this.start;
      this.bytesWritten = 0;
      this.autoClose = opts.autoClose !== false;
    }
    _construct(cb) {
      if (typeof this.fd === "number") return cb(null);
      open(this.path, this.flags, this.mode, (err, fd) => {
        if (err) return cb(err);
        this.fd = fd; this.emit("open", fd); this.emit("ready"); cb(null);
      });
    }
    _write(chunk, enc, cb) {
      const buf = typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
      write(this.fd, buf, 0, buf.length, this.pos !== undefined ? this.pos : null, (err, written) => {
        if (err) return cb(err);
        this.bytesWritten += written;
        if (this.pos !== undefined) this.pos += written;
        cb(null);
      });
    }
    _destroy(err, cb) {
      if (typeof this.fd === "number" && this.autoClose) {
        const fd = this.fd; this.fd = null;
        close(fd, (er) => cb(err || er));
      } else cb(err);
    }
  }

  const createReadStream = (p, opts) => new ReadStream(p, opts);
  const createWriteStream = (p, opts) => new WriteStream(p, opts);

  const fsObj = {
    constants, Stats, Dirent, ReadStream, WriteStream, createReadStream, createWriteStream,
    existsSync, exists, statSync, stat, lstatSync, lstat, fstatSync, fstat,
    readFileSync, readFile, writeFileSync, writeFile, appendFileSync, appendFile,
    openSync, open, closeSync, close, readSync, read, writeSync, write,
    mkdirSync, mkdir, readdirSync, readdir, unlinkSync, unlink, rmdirSync, rmdir, rmSync, rm,
    renameSync, rename, copyFileSync, copyFile, cpSync, cp,
    realpathSync, realpath, mkdtempSync, mkdtemp,
    symlinkSync, symlink, readlinkSync, readlink, linkSync, link,
    chmodSync, chmod, chownSync, chown, truncateSync, truncate, ftruncateSync, ftruncate,
    utimesSync, utimes, accessSync, access, fsyncSync, fsync,
    watch: () => Object.assign(new EventEmitter(), { close() {}, ref() { return this; }, unref() { return this; } }),
    watchFile: () => {}, unwatchFile: () => {},
  };
  Object.defineProperty(fsObj, "promises", { get: () => getBuiltin("fs/promises"), enumerable: true, configurable: true });
  return fsObj;
};

LAZY_BUILTINS["fs/promises"] = () => {
  const fs = getBuiltin("fs");
  class FileHandle {
    constructor(fd) { this.fd = fd; }
    read(buffer, offset, length, position) { return promisify(fs.read)(this.fd, buffer, offset, length, position); }
    write(buffer, offset, length, position) { return promisify(fs.write)(this.fd, buffer, offset, length, position); }
    readFile(opts) { return promisify(fs.readFile)(this.fd, opts); }
    writeFile(data, opts) { return promisify(fs.writeFile)(this.fd, data, opts); }
    appendFile(data, opts) { return promisify(fs.appendFile)(this.fd, data, opts); }
    stat(opts) { return promisify(fs.fstat)(this.fd, opts); }
    truncate(len = 0) { return promisify(fs.ftruncate)(this.fd, len); }
    sync() { return promisify(fs.fsync)(this.fd); }
    datasync() { return promisify(fs.fsync)(this.fd); }
    createReadStream(opts) { return fs.createReadStream(null, { ...opts, fd: this.fd }); }
    createWriteStream(opts) { return fs.createWriteStream(null, { ...opts, fd: this.fd }); }
    async close() { if (this.fd !== null) { const fd = this.fd; this.fd = null; await promisify(fs.close)(fd); } }
  }
  if (Symbol.asyncDispose) FileHandle.prototype[Symbol.asyncDispose] = function () { return this.close(); };

  return {
    constants: fs.constants,
    open: async (p, flags = "r", mode = 0o666) => new FileHandle(await promisify(fs.open)(p, flags, mode)),
    access: promisify(fs.access),
    copyFile: promisify(fs.copyFile),
    cp: promisify(fs.cp),
    mkdir: promisify(fs.mkdir),
    mkdtemp: promisify(fs.mkdtemp),
    readdir: promisify(fs.readdir),
    readFile: promisify(fs.readFile),
    readlink: promisify(fs.readlink),
    realpath: promisify(fs.realpath),
    rename: promisify(fs.rename),
    rmdir: promisify(fs.rmdir),
    rm: promisify(fs.rm),
    stat: promisify(fs.stat),
    lstat: promisify(fs.lstat),
    symlink: promisify(fs.symlink),
    link: promisify(fs.link),
    truncate: promisify(fs.truncate),
    unlink: promisify(fs.unlink),
    utimes: promisify(fs.utimes),
    chmod: promisify(fs.chmod),
    chown: promisify(fs.chown),
    writeFile: promisify(fs.writeFile),
    appendFile: promisify(fs.appendFile),
  };
};

// ---- node:os & node:constants
LAZY_BUILTINS.os = () => {
  let cachedInfo = null;
  const info = () => cachedInfo || (cachedInfo = N.osInfo ? N.osInfo() : {});
  const isWin = process.platform === "win32";
  const isLE = new Uint8Array(Uint16Array.of(1).buffer)[0] === 1;
  const osConsts = {
    UV_UDP_REUSEADDR: 4,
    signals: { ...SIG_NUMS },
    errno: { E2BIG: 7, EACCES: 13, EADDRINUSE: 98, EADDRNOTAVAIL: 99, EAFNOSUPPORT: 97, EAGAIN: 11, EALREADY: 114, EBADF: 9, EBUSY: 16, ECANCELED: 125, ECHILD: 10, ECONNABORTED: 103, ECONNREFUSED: 111, ECONNRESET: 104, EEXIST: 17, EFAULT: 14, EHOSTUNREACH: 113, EINPROGRESS: 115, EINTR: 4, EINVAL: 22, EIO: 5, EISCONN: 106, EISDIR: 21, ELOOP: 40, EMFILE: 24, ENAMETOOLONG: 36, ENETDOWN: 100, ENETUNREACH: 101, ENFILE: 23, ENOBUFS: 105, ENODEV: 19, ENOENT: 2, ENOMEM: 12, ENOSPC: 28, ENOSYS: 38, ENOTCONN: 107, ENOTDIR: 20, ENOTEMPTY: 39, ENOTSOCK: 88, ENOTSUP: 95, EPERM: 1, EPIPE: 32, EPROTO: 71, EPROTONOSUPPORT: 93, ERANGE: 34, EROFS: 30, ESRCH: 3, ETIMEDOUT: 110, EXDEV: 18 },
    priority: { PRIORITY_LOW: 19, PRIORITY_BELOW_NORMAL: 10, PRIORITY_NORMAL: 0, PRIORITY_ABOVE_NORMAL: -7, PRIORITY_HIGH: -14, PRIORITY_HIGHEST: -20 },
  };
  return {
    EOL: isWin ? "\r\n" : "\n",
    devNull: isWin ? "\\\\.\\nul" : "/dev/null",
    arch: () => process.arch,
    platform: () => process.platform,
    endianness: () => isLE ? "LE" : "BE",
    homedir: () => info().homedir || process.env.HOME || process.env.USERPROFILE || "/tmp",
    tmpdir: () => (process.env.TMPDIR || process.env.TMP || process.env.TEMP || info().tmpdir || "/tmp").replace(/\/+$/, "") || "/tmp",
    hostname: () => info().hostname || "localhost",
    type: () => info().type || (process.platform === "darwin" ? "Darwin" : isWin ? "Windows_NT" : "Linux"),
    release: () => info().release || "6.0.0",
    machine: () => process.arch === "arm64" ? "aarch64" : "x86_64",
    totalmem: () => (N.osInfo ? N.osInfo().totalmem : 0) || 8 * 1024 * 1024 * 1024,
    freemem: () => (N.osInfo ? N.osInfo().freemem : 0) || 4 * 1024 * 1024 * 1024,
    uptime: () => (N.osInfo ? N.osInfo().uptime : 0) || Math.floor(process.uptime()) + 1,
    loadavg: () => [0, 0, 0],
    cpus: () => info().cpus || [{ model: "Vein CPU", speed: 3000, times: { user: 100, nice: 0, sys: 50, idle: 10000, irq: 0 } }],
    availableParallelism: () => (info().cpus && info().cpus.length) || 4,
    userInfo: (opts) => {
      const u = info().userInfo || { uid: isWin ? -1 : 1000, gid: isWin ? -1 : 1000, username: process.env.USER || "user", homedir: process.env.HOME || "/tmp", shell: process.env.SHELL || "/bin/sh" };
      if (opts && opts.encoding === "buffer") return { ...u, username: Buffer.from(u.username), homedir: Buffer.from(u.homedir), shell: u.shell ? Buffer.from(u.shell) : null };
      return { ...u };
    },
    networkInterfaces: () => info().networkInterfaces || { lo: [{ address: "127.0.0.1", netmask: "255.0.0.0", family: "IPv4", mac: "00:00:00:00:00:00", internal: true, cidr: "127.0.0.1/8" }] },
    constants: osConsts,
  };
};

LAZY_BUILTINS.constants = () => {
  const os = getBuiltin("os"), fs = getBuiltin("fs");
  return { ...os.constants.errno, ...os.constants.signals, ...fs.constants };
};

// ---- node:crypto
LAZY_BUILTINS.crypto = () => {
  const { Transform } = getBuiltin("stream");
  const HASH_MAP = {
    sha1: 1, "sha-1": 1,
    sha256: 2, "sha-256": 2,
    sha384: 3, "sha-384": 3,
    sha512: 4, "sha-512": 4,
    blake2b512: 5, "blake2b-512": 5,
    blake2s256: 6, "blake2s-256": 6,
    blake3: 7,
    md5: 99,
  };
  const HASH_BLOCKS = { 1: 64, 2: 64, 3: 128, 4: 128, 5: 128, 6: 64, 7: 64, 99: 64 };

  // Compact RFC 1321 MD5 fallback for legacy npm tooling
  function md5Bytes(msg) {
    const n = msg.length, bitLen = n * 8;
    const wordsLen = (((n + 8) >>> 6) + 1) << 4;
    const M = new Int32Array(wordsLen);
    for (let i = 0; i < n; i++) M[i >> 2] |= msg[i] << ((i & 3) * 8);
    M[n >> 2] |= 0x80 << ((n & 3) * 8);
    M[wordsLen - 2] = bitLen | 0; M[wordsLen - 1] = Math.floor(bitLen / 0x100000000) | 0;
    const K = new Int32Array(64); for (let i = 0; i < 64; i++) K[i] = Math.floor(Math.abs(Math.sin(i + 1)) * 0x100000000) | 0;
    const S = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    let a0 = 0x67452301, b0 = 0xefcdab89 | 0, c0 = 0x98badcfe | 0, d0 = 0x10325476;
    for (let i = 0; i < wordsLen; i += 16) {
      let A = a0, B = b0, C = c0, D = d0;
      for (let j = 0; j < 64; j++) {
        let F, g;
        if (j < 16) { F = (B & C) | (~B & D); g = j; }
        else if (j < 32) { F = (D & B) | (~D & C); g = (5 * j + 1) & 15; }
        else if (j < 48) { F = B ^ C ^ D; g = (3 * j + 5) & 15; }
        else { F = C ^ (B | ~D); g = (7 * j) & 15; }
        const s = S[((j >> 4) << 2) + (j & 3)];
        const tmp = D; D = C; C = B;
        const x = (A + F + K[j] + M[i + g]) | 0;
        B = (B + ((x << s) | (x >>> (32 - s)))) | 0;
        A = tmp;
      }
      a0 = (a0 + A) | 0; b0 = (b0 + B) | 0; c0 = (c0 + C) | 0; d0 = (d0 + D) | 0;
    }
    const out = new Uint8Array(16), dv = new DataView(out.buffer);
    dv.setInt32(0, a0, true); dv.setInt32(4, b0, true); dv.setInt32(8, c0, true); dv.setInt32(12, d0, true);
    return out;
  }

  // Compact AES-128/256 block primitive for aes-128/256-cbc and aes-128/256-ctr fallbacks
  let aesSbox = null, aesInvSbox = null;
  function initAesTables() {
    if (aesSbox) return;
    aesSbox = new Uint8Array(256); aesInvSbox = new Uint8Array(256);
    let p = 1, q = 1;
    do {
      p = p ^ (p << 1) ^ (p & 0x80 ? 0x11b : 0); p &= 0xff;
      q ^= q << 1; q ^= q << 2; q ^= q << 4; q ^= q & 0x80 ? 0x09 : 0; q &= 0xff;
      const x = q ^ ((q << 1) | (q >>> 7)) ^ ((q << 2) | (q >>> 6)) ^ ((q << 3) | (q >>> 5)) ^ ((q << 4) | (q >>> 4)) ^ 0x63;
      aesSbox[p] = x & 0xff; aesInvSbox[x & 0xff] = p;
    } while (p !== 1);
    aesSbox[0] = 0x63; aesInvSbox[0x63] = 0;
  }
  const gmul = (a, b) => { let p = 0; for (let i = 0; i < 8; i++) { if (b & 1) p ^= a; const hi = a & 0x80; a = (a << 1) & 0xff; if (hi) a ^= 0x1b; b >>>= 1; } return p; };
  function aesExpandKey(key) {
    initAesTables();
    const nk = key.length >>> 2, nr = nk + 6, total = 4 * (nr + 1) * 4;
    const w = new Uint8Array(total); w.set(key);
    let rcon = 1;
    for (let i = nk; i < 4 * (nr + 1); i++) {
      let t0 = w[(i - 1) * 4], t1 = w[(i - 1) * 4 + 1], t2 = w[(i - 1) * 4 + 2], t3 = w[(i - 1) * 4 + 3];
      if (i % nk === 0) {
        const tmp = t0; t0 = aesSbox[t1] ^ rcon; t1 = aesSbox[t2]; t2 = aesSbox[t3]; t3 = aesSbox[tmp];
        rcon = gmul(rcon, 2);
      } else if (nk > 6 && i % nk === 4) {
        t0 = aesSbox[t0]; t1 = aesSbox[t1]; t2 = aesSbox[t2]; t3 = aesSbox[t3];
      }
      const prev = (i - nk) * 4;
      w[i * 4] = w[prev] ^ t0; w[i * 4 + 1] = w[prev + 1] ^ t1; w[i * 4 + 2] = w[prev + 2] ^ t2; w[i * 4 + 3] = w[prev + 3] ^ t3;
    }
    return { w, nr };
  }
  function aesEncBlock(ks, block) {
    const { w, nr } = ks, s = new Uint8Array(block), t = new Uint8Array(16);
    for (let i = 0; i < 16; i++) s[i] ^= w[i];
    for (let r = 1; r <= nr; r++) {
      for (let c = 0; c < 4; c++) for (let row = 0; row < 4; row++) t[c * 4 + row] = aesSbox[s[((c + row) & 3) * 4 + row]];
      if (r < nr) {
        for (let c = 0; c < 4; c++) {
          const i = c * 4, a0 = t[i], a1 = t[i + 1], a2 = t[i + 2], a3 = t[i + 3];
          s[i] = gmul(a0, 2) ^ gmul(a1, 3) ^ a2 ^ a3;
          s[i + 1] = a0 ^ gmul(a1, 2) ^ gmul(a2, 3) ^ a3;
          s[i + 2] = a0 ^ a1 ^ gmul(a2, 2) ^ gmul(a3, 3);
          s[i + 3] = gmul(a0, 3) ^ a1 ^ a2 ^ gmul(a3, 2);
        }
      } else s.set(t);
      for (let i = 0; i < 16; i++) s[i] ^= w[r * 16 + i];
    }
    return s;
  }
  function aesDecBlock(ks, block) {
    const { w, nr } = ks, s = new Uint8Array(block), t = new Uint8Array(16);
    for (let i = 0; i < 16; i++) s[i] ^= w[nr * 16 + i];
    for (let r = nr - 1; r >= 0; r--) {
      for (let c = 0; c < 4; c++) for (let row = 0; row < 4; row++) t[c * 4 + row] = aesInvSbox[s[((c - row + 4) & 3) * 4 + row]];
      for (let i = 0; i < 16; i++) t[i] ^= w[r * 16 + i];
      if (r > 0) {
        for (let c = 0; c < 4; c++) {
          const i = c * 4, a0 = t[i], a1 = t[i + 1], a2 = t[i + 2], a3 = t[i + 3];
          s[i] = gmul(a0, 14) ^ gmul(a1, 11) ^ gmul(a2, 13) ^ gmul(a3, 9);
          s[i + 1] = gmul(a0, 9) ^ gmul(a1, 14) ^ gmul(a2, 11) ^ gmul(a3, 13);
          s[i + 2] = gmul(a0, 13) ^ gmul(a1, 9) ^ gmul(a2, 14) ^ gmul(a3, 11);
          s[i + 3] = gmul(a0, 11) ^ gmul(a1, 13) ^ gmul(a2, 9) ^ gmul(a3, 14);
        }
      } else s.set(t);
    }
    return s;
  }

  const toBufBytes = (data, inputEnc) => {
    if (typeof data === "string") return fromString(data, inputEnc || "utf8");
    if (data instanceof Uint8Array) return data;
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Expected string, Buffer, TypedArray, DataView, or ArrayBuffer");
  };
  const EMPTY_U8 = new Uint8Array(0);
  const EMPTY_BUF = mkBuf(0);
  const fmtOut = (u8, outEnc) => {
    if (!outEnc || outEnc === "buffer") return u8.byteLength === 0 ? EMPTY_BUF : adoptU8(u8);
    return adoptU8(u8).toString(outEnc);
  };
  function computeDigest(kind, bytes) {
    if (kind === 99) return md5Bytes(bytes);
    return N.digest(kind, bytes);
  }
  function computeHmac(kind, keyBytes, dataBytes) {
    if (kind >= 1 && kind <= 4 && N.hmac) return N.hmac(kind, keyBytes, dataBytes);
    const blockLen = HASH_BLOCKS[kind] || 64;
    const k = keyBytes.length > blockLen ? computeDigest(kind, keyBytes) : keyBytes;
    const ipad = new Uint8Array(blockLen).fill(0x36), opad = new Uint8Array(blockLen).fill(0x5c);
    for (let i = 0; i < k.length; i++) { ipad[i] ^= k[i]; opad[i] ^= k[i]; }
    const inner = new Uint8Array(blockLen + dataBytes.length); inner.set(ipad); inner.set(dataBytes, blockLen);
    const innerHash = computeDigest(kind, inner);
    const outer = new Uint8Array(blockLen + innerHash.length); outer.set(opad); outer.set(innerHash, blockLen);
    return computeDigest(kind, outer);
  }

  class KeyObject {
    constructor(type, raw, asymType) {
      this.type = type; // 'secret' | 'public' | 'private'
      this._raw = new Uint8Array(raw);
      if (asymType) this.asymmetricKeyType = asymType;
      if (type === "secret") this.symmetricKeySize = this._raw.length;
    }
    export(opts = {}) {
      if (this.type === "secret") {
        if (opts.format === "jwk") return { kty: "oct", k: b64Encode(this._raw, true) };
        return Buffer.from(this._raw);
      }
      const isEd = this.asymmetricKeyType === "ed25519";
      const format = opts.format || "der", type = opts.type || (this.type === "public" ? "spki" : "pkcs8");
      if (format === "jwk") {
        const pub = this.type === "public" ? this._raw : (isEd ? N.ed25519Pub(this._raw) : N.x25519Pub(this._raw));
        const jwk = { crv: isEd ? "Ed25519" : "X25519", x: b64Encode(pub, true), kty: "OKP" };
        if (this.type === "private") jwk.d = b64Encode(this._raw, true);
        return jwk;
      }
      let der;
      if (this.type === "public") {
        if (type !== "spki") throw codeErr(TypeError, "ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS", "Unsupported public key export type: " + type);
        der = Buffer.allocUnsafe(44); der.set(isEd ? ED25519_SPKI_PREFIX : X25519_SPKI_PREFIX); der.set(this._raw, 12);
      } else {
        if (type !== "pkcs8") throw codeErr(TypeError, "ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS", "Unsupported private key export type: " + type);
        der = Buffer.allocUnsafe(48); der.set(isEd ? ED25519_PKCS8_PREFIX : X25519_PKCS8_PREFIX); der.set(this._raw, 16);
      }
      if (format === "der") return der;
      const label = this.type === "public" ? "PUBLIC KEY" : "PRIVATE KEY";
      const lines = b64Encode(der, false).match(/.{1,64}/g) || [];
      return "-----BEGIN " + label + "-----\n" + lines.join("\n") + "\n-----END " + label + "-----\n";
    }
    equals(other) {
      return other instanceof KeyObject && this.type === other.type && this.asymmetricKeyType === other.asymmetricKeyType && timingSafeEqual(this._raw, other._raw);
    }
    static from(cryptoKey) {
      if (!cryptoKeyRaws.has(cryptoKey)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Expected CryptoKey");
      const raw = cryptoKeyRaws.get(cryptoKey), name = cryptoKey.algorithm.name.toLowerCase();
      return new KeyObject(cryptoKey.type, raw, cryptoKey.type === "secret" ? undefined : name);
    }
  }
  const createSecretKey = (key, enc) => new KeyObject("secret", toBufBytes(key, enc));
  function parseAsymKey(input, wantPrivate) {
    if (input instanceof KeyObject) {
      if (wantPrivate && input.type !== "private") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Expected private key");
      if (!wantPrivate && input.type === "private") {
        const pub = input.asymmetricKeyType === "ed25519" ? N.ed25519Pub(input._raw) : N.x25519Pub(input._raw);
        return new KeyObject("public", pub, input.asymmetricKeyType);
      }
      return input;
    }
    if (cryptoKeyRaws.has(input)) return parseAsymKey(KeyObject.from(input), wantPrivate);
    let keyData = input, format = "pem", type;
    if (typeof input === "object" && input !== null && !(input instanceof Uint8Array) && !ArrayBuffer.isView(input)) {
      if (input.format === "jwk") {
        const jwk = input.key;
        const asym = jwk.crv === "Ed25519" ? "ed25519" : jwk.crv === "X25519" ? "x25519" : null;
        if (!asym) throw codeErr(TypeError, "ERR_CRYPTO_INVALID_JWK", "Unsupported JWK curve");
        if (wantPrivate) return new KeyObject("private", b64Decode(jwk.d, true), asym);
        return new KeyObject("public", b64Decode(jwk.x, true), asym);
      }
      keyData = input.key; format = input.format || (typeof keyData === "string" ? "pem" : "der"); type = input.type;
    }
    let der;
    if (typeof keyData === "string" || (format === "pem" && keyData instanceof Uint8Array)) {
      const str = typeof keyData === "string" ? keyData : utf8Dec(keyData);
      const m = /-----BEGIN ([A-Z ]+)-----([\s\S]+?)-----END \1-----/.exec(str);
      if (!m) throw codeErr(Error, "ERR_OSSL_PEM_NO_START_LINE", "Invalid PEM key");
      der = b64Decode(m[2], false);
    } else der = toBufBytes(keyData);
    if (der.length === 44 && hasPrefix(der, ED25519_SPKI_PREFIX)) return new KeyObject("public", der.slice(12), "ed25519");
    if (der.length === 44 && hasPrefix(der, X25519_SPKI_PREFIX)) return new KeyObject("public", der.slice(12), "x25519");
    if (der.length === 48 && hasPrefix(der, ED25519_PKCS8_PREFIX)) {
      const priv = new KeyObject("private", der.slice(16), "ed25519");
      return wantPrivate ? priv : parseAsymKey(priv, false);
    }
    if (der.length === 48 && hasPrefix(der, X25519_PKCS8_PREFIX)) {
      const priv = new KeyObject("private", der.slice(16), "x25519");
      return wantPrivate ? priv : parseAsymKey(priv, false);
    }
    throw codeErr(Error, "ERR_OSSL_ASN1_BAD_OBJECT_HEADER", "Unsupported key encoding" + (type ? " (" + type + ")" : ""));
  }
  const createPublicKey = (k) => parseAsymKey(k, false);
  const createPrivateKey = (k) => parseAsymKey(k, true);

  class Hash extends Transform {
    constructor(algorithm, opts) {
      super(opts);
      const k = HASH_MAP[String(algorithm).toLowerCase()];
      if (!k) throw codeErr(Error, "ERR_OSSL_EVP_UNSUPPORTED", "Digest method not supported: " + algorithm);
      this._kind = k; this._alg = algorithm; this._first = null; this._chunks = null; this._finalized = false;
    }
    update(data, inputEncoding) {
      if (this._finalized) throw codeErr(Error, "ERR_CRYPTO_HASH_FINALIZED", "Digest already called");
      const b = toBufBytes(data, inputEncoding);
      if (this._chunks !== null) {
        this._chunks.push(typeof data === "string" ? b : b.slice());
      } else if (this._first === null) {
        this._first = b;
      } else {
        this._chunks = [this._first.slice(), typeof data === "string" ? b : b.slice()];
        this._first = null;
      }
      return this;
    }
    digest(outputEncoding) {
      if (this._finalized) throw codeErr(Error, "ERR_CRYPTO_HASH_FINALIZED", "Digest already called");
      this._finalized = true;
      const all = this._chunks !== null ? Buffer.concat(this._chunks) : (this._first || EMPTY_U8);
      this._first = null; this._chunks = null;
      return fmtOut(computeDigest(this._kind, all), outputEncoding);
    }
    copy() {
      if (this._finalized) throw codeErr(Error, "ERR_CRYPTO_HASH_FINALIZED", "Digest already called");
      const h = new Hash(this._alg);
      if (this._chunks !== null) h._chunks = this._chunks.map((c) => c.slice());
      else if (this._first !== null) h._first = this._first.slice();
      return h;
    }
    _transform(chunk, enc, cb) { this.update(chunk, enc); cb(null); }
    _flush(cb) { this.push(this.digest()); cb(null); }
  }

  class Hmac extends Transform {
    constructor(algorithm, key, opts) {
      super(opts);
      const k = HASH_MAP[String(algorithm).toLowerCase()];
      if (!k) throw codeErr(Error, "ERR_OSSL_EVP_UNSUPPORTED", "Digest method not supported: " + algorithm);
      this._kind = k;
      this._key = key instanceof KeyObject ? key._raw : toBufBytes(key).slice();
      this._first = null; this._chunks = null; this._finalized = false;
    }
    update(data, inputEncoding) {
      if (this._finalized) throw codeErr(Error, "ERR_CRYPTO_HASH_FINALIZED", "Digest already called");
      const b = toBufBytes(data, inputEncoding);
      if (this._chunks !== null) {
        this._chunks.push(typeof data === "string" ? b : b.slice());
      } else if (this._first === null) {
        this._first = b;
      } else {
        this._chunks = [this._first.slice(), typeof data === "string" ? b : b.slice()];
        this._first = null;
      }
      return this;
    }
    digest(outputEncoding) {
      if (this._finalized) throw codeErr(Error, "ERR_CRYPTO_HASH_FINALIZED", "Digest already called");
      this._finalized = true;
      const all = this._chunks !== null ? Buffer.concat(this._chunks) : (this._first || EMPTY_U8);
      this._first = null; this._chunks = null;
      return fmtOut(computeHmac(this._kind, this._key, all), outputEncoding);
    }
    _transform(chunk, enc, cb) { this.update(chunk, enc); cb(null); }
    _flush(cb) { this.push(this.digest()); cb(null); }
  }

  const CIPHERS = {
    "aes-128-gcm": { mode: "aead", aeadKind: 1, keyLen: 16, ivLen: 12 },
    "aes-256-gcm": { mode: "aead", aeadKind: 1, keyLen: 32, ivLen: 12 },
    "chacha20-poly1305": { mode: "aead", aeadKind: 2, keyLen: 32, ivLen: 12 },
    "aes-128-cbc": { mode: "cbc", keyLen: 16, ivLen: 16 },
    "aes-256-cbc": { mode: "cbc", keyLen: 32, ivLen: 16 },
    "aes-128-ctr": { mode: "ctr", keyLen: 16, ivLen: 16 },
    "aes-256-ctr": { mode: "ctr", keyLen: 32, ivLen: 16 },
  };
  const callAead = (kind, seal, key, iv, aad, data) => {
    if (N.aead) return N.aead(kind, seal, key, iv, aad, data);
    if (kind === 1 && N.seal) return N.seal(seal, key, iv, aad, data);
    throw new Error("Native AEAD hook N.aead is required for " + (kind === 1 ? "AES-GCM" : "ChaCha20-Poly1305"));
  };
  const callAeadOpen = (kind, key, iv, aad, ct, tag) => {
    if (N.aeadOpen) return N.aeadOpen(kind, key, iv, aad, ct, tag);
    const ctWithTag = new Uint8Array(ct.length + 16);
    ctWithTag.set(ct); ctWithTag.set(tag, ct.length);
    return callAead(kind, false, key, iv, aad, ctWithTag);
  };

  class CipherBase extends Transform {
    constructor(enc, algorithm, key, iv, opts) {
      super(opts);
      const spec = CIPHERS[String(algorithm).toLowerCase()];
      if (!spec) throw codeErr(TypeError, "ERR_CRYPTO_UNKNOWN_CIPHER", "Unknown cipher: " + algorithm);
      const kBytes = key instanceof KeyObject ? key._raw : toBufBytes(key).slice();
      const ivBytes = iv === null ? EMPTY_U8 : toBufBytes(iv).slice();
      if (kBytes.length !== spec.keyLen) throw codeErr(RangeError, "ERR_CRYPTO_INVALID_KEYLEN", "Invalid key length: " + kBytes.length);
      if (ivBytes.length !== spec.ivLen) throw codeErr(RangeError, "ERR_CRYPTO_INVALID_IV", "Invalid IV length: " + ivBytes.length);
      this._enc = enc; this._spec = spec; this._key = kBytes; this._iv = ivBytes;
      this._aad = EMPTY_U8; this._tag = null; this._autoPad = true;
      this._acc = []; this._emitted = 0; this._started = false; this._done = false;
      this._fastOk = false; this._fastTag = null; this._fastAad = null;
      if (spec.mode !== "aead") {
        this._ks = aesExpandKey(kBytes);
        this._stateIv = ivBytes.slice();
        this._ctrOff = 0; this._ctrStream = null;
        this._cbcRem = EMPTY_U8;
      }
    }
    setAutoPadding(autoPad = true) { this._autoPad = !!autoPad; return this; }
    setAAD(buf) {
      if (this._spec.mode !== "aead" || this._started) throw codeErr(Error, "ERR_CRYPTO_INVALID_STATE", "Invalid state for setAAD");
      this._aad = toBufBytes(buf).slice();
      return this;
    }
    getAuthTag() {
      if (!this._enc || this._spec.mode !== "aead" || !this._done || !this._tag) throw codeErr(Error, "ERR_CRYPTO_INVALID_STATE", "getAuthTag must be called after final()");
      return wrapU8(this._tag);
    }
    setAuthTag(buf) {
      if (this._enc || this._spec.mode !== "aead" || this._done) throw codeErr(Error, "ERR_CRYPTO_INVALID_STATE", "Invalid state for setAuthTag");
      const t = toBufBytes(buf).slice();
      if (t.length !== 16) throw codeErr(TypeError, "ERR_CRYPTO_INVALID_AUTH_TAG", "Invalid authentication tag length: " + t.length);
      this._tag = t;
      return this;
    }
    update(data, inputEnc, outputEnc) {
      if (this._done) throw codeErr(Error, "ERR_CRYPTO_INVALID_STATE", "Cipher already finalized");
      this._started = true;
      const chunk = toBufBytes(data, inputEnc);
      if (this._spec.mode === "aead") {
        if (chunk.length === 0) return fmtOut(EMPTY_U8, outputEnc);
        // Fast path 1: single-chunk AEAD encrypt — seals once with AAD and caches 16-byte tag for final()
        if (this._enc && this._acc.length === 0) {
          const sealed = callAead(this._spec.aeadKind, true, this._key, this._iv, this._aad, chunk);
          if (!sealed) throw new Error("Cipher operation failed");
          this._acc.push(chunk);
          this._tag = sealed.subarray(chunk.length);
          this._fastAad = this._aad;
          this._emitted = chunk.length;
          return fmtOut(sealed.subarray(0, chunk.length), outputEnc);
        }
        // Fast path 2: single-chunk AEAD decrypt when setAuthTag() was already called — opens & authenticates in 1 pass!
        if (!this._enc && this._acc.length === 0 && this._tag) {
          const opened = callAeadOpen(this._spec.aeadKind, this._key, this._iv, this._aad, chunk, this._tag);
          if (opened) {
            this._fastOk = true;
            this._fastTag = this._tag;
            this._fastAad = this._aad;
            this._acc.push(chunk);
            this._emitted = chunk.length;
            return fmtOut(opened, outputEnc);
          }
        }
        // Multi-chunk or late-setAuthTag streaming fallback
        if (this._acc.length === 1) {
          this._acc[0] = this._acc[0].slice();
          this._fastOk = false;
        }
        this._acc.push(chunk.slice());
        const full = this._acc.length === 1 ? this._acc[0] : Buffer.concat(this._acc);
        const sealed = callAead(this._spec.aeadKind, true, this._key, this._iv, this._enc ? this._aad : EMPTY_U8, full);
        if (!sealed) throw new Error("Cipher operation failed");
        const out = sealed.subarray(this._emitted, full.length);
        if (this._enc) { this._tag = sealed.subarray(full.length); this._fastAad = this._aad; }
        this._emitted = full.length;
        return fmtOut(out, outputEnc);
      }
      if (this._spec.mode === "ctr") {
        const out = new Uint8Array(chunk.length);
        for (let i = 0; i < chunk.length; i++) {
          if (!this._ctrStream || this._ctrOff === 16) {
            this._ctrStream = aesEncBlock(this._ks, this._stateIv);
            this._ctrOff = 0;
            for (let k = 15; k >= 0; k--) { this._stateIv[k] = (this._stateIv[k] + 1) & 0xff; if (this._stateIv[k] !== 0) break; }
          }
          out[i] = chunk[i] ^ this._ctrStream[this._ctrOff++];
        }
        return fmtOut(out, outputEnc);
      }
      // CBC mode
      const combined = new Uint8Array(this._cbcRem.length + chunk.length);
      combined.set(this._cbcRem); combined.set(chunk, this._cbcRem.length);
      if (this._enc) {
        const blocks = combined.length >>> 4;
        const out = new Uint8Array(blocks * 16);
        for (let b = 0; b < blocks; b++) {
          const blk = combined.subarray(b * 16, b * 16 + 16);
          for (let j = 0; j < 16; j++) this._stateIv[j] ^= blk[j];
          this._stateIv = aesEncBlock(this._ks, this._stateIv);
          out.set(this._stateIv, b * 16);
        }
        this._cbcRem = combined.slice(blocks * 16);
        return fmtOut(out, outputEnc);
      }
      const keep = this._autoPad ? 16 : 0;
      const avail = combined.length > keep ? ((combined.length - keep) & ~15) : 0;
      const out = new Uint8Array(avail);
      for (let off = 0; off < avail; off += 16) {
        const ct = combined.subarray(off, off + 16);
        const dec = aesDecBlock(this._ks, ct);
        for (let j = 0; j < 16; j++) out[off + j] = dec[j] ^ this._stateIv[j];
        this._stateIv = ct.slice();
      }
      this._cbcRem = combined.slice(avail);
      return fmtOut(out, outputEnc);
    }
    final(outputEnc) {
      if (this._done) throw codeErr(Error, "ERR_CRYPTO_INVALID_STATE", "Cipher already finalized");
      this._done = true;
      if (this._spec.mode === "aead") {
        if (this._enc) {
          if (this._tag && this._fastAad === this._aad) {
            this._acc = [];
            return fmtOut(EMPTY_U8, outputEnc);
          }
          const full = this._acc.length === 0 ? EMPTY_U8 : this._acc.length === 1 ? this._acc[0] : Buffer.concat(this._acc);
          this._acc = [];
          const sealed = callAead(this._spec.aeadKind, true, this._key, this._iv, this._aad, full);
          if (!sealed) throw new Error("AEAD seal failed");
          this._tag = sealed.slice(full.length);
          return fmtOut(EMPTY_U8, outputEnc);
        }
        if (!this._tag) { this._acc = []; throw new Error("Unsupported state or unable to authenticate data"); }
        if (this._fastOk && this._acc.length === 1 && this._fastTag === this._tag && this._fastAad === this._aad) {
          this._acc = [];
          return fmtOut(EMPTY_U8, outputEnc);
        }
        const full = this._acc.length === 0 ? EMPTY_U8 : this._acc.length === 1 ? this._acc[0] : Buffer.concat(this._acc);
        this._acc = [];
        const verified = callAeadOpen(this._spec.aeadKind, this._key, this._iv, this._aad, full, this._tag);
        if (!verified) throw new Error("Unsupported state or unable to authenticate data");
        return fmtOut(EMPTY_U8, outputEnc);
      }
      if (this._spec.mode === "ctr") return fmtOut(EMPTY_U8, outputEnc);
      // CBC final
      if (this._enc) {
        if (!this._autoPad) {
          if (this._cbcRem.length !== 0) throw codeErr(Error, "ERR_OSSL_EVP_WRONG_FINAL_BLOCK_LENGTH", "wrong final block length");
          return fmtOut(new Uint8Array(0), outputEnc);
        }
        const pad = 16 - this._cbcRem.length;
        const blk = new Uint8Array(16).fill(pad); blk.set(this._cbcRem);
        for (let j = 0; j < 16; j++) this._stateIv[j] ^= blk[j];
        this._stateIv = aesEncBlock(this._ks, this._stateIv);
        return fmtOut(this._stateIv, outputEnc);
      }
      if (this._cbcRem.length === 0 && !this._autoPad) return fmtOut(new Uint8Array(0), outputEnc);
      if (this._cbcRem.length !== 16) throw codeErr(Error, "ERR_OSSL_EVP_WRONG_FINAL_BLOCK_LENGTH", "wrong final block length");
      const dec = aesDecBlock(this._ks, this._cbcRem);
      for (let j = 0; j < 16; j++) dec[j] ^= this._stateIv[j];
      if (!this._autoPad) return fmtOut(dec, outputEnc);
      const pad = dec[15];
      if (pad < 1 || pad > 16) throw codeErr(Error, "ERR_OSSL_EVP_BAD_DECRYPT", "bad decrypt");
      for (let j = 16 - pad; j < 16; j++) if (dec[j] !== pad) throw codeErr(Error, "ERR_OSSL_EVP_BAD_DECRYPT", "bad decrypt");
      return fmtOut(dec.subarray(0, 16 - pad), outputEnc);
    }
    _transform(chunk, enc, cb) { try { this.push(this.update(chunk, enc)); cb(null); } catch (e) { cb(e); } }
    _flush(cb) { try { const f = this.final(); if (f.length) this.push(f); cb(null); } catch (e) { cb(e); } }
  }

  function timingSafeEqual(a, b) {
    if (!ArrayBuffer.isView(a) || !ArrayBuffer.isView(b)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Inputs must be Buffer, TypedArray, or DataView");
    if (a.byteLength !== b.byteLength) throw codeErr(RangeError, "ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH", "Input buffers must have the same byte length");
    const ua = new Uint8Array(a.buffer, a.byteOffset, a.byteLength), ub = new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    if (N.timingSafeEqual) return !!N.timingSafeEqual(ua, ub);
    let diff = 0; for (let i = 0; i < ua.length; i++) diff |= ua[i] ^ ub[i];
    return diff === 0;
  }

  function randomBytes(size, cb) {
    if (typeof size !== "number" || size < 0 || size > kMaxLength || !Number.isInteger(size)) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "Invalid randomBytes size");
    const b = Buffer.allocUnsafe(size);
    fillRandom(b);
    if (typeof cb === "function") { nextTick(cb, null, b); return undefined; }
    return b;
  }
  function randomFillSync(buf, offset = 0, size) {
    if (!ArrayBuffer.isView(buf) && !(buf instanceof ArrayBuffer)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "buf must be an ArrayBufferView or ArrayBuffer");
    const u = buf instanceof ArrayBuffer ? new Uint8Array(buf) : new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
    if (size === undefined) size = u.length - offset;
    if (offset < 0 || size < 0 || offset + size > u.length) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "offset/size out of range");
    fillRandom(u.subarray(offset, offset + size));
    return buf;
  }
  function randomFill(buf, offset, size, cb) {
    if (typeof offset === "function") { cb = offset; offset = 0; size = undefined; }
    else if (typeof size === "function") { cb = size; size = undefined; }
    try { randomFillSync(buf, offset, size); nextTick(cb, null, buf); } catch (e) { nextTick(cb, e); }
  }
  function randomInt(min, max, cb) {
    if (typeof max === "function" || max === undefined) { cb = max; max = min; min = 0; }
    if (!Number.isSafeInteger(min) || !Number.isSafeInteger(max)) throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "min and max must be safe integers");
    const range = max - min;
    if (range <= 0 || range > 0xffffffffffff) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "The value of \"max - min\" is out of range (must be > 0 and <= 2^48 - 1)");
    let bits = 1, mask = 1;
    while (mask < range - 1) { mask = mask * 2 + 1; bits++; }
    const bytesNeeded = Math.ceil(bits / 8), tmp = new Uint8Array(bytesNeeded);
    let val;
    do {
      fillRandom(tmp);
      val = 0; for (let i = 0; i < bytesNeeded; i++) val = val * 256 + tmp[i];
      val = val - Math.floor(val / (mask + 1)) * (mask + 1);
    } while (val >= range);
    const res = min + val;
    if (typeof cb === "function") { nextTick(cb, null, res); return undefined; }
    return res;
  }

  function pbkdf2Sync(password, salt, iterations, keylen, digest = "sha1") {
    const kind = HASH_MAP[String(digest).toLowerCase()];
    if (!kind || kind > 4) throw codeErr(TypeError, "ERR_CRYPTO_INVALID_DIGEST", "Invalid digest: " + digest);
    if (!Number.isInteger(iterations) || iterations < 1) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "iterations must be >= 1");
    if (!Number.isInteger(keylen) || keylen < 0) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "keylen must be >= 0");
    if (keylen === 0) return Buffer.alloc(0);
    const r = N.derive(kind, toBufBytes(password), toBufBytes(salt), new Uint8Array(0), iterations, keylen);
    if (!r) throw new Error("PBKDF2 derivation failed");
    return Buffer.from(r.buffer, r.byteOffset, r.byteLength);
  }
  function pbkdf2(password, salt, iterations, keylen, digest, cb) {
    if (typeof digest === "function") { cb = digest; digest = "sha1"; }
    if (typeof cb !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "callback must be a function");
    try { const b = pbkdf2Sync(password, salt, iterations, keylen, digest); nextTick(cb, null, b); } catch (e) { nextTick(cb, e); }
  }
  function hkdfSync(digest, ikm, salt, info, keylen) {
    const kind = HASH_MAP[String(digest).toLowerCase()];
    if (!kind || kind > 4) throw codeErr(TypeError, "ERR_CRYPTO_INVALID_DIGEST", "Invalid digest: " + digest);
    const ikmBytes = ikm instanceof KeyObject ? ikm._raw : toBufBytes(ikm);
    if (keylen === 0) return new ArrayBuffer(0);
    const r = N.derive(kind, ikmBytes, toBufBytes(salt), toBufBytes(info), 0, keylen);
    if (!r) throw codeErr(RangeError, "ERR_CRYPTO_INVALID_KEYLEN", "HKDF length too large");
    return r.slice().buffer;
  }
  function hkdf(digest, ikm, salt, info, keylen, cb) {
    if (typeof cb !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "callback must be a function");
    try { const ab = hkdfSync(digest, ikm, salt, info, keylen); nextTick(cb, null, ab); } catch (e) { nextTick(cb, e); }
  }

  function generateKeyPairSync(type, opts = {}) {
    const t = String(type).toLowerCase();
    if (t !== "ed25519" && t !== "x25519") throw codeErr(TypeError, "ERR_INVALID_ARG_VALUE", "Unsupported key type: " + type);
    const seed = new Uint8Array(32); fillRandom(seed);
    const pubRaw = t === "ed25519" ? N.ed25519Pub(seed) : N.x25519Pub(seed);
    const pubKey = new KeyObject("public", pubRaw, t);
    const privKey = new KeyObject("private", seed, t);
    return {
      publicKey: opts.publicKeyEncoding ? pubKey.export(opts.publicKeyEncoding) : pubKey,
      privateKey: opts.privateKeyEncoding ? privKey.export(opts.privateKeyEncoding) : privKey,
    };
  }
  function generateKeyPair(type, opts, cb) {
    if (typeof opts === "function") { cb = opts; opts = {}; }
    try { const { publicKey, privateKey } = generateKeyPairSync(type, opts); nextTick(cb, null, publicKey, privateKey); }
    catch (e) { nextTick(cb, e); }
  }
  generateKeyPair[kCustomPromisifiedArgs] = ["publicKey", "privateKey"];

  function signOneShot(algorithm, data, key, cb) {
    const run = () => {
      const priv = parseAsymKey(key, true);
      if (priv.asymmetricKeyType !== "ed25519") throw codeErr(Error, "ERR_CRYPTO_OPERATION_FAILED", "sign() requires an Ed25519 key");
      if (algorithm !== null && algorithm !== undefined) throw codeErr(Error, "ERR_CRYPTO_SIGN_KEY_REQUIRED", "Ed25519 sign requires algorithm to be null or undefined");
      const sig = N.ed25519Sign(priv._raw, toBufBytes(data));
      return Buffer.from(sig.buffer, sig.byteOffset, sig.byteLength);
    };
    if (typeof cb === "function") { try { nextTick(cb, null, run()); } catch (e) { nextTick(cb, e); } return undefined; }
    return run();
  }
  function verifyOneShot(algorithm, data, key, signature, cb) {
    const run = () => {
      const pub = parseAsymKey(key, false);
      if (pub.asymmetricKeyType !== "ed25519") throw codeErr(Error, "ERR_CRYPTO_OPERATION_FAILED", "verify() requires an Ed25519 key");
      if (algorithm !== null && algorithm !== undefined) throw codeErr(Error, "ERR_CRYPTO_SIGN_KEY_REQUIRED", "Ed25519 verify requires algorithm to be null or undefined");
      const sig = toBufBytes(signature);
      return sig.length === 64 && !!N.ed25519Verify(pub._raw, toBufBytes(data), sig);
    };
    if (typeof cb === "function") { try { nextTick(cb, null, run()); } catch (e) { nextTick(cb, e); } return undefined; }
    return run();
  }
  function diffieHellman(opts) {
    if (!opts || typeof opts !== "object") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "options must be an object");
    const priv = parseAsymKey(opts.privateKey, true);
    const pub = parseAsymKey(opts.publicKey, false);
    if (priv.asymmetricKeyType !== "x25519" || pub.asymmetricKeyType !== "x25519") throw codeErr(TypeError, "ERR_INVALID_ARG_VALUE", "diffieHellman supports X25519 keys");
    const shared = N.x25519Shared(priv._raw, pub._raw);
    if (!shared) throw codeErr(Error, "ERR_CRYPTO_OPERATION_FAILED", "X25519 key agreement failed");
    return Buffer.from(shared.buffer, shared.byteOffset, shared.byteLength);
  }

  return {
    Hash, Hmac, KeyObject,
    createHash: (alg, opts) => new Hash(alg, opts),
    createHmac: (alg, key, opts) => new Hmac(alg, key, opts),
    createCipheriv: (alg, key, iv, opts) => new CipherBase(true, alg, key, iv, opts),
    createDecipheriv: (alg, key, iv, opts) => new CipherBase(false, alg, key, iv, opts),
    createSecretKey, createPublicKey, createPrivateKey,
    generateKeyPairSync, generateKeyPair,
    sign: signOneShot, verify: verifyOneShot, diffieHellman,
    hash: (alg, data, enc) => new Hash(alg).update(data).digest(enc),
    randomBytes, randomFillSync, randomFill, randomUUID, randomInt,
    getRandomValues: (a) => webcryptoObj.getRandomValues(a),
    pbkdf2Sync, pbkdf2, hkdfSync, hkdf,
    timingSafeEqual,
    getHashes: () => ["sha1", "sha256", "sha384", "sha512", "blake2b512", "blake2s256", "blake3", "md5"],
    getCiphers: () => Object.keys(CIPHERS),
    webcrypto: webcryptoObj,
    get subtle() { return webcryptoObj.subtle; },
    constants: {},
  };
};

// ---- node:zlib
LAZY_BUILTINS.zlib = () => {
  const { Transform } = getBuiltin("stream");
  // Pure-JS CRC32 table fallback when N.crc32 is not wired
  let crcTable = null;
  function jsCrc32(u8, init = 0) {
    if (!crcTable) {
      crcTable = new Uint32Array(256);
      for (let n = 0; n < 256; n++) { let c = n; for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1); crcTable[n] = c >>> 0; }
    }
    let crc = (init ^ 0xffffffff) >>> 0;
    for (let i = 0; i < u8.length; i++) crc = crcTable[(crc ^ u8[i]) & 0xff] ^ (crc >>> 8);
    return (crc ^ 0xffffffff) >>> 0;
  }
  function crc32(data, value = 0) {
    const u = typeof data === "string" ? utf8Enc(data) : ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : (() => { throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "data must be string, Buffer, TypedArray, or DataView"); })();
    if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) throw codeErr(RangeError, "ERR_OUT_OF_RANGE", "crc32 initial value must be uint32");
    return N.crc32 ? (N.crc32(u, value >>> 0) >>> 0) : jsCrc32(u, value >>> 0);
  }

  const toZBytes = (buf) => {
    if (typeof buf === "string") return utf8Enc(buf);
    if (buf instanceof Uint8Array) return buf;
    if (ArrayBuffer.isView(buf)) return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
    if (buf instanceof ArrayBuffer) return new Uint8Array(buf);
    throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "buffer" argument must be of type string, Buffer, TypedArray, DataView, or ArrayBuffer');
  };
  const runZlibSync = (fmt, compress, buf, opts) => {
    const u = toZBytes(buf);
    const actualFmt = fmt === 0 ? (u.length >= 2 && u[0] === 0x1f && u[1] === 0x8b ? 1 : 2) : fmt;
    const level = opts && typeof opts.level === "number" ? opts.level : -1;
    return adoptU8(N.zlib(actualFmt, compress, u, level));
  };
  const makeSync = (fmt, comp) => (buf, opts) => runZlibSync(fmt, comp, buf, opts);
  const makeAsync = (syncFn) => (buf, opts, cb) => {
    if (typeof opts === "function") { cb = opts; opts = undefined; }
    if (typeof cb !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "callback must be a function");
    setImmediate(() => { try { cb(null, syncFn(buf, opts)); } catch (e) { cb(e); } }).unref();
  };
  const makeStreamClass = (fmt, comp) => class ZlibStream extends Transform {
    constructor(opts) { super(opts); this._zOpts = opts; this._chunks = []; }
    _transform(chunk, _enc, cb) { this._chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk)); cb(null); }
    _flush(cb) { try { const out = runZlibSync(fmt, comp, Buffer.concat(this._chunks), this._zOpts); this._chunks = []; if (out.length) this.push(out); cb(null); } catch (e) { cb(e); } }
  };

  const gzipSync = makeSync(1, true), gunzipSync = makeSync(1, false);
  const deflateSync = makeSync(2, true), inflateSync = makeSync(2, false);
  const deflateRawSync = makeSync(3, true), inflateRawSync = makeSync(3, false);
  const unzipSync = makeSync(0, false);
  const brotliCompressSync = makeSync(4, true), brotliDecompressSync = makeSync(4, false);
  const zstdCompressSync = makeSync(5, true), zstdDecompressSync = makeSync(5, false);

  const Gzip = makeStreamClass(1, true), Gunzip = makeStreamClass(1, false);
  const Deflate = makeStreamClass(2, true), Inflate = makeStreamClass(2, false);
  const DeflateRaw = makeStreamClass(3, true), InflateRaw = makeStreamClass(3, false);
  const Unzip = makeStreamClass(0, false);
  const BrotliCompress = makeStreamClass(4, true), BrotliDecompress = makeStreamClass(4, false);
  const ZstdCompress = makeStreamClass(5, true), ZstdDecompress = makeStreamClass(5, false);

  const constants = {
    Z_NO_FLUSH: 0, Z_PARTIAL_FLUSH: 1, Z_SYNC_FLUSH: 2, Z_FULL_FLUSH: 3, Z_FINISH: 4, Z_BLOCK: 5,
    Z_OK: 0, Z_STREAM_END: 1, Z_NEED_DICT: 2, Z_ERRNO: -1, Z_STREAM_ERROR: -2, Z_DATA_ERROR: -3, Z_MEM_ERROR: -4, Z_BUF_ERROR: -5, Z_VERSION_ERROR: -6,
    Z_NO_COMPRESSION: 0, Z_BEST_SPEED: 1, Z_BEST_COMPRESSION: 9, Z_DEFAULT_COMPRESSION: -1,
    Z_FILTERED: 1, Z_HUFFMAN_ONLY: 2, Z_RLE: 3, Z_FIXED: 4, Z_DEFAULT_STRATEGY: 0,
    BROTLI_OPERATION_PROCESS: 0, BROTLI_OPERATION_FLUSH: 1, BROTLI_OPERATION_FINISH: 2,
    BROTLI_PARAM_QUALITY: 1, BROTLI_MIN_QUALITY: 0, BROTLI_MAX_QUALITY: 11, BROTLI_DEFAULT_QUALITY: 11,
  };
  return {
    crc32, constants,
    gzipSync, gzip: makeAsync(gzipSync), gunzipSync, gunzip: makeAsync(gunzipSync),
    deflateSync, deflate: makeAsync(deflateSync), inflateSync, inflate: makeAsync(inflateSync),
    deflateRawSync, deflateRaw: makeAsync(deflateRawSync), inflateRawSync, inflateRaw: makeAsync(inflateRawSync),
    unzipSync, unzip: makeAsync(unzipSync),
    brotliCompressSync, brotliCompress: makeAsync(brotliCompressSync),
    brotliDecompressSync, brotliDecompress: makeAsync(brotliDecompressSync),
    zstdCompressSync, zstdCompress: makeAsync(zstdCompressSync),
    zstdDecompressSync, zstdDecompress: makeAsync(zstdDecompressSync),
    Gzip, Gunzip, Deflate, Inflate, DeflateRaw, InflateRaw, Unzip, BrotliCompress, BrotliDecompress, ZstdCompress, ZstdDecompress,
    createGzip: (o) => new Gzip(o), createGunzip: (o) => new Gunzip(o),
    createDeflate: (o) => new Deflate(o), createInflate: (o) => new Inflate(o),
    createDeflateRaw: (o) => new DeflateRaw(o), createInflateRaw: (o) => new InflateRaw(o),
    createUnzip: (o) => new Unzip(o),
    createBrotliCompress: (o) => new BrotliCompress(o), createBrotliDecompress: (o) => new BrotliDecompress(o),
    createZstdCompress: (o) => new ZstdCompress(o), createZstdDecompress: (o) => new ZstdDecompress(o),
  };
};

// ---- node:sqlite (node:-only builtin)
LAZY_BUILTINS["node:sqlite"] = () => {
  const normParam = (v) => {
    if (v === null || v === undefined) return null;
    if (typeof v === "bigint") return { __bigint: v.toString() };
    if (typeof v === "number" || typeof v === "string") return v;
    if (v instanceof Uint8Array) return new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "Unsupported SQLite parameter value: " + typeof v);
  };
  function splitSqlArgs(args, allowBare) {
    let named = null;
    const pos = [];
    for (let i = 0; i < args.length; i++) {
      const a = args[i];
      if (i === 0 && a !== null && typeof a === "object" && !ArrayBuffer.isView(a) && !(a instanceof ArrayBuffer)) {
        named = Object.create(null);
        for (const k of Object.keys(a)) {
          const val = normParam(a[k]);
          if (k[0] === ":" || k[0] === "@" || k[0] === "$") named[k] = val;
          else if (allowBare) { named[":" + k] = val; named["@" + k] = val; named["$" + k] = val; named[k] = val; }
          else throw codeErr(TypeError, "ERR_INVALID_STATE", "Cannot bind bare named parameter '" + k + "'");
        }
      } else pos.push(normParam(a));
    }
    return [pos, named];
  }
  function fastPosArgs(args) {
    for (let i = 0; i < args.length; i++) {
      const a = args[i];
      const t = typeof a;
      if (t === "number" || t === "string" || a === null) continue;
      if (a === undefined) { args[i] = null; continue; }
      if (a instanceof Uint8Array) continue;
      return false;
    }
    return true;
  }
  function decodeCell(typeCode, rawVal, readBigInts) {
    if (typeCode === 5 || rawVal === null || rawVal === undefined) return null;
    if (typeCode === 1) return readBigInts ? BigInt(rawVal) : Number(rawVal);
    if (typeCode === 4) return rawVal.constructor === Uint8Array ? rawVal : new Uint8Array(rawVal.buffer, rawVal.byteOffset, rawVal.byteLength);
    return rawVal;
  }
  const normBlobCell = (v) => (typeof v === "object" && v !== null && v.constructor !== Uint8Array && ArrayBuffer.isView(v)) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength) : v;
  function buildRow(cols, types, values, offset, returnArrays, readBigInts) {
    const n = cols.length;
    if (returnArrays) {
      const arr = new Array(n);
      for (let i = 0; i < n; i++) arr[i] = types ? decodeCell(types[offset + i], values[offset + i], readBigInts) : normBlobCell(values[offset + i]);
      return arr;
    }
    const row = Object.create(null);
    if (!types) {
      for (let i = 0; i < n; i++) row[cols[i]] = normBlobCell(values[offset + i]);
      return row;
    }
    for (let i = 0; i < n; i++) row[cols[i]] = decodeCell(types[offset + i], values[offset + i], readBigInts);
    return row;
  }
  const isTupleReply = (r) => r.length === 3 && r[1] && Object.prototype.toString.call(r[1]) === "[object Int32Array]";
  const sqlRunOut = new Float64Array(2);
  const isFastPrim = (a) => {
    const t = typeof a;
    return t === "number" || t === "string" || a === null || a === undefined || a instanceof Uint8Array;
  };

  let makingStmt = false;
  class StatementSync {
    constructor(db, id, sql, opts = {}) {
      if (!makingStmt) throw new TypeError("Illegal constructor");
      this._db = db; this._id = id; this._sql = sql;
      this._cols = null;
      this._readBigInts = !!opts.readBigInts;
      this._returnArrays = !!opts.returnArrays;
      this._allowBare = opts.allowBareNamedParameters !== undefined ? !!opts.allowBareNamedParameters : true;
      this._allowUnknown = !!opts.allowUnknownNamedParameters;
    }
    _chk() { if (!this._db._open) throw codeErr(Error, "ERR_INVALID_STATE", "database is not open"); }
    _getCols() { return this._cols || (this._cols = N.sqliteColumns ? N.sqliteColumns(this._id) : []); }
    get sourceSQL() { this._chk(); return N.sqliteSql ? N.sqliteSql(this._id, false) : this._sql; }
    get expandedSQL() { this._chk(); return N.sqliteSql ? N.sqliteSql(this._id, true) : this._sql; }
    setReadBigInts(v) { this._readBigInts = !!v; }
    setReturnArrays(v) { this._returnArrays = !!v; }
    setAllowBareNamedParameters(v) { this._allowBare = !!v; }
    setAllowUnknownNamedParameters(v) { this._allowUnknown = !!v; }
    columns() {
      this._chk();
      return this._getCols().map((c) => typeof c === "string" ? { name: c, column: c, table: null, database: null, type: null } : c);
    }
    run() {
      this._chk();
      const n = arguments.length;
      if (!this._readBigInts && N.sqliteRunFast && n <= 4) {
        const a0 = n > 0 ? arguments[0] : null, a1 = n > 1 ? arguments[1] : null, a2 = n > 2 ? arguments[2] : null, a3 = n > 3 ? arguments[3] : null;
        if ((n < 1 || isFastPrim(a0)) && (n < 2 || isFastPrim(a1)) && (n < 3 || isFastPrim(a2)) && (n < 4 || isFastPrim(a3))) {
          N.sqliteRunFast(this._id, sqlRunOut, n, a0 === undefined ? null : a0, a1 === undefined ? null : a1, a2 === undefined ? null : a2, a3 === undefined ? null : a3);
          return { changes: sqlRunOut[0], lastInsertRowid: sqlRunOut[1] };
        }
      }
      const params = Array.from(arguments);
      let pos = params, named = null;
      if (params.length > 0 && !fastPosArgs(params)) [pos, named] = splitSqlArgs(params, this._allowBare);
      const r = N.sqliteQuery(this._id, pos, named, 0, this._readBigInts);
      if (!this._readBigInts && typeof r[0] === "number") return { changes: r[0], lastInsertRowid: r[1] };
      return {
        changes: this._readBigInts ? BigInt(r[0]) : Number(r[0]),
        lastInsertRowid: this._readBigInts ? BigInt(r[1]) : Number(r[1]),
      };
    }
    get() {
      this._chk();
      const n = arguments.length;
      if (!this._readBigInts && N.sqliteGetFast && n <= 4) {
        const a0 = n > 0 ? arguments[0] : null, a1 = n > 1 ? arguments[1] : null, a2 = n > 2 ? arguments[2] : null, a3 = n > 3 ? arguments[3] : null;
        if ((n < 1 || isFastPrim(a0)) && (n < 2 || isFastPrim(a1)) && (n < 3 || isFastPrim(a2)) && (n < 4 || isFastPrim(a3))) {
          const r = N.sqliteGetFast(this._id, n, a0 === undefined ? null : a0, a1 === undefined ? null : a1, a2 === undefined ? null : a2, a3 === undefined ? null : a3);
          if (!r) return undefined;
          const cols = this._getCols();
          if (!this._returnArrays) {
            const row = Object.create(null);
            for (let i = 0; i < cols.length; i++) row[cols[i]] = normBlobCell(r[i]);
            return row;
          }
          return r.map(normBlobCell);
        }
      }
      const params = Array.from(arguments);
      let pos = params, named = null;
      if (params.length > 0 && !fastPosArgs(params)) [pos, named] = splitSqlArgs(params, this._allowBare);
      const r = N.sqliteQuery(this._id, pos, named, 1, this._readBigInts);
      if (!r) return undefined;
      if (isTupleReply(r)) return buildRow(r[0] || this._getCols(), r[1], r[2], 0, this._returnArrays, this._readBigInts);
      const cols = this._getCols();
      if (!this._returnArrays) {
        const row = Object.create(null);
        for (let i = 0; i < cols.length; i++) row[cols[i]] = normBlobCell(r[i]);
        return row;
      }
      return r.map(normBlobCell);
    }
    all(...params) {
      this._chk();
      let pos = params, named = null;
      if (params.length > 0 && !fastPosArgs(params)) [pos, named] = splitSqlArgs(params, this._allowBare);
      const r = N.sqliteQuery(this._id, pos, named, 2, this._readBigInts);
      if (!r) return [];
      if (isTupleReply(r)) {
        const cols = r[0] || this._getCols(), types = r[1], vals = r[2], ncols = cols.length;
        if (ncols === 0 || vals.length === 0) return [];
        const nrows = vals.length / ncols, out = new Array(nrows);
        for (let row = 0; row < nrows; row++) out[row] = buildRow(cols, types, vals, row * ncols, this._returnArrays, this._readBigInts);
        return out;
      }
      const cols = this._getCols(), ncols = cols.length;
      if (ncols === 0 || r.length === 0) return [];
      const nrows = r.length / ncols, out = new Array(nrows);
      for (let row = 0; row < nrows; row++) out[row] = buildRow(cols, null, r, row * ncols, this._returnArrays, false);
      return out;
    }
    *iterate(...params) {
      this._chk();
      let pos = params, named = null;
      if (params.length > 0 && !fastPosArgs(params)) [pos, named] = splitSqlArgs(params, this._allowBare);
      N.sqliteQuery(this._id, pos, named, 3, this._readBigInts);
      let done = false;
      try {
        for (;;) {
          const r = N.sqliteQuery(this._id, [], null, 4, this._readBigInts);
          if (!r) { done = true; break; }
          if (isTupleReply(r)) yield buildRow(r[0] || this._getCols(), r[1], r[2], 0, this._returnArrays, this._readBigInts);
          else yield buildRow(this._getCols(), null, r, 0, this._returnArrays, false);
        }
      } finally {
        if (!done && this._db._open) N.sqliteQuery(this._id, [], null, 5, false);
      }
    }
  }

  class DatabaseSync {
    constructor(location, opts = {}) {
      if (typeof location !== "string" && !(location instanceof Buffer) && !(location instanceof URL)) {
        throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", "location must be a string, Buffer, or URL");
      }
      this._path = location instanceof URL ? fileURLToPath(location) : location instanceof Buffer ? location.toString("utf8") : location;
      this._opts = opts || {};
      this._id = 0;
      this._open = false;
      this._stmts = [];
      if (this._opts.open !== false) this.open();
    }
    get isOpen() { return this._open; }
    location(dbName = "main") { this._chk(); return dbName === "main" && this._path !== ":memory:" ? this._path : null; }
    _chk() { if (!this._open) throw codeErr(Error, "ERR_INVALID_STATE", "database is not open"); }
    open() {
      if (this._open) throw codeErr(Error, "ERR_INVALID_STATE", "database is already open");
      this._id = N.sqliteOpen(this._path, !!this._opts.readOnly);
      this._open = true;
    }
    close() {
      if (!this._open) throw codeErr(Error, "ERR_INVALID_STATE", "database is not open");
      this._open = false;
      for (const s of this._stmts.splice(0)) { try { N.sqliteQuery(s._id, [], null, 6, false); } catch {} }
      N.sqliteClose(this._id);
      this._id = 0;
    }
    exec(sql) {
      this._chk();
      if (typeof sql !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "sql" argument must be of type string');
      N.sqliteExec(this._id, sql);
    }
    prepare(sql, opts) {
      this._chk();
      if (typeof sql !== "string") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", 'The "sql" argument must be of type string');
      const sid = N.sqlitePrepare(this._id, sql);
      makingStmt = true;
      const st = new StatementSync(this, sid, sql, { ...this._opts, ...opts });
      makingStmt = false;
      this._stmts.push(st);
      return st;
    }
  }
  if (Symbol.dispose) DatabaseSync.prototype[Symbol.dispose] = function () { if (this._open) this.close(); };

  return { DatabaseSync, StatementSync, constants: {} };
};

// ---- node:net
const netServers = new Map(), netSockets = new Map();
let nextNetId = 1;

LAZY_BUILTINS.net = () => {
  const { Duplex } = getBuiltin("stream");

  const isIPv4 = (s) => {
    if (typeof s !== "string") return false;
    const parts = s.split(".");
    if (parts.length !== 4) return false;
    for (const p of parts) { if (!/^\d{1,3}$/.test(p) || (p.length > 1 && p[0] === "0") || +p > 255) return false; }
    return true;
  };
  const isIPv6 = (s) => {
    if (typeof s !== "string" || s.length < 2) return false;
    const zone = s.indexOf("%"); if (zone >= 0) s = s.slice(0, zone);
    if (s.includes(":::")) return false;
    const dbl = s.split("::");
    if (dbl.length > 2) return false;
    const parseSide = (side) => {
      if (!side) return 0;
      const segs = side.split(":");
      let count = 0;
      for (let i = 0; i < segs.length; i++) {
        if (i === segs.length - 1 && segs[i].includes(".")) { if (!isIPv4(segs[i])) return -1; count += 2; }
        else if (!/^[0-9a-fA-F]{1,4}$/.test(segs[i])) return -1;
        else count += 1;
      }
      return count;
    };
    const left = parseSide(dbl[0]); if (left < 0) return false;
    if (dbl.length === 1) return left === 8;
    const right = parseSide(dbl[1]); if (right < 0) return false;
    return left + right < 8;
  };
  const isIP = (s) => isIPv4(s) ? 4 : isIPv6(s) ? 6 : 0;

  class Socket extends Duplex {
    constructor(opts = {}) {
      super({ ...opts, allowHalfOpen: !!opts.allowHalfOpen });
      this._id = opts._acceptedId || 0;
      this._ref = null;
      this.connecting = false;
      this.pending = !opts._acceptedId;
      this.readyState = opts._acceptedId ? "open" : "closed";
      this.remoteAddress = opts.remoteAddress || undefined;
      this.remotePort = opts.remotePort || undefined;
      this.remoteFamily = opts.remoteAddress && isIPv6(opts.remoteAddress) ? "IPv6" : "IPv4";
      this.localAddress = opts.localAddress || undefined;
      this.localPort = opts.localPort || undefined;
      this.bytesRead = 0;
      this.bytesWritten = 0;
      this.timeout = 0;
      this._timer = null;
      this._preWriteQ = [];
      if (opts._acceptedId) {
        this._ref = makeRef(true);
        netSockets.set(this._id, this);
      }
    }
    address() { return this.localPort ? { address: this.localAddress || "127.0.0.1", family: this.localAddress && isIPv6(this.localAddress) ? "IPv6" : "IPv4", port: this.localPort } : {}; }
    setNoDelay() { return this; }
    setKeepAlive() { return this; }
    setTimeout(ms, cb) {
      this.timeout = +ms || 0;
      if (this._timer) { clearTimeout(this._timer); this._timer = null; }
      if (cb) this.once("timeout", cb);
      if (this.timeout > 0) this._resetTimeout();
      return this;
    }
    _resetTimeout() {
      if (this._timer) clearTimeout(this._timer);
      if (this.timeout > 0 && !this.destroyed) this._timer = setTimeout(() => this.emit("timeout"), this.timeout).unref();
    }
    ref() { if (this._ref) this._ref.ref(); else this._wantUnref = false; return this; }
    unref() { if (this._ref) this._ref.unref(); else this._wantUnref = true; return this; }
    connect(...args) {
      let opts = {}, cb;
      if (typeof args[args.length - 1] === "function") cb = args.pop();
      if (typeof args[0] === "object" && args[0] !== null) opts = args[0];
      else { opts.port = +args[0]; if (typeof args[1] === "string") opts.host = args[1]; }
      if (opts.allowHalfOpen !== undefined) this.allowHalfOpen = !!opts.allowHalfOpen;
      if (cb) this.once("connect", cb);
      const host = opts.host || opts.hostname || "127.0.0.1";
      const port = +opts.port;
      if (!Number.isInteger(port) || port < 0 || port > 65535) throw codeErr(RangeError, "ERR_SOCKET_BAD_PORT", "Port should be >= 0 and < 65536: " + opts.port);
      this._id = nextNetId++;
      this.connecting = true; this.pending = true; this.readyState = "opening";
      this._ref = makeRef(!this._wantUnref);
      netSockets.set(this._id, this);
      N.tcpConnect(this._id, host, port, !!opts.tls, opts.servername || host);
      return this;
    }
    _onConnected(lAddr, lPort, rAddr, rPort) {
      this.connecting = false; this.pending = false; this.readyState = "open";
      this.localAddress = lAddr; this.localPort = lPort;
      this.remoteAddress = rAddr; this.remotePort = rPort;
      this.remoteFamily = rAddr && isIPv6(rAddr) ? "IPv6" : "IPv4";
      this._resetTimeout();
      this.emit("connect");
      this.emit("ready");
      for (const fn of this._preWriteQ.splice(0)) fn();
    }
    _onData(bytes) {
      this._resetTimeout();
      if (bytes.length === 0) {
        this.push(null);
        if (!this.allowHalfOpen && !this._writableState.ending) this.end();
      } else {
        this.bytesRead += bytes.length;
        this.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
      }
    }
    _write(chunk, enc, cb) {
      const buf = typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
      const send = () => {
        if (this.destroyed || !this._id) return cb(codeErr(Error, "ERR_STREAM_DESTROYED", "Socket destroyed"));
        this._resetTimeout();
        this.bytesWritten += buf.length;
        const reqId = registerIo((err) => cb(err), this._ref ? this._ref.hasRef() : true);
        N.tcpWrite(this._id, buf, reqId);
      };
      if (this.connecting) this._preWriteQ.push(send);
      else send();
    }
    _final(cb) {
      const sendFin = () => {
        if (this._id && !this.destroyed) N.tcpClose(this._id, true);
        cb(null);
      };
      if (this.connecting) this._preWriteQ.push(sendFin);
      else sendFin();
    }
    _destroy(err, cb) {
      if (this._timer) { clearTimeout(this._timer); this._timer = null; }
      if (this._ref) this._ref.close();
      const id = this._id;
      if (id && netSockets.delete(id)) {
        this._id = 0;
        if (N.tcpClose) N.tcpClose(id, false);
      }
      this.readyState = "closed";
      cb(err);
    }
  }

  class Server extends EventEmitter {
    constructor(opts, connectionListener) {
      super();
      if (typeof opts === "function") { connectionListener = opts; opts = {}; }
      this._opts = opts || {};
      this._id = 0;
      this._addr = null;
      this._ref = null;
      this.listening = false;
      this._connections = new Set();
      if (typeof connectionListener === "function") this.on("connection", connectionListener);
    }
    address() { return this.listening ? { ...this._addr } : null; }
    getConnections(cb) { nextTick(cb, null, this._connections.size); return this; }
    ref() { if (this._ref) this._ref.ref(); else this._wantUnref = false; return this; }
    unref() { if (this._ref) this._ref.unref(); else this._wantUnref = true; return this; }
    listen(...args) {
      let port = 0, host = "0.0.0.0", cb;
      if (typeof args[args.length - 1] === "function") cb = args.pop();
      if (args[0] && typeof args[0] === "object") {
        port = args[0].port !== undefined ? +args[0].port : 0;
        host = args[0].host || "0.0.0.0";
      } else {
        if (args[0] !== undefined) port = +args[0];
        if (typeof args[1] === "string") host = args[1];
      }
      if (cb) this.once("listening", cb);
      this._id = nextNetId++;
      const [boundAddr, boundPort, family] = N.tcpListen(this._id, host, port);
      this._addr = { address: boundAddr, family: family || (isIPv6(boundAddr) ? "IPv6" : "IPv4"), port: boundPort };
      this.listening = true;
      this._ref = makeRef(!this._wantUnref);
      netServers.set(this._id, this);
      nextTick(() => { if (this.listening) this.emit("listening"); });
      return this;
    }
    _onAccept(sockId, rAddr, rPort, lAddr, lPort) {
      const sock = new Socket({ ...this._opts, _acceptedId: sockId, remoteAddress: rAddr, remotePort: rPort, localAddress: lAddr || (this._addr && this._addr.address), localPort: lPort || (this._addr && this._addr.port) });
      this._connections.add(sock);
      sock.once("close", () => this._connections.delete(sock));
      this.emit("connection", sock);
    }
    close(cb) {
      if (typeof cb === "function") this.once("close", cb);
      if (!this.listening) { nextTick(() => this.emit("close", codeErr(Error, "ERR_SERVER_NOT_RUNNING", "Server is not running"))); return this; }
      this.listening = false;
      this._addr = null;
      if (this._ref) this._ref.close();
      const id = this._id; this._id = 0;
      netServers.delete(id);
      if (N.tcpServerClose) N.tcpServerClose(id);
      nextTick(() => this.emit("close"));
      return this;
    }
  }
  if (Symbol.asyncDispose) Server.prototype[Symbol.asyncDispose] = function () { return new Promise((r) => this.close(r)); };

  const createServer = (opts, fn) => new Server(opts, fn);
  const createConnection = (...args) => new Socket().connect(...args);
  return { Server, Socket, Stream: Socket, createServer, connect: createConnection, createConnection, isIP, isIPv4, isIPv6 };
};

// ---- node:http & node:https (full HTTP/1.1 framing + chunked encoding over node:net)
LAZY_BUILTINS.http = () => {
  const net = getBuiltin("net");
  const { Readable, Writable } = getBuiltin("stream");

  const STATUS_CODES = {
    100: "Continue", 101: "Switching Protocols", 102: "Processing", 103: "Early Hints",
    200: "OK", 201: "Created", 202: "Accepted", 203: "Non-Authoritative Information", 204: "No Content", 205: "Reset Content", 206: "Partial Content",
    300: "Multiple Choices", 301: "Moved Permanently", 302: "Found", 303: "See Other", 304: "Not Modified", 307: "Temporary Redirect", 308: "Permanent Redirect",
    400: "Bad Request", 401: "Unauthorized", 402: "Payment Required", 403: "Forbidden", 404: "Not Found", 405: "Method Not Allowed", 406: "Not Acceptable", 408: "Request Timeout", 409: "Conflict", 410: "Gone", 411: "Length Required", 412: "Precondition Failed", 413: "Payload Too Large", 414: "URI Too Long", 415: "Unsupported Media Type", 418: "I'm a teapot", 422: "Unprocessable Entity", 425: "Too Early", 426: "Upgrade Required", 428: "Precondition Required", 429: "Too Many Requests", 431: "Request Header Fields Too Large",
    500: "Internal Server Error", 501: "Not Implemented", 502: "Bad Gateway", 503: "Service Unavailable", 504: "Gateway Timeout", 505: "HTTP Version Not Supported",
  };
  const METHODS = ["ACL", "BIND", "CHECKOUT", "CONNECT", "COPY", "DELETE", "GET", "HEAD", "LINK", "LOCK", "M-SEARCH", "MERGE", "MKACTIVITY", "MKCALENDAR", "MKCOL", "MOVE", "NOTIFY", "OPTIONS", "PATCH", "POST", "PROPFIND", "PROPPATCH", "PURGE", "PUT", "REBIND", "REPORT", "SEARCH", "SOURCE", "SUBSCRIBE", "TRACE", "UNBIND", "UNLINK", "UNLOCK", "UNSUBSCRIBE"];

  function findCrlfCrlf(b) {
    for (let i = 0; i + 3 < b.length; i++) {
      if (b[i] === 13 && b[i + 1] === 10 && b[i + 2] === 13 && b[i + 3] === 10) return i;
    }
    return -1;
  }
  function findCrlf(b, from = 0) {
    for (let i = from; i + 1 < b.length; i++) if (b[i] === 13 && b[i + 1] === 10) return i;
    return -1;
  }
  function parseHeaderBlock(lines) {
    const headers = Object.create(null), rawHeaders = [];
    for (const line of lines) {
      const col = line.indexOf(":");
      if (col <= 0) continue;
      const rawName = line.slice(0, col).trim(), val = line.slice(col + 1).trim();
      rawHeaders.push(rawName, val);
      const low = rawName.toLowerCase();
      if (low === "set-cookie") { if (!headers[low]) headers[low] = [val]; else headers[low].push(val); }
      else if (low === "cookie") headers[low] = headers[low] !== undefined ? headers[low] + "; " + val : val;
      else if (headers[low] !== undefined) {
        if (!["content-length", "content-type", "host", "authorization", "user-agent", "from", "Location", "max-forwards", "referer"].includes(low)) headers[low] += ", " + val;
      } else headers[low] = val;
    }
    return { headers, rawHeaders };
  }

  class IncomingMessage extends Readable {
    constructor(socket) {
      super();
      this.socket = this.connection = socket;
      this.httpVersionMajor = 1; this.httpVersionMinor = 1; this.httpVersion = "1.1";
      this.complete = false;
      this.headers = Object.create(null);
      this.rawHeaders = [];
      this.trailers = Object.create(null);
      this.rawTrailers = [];
      this.aborted = false;
      this.url = "";
      this.method = null;
      this.statusCode = null;
      this.statusMessage = null;
    }
    setTimeout(ms, cb) { if (this.socket) this.socket.setTimeout(ms, cb); return this; }
  }

  class OutgoingBase extends Writable {
    constructor(socket) {
      super({ autoDestroy: false });
      this.socket = this.connection = socket;
      this._headers = new Map(); // lowKey -> [origName, value]
      this.headersSent = false;
      this.sendDate = true;
      this._chunked = false;
      this._hasBody = true;
    }
    setHeader(name, value) {
      if (this.headersSent) throw codeErr(Error, "ERR_HTTP_HEADERS_SENT", "Cannot set headers after they are sent");
      if (typeof name !== "string" || !name) throw codeErr(TypeError, "ERR_INVALID_HTTP_TOKEN", "Header name must be a valid HTTP token");
      if (value === undefined) throw codeErr(TypeError, "ERR_HTTP_INVALID_HEADER_VALUE", "Invalid value \"undefined\" for header \"" + name + "\"");
      this._headers.set(name.toLowerCase(), [name, value]);
      return this;
    }
    appendHeader(name, value) {
      const low = String(name).toLowerCase(), cur = this._headers.get(low);
      if (!cur) return this.setHeader(name, value);
      const prev = cur[1];
      this._headers.set(low, [cur[0], Array.isArray(prev) ? [...prev, ...(Array.isArray(value) ? value : [value])] : [prev, ...(Array.isArray(value) ? value : [value])]]);
      return this;
    }
    getHeader(name) { const e = this._headers.get(String(name).toLowerCase()); return e ? e[1] : undefined; }
    getHeaders() { const o = Object.create(null); for (const [k, [, v]] of this._headers) o[k] = v; return o; }
    getHeaderNames() { return [...this._headers.keys()]; }
    hasHeader(name) { return this._headers.has(String(name).toLowerCase()); }
    removeHeader(name) {
      if (this.headersSent) throw codeErr(Error, "ERR_HTTP_HEADERS_SENT", "Cannot remove headers after they are sent");
      this._headers.delete(String(name).toLowerCase());
    }
    _serializeHeaderLines() {
      let s = "";
      for (const [, [orig, val]] of this._headers) {
        if (Array.isArray(val)) for (const item of val) s += orig + ": " + String(item) + "\r\n";
        else s += orig + ": " + String(val) + "\r\n";
      }
      return s + "\r\n";
    }
  }

  class ServerResponse extends OutgoingBase {
    constructor(req) {
      super(req.socket);
      this.req = req;
      this.statusCode = 200;
      this.statusMessage = undefined;
      this._keepAlive = !/^close$/i.test(req.headers.connection || "") && req.httpVersion !== "1.0";
      this._wroteAny = false;
    }
    writeHead(statusCode, statusMessage, headers) {
      if (this.headersSent) throw codeErr(Error, "ERR_HTTP_HEADERS_SENT", "Cannot set headers after they are sent to the client");
      if (typeof statusMessage === "object" && statusMessage !== null) { headers = statusMessage; statusMessage = undefined; }
      this.statusCode = +statusCode | 0;
      if (statusMessage !== undefined) this.statusMessage = String(statusMessage);
      if (headers) {
        if (Array.isArray(headers)) {
          for (let i = 0; i < headers.length; i += 2) this.appendHeader(headers[i], headers[i + 1]);
        } else {
          for (const k of Object.keys(headers)) if (headers[k] !== undefined) this.setHeader(k, headers[k]);
        }
      }
      return this;
    }
    flushHeaders() { if (!this.headersSent) this._sendHead(null); }
    _sendHead(knownTotalLen) {
      if (this.headersSent) return;
      this.headersSent = true;
      const code = this.statusCode | 0;
      const msg = this.statusMessage !== undefined ? this.statusMessage : (STATUS_CODES[code] || "OK");
      this._hasBody = this.req.method !== "HEAD" && code !== 204 && code !== 304 && !(code >= 100 && code < 200);
      if (this.sendDate && !this.hasHeader("date")) this._headers.set("date", ["Date", new Date().toUTCString()]);
      if (this.hasHeader("connection") && /^close$/i.test(String(this.getHeader("connection")))) this._keepAlive = false;
      else if (!this.hasHeader("connection")) this._headers.set("connection", ["Connection", this._keepAlive ? "keep-alive" : "close"]);

      if (!this._hasBody) {
        this._chunked = false;
      } else if (this.hasHeader("content-length")) {
        this._chunked = false;
      } else if (this.hasHeader("transfer-encoding")) {
        this._chunked = /chunked/i.test(String(this.getHeader("transfer-encoding")));
      } else if (knownTotalLen !== null) {
        this._headers.set("content-length", ["Content-Length", String(knownTotalLen)]);
        this._chunked = false;
      } else {
        this._headers.set("transfer-encoding", ["Transfer-Encoding", "chunked"]);
        this._chunked = true;
      }
      this._headBuf = Buffer.from("HTTP/1.1 " + code + " " + msg + "\r\n" + this._serializeHeaderLines());
    }
    _write(chunk, enc, cb) {
      this._wroteAny = true;
      const buf = typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
      let prefix = null;
      if (!this.headersSent) { this._sendHead(null); prefix = this._headBuf; this._headBuf = null; }
      if (!this._hasBody || buf.length === 0) {
        if (prefix) return this.socket.write(prefix, cb);
        return cb(null);
      }
      const frame = this._chunked ? Buffer.concat([Buffer.from(buf.length.toString(16) + "\r\n"), buf, Buffer.from("\r\n")]) : buf;
      this.socket.write(prefix ? Buffer.concat([prefix, frame]) : frame, cb);
    }
    end(chunk, enc, cb) {
      if (typeof chunk === "function") { cb = chunk; chunk = undefined; enc = undefined; }
      else if (typeof enc === "function") { cb = enc; enc = undefined; }
      if (!this.headersSent && !this._wroteAny && this._writableState.queue.length === 0) {
        const bodyBuf = chunk !== undefined && chunk !== null ? (typeof chunk === "string" ? Buffer.from(chunk, enc || "utf8") : Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk)) : Buffer.alloc(0);
        this._sendHead(bodyBuf.length);
        const head = this._headBuf; this._headBuf = null;
        const payload = this._hasBody && bodyBuf.length > 0 ? Buffer.concat([head, bodyBuf]) : head;
        this._wroteAny = true;
        this.socket.write(payload, (err) => {
          if (!this._keepAlive && !this.socket.destroyed) this.socket.end();
          super.end(undefined, undefined, cb);
          if (err) this.destroy(err);
        });
        return this;
      }
      return super.end(chunk, enc, cb);
    }
    _final(cb) {
      let out = null;
      if (!this.headersSent) { this._sendHead(0); out = this._headBuf; this._headBuf = null; }
      if (this._chunked) {
        const term = Buffer.from("0\r\n\r\n");
        out = out ? Buffer.concat([out, term]) : term;
      }
      const finish = (err) => {
        if (!this._keepAlive && this.socket && !this.socket.destroyed) this.socket.end();
        cb(err || null);
      };
      if (out) this.socket.write(out, finish);
      else finish(null);
    }
  }

  // Incremental HTTP/1.1 body framing reader (used by both Server and Client)
  function createHttpStreamParser(socket, isServer, onMessage) {
    let buf = Buffer.alloc(0);
    let state = "head"; // 'head' | 'fixed' | 'chunkSize' | 'chunkData' | 'eof'
    let msg = null, remLen = 0;

    function process() {
      for (;;) {
        if (state === "head") {
          const hEnd = findCrlfCrlf(buf);
          if (hEnd < 0) return;
          const headText = buf.subarray(0, hEnd).toString("latin1");
          buf = buf.subarray(hEnd + 4);
          const lines = headText.split("\r\n");
          const firstLine = lines.shift() || "";
          const { headers, rawHeaders } = parseHeaderBlock(lines);
          msg = new IncomingMessage(socket);
          msg.headers = headers; msg.rawHeaders = rawHeaders;

          if (isServer) {
            const m = /^(\S+)\s+(\S+)\s+HTTP\/(\d+)\.(\d+)$/.exec(firstLine);
            if (!m) { socket.destroy(codeErr(Error, "HPE_INVALID_METHOD", "Malformed HTTP request line")); return; }
            msg.method = m[1]; msg.url = m[2];
            msg.httpVersionMajor = +m[3]; msg.httpVersionMinor = +m[4]; msg.httpVersion = m[3] + "." + m[4];
          } else {
            const m = /^HTTP\/(\d+)\.(\d+)\s+(\d{3})(?:\s+(.*))?$/.exec(firstLine);
            if (!m) { socket.destroy(codeErr(Error, "HPE_INVALID_CONSTANT", "Malformed HTTP status line")); return; }
            msg.httpVersionMajor = +m[1]; msg.httpVersionMinor = +m[2]; msg.httpVersion = m[1] + "." + m[2];
            msg.statusCode = +m[3]; msg.statusMessage = m[4] !== undefined ? m[4] : (STATUS_CODES[msg.statusCode] || "");
          }

          const te = headers["transfer-encoding"], cl = headers["content-length"];
          const noBodyStatus = !isServer && ((msg.statusCode >= 100 && msg.statusCode < 200) || msg.statusCode === 204 || msg.statusCode === 304);
          const isHeadResp = !isServer && onMessage.isHead && onMessage.isHead();
          if (noBodyStatus || isHeadResp) {
            state = "head";
            onMessage(msg);
            msg.complete = true; msg.push(null); msg = null;
            continue;
          }
          if (te && /chunked/i.test(te)) {
            state = "chunkSize";
            onMessage(msg);
          } else if (cl !== undefined) {
            remLen = parseInt(cl, 10) || 0;
            state = remLen === 0 ? "head" : "fixed";
            onMessage(msg);
            if (remLen === 0) { msg.complete = true; msg.push(null); msg = null; }
          } else if (isServer) {
            state = "head";
            onMessage(msg);
            msg.complete = true; msg.push(null); msg = null;
          } else {
            state = "eof";
            onMessage(msg);
          }
          continue;
        }
        if (state === "fixed") {
          if (buf.length === 0) return;
          const take = Math.min(buf.length, remLen);
          const chunk = buf.subarray(0, take);
          buf = buf.subarray(take);
          remLen -= take;
          msg.push(Buffer.from(chunk));
          if (remLen === 0) { state = "head"; msg.complete = true; msg.push(null); msg = null; }
          continue;
        }
        if (state === "chunkSize") {
          const lf = findCrlf(buf);
          if (lf < 0) return;
          const sizeLine = buf.subarray(0, lf).toString("ascii").split(";")[0].trim();
          const sz = parseInt(sizeLine, 16);
          if (Number.isNaN(sz) || sz < 0) { socket.destroy(codeErr(Error, "HPE_INVALID_CHUNK_SIZE", "Invalid chunk size")); return; }
          buf = buf.subarray(lf + 2);
          if (sz === 0) {
            // Expect trailing CRLF (or trailers + CRLFCRLF)
            if (buf.length < 2) { state = "chunkEnd"; return; }
            if (buf[0] === 13 && buf[1] === 10) {
              buf = buf.subarray(2);
              state = "head"; msg.complete = true; msg.push(null); msg = null;
              continue;
            }
            const tEnd = findCrlfCrlf(buf);
            if (tEnd < 0) { state = "chunkEnd"; return; }
            buf = buf.subarray(tEnd + 4);
            state = "head"; msg.complete = true; msg.push(null); msg = null;
            continue;
          }
          remLen = sz; state = "chunkData";
          continue;
        }
        if (state === "chunkEnd") {
          if (buf.length >= 2 && buf[0] === 13 && buf[1] === 10) {
            buf = buf.subarray(2);
            state = "head"; msg.complete = true; msg.push(null); msg = null;
            continue;
          }
          const tEnd = findCrlfCrlf(buf);
          if (tEnd < 0) return;
          buf = buf.subarray(tEnd + 4);
          state = "head"; msg.complete = true; msg.push(null); msg = null;
          continue;
        }
        if (state === "chunkData") {
          if (buf.length === 0) return;
          if (remLen > 0) {
            const take = Math.min(buf.length, remLen);
            msg.push(Buffer.from(buf.subarray(0, take)));
            buf = buf.subarray(take);
            remLen -= take;
            if (remLen > 0) return;
          }
          if (buf.length < 2) return;
          buf = buf.subarray(2); // skip \r\n after chunk data
          state = "chunkSize";
          continue;
        }
        if (state === "eof") {
          if (buf.length === 0) return;
          msg.push(Buffer.from(buf));
          buf = Buffer.alloc(0);
          return;
        }
      }
    }
    socket.on("data", (chunk) => {
      buf = buf.length === 0 ? chunk : Buffer.concat([buf, chunk]);
      process();
    });
    socket.on("end", () => {
      if (msg && state === "eof") { msg.complete = true; msg.push(null); msg = null; }
      else if (msg && !msg.complete) { msg.aborted = true; msg.emit("aborted"); msg.destroy(codeErr(Error, "ECONNRESET", "socket hang up")); msg = null; }
    });
  }

  class Server extends net.Server {
    constructor(opts, requestListener) {
      if (typeof opts === "function") { requestListener = opts; opts = {}; }
      super(opts);
      this.timeout = 0; this.keepAliveTimeout = 5000; this.headersTimeout = 60000; this.maxHeadersCount = null;
      this._httpSockets = new Set();
      if (typeof requestListener === "function") this.on("request", requestListener);
      this.on("connection", (socket) => {
        socket._httpActiveReqs = 0;
        this._httpSockets.add(socket);
        socket.once("close", () => this._httpSockets.delete(socket));
        createHttpStreamParser(socket, true, (req) => {
          socket._httpActiveReqs = (socket._httpActiveReqs || 0) + 1;
          const res = new ServerResponse(req);
          let finishedReq = false;
          const onReqDone = () => {
            if (finishedReq) return;
            finishedReq = true;
            socket._httpActiveReqs = Math.max(0, (socket._httpActiveReqs || 1) - 1);
            if (!this.listening && socket._httpActiveReqs === 0 && !socket.destroyed) socket.destroy();
          };
          res.once("finish", onReqDone);
          res.once("close", onReqDone);
          this.emit("request", req, res);
        });
      });
    }
    closeIdleConnections() {
      for (const sock of [...this._httpSockets]) {
        if (!sock._httpActiveReqs && !sock.destroyed) sock.destroy();
      }
    }
    closeAllConnections() {
      for (const sock of [...this._httpSockets]) {
        if (!sock.destroyed) sock.destroy();
      }
    }
    close(cb) {
      this.closeIdleConnections();
      return super.close(cb);
    }
    setTimeout(ms, cb) { this.timeout = ms; if (cb) this.on("timeout", cb); return this; }
  }

  class Agent extends EventEmitter {
    constructor(opts = {}) {
      super();
      this.options = opts;
      this.keepAlive = !!opts.keepAlive;
      this.maxSockets = opts.maxSockets || Infinity;
      this.defaultPort = opts.defaultPort || 80;
      this.protocol = opts.protocol || "http:";
    }
    createConnection(opts, cb) { return net.createConnection(opts, cb); }
    destroy() {}
  }
  const globalAgent = new Agent();

  class ClientRequest extends OutgoingBase {
    constructor(input, options, cb, defaultTls = false) {
      if (typeof input === "string") input = new URL(input);
      if (input instanceof URL) {
        const uOpts = getBuiltin("url").urlToHttpOptions(input);
        if (typeof options === "function") { cb = options; options = uOpts; }
        else options = { ...uOpts, ...options };
      } else {
        if (typeof options === "function") { cb = options; }
        options = { ...input };
      }
      const isTls = defaultTls || options.protocol === "https:";
      const host = options.hostname || (options.host ? String(options.host).split(":")[0] : "localhost");
      const port = options.port !== undefined ? +options.port : (options.host && String(options.host).includes(":") ? +String(options.host).split(":")[1] : (isTls ? 443 : 80));
      const sock = new net.Socket();
      super(sock);

      this.method = (options.method ? String(options.method) : "GET").toUpperCase();
      this.path = options.path || (options.pathname || "/") + (options.search || "");
      this.host = host;
      this.protocol = isTls ? "https:" : "http:";
      this.aborted = false;
      this._bodyChunks = [];
      this._connected = false;
      this._endCalled = false;

      if (options.headers) {
        for (const k of Object.keys(options.headers)) if (options.headers[k] !== undefined) this.setHeader(k, options.headers[k]);
      }
      if (!this.hasHeader("host")) {
        const defP = isTls ? 443 : 80;
        this.setHeader("Host", port && port !== defP ? host + ":" + port : host);
      }
      if (options.auth && !this.hasHeader("authorization")) {
        this.setHeader("Authorization", "Basic " + Buffer.from(String(options.auth)).toString("base64"));
      }
      if (!this.hasHeader("connection")) this.setHeader("Connection", "close");
      if (typeof cb === "function") this.once("response", cb);

      if (options.signal) {
        if (options.signal.aborted) nextTick(() => this.destroy(options.signal.reason));
        else options.signal.addEventListener("abort", () => this.destroy(options.signal.reason), { once: true });
      }
      if (options.timeout) sock.setTimeout(options.timeout, () => this.emit("timeout"));

      let gotResponse = false;
      const onResp = (res) => { gotResponse = true; this.res = res; this.emit("response", res); };
      onResp.isHead = () => this.method === "HEAD";
      createHttpStreamParser(sock, false, onResp);

      sock.on("error", (err) => this.emit("error", err));
      sock.on("close", () => {
        if (!gotResponse && !this.destroyed && !this.aborted) this.emit("error", codeErr(Error, "ECONNRESET", "socket hang up"));
        this.emit("close");
      });

      sock.connect({ host, port, tls: isTls, servername: options.servername || host }, () => {
        this._connected = true;
        this._flushToSocket();
      });
    }
    flushHeaders() { this._forceFlushHead = true; if (this._connected) this._flushToSocket(); }
    abort() { this.aborted = true; this.destroy(); }
    setTimeout(ms, cb) { this.socket.setTimeout(ms, cb); return this; }
    setNoDelay(v) { this.socket.setNoDelay(v); return this; }
    setSocketKeepAlive(e, d) { this.socket.setKeepAlive(e, d); return this; }

    _buildReqHead(knownBodyLen) {
      if (this.headersSent) return Buffer.alloc(0);
      const canHaveBody = this.method !== "GET" && this.method !== "HEAD" && (knownBodyLen === null || knownBodyLen > 0 || this.hasHeader("content-length") || this.hasHeader("transfer-encoding"));
      if (this.hasHeader("transfer-encoding")) {
        this._chunked = /chunked/i.test(String(this.getHeader("transfer-encoding")));
      } else if (!this.hasHeader("content-length")) {
        if (knownBodyLen !== null) {
          if (canHaveBody || knownBodyLen > 0) this.setHeader("Content-Length", String(knownBodyLen));
          this._chunked = false;
        } else if (canHaveBody) {
          this.setHeader("Transfer-Encoding", "chunked");
          this._chunked = true;
        }
      }
      this.headersSent = true;
      return Buffer.from(this.method + " " + this.path + " HTTP/1.1\r\n" + this._serializeHeaderLines());
    }
    _flushToSocket() {
      if (!this._connected || this.destroyed) return;
      if (!this.headersSent) {
        if (this._endCalled) {
          const body = this._bodyChunks.length ? Buffer.concat(this._bodyChunks) : Buffer.alloc(0);
          this._bodyChunks = [];
          const head = this._buildReqHead(body.length);
          if (this._chunked) {
            const parts = [head];
            if (body.length) parts.push(Buffer.from(body.length.toString(16) + "\r\n"), body, Buffer.from("\r\n"));
            parts.push(Buffer.from("0\r\n\r\n"));
            this.socket.write(Buffer.concat(parts));
          } else {
            this.socket.write(body.length ? Buffer.concat([head, body]) : head);
          }
          return;
        }
        if (this._bodyChunks.length > 0 || this._forceFlushHead) {
          const head = this._buildReqHead(null);
          this.socket.write(head);
        } else return;
      }
      while (this._bodyChunks.length > 0) {
        const c = this._bodyChunks.shift();
        if (c.length === 0) continue;
        if (this._chunked) this.socket.write(Buffer.concat([Buffer.from(c.length.toString(16) + "\r\n"), c, Buffer.from("\r\n")]));
        else this.socket.write(c);
      }
      if (this._endCalled && !this._sentChunkEnd) {
        this._sentChunkEnd = true;
        if (this._chunked) this.socket.write("0\r\n\r\n");
      }
    }
    _write(chunk, enc, cb) {
      const buf = typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
      this._bodyChunks.push(buf);
      if (this._connected) this._flushToSocket();
      cb(null);
    }
    _final(cb) {
      this._endCalled = true;
      if (this._connected) this._flushToSocket();
      cb(null);
    }
    _destroy(err, cb) {
      if (this.socket && !this.socket.destroyed) this.socket.destroy(err);
      cb(err);
    }
  }

  const createServer = (opts, fn) => new Server(opts, fn);
  const request = (url, opts, cb) => new ClientRequest(url, opts, cb, false);
  const get = (url, opts, cb) => { const req = request(url, opts, cb); req.end(); return req; };

  return {
    METHODS, STATUS_CODES, IncomingMessage, ServerResponse, ClientRequest, Server, Agent, globalAgent,
    createServer, request, get, maxHeaderSize: 16384,
    _makeHttpsRequest: (url, opts, cb) => new ClientRequest(url, opts, cb, true),
  };
};

LAZY_BUILTINS.https = () => {
  const http = getBuiltin("http");
  class Agent extends http.Agent {
    constructor(opts = {}) { super({ defaultPort: 443, protocol: "https:", ...opts }); }
  }
  const globalAgent = new Agent();
  const request = (url, opts, cb) => http._makeHttpsRequest(url, opts, cb);
  const get = (url, opts, cb) => { const req = request(url, opts, cb); req.end(); return req; };
  return { Agent, globalAgent, Server: http.Server, createServer: http.createServer, request, get };
};

LAZY_BUILTINS.tls = () => {
  const net = getBuiltin("net");
  const connect = (portOrOpts, host, opts, cb) => {
    let o = {};
    if (typeof portOrOpts === "object") { o = { ...portOrOpts }; cb = typeof host === "function" ? host : opts; }
    else { o.port = portOrOpts; if (typeof host === "string") { o.host = host; if (typeof opts === "function") cb = opts; else Object.assign(o, opts); } else if (typeof host === "function") cb = host; else { Object.assign(o, host); cb = opts; } }
    o.tls = true;
    return net.connect(o, cb);
  };
  return { TLSSocket: net.Socket, connect, createServer: net.createServer };
};

// ---- node:child_process
const activeProcs = new Map();
let nextProcId = 1;

LAZY_BUILTINS.child_process = () => {
  const { Readable, Writable } = getBuiltin("stream");

  const defaultShell = () => process.platform === "win32" ? (process.env.COMSPEC || "cmd.exe") : "/bin/sh";
  function prepareCommand(file, args, opts) {
    args = Array.isArray(args) ? args.map(String) : [];
    const shell = opts && opts.shell;
    if (shell) {
      const sh = typeof shell === "string" ? shell : defaultShell();
      const fullCmd = args.length ? [file, ...args].join(" ") : String(file);
      return process.platform === "win32" && /cmd(?:\.exe)?$/i.test(sh) ? [sh, ["/d", "/s", "/c", fullCmd]] : [sh, ["-c", fullCmd]];
    }
    return [String(file), args];
  }
  function buildEnvPairs(envObj) {
    const src = envObj !== undefined ? envObj : process.env;
    const out = [];
    for (const k of Object.keys(src)) if (src[k] !== undefined) out.push(k + "=" + String(src[k]));
    return out;
  }
  function fmtStdioOut(u8, enc) {
    if (!u8) return null;
    const b = Buffer.from(u8.buffer, u8.byteOffset, u8.byteLength);
    return enc && enc !== "buffer" ? b.toString(enc) : b;
  }

  function spawnSync(command, args, opts) {
    if (args && !Array.isArray(args) && typeof args === "object") { opts = args; args = []; }
    opts = opts || {};
    const [file, finalArgs] = prepareCommand(command, args, opts);
    const inputBytes = opts.input !== undefined && opts.input !== null ? (typeof opts.input === "string" ? fromString(opts.input, opts.encoding && opts.encoding !== "buffer" ? opts.encoding : "utf8") : opts.input instanceof Uint8Array ? opts.input : new Uint8Array(opts.input.buffer, opts.input.byteOffset, opts.input.byteLength)) : undefined;
    const r = N.spawnSync(file, finalArgs, {
      cwd: opts.cwd ? String(opts.cwd) : process.cwd(),
      env: buildEnvPairs(opts.env),
      input: inputBytes,
      timeout: opts.timeout || 0,
      stdio: Array.isArray(opts.stdio) ? opts.stdio.map(String) : typeof opts.stdio === "string" ? [opts.stdio, opts.stdio, opts.stdio] : ["pipe", "pipe", "pipe"],
    });
    const stdout = fmtStdioOut(r.stdout || new Uint8Array(0), opts.encoding);
    const stderr = fmtStdioOut(r.stderr || new Uint8Array(0), opts.encoding);
    const error = r.errCode || r.errMsg ? sysErr(r.errCode || "ERR_CHILD_PROCESS", "spawnSync " + file, file, r.errMsg || r.errCode) : undefined;
    return {
      pid: r.pid || 0,
      output: [null, stdout, stderr],
      stdout,
      stderr,
      status: r.status !== undefined ? r.status : null,
      signal: r.signal || null,
      error,
    };
  }

  function execFileSync(file, args, opts) {
    if (args && !Array.isArray(args) && typeof args === "object") { opts = args; args = []; }
    opts = opts || {};
    const res = spawnSync(file, args, opts);
    if (res.error) throw res.error;
    if (res.status !== 0 || res.signal) {
      const err = new Error("Command failed: " + file + (res.stderr ? "\n" + String(res.stderr) : ""));
      err.status = res.status; err.signal = res.signal; err.stdout = res.stdout; err.stderr = res.stderr; err.output = res.output; err.pid = res.pid;
      throw err;
    }
    return res.stdout;
  }
  function execSync(command, opts) {
    opts = opts || {};
    return execFileSync(command, [], { ...opts, shell: opts.shell || true });
  }

  class ChildProcess extends EventEmitter {
    constructor() {
      super();
      this._id = 0; this._ref = null;
      this.pid = undefined; this.connected = false; this.killed = false;
      this.exitCode = null; this.signalCode = null; this.spawnargs = []; this.spawnfile = "";
      this.stdin = null; this.stdout = null; this.stderr = null; this.stdio = [null, null, null];
      this._openPipes = 0; this._exited = false;
    }
    ref() { if (this._ref) this._ref.ref(); return this; }
    unref() { if (this._ref) this._ref.unref(); return this; }
    kill(sig = "SIGTERM") {
      const num = typeof sig === "number" ? sig : (SIG_NUMS[sig] || 15);
      this.killed = true;
      return this._id && N.procKill ? !!N.procKill(this._id, num) : false;
    }
    _tryClose() {
      if (this._exited && this._openPipes <= 0 && !this._closed) {
        this._closed = true;
        if (this._ref) this._ref.close();
        activeProcs.delete(this._id);
        this.emit("close", this.exitCode, this.signalCode);
      }
    }
  }

  function spawn(command, args, opts) {
    if (args && !Array.isArray(args) && typeof args === "object") { opts = args; args = []; }
    opts = opts || {};
    const [file, finalArgs] = prepareCommand(command, args, opts);
    const cp = new ChildProcess();
    const id = nextProcId++;
    cp._id = id; cp.spawnfile = file; cp.spawnargs = [file, ...finalArgs];
    cp._ref = makeRef(true);
    const stdioCfg = Array.isArray(opts.stdio) ? opts.stdio : typeof opts.stdio === "string" ? [opts.stdio, opts.stdio, opts.stdio] : ["pipe", "pipe", "pipe"];

    if (stdioCfg[0] === "pipe" || stdioCfg[0] === undefined) {
      cp.stdin = new Writable({
        write(chunk, enc, cb) {
          const b = typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk;
          if (N.procWrite) N.procWrite(id, b);
          cb(null);
        },
        final(cb) { if (N.procWrite) N.procWrite(id, null); cb(null); },
      });
    }
    if (stdioCfg[1] === "pipe" || stdioCfg[1] === undefined) { cp.stdout = new Readable({ read() {} }); cp._openPipes++; }
    if (stdioCfg[2] === "pipe" || stdioCfg[2] === undefined) { cp.stderr = new Readable({ read() {} }); cp._openPipes++; }
    cp.stdio = [cp.stdin, cp.stdout, cp.stderr];
    activeProcs.set(id, cp);

    try {
      const pid = N.spawn(id, file, finalArgs, {
        cwd: opts.cwd ? String(opts.cwd) : process.cwd(),
        env: buildEnvPairs(opts.env),
        stdio: stdioCfg.map((x) => typeof x === "string" ? x : "pipe"),
      });
      if (pid > 0) { cp.pid = pid; nextTick(() => cp.emit("spawn")); }
    } catch (e) {
      cp._openPipes = 0; cp._exited = true;
      if (cp._ref) cp._ref.close();
      activeProcs.delete(id);
      nextTick(() => cp.emit("error", e));
    }
    return cp;
  }

  function execFile(file, args, opts, cb) {
    if (typeof args === "function") { cb = args; args = []; opts = {}; }
    else if (typeof opts === "function") { cb = opts; if (!Array.isArray(args)) { opts = args; args = []; } else opts = {}; }
    opts = opts || {};
    const enc = opts.encoding !== undefined ? opts.encoding : "utf8";
    const cp = spawn(file, args, opts);
    const outChunks = [], errChunks = [];
    if (cp.stdout) cp.stdout.on("data", (c) => outChunks.push(c));
    if (cp.stderr) cp.stderr.on("data", (c) => errChunks.push(c));
    let done = false, timer = null;
    const finish = (err, code, signal) => {
      if (done) return;
      done = true;
      if (timer) clearTimeout(timer);
      const outBuf = Buffer.concat(outChunks), errBuf = Buffer.concat(errChunks);
      const stdout = enc && enc !== "buffer" ? outBuf.toString(enc) : outBuf;
      const stderr = enc && enc !== "buffer" ? errBuf.toString(enc) : errBuf;
      if (!err && (code !== 0 || signal)) {
        err = new Error("Command failed: " + file + (stderr ? "\n" + String(stderr) : ""));
        err.code = code; err.signal = signal; err.killed = cp.killed;
      }
      if (err) { err.stdout = stdout; err.stderr = stderr; }
      if (typeof cb === "function") cb(err || null, stdout, stderr);
    };
    if (opts.timeout > 0) timer = setTimeout(() => { cp.kill(opts.killSignal || "SIGTERM"); }, opts.timeout).unref();
    cp.on("error", (e) => finish(e, null, null));
    cp.on("close", (code, sig) => finish(null, code, sig));
    return cp;
  }
  execFile[kPromisifyCustom] = (file, args, opts) => new Promise((resolve, reject) => {
    execFile(file, args, opts, (err, stdout, stderr) => err ? reject(err) : resolve({ stdout, stderr }));
  });

  function exec(command, opts, cb) {
    if (typeof opts === "function") { cb = opts; opts = {}; }
    opts = opts || {};
    return execFile(command, [], { ...opts, shell: opts.shell || true }, cb);
  }
  exec[kPromisifyCustom] = (command, opts) => new Promise((resolve, reject) => {
    exec(command, opts, (err, stdout, stderr) => err ? reject(err) : resolve({ stdout, stderr }));
  });

  const fork = (modulePath, args = [], opts = {}) => spawn(process.execPath, ["run", modulePath, ...args], opts);

  return { ChildProcess, spawn, spawnSync, exec, execSync, execFile, execFileSync, fork };
};

// ---- node:timers, node:timers/promises, node:perf_hooks, node:worker_threads, node:async_hooks, etc.
LAZY_BUILTINS.timers = () => ({
  setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate,
  get promises() { return getBuiltin("timers/promises"); },
});

LAZY_BUILTINS["timers/promises"] = () => {
  function setTimeoutP(delay = 1, value, opts = {}) {
    const sig = opts && opts.signal;
    if (sig && sig.aborted) return Promise.reject(sig.reason);
    return new Promise((resolve, reject) => {
      const t = setTimeout(() => { if (onAbort) sig.removeEventListener("abort", onAbort); resolve(value); }, delay);
      if (opts && opts.ref === false) t.unref();
      let onAbort = null;
      if (sig) {
        onAbort = () => { clearTimeout(t); reject(sig.reason); };
        sig.addEventListener("abort", onAbort, { once: true });
      }
    });
  }
  function setImmediateP(value, opts = {}) {
    const sig = opts && opts.signal;
    if (sig && sig.aborted) return Promise.reject(sig.reason);
    return new Promise((resolve, reject) => {
      const im = setImmediate(() => { if (onAbort) sig.removeEventListener("abort", onAbort); resolve(value); });
      if (opts && opts.ref === false) im.unref();
      let onAbort = null;
      if (sig) {
        onAbort = () => { clearImmediate(im); reject(sig.reason); };
        sig.addEventListener("abort", onAbort, { once: true });
      }
    });
  }
  async function* setIntervalP(delay = 1, value, opts = {}) {
    const sig = opts && opts.signal;
    if (sig) sig.throwIfAborted();
    for (;;) {
      await setTimeoutP(delay, undefined, opts);
      yield value;
    }
  }
  return {
    setTimeout: setTimeoutP, setImmediate: setImmediateP, setInterval: setIntervalP,
    scheduler: { wait: (delay, opts) => setTimeoutP(delay, undefined, opts), yield: () => setImmediateP() },
  };
};

LAZY_BUILTINS.perf_hooks = () => ({
  performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceObserver,
  monitorEventLoopDelay: () => ({ enable() {}, disable() {}, reset() {}, min: 0, max: 0, mean: 0, stddev: 0, percentiles: new Map(), percentile: () => 0 }),
  constants: {},
});

LAZY_BUILTINS.worker_threads = () => {
  const { MessageChannel, MessagePort, BroadcastChannel } = loadMsgGlobals();
  const envData = new Map();
  return {
    isMainThread: true,
    threadId: 0,
    parentPort: null,
    workerData: null,
    MessageChannel, MessagePort, BroadcastChannel,
    setEnvironmentData(k, v) { if (v === undefined) envData.delete(k); else envData.set(k, v); },
    getEnvironmentData: (k) => envData.get(k),
    markAsUntransferable() {},
    SHARE_ENV: Symbol.for("nodejs.worker_threads.SHARE_ENV"),
  };
};

LAZY_BUILTINS.async_hooks = () => {
  class AsyncLocalStorage {
    constructor() { this._store = undefined; this._enabled = false; }
    getStore() { return this._enabled ? this._store : undefined; }
    enterWith(store) { this._enabled = true; this._store = store; }
    disable() { this._enabled = false; this._store = undefined; }
    run(store, fn, ...args) {
      const prevOn = this._enabled, prev = this._store;
      this._enabled = true; this._store = store;
      try {
        const r = fn(...args);
        if (r && typeof r.then === "function") return r.finally(() => { this._enabled = prevOn; this._store = prev; });
        this._enabled = prevOn; this._store = prev;
        return r;
      } catch (e) { this._enabled = prevOn; this._store = prev; throw e; }
    }
    exit(fn, ...args) { return this.run(undefined, fn, ...args); }
    static bind(fn) { return fn; }
    static snapshot() { return (fn, ...a) => fn(...a); }
  }
  class AsyncResource {
    constructor(type) { this.type = type; }
    runInAsyncScope(fn, thisArg, ...args) { return Reflect.apply(fn, thisArg, args); }
    bind(fn, thisArg) { return thisArg !== undefined ? fn.bind(thisArg) : fn; }
    emitDestroy() { return this; }
    asyncId() { return 1; }
    triggerAsyncId() { return 0; }
    static bind(fn, _type, thisArg) { return thisArg !== undefined ? fn.bind(thisArg) : fn; }
  }
  return { AsyncLocalStorage, AsyncResource, executionAsyncId: () => 1, triggerAsyncId: () => 0, createHook: () => ({ enable() { return this; }, disable() { return this; } }) };
};

LAZY_BUILTINS.diagnostics_channel = () => {
  const channels = new Map();
  class Channel {
    constructor(name) { this.name = name; this._subs = new Set(); }
    get hasSubscribers() { return this._subs.size > 0; }
    subscribe(fn) { this._subs.add(fn); }
    unsubscribe(fn) { return this._subs.delete(fn); }
    publish(msg) { for (const fn of this._subs) fn(msg, this.name); }
  }
  const channel = (name) => { let c = channels.get(name); if (!c) channels.set(name, c = new Channel(name)); return c; };
  return { Channel, channel, hasSubscribers: (n) => channels.has(n) && channels.get(n).hasSubscribers, subscribe: (n, f) => channel(n).subscribe(f), unsubscribe: (n, f) => channel(n).unsubscribe(f) };
};

LAZY_BUILTINS.tty = () => ({
  isatty: (fd) => (fd === 0 || fd === 1 || fd === 2) ? !!ttyFlags[fd] : false,
  ReadStream: getBuiltin("net").Socket,
  WriteStream: getBuiltin("net").Socket,
});

LAZY_BUILTINS.readline = () => {
  function createInterface(input, output) {
    const opts = input && typeof input === "object" && !input.on ? input : { input, output };
    const ee = new EventEmitter();
    let buf = "", closed = false;
    const inp = opts.input;
    if (inp) {
      inp.on("data", (chunk) => {
        buf += typeof chunk === "string" ? chunk : chunk.toString("utf8");
        let nl;
        while ((nl = buf.indexOf("\n")) >= 0) {
          const line = buf.slice(0, nl).replace(/\r$/, "");
          buf = buf.slice(nl + 1);
          ee.emit("line", line);
        }
      });
      inp.on("end", () => { if (buf.length) { ee.emit("line", buf.replace(/\r$/, "")); buf = ""; } ee.close(); });
    }
    ee.question = (q, cb) => { if (opts.output) opts.output.write(String(q)); ee.once("line", cb); };
    ee.close = () => { if (!closed) { closed = true; ee.emit("close"); } };
    ee.prompt = () => {};
    ee[Symbol.asyncIterator] = () => EventEmitter.on(ee, "line");
    return ee;
  }
  return { createInterface, clearLine() {}, clearScreenDown() {}, cursorTo() {}, moveCursor() {} };
};

LAZY_BUILTINS["readline/promises"] = () => {
  const rl = getBuiltin("readline");
  return {
    createInterface(opts) {
      const i = rl.createInterface(opts);
      const origQ = i.question.bind(i);
      i.question = (q) => new Promise((r) => origQ(q, r));
      return i;
    },
  };
};

LAZY_BUILTINS.vm = () => {
  const isCtx = new WeakSet();
  class Script {
    constructor(code, opts) { this._code = String(code); this._file = (typeof opts === "string" ? opts : opts && opts.filename) || "evalmachine.<anonymous>"; }
    runInThisContext() { return N.run ? N.run(this._code, this._file) : (0, eval)(this._code); }
    runInContext(ctx) {
      const keys = Object.keys(ctx), vals = keys.map((k) => ctx[k]);
      const fn = new Function(...keys, "return eval(" + JSON.stringify(this._code) + ");");
      return fn.apply(ctx, vals);
    }
    runInNewContext(ctx = {}) { return this.runInContext(createContext(ctx)); }
  }
  const createContext = (sandbox = {}) => { isCtx.add(sandbox); return sandbox; };
  return {
    Script, createContext, isContext: (o) => isCtx.has(o),
    runInThisContext: (code, opts) => new Script(code, opts).runInThisContext(),
    runInContext: (code, ctx, opts) => new Script(code, opts).runInContext(ctx),
    runInNewContext: (code, ctx, opts) => new Script(code, opts).runInNewContext(ctx),
  };
};

LAZY_BUILTINS.dns = () => {
  const lookup = (hostname, opts, cb) => {
    if (typeof opts === "function") { cb = opts; opts = {}; }
    const all = opts && opts.all;
    const addr = hostname === "localhost" ? "127.0.0.1" : hostname;
    nextTick(() => all ? cb(null, [{ address: addr, family: 4 }]) : cb(null, addr, 4));
  };
  lookup[kPromisifyCustom] = (h, o) => new Promise((r, j) => lookup(h, o, (e, a, f) => e ? j(e) : r(o && o.all ? a : { address: a, family: f })));
  return { lookup, get promises() { return getBuiltin("dns/promises"); } };
};
LAZY_BUILTINS["dns/promises"] = () => ({ lookup: getBuiltin("dns").lookup[kPromisifyCustom] });
LAZY_BUILTINS.v8 = () => ({ cachedDataVersionTag: () => 0, getHeapStatistics: () => ({ total_heap_size: 16 * 1024 * 1024, used_heap_size: 8 * 1024 * 1024 }) });
LAZY_BUILTINS["node:sea"] = () => ({ isSea: () => false });

// ---- node:test (TAP v13 test runner + describe/it/hooks + mock tracker)
LAZY_BUILTINS["node:test"] = () => {
  const assertMod = getBuiltin("assert/strict");

  class MockTracker {
    constructor() { this._restores = []; }
    fn(original, implementation, opts = {}) {
      if (typeof original === "object" && original !== null) { opts = original; original = undefined; implementation = undefined; }
      else if (typeof implementation === "object" && implementation !== null) { opts = implementation; implementation = undefined; }
      const base = typeof original === "function" ? original : () => undefined;
      let impl = typeof implementation === "function" ? implementation : base;
      const timedImpls = new Map();
      const times = opts && opts.times !== undefined ? +opts.times : Infinity;
      let callIdx = 0;
      const calls = [];
      const ctx = {
        calls,
        callCount: () => calls.length,
        mockImplementation(fn) { impl = fn; },
        mockImplementationOnce(fn, onCall) { timedImpls.set(onCall !== undefined ? onCall : callIdx, fn); },
        resetCalls() { calls.length = 0; },
        restore() { impl = base; timedImpls.clear(); },
      };
      function mocked(...args) {
        const idx = callIdx++;
        const fnToUse = timedImpls.has(idx) ? (constFn(timedImpls.get(idx), timedImpls.delete(idx))) : (idx < times ? impl : base);
        let result, error, target = new.target;
        try {
          result = target ? Reflect.construct(fnToUse, args, target) : fnToUse.apply(this, args);
        } catch (e) {
          error = e;
          calls.push({ arguments: args, error, result: undefined, target, this: this });
          throw e;
        }
        calls.push({ arguments: args, error: undefined, result, target, this: this });
        return result;
      }
      const constFn = (v) => v;
      mocked.mock = ctx;
      this._restores.push(() => ctx.restore());
      return mocked;
    }
    method(obj, methodName, implementation, opts = {}) {
      if (typeof implementation === "object" && implementation !== null) { opts = implementation; implementation = undefined; }
      const desc = Object.getOwnPropertyDescriptor(obj, methodName);
      const orig = obj[methodName];
      if (typeof orig !== "function") throw codeErr(TypeError, "ERR_INVALID_ARG_TYPE", String(methodName) + " is not a method");
      const wrapped = this.fn(orig, implementation, opts);
      obj[methodName] = wrapped;
      const origRestore = wrapped.mock.restore;
      wrapped.mock.restore = () => { origRestore(); if (desc) Object.defineProperty(obj, methodName, desc); else delete obj[methodName]; };
      this._restores.push(wrapped.mock.restore);
      return wrapped;
    }
    getter(obj, prop, impl, opts) {
      const desc = Object.getOwnPropertyDescriptor(obj, prop);
      const orig = desc && desc.get ? desc.get : () => obj[prop];
      const wrapped = this.fn(orig, impl, opts);
      Object.defineProperty(obj, prop, { get: wrapped, set: desc && desc.set, configurable: true, enumerable: desc ? desc.enumerable : true });
      wrapped.mock.restore = () => { if (desc) Object.defineProperty(obj, prop, desc); };
      this._restores.push(wrapped.mock.restore);
      return wrapped;
    }
    setter(obj, prop, impl, opts) {
      const desc = Object.getOwnPropertyDescriptor(obj, prop);
      const orig = desc && desc.set ? desc.set : () => {};
      const wrapped = this.fn(orig, impl, opts);
      Object.defineProperty(obj, prop, { get: desc && desc.get, set: wrapped, configurable: true, enumerable: desc ? desc.enumerable : true });
      wrapped.mock.restore = () => { if (desc) Object.defineProperty(obj, prop, desc); };
      this._restores.push(wrapped.mock.restore);
      return wrapped;
    }
    reset() { this.restoreAll(); this._restores.length = 0; }
    restoreAll() { for (const r of this._restores.splice(0).reverse()) try { r(); } catch {} }
    get timers() { return { enable() {}, reset() {}, tick() {}, runAll() {} }; }
  }
  const rootMock = new MockTracker();

  const rootNode = { name: "<root>", isSuite: true, children: [], before: [], after: [], beforeEach: [], afterEach: [], opts: {} };
  let collectParent = rootNode;
  let scheduledRun = false;
  const stats = { tests: 0, suites: 0, pass: 0, fail: 0, skipped: 0, todo: 0 };

  function parseTestArgs(name, opts, fn, extraOpts = {}) {
    if (typeof name === "function") { fn = name; opts = {}; name = fn.name || "<anonymous>"; }
    else if (typeof name === "object" && name !== null) { fn = opts; opts = name; name = fn && fn.name || "<anonymous>"; }
    else if (typeof opts === "function") { fn = opts; opts = {}; }
    return { name: String(name || "<anonymous>"), opts: { ...(opts || {}), ...extraOpts }, fn };
  }

  function addNode(isSuite, rawName, rawOpts, rawFn, extraOpts) {
    const { name, opts, fn } = parseTestArgs(rawName, rawOpts, rawFn, extraOpts);
    let resolveDone;
    const donePromise = new Promise((r) => { resolveDone = r; });
    const node = { name, isSuite, opts, fn, children: [], before: [], after: [], beforeEach: [], afterEach: [], resolveDone, donePromise };
    collectParent.children.push(node);
    if (isSuite && typeof fn === "function" && !opts.skip && !opts.todo) {
      const prev = collectParent;
      collectParent = node;
      try {
        const r = fn();
        if (r && typeof r.then === "function") node._asyncCollect = r.finally(() => { if (collectParent === node) collectParent = prev; });
      } finally {
        if (!node._asyncCollect) collectParent = prev;
      }
    }
    scheduleRunner();
    return donePromise;
  }

  function makeTestContext(node, ancBeforeEach, ancAfterEach) {
    return {
      name: node.name,
      signal: new AbortSignal(),
      assert: assertMod,
      mock: new MockTracker(),
      diagnostic(msg) { node._diag = (node._diag || []).concat(String(msg)); },
      skip(msg) { node.opts.skip = msg === undefined ? true : msg; },
      todo(msg) { node.opts.todo = msg === undefined ? true : msg; },
      before: (fn) => node.before.push(fn),
      after: (fn) => node.after.push(fn),
      beforeEach: (fn) => node.beforeEach.push(fn),
      afterEach: (fn) => node.afterEach.push(fn),
      test(n, o, f) {
        const { name, opts, fn } = parseTestArgs(n, o, f);
        let resolveDone;
        const donePromise = new Promise((r) => { resolveDone = r; });
        const sub = { name, isSuite: false, opts, fn, children: [], before: [], after: [], beforeEach: [], afterEach: [], resolveDone, donePromise, _ancBE: [...ancBeforeEach, ...node.beforeEach], _ancAE: [...node.afterEach, ...ancAfterEach] };
        node.children.push(sub);
        return donePromise;
      },
    };
  }

  async function invokeFn(fn, ctx) {
    if (!fn) return;
    if (fn.length >= 2) {
      await new Promise((resolve, reject) => {
        const r = fn(ctx, (err) => err ? reject(err) : resolve());
        if (r && typeof r.then === "function") r.then(undefined, reject);
      });
    } else {
      await fn(ctx);
    }
  }

  async function runNode(node, idx, indent, ancBE, ancAE) {
    const pad = "    ".repeat(indent);
    const t0 = nowMs();
    const hasOnlySiblings = node._onlyFiltered;
    if (hasOnlySiblings) {
      stats.skipped++;
      writeStdout(pad + "ok " + idx + " - " + node.name + " # SKIP\n");
      node.resolveDone();
      return true;
    }
    if (node.opts.skip) {
      if (node.isSuite) stats.suites++; else stats.tests++;
      stats.skipped++;
      const reason = typeof node.opts.skip === "string" ? " " + node.opts.skip : "";
      writeStdout(pad + "ok " + idx + " - " + node.name + " # SKIP" + reason + "\n");
      node.resolveDone();
      return true;
    }
    if (node.opts.todo && !node.fn) {
      if (node.isSuite) stats.suites++; else stats.tests++;
      stats.todo++;
      const reason = typeof node.opts.todo === "string" ? " " + node.opts.todo : "";
      writeStdout(pad + "ok " + idx + " - " + node.name + " # TODO" + reason + "\n");
      node.resolveDone();
      return true;
    }

    writeStdout(pad + "# Subtest: " + node.name + "\n");
    const ctx = makeTestContext(node, ancBE, ancAE);
    let err = null, childrenOk = true;

    try {
      if (node._asyncCollect) await node._asyncCollect;
      if (!node.isSuite) for (const h of ancBE) await invokeFn(h, ctx);
      for (const h of node.before) await invokeFn(h, ctx);
      if (!node.isSuite) await invokeFn(node.fn, ctx);

      if (node.children.length > 0) {
        const anyOnly = node.children.some((c) => c.opts.only);
        if (anyOnly) for (const c of node.children) if (!c.opts.only) c._onlyFiltered = true;
        const nextBE = [...ancBE, ...node.beforeEach];
        const nextAE = [...node.afterEach, ...ancAE];
        let cIdx = 0;
        for (let i = 0; i < node.children.length; i++) {
          const ok = await runNode(node.children[i], ++cIdx, indent + 1, nextBE, nextAE);
          if (!ok) childrenOk = false;
        }
        writeStdout("    ".repeat(indent + 1) + "1.." + cIdx + "\n");
      }
    } catch (e) {
      err = e;
    } finally {
      for (const h of node.after) { try { await invokeFn(h, ctx); } catch (e) { if (!err) err = e; } }
      if (!node.isSuite) for (const h of ancAE) { try { await invokeFn(h, ctx); } catch (e) { if (!err) err = e; } }
      ctx.mock.restoreAll();
    }

    const dur = (nowMs() - t0).toFixed(6);
    const ok = !err && childrenOk;
    if (node.isSuite) stats.suites++;
    else { stats.tests++; if (node.opts.todo) stats.todo++; else if (ok) stats.pass++; else stats.fail++; }
    if (node.isSuite && !ok && err) stats.fail++;

    const directive = node.opts.todo ? " # TODO" + (typeof node.opts.todo === "string" ? " " + node.opts.todo : "") : node.opts.skip ? " # SKIP" : "";
    writeStdout(pad + (ok ? "ok " : "not ok ") + idx + " - " + node.name + directive + "\n");
    writeStdout(pad + "  ---\n" + pad + "  duration_ms: " + dur + "\n" + pad + "  type: '" + (node.isSuite ? "suite" : "test") + "'\n");
    if (err) writeStdout(pad + "  error: " + quoteSingle(err && err.message ? err.message : String(err)) + "\n");
    writeStdout(pad + "  ...\n");
    if (node._diag) for (const d of node._diag) writeStdout(pad + "# " + d + "\n");
    if (!ok && !node.opts.todo) process.exitCode = 1;
    node.resolveDone();
    return ok;
  }

  function scheduleRunner() {
    if (scheduledRun) return;
    scheduledRun = true;
    const ref = makeRef(true);
    setImmediate(async () => {
      const startAll = nowMs();
      writeStdout("TAP version 13\n");
      try {
        for (const h of rootNode.before) await invokeFn(h, {});
        const anyOnly = rootNode.children.some((c) => c.opts.only);
        if (anyOnly) for (const c of rootNode.children) if (!c.opts.only) c._onlyFiltered = true;
        let idx = 0;
        for (let i = 0; i < rootNode.children.length; i++) {
          await runNode(rootNode.children[i], ++idx, 0, rootNode.beforeEach, rootNode.afterEach);
        }
        for (const h of rootNode.after) await invokeFn(h, {});
        writeStdout("1.." + idx + "\n");
        writeStdout("# tests " + stats.tests + "\n# suites " + stats.suites + "\n# pass " + stats.pass + "\n# fail " + stats.fail + "\n# cancelled 0\n# skipped " + stats.skipped + "\n# todo " + stats.todo + "\n# duration_ms " + (nowMs() - startAll).toFixed(6) + "\n");
      } finally {
        ref.close();
      }
    });
  }

  const test = (name, opts, fn) => addNode(false, name, opts, fn);
  test.skip = (name, opts, fn) => addNode(false, name, opts, fn, { skip: true });
  test.todo = (name, opts, fn) => addNode(false, name, opts, fn, { todo: true });
  test.only = (name, opts, fn) => addNode(false, name, opts, fn, { only: true });

  const describe = (name, opts, fn) => addNode(true, name, opts, fn);
  describe.skip = (name, opts, fn) => addNode(true, name, opts, fn, { skip: true });
  describe.todo = (name, opts, fn) => addNode(true, name, opts, fn, { todo: true });
  describe.only = (name, opts, fn) => addNode(true, name, opts, fn, { only: true });

  const it = (name, opts, fn) => addNode(false, name, opts, fn);
  it.skip = test.skip; it.todo = test.todo; it.only = test.only;

  const hookArg = (fnOrOpts, maybeFn) => typeof fnOrOpts === "function" ? fnOrOpts : maybeFn;
  const before = (a, b) => { collectParent.before.push(hookArg(a, b)); };
  const after = (a, b) => { collectParent.after.push(hookArg(a, b)); };
  const beforeEach = (a, b) => { collectParent.beforeEach.push(hookArg(a, b)); };
  const afterEach = (a, b) => { collectParent.afterEach.push(hookArg(a, b)); };

  test.describe = describe; test.suite = describe; test.it = it;
  test.before = before; test.after = after; test.beforeEach = beforeEach; test.afterEach = afterEach;
  test.mock = rootMock; test.assert = assertMod;

  return {
    test, describe, suite: describe, it,
    before, after, beforeEach, afterEach,
    skip: test.skip, todo: test.todo, only: test.only,
    mock: rootMock, assert: assertMod,
  };
};

// ============================================================================
// N.hooks — Native Host Entry Points & Event Loop Callbacks
// ============================================================================
N.hooks = {
  runMain(entryPath) {
    try {
      const abs = activePath.resolve(String(entryPath));
      if (!Array.isArray(N.argv)) process.argv = [process.execPath, abs];
      const [, resolved, format] = resolveSpec(abs, process.cwd() + "/[main]", false);
      if (format === "esm" || resolved.endsWith(".mjs")) {
        const rec = prepareEsmFile(resolved, true);
        const wait = evalEsmSyncOrAsync(rec);
        if (wait && typeof wait.then === "function") {
          const ref = makeRef(true);
          wait.then(() => ref.close(), (e) => { ref.close(); uncaught(e); });
        }
      } else {
        Module._load(resolved, null, true);
      }
    } catch (e) {
      uncaught(e);
    } finally {
      drainNextTicks();
    }
  },

  eval(code, print = false, isEsm = false) {
    try {
      const anchor = activePath.join(process.cwd(), isEsm ? "[eval].mjs" : "[eval]");
      if (isEsm) {
        const src = print ? "console.log(\n" + code + "\n);" : String(code);
        const rec = prepareEsmFile(anchor, true, src);
        const wait = evalEsmSyncOrAsync(rec);
        if (wait && typeof wait.then === "function") {
          const ref = makeRef(true);
          wait.then(() => ref.close(), (e) => { ref.close(); uncaught(e); });
        }
      } else {
        const mod = new Module("[eval]", null);
        mod.filename = anchor; mod.paths = [];
        mainModule = process.mainModule = mod;
        const req = makeRequireFor(mod, anchor);
        G.require = req; G.exports = mod.exports; G.module = mod; G.__filename = "[eval]"; G.__dirname = ".";
        const val = N.run ? N.run(String(code), "[eval]") : (0, eval)(String(code));
        if (print) {
          if (val && typeof val.then === "function") {
            const ref = makeRef(true);
            val.then((v) => { ref.close(); writeStdout((typeof v === "string" ? v : inspect(v)) + "\n"); }, (e) => { ref.close(); uncaught(e); });
          } else {
            writeStdout((typeof val === "string" ? val : inspect(val)) + "\n");
          }
        }
      }
    } catch (e) {
      uncaught(e);
    } finally {
      drainNextTicks();
    }
  },

  tick(now) {
    if (now === undefined) now = nowMs();
    if (ntHead < ntQ.length) { drainNextTicks(); return 0; }

    while (timerHeap.length > 0 && timerHeap[0]._off) popTimer();
    if (timerHeap.length > 0 && timerHeap[0]._t <= now) {
      const t = popTimer();
      if (t._repeat && !t._off) {
        t._t = now + t._ms;
        t._seq = ++timerSeq;
        pushTimer(t);
      } else {
        t._active = false; t._off = true;
        if (t._refed) refTimers--;
        timersById.delete(t._id);
      }
      try {
        if (t._args.length === 0) t._fn.call(t);
        else t._fn.apply(t, t._args);
      } catch (e) { uncaught(e); }
      finally { drainNextTicks(); }
      return 0;
    }

    while (immHead < immQ.length && immQ[immHead]._off) immHead++;
    if (immHead < immQ.length) {
      const im = immQ[immHead];
      immQ[immHead++] = undefined;
      if (immHead >= immQ.length) { immQ.length = 0; immHead = 0; }
      im._active = false; im._off = true;
      if (im._refed) refImmediates--;
      try {
        if (im._args.length === 0) im._fn.call(im);
        else im._fn.apply(im, im._args);
      } catch (e) { uncaught(e); }
      finally { drainNextTicks(); }
      return 0;
    }

    if (!hasWork()) {
      if (!beforeExitFired && !exitEmitted) {
        beforeExitFired = true;
        try { process.emit("beforeExit", (process.exitCode || 0) | 0); }
        catch (e) { uncaught(e); }
        finally { drainNextTicks(); }
        if (hasWork()) { beforeExitFired = false; return 0; }
      }
      return -1;
    }
    beforeExitFired = false;
    while (timerHeap.length > 0 && timerHeap[0]._off) popTimer();
    return timerHeap.length > 0 ? Math.max(0, timerHeap[0]._t - now) : -1;
  },

  hasWork,
  onExit: emitExitOnce,

  io(reqId, err, result) {
    const entry = ioPending.get(reqId);
    if (!entry) return;
    ioPending.delete(reqId);
    if (entry.ref) refHandles--;
    try { entry.cb(normErr(err), result); }
    catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  netAccept(srvId, sockId, rAddr, rPort, lAddr, lPort) {
    const srv = netServers.get(srvId);
    if (!srv) return;
    try { srv._onAccept(sockId, rAddr, rPort, lAddr, lPort); }
    catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  netConnect(sockId, lAddr, lPort, rAddr, rPort, err) {
    const sock = netSockets.get(sockId);
    if (!sock) return;
    try {
      if (err) sock.destroy(normErr(err));
      else sock._onConnected(lAddr, lPort, rAddr, rPort);
    } catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  netData(sockId, bytes) {
    const sock = netSockets.get(sockId);
    if (!sock) return;
    try { sock._onData(bytes); }
    catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  netClose(sockId, err) {
    const sock = netSockets.get(sockId);
    if (!sock) return;
    try { sock.destroy(normErr(err)); }
    catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  fetchReply(reqId, status, url, headersStr, bodyBytes, errMsg) {
    const fn = fetchInflight.get(reqId);
    if (!fn) return;
    try { fn(status, url, headersStr, bodyBytes, errMsg); }
    catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  wsEvent(wsId, what, a, b) {
    const ws = wsActive.get(wsId);
    if (!ws) return;
    try {
      if (what === 0) { ws.readyState = 1; ws.protocol = a || ""; ws.dispatchEvent(new Event("open")); }
      else if (what === 1) {
        const data = typeof a === "string" ? a : ws.binaryType === "arraybuffer" ? a.slice().buffer : new G.Blob([a]);
        ws.dispatchEvent(new MessageEvent("message", { data }));
      } else {
        wsActive.delete(wsId);
        ws.readyState = 3;
        ws._ref.close();
        if (what === 3) ws.dispatchEvent(new Event("error"));
        ws.dispatchEvent(new CloseEvent("close", { code: a || 1006, reason: b || "", wasClean: what === 2 }));
      }
    } catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  procData(procId, fd, bytes) {
    const cp = activeProcs.get(procId);
    if (!cp) return;
    const stream = fd === 2 ? cp.stderr : cp.stdout;
    if (!stream) return;
    try {
      if (bytes.length === 0) {
        stream.push(null);
        cp._openPipes--;
        cp._tryClose();
      } else {
        stream.push(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength));
      }
    } catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  procExit(procId, status, signal, err) {
    const cp = activeProcs.get(procId);
    if (!cp) return;
    try {
      if (err) {
        cp._exited = true; cp._openPipes = 0;
        if (cp._ref) cp._ref.close();
        activeProcs.delete(procId);
        cp.emit("error", normErr(err));
        return;
      }
      cp.exitCode = status; cp.signalCode = signal || null;
      cp._exited = true;
      cp.emit("exit", cp.exitCode, cp.signalCode);
      cp._tryClose();
    } catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
  },

  rejected(promise, reason) {
    try {
      if (process.listenerCount("unhandledRejection") > 0) {
        process.emit("unhandledRejection", reason, promise);
        return;
      }
    } catch (e) { uncaught(e); return; }
    const msg = formatErrStack(reason, "UnhandledPromiseRejection: ");
    writeStderr(msg + "\n");
    process.exitCode = 1;
  },

  signal(sigName) {
    if (process.listenerCount(sigName) === 0) return false;
    try { process.emit(sigName, sigName); }
    catch (e) { uncaught(e); }
    finally { drainNextTicks(); }
    return true;
  },

  getBuiltin,
};
}
