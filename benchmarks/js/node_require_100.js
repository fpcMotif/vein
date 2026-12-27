// Node CJS require() 100-module dependency graph benchmark
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vein-bench-req-"));
const N = 100;
let total = 0;
try {
  for (let i = 0; i < N; i++) {
    const dep = i > 0 ? `const prev = require('./m_${i - 1}.js');\n` : "const prev = { val: 0 };\n";
    const body = `${dep}module.exports = { id: ${i}, val: prev.val + ${i + 1} };\n`;
    fs.writeFileSync(path.join(dir, `m_${i}.js`), body);
  }
  const top = require(path.join(dir, `m_${N - 1}.js`));
  total = top.val;
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
if (total !== (N * (N + 1)) / 2) throw new Error("bad sum: " + total);
console.log("RESULT:" + total);
