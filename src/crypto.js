// crypto.subtle: hashes, HMAC, AES-GCM, PBKDF2 and HKDF. It loads when a page first asks for it.
(G, N) => {
"use strict";
const { DOMException } = G, HASH = { "SHA-1": 1, "SHA-256": 2, "SHA-384": 3, "SHA-512": 4 }, SIZE = [0, 20, 32, 48, 64], BLOCK = [0, 64, 64, 128, 128];
const NAMES = ["HMAC", "AES-GCM", "PBKDF2", "HKDF"], USES = ["encrypt", "decrypt", "sign", "verify", "deriveKey", "deriveBits", "wrapKey", "unwrapKey"], MAY = { HMAC: ["sign", "verify"], "AES-GCM": ["encrypt", "decrypt", "wrapKey", "unwrapKey"], PBKDF2: ["deriveKey", "deriveBits"], HKDF: ["deriveKey", "deriveBits"] };
const wrong = (name, text) => new DOMException(text, name), unknown = (n) => wrong("NotSupportedError", "This algorithm is not supported: " + n);
// A buffer that was moved away counts as empty
const bytes = (b) => { if (b instanceof ArrayBuffer && b.detached || ArrayBuffer.isView(b) && b.buffer.detached) return new Uint8Array(0); if (b instanceof ArrayBuffer) return new Uint8Array(b.slice(0)); if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength).slice(); throw new TypeError("Not bytes"); };
const alg = (a) => { const o = typeof a === "string" ? { name: a } : a; if (o === null || typeof o !== "object" || o.name === undefined) throw new TypeError("The algorithm has no name"); return { o, name: String(o.name).toUpperCase() }; };
const cipher = (a) => { const x = alg(a); if (!NAMES.includes(x.name)) throw unknown(x.name); return x; };
const hash = (a) => { if (a === undefined) throw new TypeError("The algorithm needs a hash"); const { name } = alg(a); if (!Object.hasOwn(HASH, name)) throw unknown(name); return name; };
const b64 = (b) => { let s = ""; for (const x of b) s += String.fromCharCode(x); return G.btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""); };
const unb64 = (s) => { if (typeof s !== "string" || /[^\w-]/.test(s)) throw wrong("DataError", "The key is not base64url"); const t = G.atob(s.replace(/-/g, "+").replace(/_/g, "/")), b = new Uint8Array(t.length); for (let i = 0; i < t.length; i++) b[i] = t.charCodeAt(i); return b; };
const raws = new WeakMap(); let making = false;
class CryptoKey { constructor() { if (!making) throw new TypeError("Illegal constructor"); } }
const uses = (l, name) => { const u = [...l].map(String); for (const x of u) if (!USES.includes(x)) throw new TypeError("Not a use for a key: " + x); for (const x of u) if (!MAY[name].includes(x)) throw wrong("SyntaxError", "A " + name + " key cannot " + x); return USES.filter((x) => u.includes(x)); };
const key = (raw, algorithm, extractable, usages) => { making = true; const k = new CryptoKey(); making = false; for (const [n, v] of Object.entries({ type: "secret", extractable: !!extractable, algorithm, usages })) Object.defineProperty(k, n, { value: v, enumerable: true }); raws.set(k, raw); return k; };
const open = (k, name, use) => { if (!raws.has(k)) throw new TypeError("Not a CryptoKey"); if (k.algorithm.name !== name || !k.usages.includes(use)) throw wrong("InvalidAccessError", "This key is not for this"); return raws.get(k); };
const same = (a, b) => { if (a.length !== b.length) return false; let d = 0; for (let i = 0; i < a.length; i++) d |= a[i] ^ b[i]; return d === 0; };
const aesSize = (n) => { if (n !== 128 && n !== 256) throw n === 192 ? unknown("AES-GCM with 192 bits") : wrong("OperationError", "An AES key has 128 or 256 bits"); return n; };
const hmacSize = (o, h) => { if (o.length === undefined) return BLOCK[HASH[h]] * 8; const n = +o.length; if (!n || n % 8) throw wrong(n ? "NotSupportedError" : "OperationError", "Not a length for this key"); return n; };
const gcm = (seal, a, k, use, data) => {
  const { o, name } = cipher(a); if (name !== "AES-GCM") throw unknown(name); const iv = bytes(o.iv), more = o.additionalData === undefined ? new Uint8Array(0) : bytes(o.additionalData), tag = o.tagLength === undefined ? 128 : +o.tagLength; if (tag !== 128) throw [32, 64, 96, 104, 112, 120].includes(tag) ? unknown("a tag of " + tag + " bits") : wrong("OperationError", "Not a length for a tag"); if (iv.length !== 12) throw unknown("an iv that is not 12 bytes");
  data = bytes(data); const r = N.seal(seal, open(k, name, use), iv, more, data); if (!r) throw wrong("OperationError", seal ? "The data could not be encrypted" : "The data or the key is wrong"); return r.buffer;
};
const derive = (a, k, bits, use) => {
  const { o, name } = cipher(a); if (name !== "PBKDF2" && name !== "HKDF") throw unknown(name); const raw = open(k, name, use), h = HASH[hash(o.hash)], salt = bytes(o.salt), info = name === "HKDF" ? bytes(o.info) : new Uint8Array(0), turns = name === "PBKDF2" ? +o.iterations : 0;
  if (bits === null || bits === undefined || bits % 8) throw wrong("OperationError", "The length must be a number of whole bytes"); if (name === "PBKDF2" && !(turns >= 1 && turns <= 4294967295)) throw wrong("OperationError", "Not a number of iterations"); if (name === "HKDF" && bits / 8 > 255 * SIZE[h]) throw wrong("OperationError", "The length is too long"); if (!bits) return new Uint8Array(0);
  const r = N.derive(h, raw, salt, info, turns, bits / 8); if (!r) throw wrong("OperationError", "The bits could not be made"); return r;
};
const importKey = (format, data, a, extractable, usages) => {
  const { o, name } = cipher(a), u = uses(usages, name); let raw; if (!["raw", "jwk", "pkcs8", "spki"].includes(format)) throw new TypeError("Not a format for a key");
  if (format === "raw") raw = bytes(data); else if (format === "jwk" && (name === "HMAC" || name === "AES-GCM")) { if (data === null || typeof data !== "object" || ArrayBuffer.isView(data) || data instanceof ArrayBuffer) throw new TypeError("Not a JSON key"); if (data.kty !== "oct" || data.ext === false && extractable || data.key_ops && !u.every((x) => data.key_ops.includes(x))) throw wrong("DataError", "The key does not fit"); raw = unb64(data.k); } else throw unknown(format + " for " + name);
  if (name === "AES-GCM") { if (raw.length !== 16 && raw.length !== 32) throw raw.length === 24 ? unknown("AES-GCM with 192 bits") : wrong("DataError", "An AES key has 16 or 32 bytes"); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(raw, { name, length: raw.length * 8 }, extractable, u); }
  if (name === "HMAC") { const h = hash(o.hash); if (!raw.length) throw wrong("DataError", "The key is empty"); if (o.length !== undefined && +o.length !== raw.length * 8) throw wrong("DataError", "The key has another length"); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(raw, { name, length: raw.length * 8, hash: { name: h } }, extractable, u); }
  if (extractable) throw wrong("SyntaxError", "This key can never be read"); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(raw, { name }, false, u);
};
const exportKey = (format, k) => { if (!raws.has(k)) throw new TypeError("Not a CryptoKey"); const { name } = k.algorithm; if (name !== "HMAC" && name !== "AES-GCM") throw unknown(name); if (!k.extractable) throw wrong("InvalidAccessError", "This key cannot be read"); const raw = raws.get(k); if (format === "raw") return raw.slice().buffer; if (format !== "jwk") throw unknown(format); return { kty: "oct", k: b64(raw), alg: name === "HMAC" ? "HS" + k.algorithm.hash.name.slice(4) : "A" + raw.length * 8 + "GCM", key_ops: [...k.usages], ext: true }; };
const generate = (a, extractable, usages) => { const { o, name } = cipher(a); if (name !== "HMAC" && name !== "AES-GCM") throw unknown(name); const u = uses(usages, name), h = name === "HMAC" ? hash(o.hash) : null, n = h ? hmacSize(o, h) : aesSize(+o.length); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(G.crypto.getRandomValues(new Uint8Array(n / 8)), h ? { name, length: n, hash: { name: h } } : { name, length: n }, extractable, u); };
class SubtleCrypto {
  constructor() { if (!making) throw new TypeError("Illegal constructor"); }
  // The algorithm is read before the bytes are copied, because reading it can run code of the page
  async digest(a, d) { const h = HASH[hash(a)]; return N.digest(h, bytes(d)).buffer; }
  async sign(a, k, d) { const { name } = cipher(a); d = bytes(d); if (name !== "HMAC") throw unknown(name); const raw = open(k, name, "sign"); return N.hmac(HASH[k.algorithm.hash.name], raw, d).buffer; }
  async verify(a, k, s, d) { const { name } = cipher(a); s = bytes(s); d = bytes(d); if (name !== "HMAC") throw unknown(name); const raw = open(k, name, "verify"); return same(s, N.hmac(HASH[k.algorithm.hash.name], raw, d)); }
  async encrypt(a, k, d) { return gcm(true, a, k, "encrypt", d); } async decrypt(a, k, d) { return gcm(false, a, k, "decrypt", d); }
  async generateKey(a, e, u) { return generate(a, e, u); } async importKey(f, d, a, e, u) { return importKey(String(f), d, a, e, u); } async exportKey(f, k) { return exportKey(String(f), k); }
  async deriveBits(a, k, n) { return derive(a, k, n, "deriveBits").buffer; } async deriveKey(a, k, to, e, u) { const t = cipher(to), n = t.name === "HMAC" ? hmacSize(t.o, hash(t.o.hash)) : t.name === "AES-GCM" ? aesSize(+t.o.length) : 256; return importKey("raw", derive(a, k, n, "deriveKey"), to, e, u); }
  async wrapKey(f, k, w, a) { const x = exportKey(String(f), k); return gcm(true, a, w, "wrapKey", f === "jwk" ? N.utf8(JSON.stringify(x)) : new Uint8Array(x)); } async unwrapKey(f, d, w, a, to, e, u) { const b = new Uint8Array(gcm(false, a, w, "unwrapKey", d)); return importKey(String(f), f === "jwk" ? JSON.parse(N.fromUtf8(b)) : b, to, e, u); }
}
for (const C of [CryptoKey, SubtleCrypto]) { Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true }); Object.defineProperty(G, C.name, { value: C, writable: true, configurable: true }); }
making = true; const s = new SubtleCrypto(); making = false; return s;
}
