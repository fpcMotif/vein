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
const obj = { a: { b: { c: 42 }, arr: [10, 20], fn(x) { return this.b.c + x; } } };
eq(obj?.a?.b?.c, 42);
eq(obj?.missing?.b?.c, undefined);
eq(obj?.a?.arr?.[1], 20);
eq(obj?.missing?.[0], undefined);
eq(obj?.a?.fn?.(8), 50);
eq(obj?.a?.nofn?.(8), undefined);

let side = 0;
const n = null;
eq(n?.[side++], undefined);
eq(n?.(side++), undefined);
eq(side, 0, "short-circuit skips arg evaluation");
eq(delete obj?.missing?.x, true);
