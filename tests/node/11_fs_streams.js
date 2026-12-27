const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const dir = fs.mkdtempSync(path.join(process.cwd(), "fs-stream-"));
const src = path.join(dir, "src.txt");
const dst = path.join(dir, "dst.txt");
const payload = "0123456789abcdef".repeat(2048);
fs.writeFileSync(src, payload);

const rs = fs.createReadStream(src, { highWaterMark: 1024 });
const ws = fs.createWriteStream(dst);
ws.on("finish", () => {
  const out = fs.readFileSync(dst, "utf8");
  assert.equal(out, payload);
  fs.rmSync(dir, { recursive: true, force: true });
  console.log("fs_streams:ok");
});
rs.pipe(ws);
