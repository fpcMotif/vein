const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const base = fs.mkdtempSync(path.join(process.cwd(), "fs-sync-"));
try {
  const sub = path.join(base, "a", "b");
  fs.mkdirSync(sub, { recursive: true });
  assert.equal(fs.existsSync(sub), true);

  const f1 = path.join(sub, "hello.txt");
  fs.writeFileSync(f1, "hello");
  fs.appendFileSync(f1, " world");
  assert.equal(fs.readFileSync(f1, "utf8"), "hello world");
  assert.deepStrictEqual(fs.readFileSync(f1), Buffer.from("hello world"));

  const st = fs.statSync(f1);
  assert.equal(st.isFile(), true);
  assert.equal(st.isDirectory(), false);
  assert.equal(st.size, 11);

  const f2 = path.join(sub, "copy.txt");
  fs.copyFileSync(f1, f2);
  const f3 = path.join(sub, "moved.txt");
  fs.renameSync(f2, f3);
  assert.equal(fs.existsSync(f2), false);
  assert.equal(fs.readFileSync(f3, "utf8"), "hello world");

  const entries = fs.readdirSync(sub).sort();
  assert.deepStrictEqual(entries, ["hello.txt", "moved.txt"]);
  assert.ok(fs.realpathSync(f1).endsWith("hello.txt"));

  fs.unlinkSync(f3);
  assert.equal(fs.existsSync(f3), false);
} finally {
  fs.rmSync(base, { recursive: true, force: true });
}
assert.equal(fs.existsSync(base), false);
console.log("fs_sync:ok");
