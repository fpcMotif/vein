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
const a = { x: 1, y: 2 };
const b = { y: 20, z: 30 };
const merged = Object.assign({}, a, b);
eq(merged.x, 1); eq(merged.y, 20); eq(merged.z, 30);
const spread = { ...a, ...b, w: 40 };
eq(spread.x, 1); eq(spread.y, 20); eq(spread.z, 30); eq(spread.w, 40);
// Getters are invoked during spread/assign
let getterRan = 0;
const src = { get g() { getterRan++; return 77; } };
const copy = { ...src };
eq(copy.g, 77);
eq(getterRan, 1);
eq("value" in Object.getOwnPropertyDescriptor(copy, "g"), true);
