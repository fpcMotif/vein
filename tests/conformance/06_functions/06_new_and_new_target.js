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
function Foo(v) {
  this.v = v;
  this.isNew = new.target === Foo;
}
const a = new Foo(7);
eq(a.v, 7);
eq(a.isNew, true);

// Returning object overrides `this`; returning primitive does not
function RetObj() { this.x = 1; return { x: 2 }; }
function RetPrim() { this.x = 1; return 42; }
eq(new RetObj().x, 2);
eq(new RetPrim().x, 1);

function checkTarget() { return new.target; }
eq(checkTarget(), undefined);
eq(new checkTarget(), checkTarget);
