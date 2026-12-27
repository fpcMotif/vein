// Dense Array map / filter / reduce pipeline benchmark (100k elements x 5)
const N = 100000;
const base = new Array(N);
for (let i = 0; i < N; i++) base[i] = (i * 7 + 13) % 1000;

let checksum = 0;
for (let iter = 0; iter < 5; iter++) {
  const mapped = base.map((x) => x * 3 + 1);
  const filtered = mapped.filter((x) => (x & 1) === 0);
  const sum = filtered.reduce((acc, x) => acc + x, 0);
  checksum += sum;
}
console.log("RESULT:" + checksum);
