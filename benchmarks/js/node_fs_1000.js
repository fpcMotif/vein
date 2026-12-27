// Node FS benchmark: write, stat, read, and remove 1,000 small files in temp dir
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vein-bench-fs-"));
const N = 1000;
let bytesRead = 0;
try {
  for (let i = 0; i < N; i++) {
    const f = path.join(dir, "f_" + i + ".txt");
    fs.writeFileSync(f, "line:" + i + ":payload-0123456789abcdef\n");
  }
  for (let i = 0; i < N; i++) {
    const f = path.join(dir, "f_" + i + ".txt");
    const st = fs.statSync(f);
    const data = fs.readFileSync(f, "utf8");
    bytesRead += st.size + data.length;
  }
  for (let i = 0; i < N; i++) {
    fs.unlinkSync(path.join(dir, "f_" + i + ".txt"));
  }
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
console.log("RESULT:" + bytesRead);
