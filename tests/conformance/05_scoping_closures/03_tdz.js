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
throws(ReferenceError, () => {
  let a = b;
  let b = 1;
});
throws(ReferenceError, () => {
  typeof tdzVar;
  let tdzVar = 1;
});
throws(ReferenceError, () => {
  const x = x + 1;
});
// Function referencing outer let before init
function test() {
  const f = () => v;
  throws(ReferenceError, f);
  let v = 42;
  eq(f(), 42);
}
test();
