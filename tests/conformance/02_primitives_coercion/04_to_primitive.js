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
const obj1 = {
  [Symbol.toPrimitive](hint) {
    if (hint === "number") return 42;
    if (hint === "string") return "forty-two";
    return "default";
  }
};
eq(+obj1, 42);
eq(`${obj1}`, "forty-two");
eq(obj1 + "", "default");

const obj2 = { valueOf() { return 7; }, toString() { return "seven"; } };
eq(obj2 + 1, 8);
eq(String(obj2), "seven");

const obj3 = { valueOf() { return {}; }, toString() { return "99"; } };
eq(+obj3, 99);

const bad = { valueOf() { return {}; }, toString() { return {}; } };
throws(TypeError, () => +bad);
