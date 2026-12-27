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
const a = [10, 20, 30, 20, NaN];
eq(a.slice(1, 3).join(","), "20,30");
eq(a.slice(-2).length, 2);
eq(a.concat([40, 50]).length, 7);
eq(a.indexOf(20), 1);
eq(a.lastIndexOf(20), 3);
eq(a.indexOf(NaN), -1);
eq(a.includes(NaN), true);
eq(a.at(-1), NaN);
eq(a.at(-2), 20);
eq(a.find(x => x > 15), 20);
eq(a.findIndex(x => x > 15), 1);
eq(a.findLast(x => x === 20), 20);
eq(a.findLastIndex(x => x === 20), 3);
