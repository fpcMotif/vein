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
const m = new Map([["a", 1], ["b", 2]]);
const seen = [];
for (const [k, v] of m) {
  seen.push(k + v);
  if (k === "a") { m.delete("b"); m.set("c", 3); }
}
eq(seen.join(","), "a1,c3");
