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
eq(Array.isArray([]), true);
eq(Array.isArray({ length: 0 }), false);
eq(Array.of(3).length, 1);
eq(Array.of(3)[0], 3);
eq(Array.from("abc").join("-"), "a-b-c");
eq(Array.from({ length: 4 }, (_, i) => i * 2).join(","), "0,2,4,6");
eq(Array.from(new Set([1, 2, 2, 3])).join(","), "1,2,3");
