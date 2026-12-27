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
eq("foo bar foo".replace("foo", "baz"), "baz bar foo");
eq("foo bar foo".replaceAll("foo", "baz"), "baz bar baz");
eq("abc".replace("b", "[$&:$`:$']"), "a[b:a:c]c");
eq("a1b2".replace(/(\w)(\d)/g, "$2$1"), "1a2b");
eq("a1b2".replace(/\d/g, (m, off) => String(Number(m) + off)), "a2b5");
throws(TypeError, () => "abc".replaceAll(/a/, "x"), "replaceAll non-global regex throws");
