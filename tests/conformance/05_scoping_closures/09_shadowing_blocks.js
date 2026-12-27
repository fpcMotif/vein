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
let x = "global";
function test(x) {
  eq(x, "param");
  {
    let x = "block1";
    eq(x, "block1");
    {
      const x = "block2";
      eq(x, "block2");
    }
    eq(x, "block1");
  }
  eq(x, "param");
}
test("param");
eq(x, "global");
