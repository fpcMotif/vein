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
const ctors = [Error, TypeError, RangeError, ReferenceError, SyntaxError, URIError, EvalError];
for (const C of ctors) {
  const e = new C("msg");
  ok(e instanceof C && e instanceof Error);
  eq(e.name, C.name);
  eq(e.message, "msg");
  eq(typeof e.stack, "string");
}
const agg = new AggregateError([new Error("a"), new Error("b")], "multi");
ok(agg instanceof AggregateError && agg instanceof Error);
eq(agg.errors.length, 2);
eq(agg.message, "multi");
