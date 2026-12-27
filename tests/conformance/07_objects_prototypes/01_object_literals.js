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
const k = "dyn", x = 1, y = 2;
const o = {
  x,
  y,
  [k]: 3,
  [1 + 2]: "three",
  sum() { return this.x + this.y + this.dyn; },
  _v: 10,
  get v() { return this._v; },
  set v(n) { this._v = n * 2; }
};
eq(o.sum(), 6);
eq(o[3], "three");
eq(o.v, 10);
o.v = 7;
eq(o.v, 14);
