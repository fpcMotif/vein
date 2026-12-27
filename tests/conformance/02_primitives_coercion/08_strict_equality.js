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
eq(1 === 1, true);
eq(1 === "1", false);
eq(0 === -0, true);
eq(NaN === NaN, false);
eq(null === undefined, false);
eq(null === null, true);
eq(undefined === undefined, true);
eq(1n === 1, false);
eq(1n === 1n, true);
const o = {};
eq(o === o, true);
eq({} === {}, false);
const s = Symbol("a");
eq(s === s, true);
eq(Symbol("a") === Symbol("a"), false);
