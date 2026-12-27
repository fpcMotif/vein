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
function* inner() {
  yield "a";
  yield "b";
  return "DONE";
}
function* outer() {
  yield 1;
  const r = yield* inner();
  yield r;
  yield* [2, 3];
}
eq([...outer()].join(","), "1,a,b,DONE,2,3");
