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
const a = new Int32Array([5, 1, 4, 2, 3]);
a.sort();
eq(a.join(","), "1,2,3,4,5");
eq(a.map(x => x * 2).join(","), "2,4,6,8,10");
eq(a.filter(x => x > 2).join(","), "3,4,5");
eq(a.reduce((s, x) => s + x, 0), 15);
eq(a.find(x => x > 3), 4);
a.fill(9, 1, 3);
eq(a.join(","), "1,9,9,4,5");
