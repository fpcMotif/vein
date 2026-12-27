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
const varFns = [];
for (var i = 0; i < 3; i++) varFns.push(() => i);
eq(varFns.map(f => f()).join(","), "3,3,3");

const letFns = [];
for (let j = 0; j < 3; j++) letFns.push(() => j);
eq(letFns.map(f => f()).join(","), "0,1,2");
