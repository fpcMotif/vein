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
class Box {
  #val;
  static #secret = 99;
  constructor(v) { this.#val = v; }
  #double() { return this.#val * 2; }
  get value() { return this.#double(); }
  static hasBox(o) { return #val in o; }
  static getSecret() { return Box.#secret; }
}
const b = new Box(21);
eq(b.value, 42);
eq(Box.hasBox(b), true);
eq(Box.hasBox({}), false);
eq(Box.getSecret(), 99);
eq(Object.keys(b).length, 0);
