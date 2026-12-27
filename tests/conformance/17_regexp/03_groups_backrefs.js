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
const m = "2026-12-27".match(/(?<y>\d{4})-(?<m>\d{2})-(?<d>\d{2})/);
eq(m[1], "2026");
eq(m.groups.y, "2026");
eq(m.groups.m, "12");
eq(m.groups.d, "27");
eq(/(\w+)-\1/.test("ha-ha"), true);
eq(/(\w+)-\1/.test("ha-ho"), false);
eq(/(?:foo)(bar)/.exec("foobar")[1], "bar");
