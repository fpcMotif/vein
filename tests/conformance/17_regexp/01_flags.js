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
eq(/abc/i.test("AbC"), true);
eq(/^b/m.test("a\nb"), true);
eq(/^b/.test("a\nb"), false);
eq(/a.b/s.test("a\nb"), true);
eq(/a.b/.test("a\nb"), false);
const r = new RegExp("foo", "gi");
eq(r.global, true);
eq(r.ignoreCase, true);
eq(r.flags, "gi");
