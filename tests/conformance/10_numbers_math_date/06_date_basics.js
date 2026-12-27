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
const d = new Date(Date.UTC(2025, 0, 15, 12, 30, 45, 500));
eq(d.getUTCFullYear(), 2025);
eq(d.getUTCMonth(), 0);
eq(d.getUTCDate(), 15);
eq(d.getUTCHours(), 12);
eq(d.getUTCMinutes(), 30);
eq(d.getUTCSeconds(), 45);
eq(d.getUTCMilliseconds(), 500);
eq(d.toISOString(), "2025-01-15T12:30:45.500Z");
eq(d.toJSON(), "2025-01-15T12:30:45.500Z");
eq(Date.parse("2025-01-15T12:30:45.500Z"), d.getTime());
