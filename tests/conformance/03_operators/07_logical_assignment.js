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
let a = 0, b = 1, c = null, d = 0;
let calls = 0;
function val(v) { calls++; return v; }
a ||= val(10);
b ||= val(20);
eq(a, 10); eq(b, 1); eq(calls, 1);
b &&= val(30);
a = 0; a &&= val(40);
eq(b, 30); eq(a, 0); eq(calls, 2);
c ??= val(50);
d ??= val(60);
eq(c, 50); eq(d, 0); eq(calls, 3);

// Setter should NOT be invoked on short-circuit
let setCount = 0;
const obj = { get x() { return 1; }, set x(v) { setCount++; } };
obj.x ||= 2;
obj.x ??= 3;
eq(setCount, 0);
