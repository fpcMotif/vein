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
const tagged = { [Symbol.toStringTag]: "VeinObj" };
eq(Object.prototype.toString.call(tagged), "[object VeinObj]");

const noSpread = [1, 2];
noSpread[Symbol.isConcatSpreadable] = false;
const c = [0].concat(noSpread);
eq(c.length, 2);
eq(c[1], noSpread);
