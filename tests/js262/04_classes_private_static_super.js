/*---
esid: sec-class-definitions
description: >
  Class definitions, #private fields, #private methods/accessors, ergonomic brand checks (#x in obj),
  static fields, static initialization blocks, derived super() & super.prop, and new.target.
features: [class-fields-private, class-methods-private, class-static-block, class-fields-private-in]
---*/

// 1. Static initialization blocks & static fields run in source evaluation order
const initOrder = [];
class StaticOrder {
  static a = (initOrder.push("field-a"), 10);
  static #secret = (initOrder.push("priv-secret"), 32);
  static exposedFromBlock;
  static {
    initOrder.push("block-1:" + this.a);
    this.exposedFromBlock = this.a + this.#secret;
  }
  static b = (initOrder.push("field-b:" + this.exposedFromBlock), 99);
  static {
    initOrder.push("block-2:" + this.b);
  }
  static readSecret() {
    return this.#secret;
  }
}
assert.compareArray(
  initOrder,
  ["field-a", "priv-secret", "block-1:10", "field-b:42", "block-2:99"],
  "Static fields and static blocks execute strictly in interleaved textual order"
);
assert.sameValue(StaticOrder.exposedFromBlock, 42, "Static block accesses private static field via `this`");
assert.sameValue(StaticOrder.readSecret(), 32, "Static method reads private static field");

// 2. Instance private fields, private methods, private getters/setters, and `#field in obj`
class Vault {
  #pin;
  #balance = 0;

  constructor(pin, initial = 0) {
    this.#pin = pin;
    this.#setBalance(initial);
  }

  #validate(pin) {
    return pin === this.#pin;
  }

  #setBalance(val) {
    if (val < 0) throw new RangeError("negative");
    this.#balance = val;
  }

  get #formatted() {
    return "$" + this.#balance;
  }

  deposit(pin, amount) {
    if (!this.#validate(pin)) throw new Error("bad pin");
    this.#setBalance(this.#balance + amount);
    return this.#formatted;
  }

  static isVault(candidate) {
    return typeof candidate === "object" && candidate !== null && #balance in candidate && #validate in candidate;
  }
}

const v = new Vault(1234, 50);
assert.sameValue(v.deposit(1234, 25), "$75", "Private method, private setter-helper, and private getter work together");
assert.sameValue(Vault.isVault(v), true, "Ergonomic brand check `#field in obj` returns true for genuine instance");
assert.sameValue(Vault.isVault({}), false, "Ergonomic brand check returns false for plain object");
assert.sameValue(Vault.isVault(Object.create(v)), false, "Private fields are not inherited across prototype chain");
assert.sameValue(Object.keys(v).length, 0, "Private fields are not visible in Object.keys");
assert.sameValue(Reflect.ownKeys(v).length, 0, "Private fields are not visible in Reflect.ownKeys");

// Accessing private field on wrong receiver throws TypeError
const readWrongReceiver = Vault.prototype.deposit;
assert.throws(TypeError, () => {
  readWrongReceiver.call({}, 1234, 10);
}, "Accessing private member on non-branded object throws TypeError");

// 3. Inheritance, `super()`, `super.method()`, static `super`, and `new.target`
const targetChain = [];
class BaseShape {
  kind = "base";
  constructor(scale) {
    targetChain.push(new.target.name);
    this.scale = scale;
  }
  describe() {
    return `Base(${this.scale})`;
  }
  static category() {
    return "Geometry";
  }
}

class Polygon extends BaseShape {
  // Public field initializer runs right after super() returns!
  kind = "polygon";
  constructor(sides, scale = 1) {
    // Accessing `this` before super() in derived constructor throws ReferenceError
    let threwBeforeSuper = false;
    try {
      void this;
    } catch (e) {
      threwBeforeSuper = e instanceof ReferenceError;
    }
    super(scale);
    this.threwBeforeSuper = threwBeforeSuper;
    this.sides = sides;
  }
  describe() {
    return `${super.describe()}->Polygon(${this.sides})`;
  }
  static category() {
    return `${super.category()}:2D`;
  }
}

const poly = new Polygon(6, 3);
assert.sameValue(poly.threwBeforeSuper, true, "Reading `this` before super() throws ReferenceError");
assert.sameValue(poly.kind, "polygon", "Derived class field overwrites base field after super()");
assert.sameValue(poly.describe(), "Base(3)->Polygon(6)", "super.method() invokes base prototype method with derived `this`");
assert.sameValue(Polygon.category(), "Geometry:2D", "Static super.method() invokes base constructor static method");
assert.sameValue(Object.getPrototypeOf(Polygon), BaseShape, "Derived constructor[[Prototype]] is Base constructor");
assert.sameValue(targetChain[0], "Polygon", "new.target inside base constructor reflects derived target");

// 4. Derived constructor returning explicit object overrides `this`
const customOverride = { custom: true };
class OverridingDerived extends BaseShape {
  constructor() {
    return customOverride;
  }
}
assert.sameValue(new OverridingDerived(), customOverride, "Derived constructor may return an object without calling super()");

assert.throws(TypeError, () => {
  class BadPrimitiveReturn extends BaseShape {
    constructor() {
      super(1);
      return 42;
    }
  }
  new BadPrimitiveReturn();
}, "Derived constructor returning non-undefined primitive throws TypeError");

// 5. Class constructors cannot be invoked without `new`, and methods are non-enumerable
assert.throws(TypeError, () => {
  BaseShape(1);
}, "Calling class constructor without `new` throws TypeError");
assert.sameValue(Object.getOwnPropertyDescriptor(Polygon.prototype, "describe").enumerable, false, "Class prototype methods are non-enumerable");
