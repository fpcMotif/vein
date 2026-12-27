// crypto.subtle: hashes, HMAC, AES-GCM, PBKDF2, HKDF, Ed25519 and X25519. It loads when a page first asks for it.
(G, N) => {
"use strict";
const { DOMException } = G, HASH = { "SHA-1": 1, "SHA-256": 2, "SHA-384": 3, "SHA-512": 4 }, SIZE = [0, 20, 32, 48, 64], BLOCK = [0, 64, 64, 128, 128];
const NAMES = ["HMAC", "AES-GCM", "PBKDF2", "HKDF", "ED25519", "X25519"], CANON = { HMAC: "HMAC", "AES-GCM": "AES-GCM", PBKDF2: "PBKDF2", HKDF: "HKDF", ED25519: "Ed25519", X25519: "X25519" };
const USES = ["encrypt", "decrypt", "sign", "verify", "deriveKey", "deriveBits", "wrapKey", "unwrapKey"];
const MAY = { HMAC: ["sign", "verify"], "AES-GCM": ["encrypt", "decrypt", "wrapKey", "unwrapKey"], PBKDF2: ["deriveKey", "deriveBits"], HKDF: ["deriveKey", "deriveBits"], ED25519: ["sign", "verify"], X25519: ["deriveKey", "deriveBits"] };
const ED25519_SPKI = Uint8Array.of(0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00);
const X25519_SPKI = Uint8Array.of(0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00);
const ED25519_PKCS8 = Uint8Array.of(0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20);
const X25519_PKCS8 = Uint8Array.of(0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04, 0x20);
const hasPre = (u, pre) => u.length >= pre.length && pre.every((b, i) => u[i] === b);
const wrong = (name, text) => new DOMException(text, name), unknown = (n) => wrong("NotSupportedError", "This algorithm is not supported: " + n);
// A buffer that was moved away counts as empty
const isAB = (b) => b instanceof ArrayBuffer || Object.prototype.toString.call(b) === "[object ArrayBuffer]";
const bytes = (b) => { if (isAB(b) && b.detached || ArrayBuffer.isView(b) && b.buffer.detached) return new Uint8Array(0); if (isAB(b)) return new Uint8Array(b.slice(0)); if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength).slice(); throw new TypeError("Not bytes"); };
const ownBuf = (u) => u.byteOffset === 0 && u.byteLength === u.buffer.byteLength ? u.buffer : u.slice().buffer;
const alg = (a) => { const o = typeof a === "string" ? { name: a } : a; if (o === null || typeof o !== "object" || o.name === undefined) throw new TypeError("The algorithm has no name"); const name = String(o.name).toUpperCase(); return { o, name, canon: CANON[name] || name }; };
const cipher = (a) => { const x = alg(a); if (!NAMES.includes(x.name)) throw unknown(x.name); return x; };
const hash = (a) => { if (a === undefined) throw new TypeError("The algorithm needs a hash"); const { name } = alg(a); if (!Object.hasOwn(HASH, name)) throw unknown(name); return name; };
const b64 = (b) => { let s = ""; for (const x of b) s += String.fromCharCode(x); return G.btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""); };
const unb64 = (s) => { if (typeof s !== "string" || /[^\w-]/.test(s) || s.length % 4 === 1) throw wrong("DataError", "The key is not base64url"); const t = G.atob(s.replace(/-/g, "+").replace(/_/g, "/")), b = new Uint8Array(t.length); for (let i = 0; i < t.length; i++) b[i] = t.charCodeAt(i); return b; };
const raws = new WeakMap(); let making = false;
class CryptoKey { constructor() { if (!making) throw new TypeError("Illegal constructor"); } }
const uses = (l, allowed, label) => { const u = [...l].map(String); for (const x of u) if (!USES.includes(x)) throw new TypeError("Not a use for a key: " + x); for (const x of u) if (!allowed.includes(x)) throw wrong("SyntaxError", "A " + label + " key cannot " + x); return USES.filter((x) => u.includes(x)); };
const key = (raw, type, algorithm, extractable, usages) => { making = true; const k = new CryptoKey(); making = false; for (const [n, v] of Object.entries({ type, extractable: !!extractable, algorithm, usages })) Object.defineProperty(k, n, { value: v, enumerable: true }); raws.set(k, raw); return k; };
const open = (k, name, use, type) => { if (!raws.has(k)) throw new TypeError("Not a CryptoKey"); if (k.algorithm.name.toUpperCase() !== name || (type && k.type !== type) || !k.usages.includes(use)) throw wrong("InvalidAccessError", "This key is not for this"); return raws.get(k); };
const same = (a, b) => { if (a.length !== b.length) return false; let d = 0; for (let i = 0; i < a.length; i++) d |= a[i] ^ b[i]; return d === 0; };
const aesSize = (n) => { if (n !== 128 && n !== 256) throw n === 192 ? unknown("AES-GCM with 192 bits") : wrong("OperationError", "An AES key has 128 or 256 bits"); return n; };
const hmacSize = (o, h) => { if (o.length === undefined) return BLOCK[HASH[h]] * 8; const n = +o.length; if (!n || n % 8) throw wrong(n ? "NotSupportedError" : "OperationError", "Not a length for this key"); return n; };
const curvePub = (isEd, raw) => isEd ? N.ed25519Pub(raw) : N.x25519Pub(raw);
const parsePkcs8 = (b, isEd) => {
  const pre = isEd ? ED25519_PKCS8 : X25519_PKCS8;
  if (b.length === 48 && hasPre(b, pre)) return b.slice(16, 48);
  const oid = isEd ? 0x70 : 0x6e, body = Uint8Array.of(0x02, 0x01, b[4], 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, oid, 0x04, 0x22, 0x04, 0x20);
  if (b[0] === 0x30 && (b[4] === 0 || b[4] === 1) && hasPre(b.subarray(2), body)) {
    const seed = b.slice(16, 48), tail = b.subarray(48);
    let emb = null;
    if (b.length === 83 && b[1] === 0x51 && tail[0] === 0x81 && tail[1] === 0x21 && tail[2] === 0x00) emb = tail.subarray(3);
    else if (b.length === 85 && b[1] === 0x53 && tail[0] === 0xa1 && tail[1] === 0x23 && tail[2] === 0x03 && tail[3] === 0x21 && tail[4] === 0x00) emb = tail.subarray(5);
    if (emb) { const pub = curvePub(isEd, seed); if (pub && same(emb, pub)) return seed; }
  }
  return null;
};
const gcm = (seal, a, k, use, data) => {
  const { o, name } = cipher(a); if (name !== "AES-GCM") throw unknown(name); const iv = bytes(o.iv), more = o.additionalData === undefined ? new Uint8Array(0) : bytes(o.additionalData), tag = o.tagLength === undefined ? 128 : +o.tagLength; if (tag !== 128) throw [32, 64, 96, 104, 112, 120].includes(tag) ? unknown("a tag of " + tag + " bits") : wrong("OperationError", "Not a length for a tag"); if (iv.length !== 12) throw unknown("an iv that is not 12 bytes");
  data = bytes(data); const r = N.seal(seal, open(k, name, use, "secret"), iv, more, data); if (!r) throw wrong("OperationError", seal ? "The data could not be encrypted" : "The data or the key is wrong"); return ownBuf(r);
};
const derive = (a, k, bits, use) => {
  const { o, name } = cipher(a);
  if (name === "X25519") {
    const priv = open(k, "X25519", use, "private");
    if (!o.public || !raws.has(o.public)) throw new TypeError("Not a CryptoKey");
    if (o.public.algorithm.name !== "X25519" || o.public.type !== "public") throw wrong("InvalidAccessError", "Public key does not match X25519");
    if (bits !== null && bits !== undefined && (!Number.isFinite(bits) || bits < 0 || bits > 256)) throw wrong("OperationError", "Invalid X25519 bit length");
    const shared = N.x25519Shared(priv, raws.get(o.public));
    if (!shared) throw wrong("OperationError", "X25519 shared secret is all zeros");
    if (bits === null || bits === undefined) return shared.slice();
    if (bits === 0) return new Uint8Array(0);
    const nb = Math.ceil(bits / 8), out = shared.slice(0, nb);
    if (bits % 8) out[nb - 1] &= 0xff << (8 - (bits % 8));
    return out;
  }
  if (name !== "PBKDF2" && name !== "HKDF") throw unknown(name);
  const raw = open(k, name, use, "secret"), h = HASH[hash(o.hash)], salt = bytes(o.salt), info = name === "HKDF" ? bytes(o.info) : new Uint8Array(0), turns = name === "PBKDF2" ? +o.iterations : 0;
  if (bits === null || bits === undefined || bits % 8) throw wrong("OperationError", "The length must be a number of whole bytes"); if (name === "PBKDF2" && !(turns >= 1 && turns <= 4294967295)) throw wrong("OperationError", "Not a number of iterations"); if (name === "HKDF" && bits / 8 > 255 * SIZE[h]) throw wrong("OperationError", "The length is too long"); if (!bits) return new Uint8Array(0);
  const r = N.derive(h, raw, salt, info, turns, bits / 8); if (!r) throw wrong("OperationError", "The bits could not be made"); return r;
};
const importKey = (format, data, a, extractable, usages) => {
  const { o, name, canon } = cipher(a);
  if (!["raw", "jwk", "pkcs8", "spki"].includes(format)) throw new TypeError("Not a format for a key");
  if (name === "ED25519" || name === "X25519") {
    const isEd = name === "ED25519", pubAllow = isEd ? ["verify"] : [], privAllow = isEd ? ["sign"] : ["deriveKey", "deriveBits"];
    if (format === "raw" || format === "spki") {
      const b = bytes(data), u = uses(usages, pubAllow, canon);
      const spkiPre = isEd ? ED25519_SPKI : X25519_SPKI;
      const raw = format === "raw" ? (b.length === 32 ? b : null) : (b.length === 44 && hasPre(b, spkiPre) ? b.slice(12) : null);
      if (!raw) throw wrong("DataError", "Invalid " + canon + " public key");
      return key(raw, "public", { name: canon }, extractable, u);
    }
    if (format === "pkcs8") {
      const b = bytes(data), u = uses(usages, privAllow, canon);
      if (!u.length) throw wrong("SyntaxError", "The key has no use");
      const raw = parsePkcs8(b, isEd);
      if (!raw) throw wrong("DataError", "Invalid " + canon + " PKCS#8 key");
      return key(raw, "private", { name: canon }, extractable, u);
    }
    if (data === null || typeof data !== "object" || ArrayBuffer.isView(data) || data instanceof ArrayBuffer) throw new TypeError("Not a JSON key");
    if (data.kty !== "OKP" || data.crv !== canon || (data.ext === false && extractable)) throw wrong("DataError", "The key does not fit");
    if (isEd && data.alg !== undefined && data.alg !== "Ed25519" && data.alg !== "EdDSA") throw wrong("DataError", "The key algorithm does not fit");
    const pub = unb64(data.x); if (pub.length !== 32) throw wrong("DataError", "Invalid OKP x");
    if (data.d !== undefined) {
      const u = uses(usages, privAllow, canon);
      if (!u.length) throw wrong("SyntaxError", "The key has no use");
      if (data.key_ops && !u.every((x) => data.key_ops.includes(x))) throw wrong("DataError", "The key_ops do not allow this use");
      const priv = unb64(data.d); if (priv.length !== 32) throw wrong("DataError", "Invalid OKP d");
      const expPub = curvePub(isEd, priv);
      if (!expPub || !same(pub, expPub)) throw wrong("DataError", "OKP public and private parts do not match");
      return key(priv, "private", { name: canon }, extractable, u);
    }
    const u = uses(usages, pubAllow, canon);
    if (data.key_ops && !u.every((x) => data.key_ops.includes(x))) throw wrong("DataError", "The key_ops do not allow this use");
    return key(pub, "public", { name: canon }, extractable, u);
  }
  const u = uses(usages, MAY[name], name); let raw;
  if (format === "raw") raw = bytes(data); else if (format === "jwk" && (name === "HMAC" || name === "AES-GCM")) { if (data === null || typeof data !== "object" || ArrayBuffer.isView(data) || data instanceof ArrayBuffer) throw new TypeError("Not a JSON key"); if (data.kty !== "oct" || data.ext === false && extractable || data.key_ops && !u.every((x) => data.key_ops.includes(x))) throw wrong("DataError", "The key does not fit"); raw = unb64(data.k); } else throw unknown(format + " for " + name);
  if (name === "AES-GCM") { if (raw.length !== 16 && raw.length !== 32) throw raw.length === 24 ? unknown("AES-GCM with 192 bits") : wrong("DataError", "An AES key has 16 or 32 bytes"); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(raw, "secret", { name, length: raw.length * 8 }, extractable, u); }
  if (name === "HMAC") { const h = hash(o.hash); if (!raw.length) throw wrong("DataError", "The key is empty"); if (o.length !== undefined && +o.length !== raw.length * 8) throw wrong("DataError", "The key has another length"); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(raw, "secret", { name, length: raw.length * 8, hash: { name: h } }, extractable, u); }
  if (extractable) throw wrong("SyntaxError", "This key can never be read"); if (!u.length) throw wrong("SyntaxError", "The key has no use"); return key(raw, "secret", { name }, false, u);
};
const exportKey = (format, k) => {
  if (!["raw", "jwk", "pkcs8", "spki"].includes(format)) throw new TypeError("Not a format for a key");
  if (!raws.has(k)) throw new TypeError("Not a CryptoKey");
  const up = k.algorithm.name.toUpperCase();
  if (!k.extractable) throw wrong("InvalidAccessError", "This key cannot be read");
  const raw = raws.get(k);
  if (up === "ED25519" || up === "X25519") {
    const isEd = up === "ED25519", canon = CANON[up];
    if (format === "raw") { if (k.type !== "public") throw wrong("InvalidAccessError", "Only public keys export as raw"); return raw.slice().buffer; }
    if (format === "spki") { if (k.type !== "public") throw wrong("InvalidAccessError", "Only public keys export as spki"); const b = new Uint8Array(44); b.set(isEd ? ED25519_SPKI : X25519_SPKI); b.set(raw, 12); return b.buffer; }
    if (format === "pkcs8") { if (k.type !== "private") throw wrong("InvalidAccessError", "Only private keys export as pkcs8"); const b = new Uint8Array(48); b.set(isEd ? ED25519_PKCS8 : X25519_PKCS8); b.set(raw, 16); return b.buffer; }
    const pub = k.type === "public" ? raw : curvePub(isEd, raw);
    const jwk = { kty: "OKP", crv: canon, x: b64(pub), key_ops: [...k.usages], ext: true };
    if (isEd) jwk.alg = "Ed25519";
    if (k.type === "private") jwk.d = b64(raw);
    return jwk;
  }
  if (up !== "HMAC" && up !== "AES-GCM") throw unknown(up);
  if (format === "raw") return raw.slice().buffer;
  if (format !== "jwk") throw unknown(format);
  return { kty: "oct", k: b64(raw), alg: up === "HMAC" ? "HS" + k.algorithm.hash.name.slice(4) : "A" + raw.length * 8 + "GCM", key_ops: [...k.usages], ext: true };
};
const generate = (a, extractable, usages) => {
  const { o, name, canon } = cipher(a);
  if (name === "ED25519" || name === "X25519") {
    const isEd = name === "ED25519", u = uses(usages, MAY[name], canon);
    const privU = u.filter((x) => isEd ? x === "sign" : (x === "deriveKey" || x === "deriveBits"));
    const pubU = u.filter((x) => isEd && x === "verify");
    if (!privU.length) throw wrong("SyntaxError", "The key has no use");
    const seed = G.crypto.getRandomValues(new Uint8Array(32)), pub = curvePub(isEd, seed);
    return { publicKey: key(pub, "public", { name: canon }, true, pubU), privateKey: key(seed, "private", { name: canon }, extractable, privU) };
  }
  if (name !== "HMAC" && name !== "AES-GCM") throw unknown(name);
  const u = uses(usages, MAY[name], name), h = name === "HMAC" ? hash(o.hash) : null, n = h ? hmacSize(o, h) : aesSize(+o.length);
  if (!u.length) throw wrong("SyntaxError", "The key has no use");
  return key(G.crypto.getRandomValues(new Uint8Array(n / 8)), "secret", h ? { name, length: n, hash: { name: h } } : { name, length: n }, extractable, u);
};
class SubtleCrypto {
  constructor() { if (!making) throw new TypeError("Illegal constructor"); }
  // The algorithm is read before the bytes are copied, because reading it can run code of the page
  async digest(a, d) { const h = HASH[hash(a)]; return ownBuf(N.digest(h, bytes(d))); }
  async sign(a, k, d) { const { name } = cipher(a); d = bytes(d); if (name === "ED25519") { const s = N.ed25519Sign(open(k, "ED25519", "sign", "private"), d); if (!s) throw wrong("OperationError", "Signing failed"); return ownBuf(s); } if (name !== "HMAC") throw unknown(name); const raw = open(k, name, "sign", "secret"); return ownBuf(N.hmac(HASH[k.algorithm.hash.name], raw, d)); }
  async verify(a, k, s, d) { const { name } = cipher(a); s = bytes(s); d = bytes(d); if (name === "ED25519") { const pub = open(k, "ED25519", "verify", "public"); return s.length === 64 && !!N.ed25519Verify(pub, d, s); } if (name !== "HMAC") throw unknown(name); const raw = open(k, name, "verify", "secret"); return same(s, N.hmac(HASH[k.algorithm.hash.name], raw, d)); }
  async encrypt(a, k, d) { return gcm(true, a, k, "encrypt", d); } async decrypt(a, k, d) { return gcm(false, a, k, "decrypt", d); }
  async generateKey(a, e, u) { return generate(a, e, u); } async importKey(f, d, a, e, u) { return importKey(String(f), d, a, e, u); } async exportKey(f, k) { return exportKey(String(f), k); }
  async deriveBits(a, k, n) { return ownBuf(derive(a, k, n, "deriveBits")); } async deriveKey(a, k, to, e, u) { const t = cipher(to), n = t.name === "HMAC" ? hmacSize(t.o, hash(t.o.hash)) : t.name === "AES-GCM" ? aesSize(+t.o.length) : 256; return importKey("raw", derive(a, k, n, "deriveKey"), to, e, u); }
  async wrapKey(f, k, w, a) { f = String(f); const x = exportKey(f, k); return gcm(true, a, w, "wrapKey", f === "jwk" ? N.utf8(JSON.stringify(x)) : new Uint8Array(x)); } async unwrapKey(f, d, w, a, to, e, u) { f = String(f); const b = new Uint8Array(gcm(false, a, w, "unwrapKey", d)); return importKey(f, f === "jwk" ? JSON.parse(N.fromUtf8(b)) : b, to, e, u); }
}
for (const C of [CryptoKey, SubtleCrypto]) { Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true }); Object.defineProperty(G, C.name, { value: C, writable: true, configurable: true }); }
making = true; const s = new SubtleCrypto(); making = false; return s;
}
