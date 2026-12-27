const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const dir = fs.mkdtempSync(path.join(process.cwd(), "cjs-"));
try {
  fs.writeFileSync(path.join(dir, "a.js"), `
    exports.val = 10;
    exports.file = __filename;
    exports.dir = __dirname;
  `);
  fs.writeFileSync(path.join(dir, "data.json"), '{"k":42}');
  fs.mkdirSync(path.join(dir, "sub"));
  fs.writeFileSync(path.join(dir, "sub", "index.js"), "module.exports = (x) => x * 3;");

  const a1 = require(path.join(dir, "a"));
  const a2 = require(path.join(dir, "a.js"));
  assert.equal(a1, a2, "require cache returns same exports object");
  assert.equal(a1.val, 10);
  assert.ok(a1.file.endsWith("a.js"));
  assert.equal(a1.dir, dir);
  assert.equal(require(path.join(dir, "data.json")).k, 42);
  assert.equal(require(path.join(dir, "sub"))(7), 21);
  assert.ok(require.resolve(path.join(dir, "a")).endsWith("a.js"));
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
console.log("cjs_require:ok");
