const assert = require("node:assert/strict");
const http = require("node:http");

const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => { body += c; });
  req.on("end", () => {
    res.writeHead(201, { "content-type": "application/json", "x-echo": req.headers["x-req"] || "" });
    res.end(JSON.stringify({ method: req.method, url: req.url, body }));
  });
});

server.listen(0, "127.0.0.1", () => {
  const { port } = server.address();
  const req = http.request(
    { hostname: "127.0.0.1", port, path: "/api/test?a=1", method: "POST", headers: { "x-req": "hello" } },
    (res) => {
      assert.equal(res.statusCode, 201);
      assert.equal(res.headers["x-echo"], "hello");
      let out = "";
      res.on("data", (c) => { out += c; });
      res.on("end", () => {
        const parsed = JSON.parse(out);
        assert.deepStrictEqual(parsed, { method: "POST", url: "/api/test?a=1", body: "payload-123" });
        server.close(() => console.log("http_server_client:ok"));
      });
    }
  );
  req.end("payload-123");
});
