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
eq(0, 0);
eq(42, 42);
eq(0xff, 255);
eq(0X10, 16);
eq(0b1010, 10);
eq(0B1111, 15);
eq(0o77, 63);
eq(0O10, 8);
eq(1_000_000, 1000000);
eq(0xff_ff, 65535);
eq(0b1010_0101, 165);
eq(1.5e2, 150);
eq(.5, 0.5);
eq(5., 5);
eq(1e-3, 0.001);
eq(1_2.3_4e+1_0, 12.34e10);
eq(123_456n, 123456n);
eq(0xffn, 255n);
eq(0b101n, 5n);
eq(0o77n, 63n);
