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
function greet(prefix, suffix) {
  return prefix + this.name + suffix;
}
const ctx = { name: "Vein" };
eq(greet.call(ctx, "Hi ", "!"), "Hi Vein!");
eq(greet.apply(ctx, ["Yo ", "?"]), "Yo Vein?");
const bound = greet.bind(ctx, "Hello ");
eq(bound("."), "Hello Vein.");
eq(bound.name, "bound greet");
eq(bound.length, 1);

// Bound constructor ignores bound `this` when invoked with `new`
function Point(x, y) { this.x = x; this.y = y; }
const BoundPoint = Point.bind({ x: 99 }, 5);
const p = new BoundPoint(6);
eq(p.x, 5);
eq(p.y, 6);
ok(p instanceof Point);
