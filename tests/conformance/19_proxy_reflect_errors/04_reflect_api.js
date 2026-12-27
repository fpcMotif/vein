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
const o = { a: 1 };
eq(Reflect.get(o, "a"), 1);
eq(Reflect.set(o, "b", 2), true);
eq(Reflect.has(o, "b"), true);
eq(Reflect.ownKeys(o).join(","), "a,b");
eq(Reflect.deleteProperty(o, "a"), true);
eq(Reflect.has(o, "a"), false);
eq(Reflect.apply(Math.max, null, [3, 9, 1]), 9);
const d = Reflect.construct(Date, [Date.UTC(2025, 0, 1)]);
eq(d.getUTCFullYear(), 2025);
