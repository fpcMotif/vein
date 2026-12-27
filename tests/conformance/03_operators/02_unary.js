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
eq(+"42", 42);
eq(-"42", -42);
eq(-0, -0);
eq(~0, -1);
eq(~-1, 0);
eq(~5, -6);
eq(!true, false);
eq(!0, true);
eq(void 0, undefined);
eq(void (1 + 2), undefined);
const o = { a: 1, b: 2 };
eq(delete o.a, true);
eq("a" in o, false);
eq(delete o.nonexistent, true);
