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
eq(encodeURIComponent("a b&c=1/2?3"), "a%20b%26c%3D1%2F2%3F3");
eq(decodeURIComponent("a%20b%26c%3D1%2F2%3F3"), "a b&c=1/2?3");
eq(encodeURI("https://example.com/a b?x=1&y=2#h"), "https://example.com/a%20b?x=1&y=2#h");
eq(decodeURI("https://example.com/a%20b"), "https://example.com/a b");
throws(URIError, () => decodeURIComponent("%E0%A4%A"));
throws(URIError, () => encodeURI("\uD800"));
