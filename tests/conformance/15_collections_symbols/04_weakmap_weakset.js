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
const wm = new WeakMap();
const k1 = {}, k2 = {};
wm.set(k1, "v1").set(k2, "v2");
eq(wm.get(k1), "v1");
eq(wm.has(k2), true);
wm.delete(k1);
eq(wm.has(k1), false);
throws(TypeError, () => wm.set(123, "bad"));

const ws = new WeakSet();
ws.add(k1);
eq(ws.has(k1), true);
ws.delete(k1);
eq(ws.has(k1), false);
throws(TypeError, () => ws.add("prim"));
