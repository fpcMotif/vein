/*---
esid: sec-keyed-collections
description: >
  Map and Set SameValueZero key semantics, live iteration during mutation, Map.groupBy,
  ES2025 Set mathematical methods, WeakMap/WeakSet object & unregistered Symbol keys, and WeakRef.
features: [Map.groupBy, set-methods, symbols-as-weakmap-keys, WeakRef]
---*/

// 1. Map SameValueZero key normalization (-0 -> +0, NaN === NaN) & insertion order
const m = new Map();
m.set(-0, "zero");
assert.sameValue(m.has(+0), true, "Map normalizes -0 key to match +0");
assert.sameValue(Object.is([...m.keys()][0], +0), true, "Stored Map key for -0 is normalized to +0");

m.set(NaN, "not-a-number-1");
m.set(Number("invalid"), "not-a-number-2");
assert.sameValue(m.size, 2, "Distinct NaN values collide to a single Map entry");
assert.sameValue(m.get(NaN), "not-a-number-2", "Second NaN set updates existing NaN entry");

// Live Map iteration sees newly added entries & skips deleted entries
const iterOrder = new Map([["a", 1], ["b", 2], ["c", 3]]);
const visited = [];
for (const [k, v] of iterOrder) {
  visited.push(`${k}:${v}`);
  if (k === "a") {
    iterOrder.delete("b");
    iterOrder.set("d", 4);
  }
}
assert.compareArray(visited, ["a:1", "c:3", "d:4"], "Map live iterator reflects deletion and append during traversal");

// 2. Map.groupBy with object keys
const EVEN_KEY = { parity: "even" };
const ODD_KEY = { parity: "odd" };
const byParity = Map.groupBy([10, 15, 20, 25, 30], (n) => (n % 2 === 0 ? EVEN_KEY : ODD_KEY));
assert.sameValue(byParity instanceof Map, true, "Map.groupBy returns a Map");
assert.compareArray(byParity.get(EVEN_KEY), [10, 20, 30], "Map.groupBy groups under object key EVEN_KEY");
assert.compareArray(byParity.get(ODD_KEY), [15, 25], "Map.groupBy groups under object key ODD_KEY");

// 3. Set uniqueness & ES2025 Set mathematical operations
const sA = new Set([1, 2, 3, 4]);
const sB = new Set([3, 4, 5, 6]);
assert.compareArray([...sA.union(sB)], [1, 2, 3, 4, 5, 6], "Set.prototype.union");
assert.compareArray([...sA.intersection(sB)], [3, 4], "Set.prototype.intersection");
assert.compareArray([...sA.difference(sB)], [1, 2], "Set.prototype.difference");
assert.compareArray([...sA.symmetricDifference(sB)], [1, 2, 5, 6], "Set.prototype.symmetricDifference");
assert.sameValue(new Set([1, 2]).isSubsetOf(sA), true, "Set.prototype.isSubsetOf");
assert.sameValue(sA.isSupersetOf(new Set([2, 4])), true, "Set.prototype.isSupersetOf");
assert.sameValue(new Set([1, 2]).isDisjointFrom(new Set([5, 6])), true, "Set.prototype.isDisjointFrom");

// 4. WeakMap & WeakSet: object keys, non-registered Symbol keys (ES2023), and invalid key rejection
const wm = new WeakMap();
const ws = new WeakSet();
const objKey = { id: 1 };
const localSym = Symbol("weak-key");
const registeredSym = Symbol.for("vein.registered.not.weak");

wm.set(objKey, "obj-payload");
wm.set(localSym, "sym-payload");
assert.sameValue(wm.get(objKey), "obj-payload", "WeakMap stores value for object key");
assert.sameValue(wm.get(localSym), "sym-payload", "WeakMap accepts non-registered Symbol key");
assert.sameValue(wm.delete(objKey), true, "WeakMap.prototype.delete returns true when present");
assert.sameValue(wm.has(objKey), false, "WeakMap entry removed after delete");

ws.add(objKey);
ws.add(localSym);
assert.sameValue(ws.has(objKey), true, "WeakSet holds object");
assert.sameValue(ws.has(localSym), true, "WeakSet holds non-registered Symbol");

for (const badKey of [null, undefined, 42, "str", true, 10n, registeredSym]) {
  assert.throws(TypeError, () => {
    wm.set(badKey, 1);
  }, "WeakMap rejects primitive or registered Symbol key: " + String(badKey));
  assert.throws(TypeError, () => {
    ws.add(badKey);
  }, "WeakSet rejects primitive or registered Symbol key: " + String(badKey));
}

// 5. WeakRef & FinalizationRegistry contract
const heldTarget = { alive: true };
const wr = new WeakRef(heldTarget);
assert.sameValue(wr.deref(), heldTarget, "WeakRef.prototype.deref returns strongly-reachable target within turn");

const fr = new FinalizationRegistry(() => {});
const token = {};
fr.register(heldTarget, "meta", token);
assert.sameValue(fr.unregister(token), true, "FinalizationRegistry.prototype.unregister returns true for active token");
assert.sameValue(fr.unregister(token), false, "Second unregister for same token returns false");
