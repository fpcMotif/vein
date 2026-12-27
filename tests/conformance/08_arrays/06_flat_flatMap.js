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
eq([1, [2, [3, [4]]]].flat().length, 3);
eq([1, [2, [3, [4]]]].flat(2).length, 4);
eq([1, [2, [3, [4]]]].flat(Infinity).join(","), "1,2,3,4");
eq([1, , 3].flat().join(","), "1,3");
eq([1, 2, 3].flatMap(x => [x, x * 10]).join(","), "1,10,2,20,3,30");
