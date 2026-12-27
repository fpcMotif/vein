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
const falsy = [false, 0, -0, 0n, "", null, undefined, NaN];
for (let i = 0; i < falsy.length; i++) {
  eq(Boolean(falsy[i]), false, "falsy idx " + i);
  eq(!falsy[i], true);
}
const truthy = [true, 1, -1, 1n, "0", "false", " ", {}, [], function() {}, Symbol()];
for (let i = 0; i < truthy.length; i++) {
  eq(Boolean(truthy[i]), true, "truthy idx " + i);
  eq(!!truthy[i], true);
}
