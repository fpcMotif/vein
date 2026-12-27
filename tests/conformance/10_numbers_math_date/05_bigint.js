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
eq(10n + 20n, 30n);
eq(10n - 25n, -15n);
eq(1000000000000000000n * 1000000000000000000n, 1000000000000000000000000000000000000n);
eq(7n / 2n, 3n);
eq(-7n / 2n, -3n);
eq(7n % 3n, 1n);
eq(2n ** 64n, 18446744073709551616n);
eq((0b1100n & 0b1010n), 0b1000n);
eq((1n << 100n) >> 100n, 1n);
eq(BigInt.asUintN(8, 257n), 1n);
eq(BigInt.asIntN(8, 128n), -128n);
throws(TypeError, () => 1n + 1);
throws(TypeError, () => +1n);
throws(RangeError, () => 1n / 0n);
throws(RangeError, () => 2n ** -1n);
