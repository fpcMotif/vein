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
const a = [1, 2, 3, 4, 5];
eq(a.map(x => x * x).join(","), "1,4,9,16,25");
eq(a.filter(x => x % 2 === 1).join(","), "1,3,5");
eq(a.reduce((acc, x) => acc + x, 0), 15);
eq(a.reduce((acc, x) => acc + x), 15);
eq(a.reduceRight((acc, x) => acc + String(x), ""), "54321");
eq(a.some(x => x > 4), true);
eq(a.some(x => x > 9), false);
eq(a.every(x => x > 0), true);
eq(a.every(x => x < 5), false);
throws(TypeError, () => [].reduce((a, b) => a + b));
