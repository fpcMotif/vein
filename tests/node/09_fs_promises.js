const assert = require("node:assert/strict");
const fsp = require("node:fs/promises");
const path = require("node:path");

(async () => {
  const dir = await fsp.mkdtemp(path.join(process.cwd(), "fsp-"));
  try {
    const f = path.join(dir, "data.json");
    await fsp.writeFile(f, JSON.stringify({ ok: true }));
    await fsp.appendFile(f, "\n");
    const txt = await fsp.readFile(f, "utf8");
    assert.deepStrictEqual(JSON.parse(txt.trim()), { ok: true });
    const st = await fsp.stat(f);
    assert.equal(st.isFile(), true);
    const names = await fsp.readdir(dir);
    assert.deepStrictEqual(names, ["data.json"]);
  } finally {
    await fsp.rm(dir, { recursive: true, force: true });
  }
  console.log("fs_promises:ok");
})();
