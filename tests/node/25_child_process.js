const assert = require("node:assert/strict");
const cp = require("node:child_process");

const res = cp.spawnSync("/bin/sh", ["-c", "echo out:$MY_VAR; echo err >&2; exit 0"], {
  encoding: "utf8",
  env: { ...process.env, MY_VAR: "vein42" }
});
assert.equal(res.status, 0);
assert.equal(res.stdout.trim(), "out:vein42");
assert.equal(res.stderr.trim(), "err");

const child = cp.spawn("/bin/sh", ["-c", "printf async-ok"]);
let out = "";
child.stdout.on("data", (d) => { out += d.toString(); });
child.on("close", (code) => {
  assert.equal(code, 0);
  assert.equal(out, "async-ok");
  console.log("child_process:ok");
});
