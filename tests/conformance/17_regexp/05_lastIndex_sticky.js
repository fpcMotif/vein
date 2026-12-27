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
const g = /a/g;
eq(g.exec("aba").index, 0);
eq(g.lastIndex, 1);
eq(g.exec("aba").index, 2);
eq(g.lastIndex, 3);
eq(g.exec("aba"), null);
eq(g.lastIndex, 0);

const y = /b/y;
y.lastIndex = 1;
eq(y.test("aba"), true);
eq(y.lastIndex, 2);
eq(y.test("aba"), false);
eq(y.lastIndex, 0);
