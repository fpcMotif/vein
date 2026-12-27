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
const a = [3, 1, 2];
eq(a.toReversed().join(","), "2,1,3");
eq(a.toSorted((x, y) => x - y).join(","), "1,2,3");
eq(a.toSpliced(1, 1, 9, 8).join(","), "3,9,8,2");
eq(a.with(1, 99).join(","), "3,99,2");
eq(a.with(-1, 77).join(","), "3,1,77");
eq(a.join(","), "3,1,2", "original untouched");
throws(RangeError, () => a.with(5, 0));
