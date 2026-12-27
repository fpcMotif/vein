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
const x = 10, y = 20;
eq(`sum=${x + y}`, "sum=30");
eq(`multi
line`, "multi\nline");
eq(`nested=${`a${1 + 2}b`}`, "nested=a3b");
function tag(strings, ...vals) {
  return strings.raw.join("|") + "::" + vals.join(",");
}
eq(tag`a\nb${1}c\td${2}e`, "a\\nb|c\\td|e::1,2");
