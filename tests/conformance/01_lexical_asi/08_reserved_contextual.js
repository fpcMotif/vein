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
// Contextual keywords usable as identifiers
let async = 1, await = 2, let_ = 3, of = 4, get = 5, set = 6, from = 7, as = 8, target = 9;
eq(async + await + let_ + of + get + set + from + as + target, 45);
// Reserved words allowed as property names
const obj = { if: 1, for: 2, class: 3, return: 4, null: 5, true: 6 };
eq(obj.if + obj.for + obj.class + obj.return + obj.null + obj.true, 21);
