const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

assert.throws(() => fs.readFileSync(path.join(process.cwd(), "does-not-exist-xyz")), (err) => {
  assert.equal(err.code, "ENOENT");
  return true;
});

const dir = fs.mkdtempSync(path.join(process.cwd(), "fs-err-"));
try {
  assert.throws(() => fs.mkdirSync(dir), (err) => err.code === "EEXIST");
  assert.throws(() => fs.readFileSync(dir), (err) => err.code === "EISDIR");
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
console.log("fs_errors:ok");
