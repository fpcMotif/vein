// Deterministic synthetic DNA RegExp matching & substitution benchmark
const alphabet = "acgt";
let seed = 42;
const chunks = [];
for (let i = 0; i < 4000; i++) {
  let line = "";
  for (let j = 0; j < 60; j++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    line += alphabet[(seed >>> 24) & 3];
  }
  chunks.push(line);
}
const dna = chunks.join("\n");
const cleaned = dna.replace(/\n/g, "");

const variants = [
  /agggtaaa|tttaccct/g,
  /[cgt]gggtaaa|tttaccc[acg]/g,
  /a[act]ggtaaa|tttacc[agt]t/g,
  /ag[act]gtaaa|tttac[agt]ct/g,
  /agg[act]taaa|ttta[agt]cct/g,
  /aggg[acg]aaa|ttt[cgt]ccct/g,
  /agggt[cgt]aa|tt[acg]accct/g,
  /agggta[cgt]a|t[acg]taccct/g,
  /agggtaa[cgt]|[acg]ttaccct/g,
];

let count = 0;
for (let i = 0; i < variants.length; i++) {
  const m = cleaned.match(variants[i]);
  if (m) count += m.length;
}
const sub = cleaned
  .replace(/tHa[Nt]/g, "<4>")
  .replace(/aND|caN|Ha[DS]|WaS/g, "<3>")
  .replace(/a[NSt]|BY/g, "<2>")
  .replace(/aggg/g, "(AGGG)");

console.log("RESULT:" + count + ":" + sub.length);
