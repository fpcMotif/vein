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
eq(0b1100 & 0b1010, 0b1000);
eq(0b1100 | 0b1010, 0b1110);
eq(0b1100 ^ 0b1010, 0b0110);
eq(1 << 4, 16);
eq(1 << 32, 1, "shift count masked by 0x1f");
eq(-8 >> 1, -4);
eq(-8 >>> 1, 2147483644);
eq(-1 >>> 0, 4294967295);
