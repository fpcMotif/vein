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
const a = [1, 2, 3];
eq(a.length, 3);
a.length = 1;
eq(a.length, 1);
eq(a[1], undefined);
a.length = 4;
eq(a.length, 4);
eq(1 in a, false);
a[10] = 99;
eq(a.length, 11);
eq(5 in a, false);
eq(a[10], 99);
