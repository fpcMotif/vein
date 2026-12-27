// META: global=window,worker
"use strict";

async function pipeBytes(chunks, stream) {
  const writer = stream.writable.getWriter();
  const writeDone = (async () => {
    for (const c of chunks) {
      await writer.write(c);
    }
    await writer.close();
  })();

  const reader = stream.readable.getReader();
  const parts = [];
  let total = 0;
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    parts.push(value);
    total += value.byteLength;
  }
  await writeDone;
  const out = new Uint8Array(total);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.byteLength;
  }
  return out;
}

for (const format of ["gzip", "deflate", "deflate-raw"]) {
  promise_test(async () => {
    assert_implements(typeof CompressionStream === "function", "CompressionStream must be defined");
    assert_implements(typeof DecompressionStream === "function", "DecompressionStream must be defined");

    const text = `Vein ${format} streaming test — `.repeat(200) + "🚀é€";
    const plain = new TextEncoder().encode(text);

    // Split input into small chunks to test streaming state across boundaries
    const inChunks = [];
    for (let i = 0; i < plain.length; i += 97) {
      inChunks.push(plain.subarray(i, Math.min(plain.length, i + 97)));
    }

    const compressed = await pipeBytes(inChunks, new CompressionStream(format));
    assert_less_than(compressed.byteLength, plain.byteLength, `${format} compresses repetitive input`);
    if (format === "gzip") {
      assert_equals(compressed[0], 0x1f, "Gzip magic byte 0");
      assert_equals(compressed[1], 0x8b, "Gzip magic byte 1");
    }

    const outChunks = [];
    for (let i = 0; i < compressed.length; i += 31) {
      outChunks.push(compressed.subarray(i, Math.min(compressed.length, i + 31)));
    }
    const restored = await pipeBytes(outChunks, new DecompressionStream(format));
    assert_equals(new TextDecoder().decode(restored), text);
  }, `CompressionStream and DecompressionStream multi-chunk roundtrip (${format})`);
}

promise_test(async () => {
  assert_implements(typeof CompressionStream === "function", "CompressionStream must be defined");
  const compressed = await pipeBytes([], new CompressionStream("gzip"));
  const restored = await pipeBytes([compressed], new DecompressionStream("gzip"));
  assert_equals(restored.byteLength, 0);
}, "CompressionStream and DecompressionStream empty input roundtrip");

test(() => {
  assert_implements(typeof CompressionStream === "function", "CompressionStream must be defined");
  assert_throws_js(TypeError, () => {
    new CompressionStream("unsupported-algo-lz99");
  });
  assert_throws_js(TypeError, () => {
    new DecompressionStream("unsupported-algo-lz99");
  });
}, "CompressionStream and DecompressionStream throw TypeError on unsupported format");
