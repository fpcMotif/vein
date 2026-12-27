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
eq(1 + 2, 3);
eq("1" + 2, "12");
eq(1 + "2", "12");
eq(1 + 2 + "3", "33");
eq("1" + 2 + 3, "123");
eq(10 - 3, 7);
eq("10" - "3", 7);
eq(6 * 7, 42);
eq(7 / 2, 3.5);
eq(7 % 3, 1);
eq(-7 % 3, -1);
eq(7 % -3, 1);
eq(-7 % -3, -1);
eq(2 ** 10, 1024);
eq(2 ** 3 ** 2, 512, "right-associative **");
eq((-2) ** 3, -8);
eq(NaN ** 0, 1);
eq(1 ** Infinity, NaN);
