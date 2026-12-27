function eq(a, b, msg) {
  if (!Object.is(a, b)) throw new Error((msg || "eq") + ": got " + String(a) + ", expected " + String(b));
}
function ok(v, msg) {
  if (!v) throw new Error(msg || "assertion failed");
}
function throws(Ctor, fn, msg) {
  try { fn(); } catch (e) {
    if (!(e instanceof Ctor)) throw new Error((msg || "throws") + ": got " + (e && e.name) + ", expected " + Ctor.name);
    return;
  }
  throw new Error((msg || "throws") + ": did not throw " + Ctor.name);
}
// Default sort is lexicographic UTF-16
eq([10, 2, 1, 20].sort().join(","), "1,10,2,20");
eq([10, 2, 1, 20].sort((a, b) => a - b).join(","), "1,2,10,20");
// ES2019 guaranteed sort stability
const items = [];
for (let i = 0; i < 30; i++) items.push({ k: i % 3, idx: i });
items.sort((a, b) => a.k - b.k);
for (let i = 1; i < items.length; i++) {
  if (items[i - 1].k === items[i].k) {
    ok(items[i - 1].idx < items[i].idx, "sort must be stable");
  }
}
