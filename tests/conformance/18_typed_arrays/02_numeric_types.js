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
const i8 = new Int8Array([127, 128, -129]);
eq(i8[0], 127); eq(i8[1], -128); eq(i8[2], 127);
const u8c = new Uint8ClampedArray([-5, 128, 300]);
eq(u8c[0], 0); eq(u8c[1], 128); eq(u8c[2], 255);
const u16 = new Uint16Array([-1, 65536]);
eq(u16[0], 65535); eq(u16[1], 0);
const f32 = new Float32Array([1.5, -2.25]);
eq(f32[0], 1.5); eq(f32[1], -2.25);
const f64 = new Float64Array([Math.PI]);
eq(f64[0], Math.PI);
