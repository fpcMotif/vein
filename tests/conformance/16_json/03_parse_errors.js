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
throws(SyntaxError, () => JSON.parse(""));
throws(SyntaxError, () => JSON.parse("{a:1}"));
throws(SyntaxError, () => JSON.parse("[1,2,]"));
throws(SyntaxError, () => JSON.parse("'single'"));
throws(SyntaxError, () => JSON.parse("01"));
throws(SyntaxError, () => JSON.parse("undefined"));
