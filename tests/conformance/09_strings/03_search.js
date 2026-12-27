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
const s = "hello world hello";
eq(s.indexOf("hello"), 0);
eq(s.indexOf("hello", 1), 12);
eq(s.lastIndexOf("hello"), 12);
eq(s.includes("world"), true);
eq(s.includes("xyz"), false);
eq(s.startsWith("hello"), true);
eq(s.startsWith("world", 6), true);
eq(s.endsWith("hello"), true);
eq(s.endsWith("world", 11), true);
