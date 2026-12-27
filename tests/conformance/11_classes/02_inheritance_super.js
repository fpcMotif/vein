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
class Animal {
  constructor(name) { this.name = name; }
  speak() { return this.name + " makes a noise"; }
  static kind() { return "animal"; }
}
class Dog extends Animal {
  constructor(name, breed) {
    super(name);
    this.breed = breed;
  }
  speak() { return super.speak() + " (woof)"; }
  static kind() { return super.kind() + ":dog"; }
}
const d = new Dog("Rex", "Lab");
eq(d.speak(), "Rex makes a noise (woof)");
eq(Dog.kind(), "animal:dog");
ok(d instanceof Dog && d instanceof Animal);
