// Streams. This file only runs when a page first asks for one of these classes.
(function (G, N) {
"use strict";
const later = () => { let ok, no; const p = new Promise((a, b) => { ok = a; no = b; }); p.catch(() => {}); return { p, ok, no }; };
const sizeOf = (s, c) => s && s.size ? s.size(c) : 1;
const mark = (s) => s && s.highWaterMark !== undefined ? +s.highWaterMark : 1;

class ReadableStream {
  constructor(src = {}, strategy) {
    this._q = []; this._size = 0; this._state = "readable"; this._error = undefined; this._reads = []; this._reader = null; this._asking = false; this._again = false; this._end = false;
    this._src = src; this._hwm = strategy && strategy.highWaterMark !== undefined ? +strategy.highWaterMark : src.type === "bytes" ? 0 : 1; this._strategy = strategy; this._up = false;
    const s = this;
    this._c = {
      get desiredSize() { return s._state === "errored" ? null : s._state === "closed" ? 0 : s._hwm - s._size; }, byobRequest: null,
      enqueue(chunk) {
        if (s._end || s._state !== "readable") throw new TypeError("The stream is closed");
        if (s._reads.length) s._reads.shift().ok({ value: chunk, done: false });
        else { const n = sizeOf(s._strategy, chunk); s._q.push([chunk, n]); s._size += n; }
        s._pull();
      },
      close() { if (s._end || s._state !== "readable") throw new TypeError("The stream is closed"); s._end = true; if (!s._q.length) s._close(); },
      error(e) { s._fail(e); },
    };
    const r = src.start ? src.start(this._c) : undefined;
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
    if (this._state === "closed") return Promise.resolve(); if (this._state === "errored") return Promise.reject(this._error);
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
  values(o) { const r = this.getReader(), keep = o && o.preventCancel; return { next: async () => { const x = await r.read(); if (x.done) r.releaseLock(); return x; }, return: async (value) => { if (!keep) await r.cancel(value); r.releaseLock(); return { value, done: true }; }, [Symbol.asyncIterator]() { return this; } }; }
  [Symbol.asyncIterator](o) { return this.values(o); }
  static from(it) { const i = it[Symbol.asyncIterator] ? it[Symbol.asyncIterator]() : it[Symbol.iterator](); return new ReadableStream({ async pull(c) { const { value, done } = await i.next(); if (done) c.close(); else c.enqueue(await value); }, cancel(w) { return i.return && i.return(w); } }, { highWaterMark: 0 }); }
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
    this._sink = sink; this._strategy = strategy; this._hwm = mark(strategy); this._q = []; this._size = 0; this._state = "writable"; this._error = undefined; this._writer = null; this._busy = false; this._ending = null; this._abort = new AbortController();
    this._ready = later(); this._closed = later(); this._roomy();
    this._ctl = { error: (e) => this._fail(e), signal: this._abort.signal };
    let r; r = sink.start ? sink.start(this._ctl) : undefined;
    this._busy = true; Promise.resolve(r).then(() => { this._busy = false; this._next(); }, (e) => { this._busy = false; this._fail(e); });
  }
  _roomy() { if (this._size < this._hwm) this._ready.ok(); }
  _fail(e) { if (this._state !== "writable") return; this._state = "errored"; this._error = e; for (const x of this._q.splice(0)) x.l.no(e); if (this._ending) this._ending.no(e); this._ready.no(e); this._ready = later(); this._ready.no(e); this._closed.no(e); }
  _next() {
    if (this._busy || this._state !== "writable") return;
    const x = this._q[0];
    if (!x) { if (!this._ending) return; this._busy = true; let r; try { r = this._sink.close ? this._sink.close() : undefined; } catch (e) { r = Promise.reject(e); } Promise.resolve(r).then(() => { this._busy = false; this._state = "closed"; this._ending.ok(); this._closed.ok(); }, (e) => { this._busy = false; this._fail(e); }); return; }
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
  get ready() { return this._of((s) => s._ready.p); } get closed() { return this._of((s) => s._closed.p); }
  get desiredSize() { const s = this._s; return s._state === "errored" ? null : s._state === "closed" ? 0 : s._hwm - s._size; }
  write(c) { return this._of((s) => s._write(c)); } close() { return this._of((s) => s._close()); } abort(why) { return this._of((s) => s._stop(why)); }
  releaseLock() { if (this._s) { this._s._writer = null; this._s = null; } }
}

class TransformStream {
  constructor(t = {}, ws, rs) {
    let c, room = later(); const me = this;
    this.readable = new ReadableStream({ start(x) { c = x; }, pull() { room.ok(); room = later(); }, cancel(why) { me.writable._stop(why); return t.cancel && t.cancel(why); } }, rs || { highWaterMark: 0 });
    const ctl = { enqueue: (x) => c.enqueue(x), error: (e) => { c.error(e); this.writable._fail(e); }, terminate: () => { c.close(); this.writable._fail(new TypeError("The stream was ended")); }, get desiredSize() { return c.desiredSize; } };
    let up;
    this.writable = new WritableStream({
      start() { up = t.start ? t.start(ctl) : undefined; return up; },
      async write(x) { if (c.desiredSize <= 0 && !me.readable._reads.length) await room.p; try { if (t.transform) await t.transform(x, ctl); else ctl.enqueue(x); } catch (e) { c.error(e); throw e; } },
      async close() { try { if (t.flush) await t.flush(ctl); if (me.readable._state === "readable" && !me.readable._end) c.close(); } catch (e) { c.error(e); throw e; } },
      abort(e) { c.error(e); },
    }, ws);
  }
}
class CountQueuingStrategy { constructor(o) { this.highWaterMark = o.highWaterMark; } size() { return 1; } }
class ByteLengthQueuingStrategy { constructor(o) { this.highWaterMark = o.highWaterMark; } size(c) { return c.byteLength; } }
class TextEncoderStream extends TransformStream { constructor() { const e = new TextEncoder(); let high = ""; super({ transform(s, c) { s = high + s; high = ""; if (/[\ud800-\udbff]$/.test(s)) { high = s.slice(-1); s = s.slice(0, -1); } if (s) c.enqueue(e.encode(s)); }, flush(c) { if (high) c.enqueue(e.encode(high)); } }); this.encoding = "utf-8"; } }
class TextDecoderStream extends TransformStream { constructor(l, o) { const d = new TextDecoder(l, o); super({ transform(b, c) { const s = d.decode(b, { stream: true }); if (s) c.enqueue(s); }, flush(c) { const s = d.decode(); if (s) c.enqueue(s); } }); this.encoding = d.encoding; } }
const FORMATS = { gzip: 1, deflate: 2, "deflate-raw": 3 };
const isAB = (b) => b instanceof ArrayBuffer || Object.prototype.toString.call(b) === "[object ArrayBuffer]";
const toChunk = (b) => {
  if (isAB(b)) { if (b.detached) throw new TypeError("Detached ArrayBuffer"); return new Uint8Array(b.slice(0)); }
  if (ArrayBuffer.isView(b)) { if (b.buffer.detached) throw new TypeError("Detached ArrayBuffer"); return new Uint8Array(b.buffer, b.byteOffset, b.byteLength).slice(); }
  throw new TypeError("Expected BufferSource");
};
const concatChunks = (parts, total) => {
  if (!parts.length) return new Uint8Array(0);
  if (parts.length === 1) return parts[0];
  const out = new Uint8Array(total); let at = 0;
  for (const p of parts) { out.set(p, at); at += p.byteLength; }
  return out;
};
const makeCodecStream = (argc, format, compress) => {
  if (!argc) throw new TypeError("1 argument required");
  const key = String(format), fmt = Object.hasOwn(FORMATS, key) ? FORMATS[key] : 0;
  if (!fmt) throw new TypeError("Unsupported compression format: " + key);
  const parts = []; let total = 0;
  return new TransformStream({
    transform(chunk) { const u = toChunk(chunk); if (u.byteLength) { parts.push(u); total += u.byteLength; } },
    flush(c) {
      const all = concatChunks(parts, total); parts.length = 0;
      const out = compress ? N.compress(fmt, all) : N.decompress(fmt, all);
      if (!out) throw new TypeError(compress ? "Compression failed" : "Corrupt compressed stream");
      if (out.byteLength) c.enqueue(out);
    },
  });
};
class CompressionStream { constructor(format) { this._t = makeCodecStream(arguments.length, format, true); } get readable() { return this._t.readable; } get writable() { return this._t.writable; } }
class DecompressionStream { constructor(format) { this._t = makeCodecStream(arguments.length, format, false); } get readable() { return this._t.readable; } get writable() { return this._t.writable; } }
for (const C of [CompressionStream, DecompressionStream]) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true });
return { ReadableStream, ReadableStreamDefaultReader, WritableStream, WritableStreamDefaultWriter, TransformStream, CountQueuingStrategy, ByteLengthQueuingStrategy, TextEncoderStream, TextDecoderStream, CompressionStream, DecompressionStream };
})
