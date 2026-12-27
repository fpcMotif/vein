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
const key = "dyn";
const { a, b: renamed, c = 30, [key]: d, nested: { e }, ...rest } = {
  a: 1, b: 2, dyn: 4, nested: { e: 5 }, extra: 6
};
eq(a, 1); eq(renamed, 2); eq(c, 30); eq(d, 4); eq(e, 5); eq(rest.extra, 6);
eq("a" in rest, false);
