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
const obj = {
  val: 42,
  getVal() {
    const arrow = () => this.val;
    return arrow();
  }
};
eq(obj.getVal(), 42);
const add = (a, b) => a + b;
eq(add(3, 4), 7);
const makeObj = x => ({ x });
eq(makeObj(9).x, 9);
throws(TypeError, () => new add(1, 2));
eq("prototype" in add, false);
