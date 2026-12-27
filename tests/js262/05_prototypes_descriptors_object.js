/*---
esid: sec-fundamental-objects
description: >
  Prototype chains, property descriptors, non-configurable invariants, Object.freeze/seal/preventExtensions,
  Object.assign, Object.is, Object.hasOwn, Object.fromEntries, and Object.groupBy.
features: [Object.hasOwn, Object.groupBy]
---*/

// 1. Null-prototype dictionaries & prototype chain mutation
const dict = Object.create(null, {
  id: { value: "root", writable: true, enumerable: true, configurable: true },
});
assert.sameValue(Object.getPrototypeOf(dict), null, "Object.create(null) has null prototype");
assert.sameValue("toString" in dict, false, "Null-prototype object does not inherit Object.prototype.toString");
assert.sameValue(Object.hasOwn(dict, "id"), true, "Object.hasOwn works safely on null-prototype objects");

const protoA = { greet() { return "A:" + this.name; } };
const protoB = { greet() { return "B:" + this.name; } };
const inst = Object.assign(Object.create(protoA), { name: "vein" });
assert.sameValue(inst.greet(), "A:vein", "Initial prototype lookup");
Object.setPrototypeOf(inst, protoB);
assert.sameValue(inst.greet(), "B:vein", "Dynamic Object.setPrototypeOf updates delegation");

// Cyclic prototype chain rejection
const cyc1 = {};
const cyc2 = Object.create(cyc1);
assert.throws(TypeError, () => {
  Object.setPrototypeOf(cyc1, cyc2);
}, "Cyclic [[Prototype]] chain throws TypeError");

// 2. Property descriptors: defaults, transitions, and non-configurable invariants
const target = {};
Object.defineProperty(target, "hidden", { value: 10 });
const dHidden = Object.getOwnPropertyDescriptor(target, "hidden");
assert.sameValue(dHidden.writable, false, "Default writable is false");
assert.sameValue(dHidden.enumerable, false, "Default enumerable is false");
assert.sameValue(dHidden.configurable, false, "Default configurable is false");

// Non-configurable writable: true -> writable: false is ALLOWED, reverse is FORBIDDEN!
const stepLock = {};
Object.defineProperty(stepLock, "x", { value: 1, writable: true, configurable: false });
Object.defineProperty(stepLock, "x", { value: 2, writable: false });
assert.sameValue(stepLock.x, 2, "Non-configurable writable property can be updated and made non-writable");
assert.throws(TypeError, () => {
  Object.defineProperty(stepLock, "x", { writable: true });
}, "Non-configurable non-writable property cannot become writable again");
assert.throws(TypeError, () => {
  Object.defineProperty(stepLock, "x", { get() { return 2; } });
}, "Non-configurable data property cannot convert to accessor");

// 3. Accessor descriptors & Object.getOwnPropertyDescriptors preserving getters/setters
let backing = 5;
const withAcc = {
  a: 1,
  get doubled() { return backing * 2; },
  set doubled(v) { backing = v / 2; },
};
const clonedWithDescriptors = Object.defineProperties({}, Object.getOwnPropertyDescriptors(withAcc));
backing = 9;
assert.sameValue(clonedWithDescriptors.doubled, 18, "getOwnPropertyDescriptors + defineProperties preserves live getter");
clonedWithDescriptors.doubled = 30;
assert.sameValue(backing, 15, "Cloned setter updates backing state");

// 4. Object.preventExtensions / seal / freeze integrity levels
const sObj = { p: 1 };
assert.sameValue(Object.isExtensible(sObj), true, "Plain object starts extensible");
Object.seal(sObj);
assert.sameValue(Object.isExtensible(sObj), false, "Sealed object is not extensible");
assert.sameValue(Object.isSealed(sObj), true, "Object.isSealed returns true");
assert.sameValue(Object.isFrozen(sObj), false, "Sealed object with writable property is not frozen");
sObj.p = 42;
assert.sameValue(sObj.p, 42, "Existing writable property on sealed object remains writable");

Object.freeze(sObj);
assert.sameValue(Object.isFrozen(sObj), true, "Object.isFrozen returns true after freeze");
assert.sameValue(Object.getOwnPropertyDescriptor(sObj, "p").writable, false, "Frozen property is non-writable");

// 5. Object.assign invokes getters on source and setters on target, skipping non-enumerables
const assignLog = [];
const assignDest = {
  set prop(v) { assignLog.push("set:" + v); },
};
const sym = Symbol("enumerableSym");
const hiddenSym = Symbol("hiddenSym");
const assignSrc = Object.defineProperties(
  {
    get prop() { assignLog.push("get"); return 99; },
    [sym]: "visible-sym",
  },
  {
    secret: { value: "no", enumerable: false },
    [hiddenSym]: { value: "no-sym", enumerable: false },
  }
);
Object.assign(assignDest, null, undefined, assignSrc);
assert.compareArray(assignLog, ["get", "set:99"], "Object.assign triggers source getter and target setter");
assert.sameValue(assignDest[sym], "visible-sym", "Object.assign copies enumerable symbol properties");
assert.sameValue(Object.hasOwn(assignDest, "secret"), false, "Object.assign ignores non-enumerable strings");
assert.sameValue(Object.hasOwn(assignDest, hiddenSym), false, "Object.assign ignores non-enumerable symbols");

// 6. Object.is, Object.entries / Object.fromEntries, and Object.groupBy
assert.sameValue(Object.is(NaN, NaN), true, "Object.is(NaN, NaN) is true");
assert.sameValue(Object.is(+0, -0), false, "Object.is(+0, -0) is false");
assert.sameValue(Object.is(-0, -0), true, "Object.is(-0, -0) is true");

const roundtrip = Object.fromEntries(new Map([["k1", 10], ["k2", 20]]));
assert.sameValue(roundtrip.k1 + roundtrip.k2, 30, "Object.fromEntries consumes Map entries");

const grouped = Object.groupBy(
  [
    { name: "a", kind: "even", v: 2 },
    { name: "b", kind: "odd", v: 3 },
    { name: "c", kind: "even", v: 4 },
  ],
  (item, idx) => `${item.kind}:${idx >= 0}`
);
assert.sameValue(Object.getPrototypeOf(grouped), null, "Object.groupBy returns null-prototype object");
assert.sameValue(grouped["even:true"].length, 2, "Object.groupBy buckets matching items");
assert.sameValue(grouped["odd:true"][0].v, 3, "Object.groupBy preserves element references");
