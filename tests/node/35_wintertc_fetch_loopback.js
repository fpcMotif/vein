const assert = require("node:assert/strict");
const http = require("node:http");

const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => { body += c; });
  req.on("end", () => {
    res.writeHead(200, { "content-type": "application/json", "x-got": req.headers["x-send"] || "" });
    res.end(JSON.stringify({ method: req.method, path: req.url, body }));
  });
});

server.listen(0, "127.0.0.1", async () => {
  const { port } = server.address();
  try {
    const r = await fetch(`http://127.0.0.1:${port}/hello`, {
      method: "POST",
      headers: { "x-send": "vein" },
      body: "fetch-body"
    });
    assert.equal(r.status, 200);
    assert.equal(r.headers.get("x-got"), "vein");
    const data = await r.json();
    assert.deepStrictEqual(data, { method: "POST", path: "/hello", body: "fetch-body" });
  } finally {
    server.close();
  }
  console.log("wintertc_fetch:ok");
});
