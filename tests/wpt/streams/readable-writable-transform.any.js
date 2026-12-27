// META: global=window,worker
"use strict";

async function collectStream(rs) {
  const out = [];
  const reader = rs.getReader();
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      out.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  return out;
}

promise_test(async () => {
  let step = 0;
  const rs = new ReadableStream({
    start(c) {
      c.enqueue("init");
    },
    pull(c) {
      if (step < 3) c.enqueue(`pull-${++step}`);
      else c.close();
    },
  });

  assert_false(rs.locked);
  const r = rs.getReader();
  assert_true(rs.locked);
  assert_throws_js(TypeError, () => rs.getReader(), "Second getReader on locked stream throws TypeError");
  r.releaseLock();
  assert_false(rs.locked);

  const items = await collectStream(rs);
  assert_array_equals(items, ["init", "pull-1", "pull-2", "pull-3"]);
}, "ReadableStream start, lazy pull, reader locking, and releaseLock");

promise_test(async () => {
  let cancelReason = null;
  const rs = new ReadableStream({
    pull(c) {
      c.enqueue(1);
    },
    cancel(reason) {
      cancelReason = reason;
    },
  });
  const reader = rs.getReader();
  const first = await reader.read();
  assert_equals(first.value, 1);
  await reader.cancel("stop-now");
  assert_equals(cancelReason, "stop-now");
  const after = await reader.read();
  assert_true(after.done);
}, "ReadableStream cancellation forwards reason to underlying source");

promise_test(async () => {
  const src = ReadableStream.from(["a", "b", "c"]);
  const [branch1, branch2] = src.tee();
  assert_true(src.locked, "tee() locks source stream");
  const [out1, out2] = await Promise.all([collectStream(branch1), collectStream(branch2)]);
  assert_array_equals(out1, ["a", "b", "c"]);
  assert_array_equals(out2, ["a", "b", "c"]);
}, "ReadableStream.from and tee() dual branch delivery");

promise_test(async () => {
  const seen = [];
  const rs = ReadableStream.from([10, 20, 30]);
  for await (const x of rs) {
    seen.push(x);
  }
  assert_array_equals(seen, [10, 20, 30]);
}, "ReadableStream async iterator (for await...of)");

promise_test(async () => {
  const written = [];
  let closed = false;
  const ws = new WritableStream(
    {
      async write(chunk) {
        await Promise.resolve();
        written.push(chunk);
      },
      close() {
        closed = true;
      },
    },
    new CountQueuingStrategy({ highWaterMark: 2 })
  );

  const writer = ws.getWriter();
  assert_equals(writer.desiredSize, 2);
  const p1 = writer.write("first");
  const p2 = writer.write("second");
  assert_less_than_equal(writer.desiredSize, 0, "Backpressure reflected in desiredSize <= 0");
  await Promise.all([p1, p2]);
  await writer.close();
  await writer.closed;
  assert_array_equals(written, ["first", "second"]);
  assert_true(closed);
}, "WritableStream write ordering, CountQueuingStrategy backpressure, and close()");

promise_test(async () => {
  const upperWithIndex = new TransformStream({
    start(c) {
      c.enqueue("HEADER");
    },
    transform(chunk, c) {
      c.enqueue(chunk.toUpperCase());
    },
    flush(c) {
      c.enqueue("FOOTER");
    },
  });

  const result = await collectStream(ReadableStream.from(["one", "two"]).pipeThrough(upperWithIndex));
  assert_array_equals(result, ["HEADER", "ONE", "TWO", "FOOTER"]);
}, "TransformStream start, transform, flush, and pipeThrough");

promise_test(async () => {
  // Split surrogate pair "🚀" ("\uD83D" + "\uDE80") across two chunks in TextEncoderStream
  // and split 4-byte UTF-8 sequence across 1-byte chunks in TextDecoderStream
  const encodedChunks = await collectStream(
    ReadableStream.from(["A\uD83D", "\uDE80Z"]).pipeThrough(new TextEncoderStream())
  );
  const merged = new Uint8Array(encodedChunks.reduce((n, b) => n + b.byteLength, 0));
  let offset = 0;
  for (const b of encodedChunks) {
    merged.set(b, offset);
    offset += b.byteLength;
  }
  assert_array_equals(merged, [0x41, 0xf0, 0x9f, 0x9a, 0x80, 0x5a]);

  const singleBytes = [...merged].map((b) => Uint8Array.of(b));
  const decodedParts = await collectStream(
    ReadableStream.from(singleBytes).pipeThrough(new TextDecoderStream())
  );
  assert_equals(decodedParts.join(""), "A🚀Z");
}, "TextEncoderStream split surrogate pair and TextDecoderStream 1-byte streaming");

test(() => {
  const bls = new ByteLengthQueuingStrategy({ highWaterMark: 1024 });
  assert_equals(bls.highWaterMark, 1024);
  assert_equals(bls.size(new Uint8Array(64)), 64);
}, "ByteLengthQueuingStrategy reports byteLength");

promise_test(async (t) => {
  const rs = new ReadableStream({
    start(c) {
      c.enqueue("x");
    },
  });
  const reader = rs.getReader();
  t.add_cleanup(() => reader.releaseLock());
  await promise_rejects_js(t, TypeError, rs.cancel("locked"), "Canceling a locked ReadableStream rejects with TypeError");
}, "ReadableStream.prototype.cancel() rejects with TypeError while locked");

promise_test(async () => {
  const out = [];
  let closed = false;
  const dest = new WritableStream({
    write(v) {
      out.push(v);
    },
    close() {
      closed = true;
    },
  });
  await ReadableStream.from([1, 2]).pipeTo(dest, { preventClose: true });
  assert_false(closed, "preventClose keeps destination WritableStream open");
  await ReadableStream.from([3, 4]).pipeTo(dest);
  assert_true(closed);
  assert_array_equals(out, [1, 2, 3, 4]);
}, "ReadableStream.prototype.pipeTo({ preventClose: true }) allows sequential piping");

promise_test(async (t) => {
  const boom = new Error("source-exploded");
  let abortedWith = null;
  const badSrc = new ReadableStream({
    pull() {
      throw boom;
    },
  });
  const sink = new WritableStream({
    abort(reason) {
      abortedWith = reason;
    },
  });
  await promise_rejects_exactly(t, boom, badSrc.pipeTo(sink));
  assert_equals(abortedWith, boom);
}, "pipeTo propagates source error to WritableStream abort()");

promise_test(async (t) => {
  const ac = new AbortController();
  const reason = new Error("user-aborted-pipe");
  ac.abort(reason);
  const src = ReadableStream.from([1, 2, 3]);
  const sink = new WritableStream({ write() {} });
  await promise_rejects_exactly(t, reason, src.pipeTo(sink, { signal: ac.signal }));
}, "pipeTo aborts immediately when passed an already-aborted AbortSignal");
