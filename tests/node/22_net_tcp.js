const assert = require("node:assert/strict");
const net = require("node:net");

const server = net.createServer((socket) => {
  socket.on("data", (buf) => {
    socket.end("echo:" + buf.toString());
  });
});

server.listen(0, "127.0.0.1", () => {
  const { port } = server.address();
  const client = net.createConnection({ host: "127.0.0.1", port }, () => {
    client.write("ping");
  });
  let received = "";
  client.on("data", (d) => { received += d.toString(); });
  client.on("end", () => {
    assert.equal(received, "echo:ping");
    server.close(() => console.log("net_tcp:ok"));
  });
});
