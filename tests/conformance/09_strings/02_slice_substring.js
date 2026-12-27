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
const s = "abcdef";
eq(s.slice(1, 4), "bcd");
eq(s.slice(-3), "def");
eq(s.slice(4, 1), "");
eq(s.substring(1, 4), "bcd");
eq(s.substring(4, 1), "bcd");
eq(s.substring(-5, 2), "ab");
eq(s.at(-1), "f");
eq(s.at(10), undefined);
