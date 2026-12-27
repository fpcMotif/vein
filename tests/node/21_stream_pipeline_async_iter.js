const assert = require("node:assert/strict");
const { Readable, PassThrough } = require("node:stream");
const { pipeline } = require("node:stream/promises");

(async () => {
  const pt = new PassThrough();
  const collected = [];
  const consumer = (async () => {
    for await (const chunk of pt) collected.push(chunk.toString());
  })();
  await pipeline(Readable.from(["a", "b", "c"]), pt);
  await consumer;
  assert.equal(collected.join(""), "abc");
  console.log("stream_pipeline:ok");
})();
