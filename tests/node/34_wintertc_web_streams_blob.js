const assert = require("node:assert/strict");

(async () => {
  const rs = new ReadableStream({
    start(controller) {
      controller.enqueue("hello ");
      controller.enqueue("streams");
      controller.close();
    }
  });
  const ts = new TransformStream({
    transform(chunk, controller) {
      controller.enqueue(chunk.toUpperCase());
    }
  });
  const reader = rs.pipeThrough(ts).getReader();
  let out = "";
  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    out += value;
  }
  assert.equal(out, "HELLO STREAMS");

  const blob = new Blob(["abc", "def"], { type: "text/plain" });
  assert.equal(blob.size, 6);
  assert.equal(await blob.text(), "abcdef");

  const h = new Headers({ "X-Test": "1" });
  h.append("x-test", "2");
  assert.equal(h.get("x-test"), "1, 2");

  const resp = new Response(JSON.stringify({ ok: 1 }), {
    status: 200,
    headers: { "content-type": "application/json" }
  });
  assert.deepStrictEqual(await resp.json(), { ok: 1 });
  console.log("wintertc_web_streams_blob:ok");
})();
