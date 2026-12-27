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
eq(/^\d{2,4}$/.test("123"), true);
eq(/^\d{2,4}$/.test("1"), false);
eq("abbbbc".match(/ab+?/)[0], "ab");
eq("abbbbc".match(/ab+/)[0], "abbbb");
eq("word123".match(/\w+/)[0], "word123");
eq("a1 b2".match(/[^\s]+/g).join(","), "a1,b2");
