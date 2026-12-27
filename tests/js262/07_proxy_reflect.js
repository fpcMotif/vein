/*---
esid: sec-reflection
description: >
  Proxy exotic objects (all 13 traps), Proxy invariant enforcement, Proxy.revocable,
  and Reflect receiver forwarding (Reflect.get / Reflect.set / Reflect.construct / Reflect.apply).
---*/

// 1. All 13 Proxy traps + recording trace
const trapsHit = [];
const baseFn = function targetFn(x) {
  if (new.target) {
    this.constructedVal = x;
  }
  return x * 2;
};
baseFn.alpha = 10;
baseFn.removable = true;

const handler = {
  getPrototypeOf(t) {
    trapsHit.push("getPrototypeOf");
    return Reflect.getPrototypeOf(t);
  },
  setPrototypeOf(t, p) {
    trapsHit.push("setPrototypeOf");
    return Reflect.setPrototypeOf(t, p);
  },
  isExtensible(t) {
    trapsHit.push("isExtensible");
    return Reflect.isExtensible(t);
  },
  preventExtensions(t) {
    trapsHit.push("preventExtensions");
    return Reflect.preventExtensions(t);
  },
  getOwnPropertyDescriptor(t, k) {
    trapsHit.push("getOwnPropertyDescriptor:" + String(k));
    return Reflect.getOwnPropertyDescriptor(t, k);
  },
  defineProperty(t, k, desc) {
    trapsHit.push("defineProperty:" + String(k));
    return Reflect.defineProperty(t, k, desc);
  },
  has(t, k) {
    trapsHit.push("has:" + String(k));
    return Reflect.has(t, k);
  },
  get(t, k, r) {
    trapsHit.push("get:" + String(k));
    return Reflect.get(t, k, r);
  },
  set(t, k, v, r) {
    trapsHit.push("set:" + String(k));
    return Reflect.set(t, k, v, r);
  },
  deleteProperty(t, k) {
    trapsHit.push("deleteProperty:" + String(k));
    return Reflect.deleteProperty(t, k);
  },
  ownKeys(t) {
    trapsHit.push("ownKeys");
    return Reflect.ownKeys(t);
  },
  apply(t, thisArg, args) {
    trapsHit.push("apply");
    return Reflect.apply(t, thisArg, args) + 1;
  },
  construct(t, args, newTarget) {
    trapsHit.push("construct");
    return Reflect.construct(t, args, newTarget);
  },
};

const p = new Proxy(baseFn, handler);
assert.sameValue(Object.getPrototypeOf(p), Function.prototype, "getPrototypeOf trap");
assert.sameValue(Object.setPrototypeOf(p, Function.prototype), p, "Object.setPrototypeOf returns target proxy");
assert.sameValue(Reflect.setPrototypeOf(p, Function.prototype), true, "Reflect.setPrototypeOf returns true");
assert.sameValue(Object.isExtensible(p), true, "isExtensible trap");
assert.sameValue("alpha" in p, true, "has trap");
assert.sameValue(p.alpha, 10, "get trap");
p.beta = 20;
assert.sameValue(baseFn.beta, 20, "set trap");
assert.sameValue(delete p.removable, true, "deleteProperty trap");
Object.defineProperty(p, "gamma", { value: 30, configurable: true, enumerable: true });
assert.sameValue(Object.getOwnPropertyDescriptor(p, "gamma").value, 30, "defineProperty & getOwnPropertyDescriptor traps");
assert.sameValue(Reflect.ownKeys(p).includes("alpha"), true, "ownKeys trap");
assert.sameValue(p(5), 11, "apply trap intercepts function call");
const instance = new p(77);
assert.sameValue(instance.constructedVal, 77, "construct trap intercepts `new`");
Object.preventExtensions(p);
assert.sameValue(Object.isExtensible(baseFn), false, "preventExtensions trap");

for (const expectedTrap of [
  "getPrototypeOf",
  "setPrototypeOf",
  "isExtensible",
  "has:alpha",
  "get:alpha",
  "set:beta",
  "deleteProperty:removable",
  "defineProperty:gamma",
  "getOwnPropertyDescriptor:gamma",
  "ownKeys",
  "apply",
  "construct",
  "preventExtensions",
]) {
  assert.sameValue(trapsHit.includes(expectedTrap), true, "Trap executed: " + expectedTrap);
}

// 2. Proxy essential internal method invariants
const lockedTarget = Object.defineProperty({}, "fixed", {
  value: 42,
  writable: false,
  configurable: false,
});
const lyingGetProxy = new Proxy(lockedTarget, {
  get() {
    return 999; // Violates [[Get]] invariant on non-configurable non-writable data property!
  },
});
assert.throws(TypeError, () => {
  void lyingGetProxy.fixed;
}, "Proxy get trap lying about non-configurable non-writable property throws TypeError");

const lyingKeysProxy = new Proxy(lockedTarget, {
  ownKeys() {
    return []; // Violates [[OwnPropertyKeys]] invariant omitting non-configurable key!
  },
});
assert.throws(TypeError, () => {
  Reflect.ownKeys(lyingKeysProxy);
}, "Proxy ownKeys omitting non-configurable property throws TypeError");

// 3. Reflect.get and Reflect.set receiver (`this`) forwarding through prototype getters/setters
const protoWithAccessor = {
  get computed() {
    return this.multiplier * 10;
  },
  set computed(val) {
    this.stored = val + this.multiplier;
  },
};
const childReceiver = { multiplier: 7 };
assert.sameValue(Reflect.get(protoWithAccessor, "computed", childReceiver), 70, "Reflect.get binds getter `this` to receiver");
assert.sameValue(Reflect.set(protoWithAccessor, "computed", 5, childReceiver), true, "Reflect.set invokes setter with receiver");
assert.sameValue(childReceiver.stored, 12, "Setter mutated receiver, not target");
assert.sameValue(Object.hasOwn(protoWithAccessor, "stored"), false, "Prototype target untouched");

// 4. Reflect.construct with overridden newTarget
function Widget(label) {
  this.label = label;
}
function CustomProtoHolder() {}
CustomProtoHolder.prototype = { customTag: "vein-proto" };
const customWidget = Reflect.construct(Widget, ["btn"], CustomProtoHolder);
assert.sameValue(customWidget.label, "btn", "Reflect.construct runs target constructor body");
assert.sameValue(customWidget.customTag, "vein-proto", "Reflect.construct uses newTarget.prototype");
assert.sameValue(Object.getPrototypeOf(customWidget), CustomProtoHolder.prototype, "Prototype matches newTarget.prototype");

// 5. Proxy.revocable
const { proxy: revProxy, revoke } = Proxy.revocable({ ok: true }, {});
assert.sameValue(revProxy.ok, true, "Revocable proxy works prior to revoke()");
revoke();
revoke(); // Idempotent second call
assert.throws(TypeError, () => {
  void revProxy.ok;
}, "Reading revoked proxy throws TypeError");
assert.throws(TypeError, () => {
  "ok" in revProxy;
}, "`in` operator on revoked proxy throws TypeError");
