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
const s1 = Symbol("desc");
const s2 = Symbol("desc");
eq(s1 === s2, false);
eq(s1.description, "desc");
eq(s1.toString(), "Symbol(desc)");
const g1 = Symbol.for("global.key");
const g2 = Symbol.for("global.key");
eq(g1 === g2, true);
eq(Symbol.keyFor(g1), "global.key");
eq(Symbol.keyFor(s1), undefined);
const o = { [s1]: 42, a: 1 };
eq(Object.keys(o).join(","), "a");
eq(Object.getOwnPropertySymbols(o)[0], s1);
