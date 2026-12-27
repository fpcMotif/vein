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
const [a, , b = 10, ...rest] = [1, 2, undefined, 4, 5];
eq(a, 1); eq(b, 10); eq(rest.join(","), "4,5");
const [[x, [y]]] = [[7, [8]]];
eq(x, 7); eq(y, 8);
