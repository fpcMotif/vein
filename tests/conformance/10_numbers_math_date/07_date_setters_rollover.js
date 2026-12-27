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
const d = new Date(Date.UTC(2024, 1, 28)); // 2024 is leap year
d.setUTCDate(d.getUTCDate() + 1);
eq(d.getUTCMonth(), 1);
eq(d.getUTCDate(), 29);
d.setUTCDate(d.getUTCDate() + 1);
eq(d.getUTCMonth(), 2);
eq(d.getUTCDate(), 1);
const inv = new Date(NaN);
eq(Number.isNaN(inv.getTime()), true);
throws(RangeError, () => inv.toISOString());
eq(inv.toJSON(), null);
