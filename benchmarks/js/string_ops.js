// String operations: concat, slice, indexOf, split, join, replace
const base = "The quick brown fox jumps over the lazy dog 0123456789 ";
let checksum = 0;
for (let iter = 0; iter < 200; iter++) {
  let s = "";
  for (let i = 0; i < 64; i++) s += base;
  const parts = s.split(" ");
  const joined = parts.join("-");
  const idx = joined.indexOf("lazy-dog");
  const sub = joined.slice(idx, idx + 40);
  const rep = sub.replaceAll("-", "_");
  checksum += parts.length + joined.length + idx + rep.length;
}
console.log("RESULT:" + checksum);
