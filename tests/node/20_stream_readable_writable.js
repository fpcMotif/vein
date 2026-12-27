const assert = require("node:assert/strict");
const { Readable, Writable, Transform } = require("node:stream");

const src = Readable.from(["hello", " ", "vein", "!"]);
const upper = new Transform({
  transform(chunk, _enc, cb) {
    cb(null, chunk.toString().toUpperCase());
  }
});
const chunks = [];
const sink = new Writable({
  write(chunk, _enc, cb) {
    chunks.push(chunk.toString());
    cb();
  }
});
sink.on("finish", () => {
  assert.equal(chunks.join(""), "HELLO VEIN!");
  console.log("stream_rw:ok");
});
src.pipe(upper).pipe(sink);
