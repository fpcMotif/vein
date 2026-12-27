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
const res = JSON.parse('{"a":1,"b":2,"drop":3}', (k, v) => {
  if (k === "drop") return undefined;
  return typeof v === "number" ? v * 10 : v;
});
eq(res.a, 10);
eq(res.b, 20);
eq("drop" in res, false);
