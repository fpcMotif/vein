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
eq(JSON.stringify({ a: 1, b: undefined, c: () => {}, d: Symbol() }), '{"a":1}');
eq(JSON.stringify([1, undefined, NaN, Infinity]), "[1,null,null,null]");
eq(JSON.stringify(undefined), undefined);
eq(JSON.stringify({ toJSON() { return { ok: true }; } }), '{"ok":true}');
const cyc = {}; cyc.self = cyc;
throws(TypeError, () => JSON.stringify(cyc));
throws(TypeError, () => JSON.stringify(1n));
