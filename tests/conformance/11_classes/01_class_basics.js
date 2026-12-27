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
class Point {
  constructor(x, y) { this.x = x; this.y = y; }
  distSq() { return this.x * this.x + this.y * this.y; }
  static origin() { return new Point(0, 0); }
}
const p = new Point(3, 4);
eq(p.distSq(), 25);
eq(Point.origin().distSq(), 0);
throws(TypeError, () => Point(1, 2), "class constructor requires new");
eq(Object.getOwnPropertyDescriptor(Point.prototype, "distSq").enumerable, false);
