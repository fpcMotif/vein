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
const a = new Set([1, 2, 3]);
const b = new Set([2, 3, 4]);
eq([...a.union(b)].join(","), "1,2,3,4");
eq([...a.intersection(b)].join(","), "2,3");
eq([...a.difference(b)].join(","), "1");
eq([...a.symmetricDifference(b)].join(","), "1,4");
eq(new Set([1, 2]).isSubsetOf(a), true);
eq(a.isSupersetOf(new Set([2, 3])), true);
eq(a.isDisjointFrom(new Set([4, 5])), true);
eq(a.isDisjointFrom(b), false);
