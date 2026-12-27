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
function classify(n) {
  if (n < 0) return "neg";
  else if (n === 0) return "zero";
  else return "pos";
}
eq(classify(-5), "neg");
eq(classify(0), "zero");
eq(classify(3), "pos");
// Dangling else binds to innermost if
let r = "none";
if (true)
  if (false) r = "a";
  else r = "b";
eq(r, "b");
