/*---
esid: sec-ecmascript-language-expressions
description: >
  Iterator protocol (abrupt completion return(), ES2025 Iterator helpers), deep destructuring,
  optional chaining short-circuiting, nullish coalescing & logical assignment, and tagged templates.
features: [iterator-helpers, optional-chaining, nullish-coalescing-operator, logical-assignment-operators]
---*/

// 1. Custom iterator protocol & abrupt completion `.return()` on `break` and destructuring slice
let returnCount = 0;
function makeTrackedRange(max) {
  return {
    [Symbol.iterator]() {
      let cur = 0;
      return {
        next() {
          return cur < max ? { value: ++cur, done: false } : { value: undefined, done: true };
        },
        return() {
          returnCount++;
          return { value: undefined, done: true };
        },
      };
    },
  };
}

const partial = [];
for (const x of makeTrackedRange(10)) {
  partial.push(x);
  if (x === 3) break;
}
assert.compareArray(partial, [1, 2, 3], "for-of reads elements up to break");
assert.sameValue(returnCount, 1, "for-of break invokes iterator.return() exactly once");

// Array destructuring closes remaining iterator elements via `.return()`
const [firstItem, secondItem] = makeTrackedRange(10);
assert.compareArray([firstItem, secondItem], [1, 2], "Array destructuring pulls requested prefix");
assert.sameValue(returnCount, 2, "Array destructuring closes unconsumed iterator via return()");

// 2. Iterator Helpers (Iterator.from, map, filter, take, drop, toArray)
const helperResult = Iterator.from([1, 2, 3, 4, 5, 6, 7, 8])
  .drop(1)
  .filter((x) => x % 2 === 0)
  .map((x) => x * 10)
  .take(2)
  .toArray();
assert.compareArray(helperResult, [20, 40], "Iterator helpers lazy pipeline drop->filter->map->take->toArray");

// 3. Nested object/array destructuring with defaults, rest properties, and computed keys
const dynKey = "targetProp";
const payload = {
  meta: { version: 2 },
  items: [{ id: 10 }, { id: 20, tag: "custom" }],
  [dynKey]: "found-dynamic",
  extra1: "e1",
  extra2: "e2",
};
const {
  meta: { version, missing = "fallback-default" },
  items: [{ id: id0, tag: tag0 = "default-tag" }, { id: id1, tag: tag1 = "default-tag" }],
  [dynKey]: extractedDyn,
  ...restPayload
} = payload;

assert.sameValue(version, 2, "Nested object destructuring");
assert.sameValue(missing, "fallback-default", "Destructuring default triggered only on undefined");
assert.compareArray([id0, tag0, id1, tag1], [10, "default-tag", 20, "custom"], "Mixed array-in-object destructuring");
assert.sameValue(extractedDyn, "found-dynamic", "Computed property destructuring");
assert.compareArray(Object.keys(restPayload).sort(), ["extra1", "extra2"], "Object rest excludes explicitly destructured keys");

// `null` does NOT trigger destructuring default (only `undefined` does!)
const { nul = "should-not-use" } = { nul: null };
assert.sameValue(nul, null, "null property value does not trigger destructuring default");

// 4. Optional chaining (`?.`, `?.()`, `?.[]`) short-circuiting
let sideEffects = 0;
const bump = () => (++sideEffects, "prop");
const nilRef = null;
assert.sameValue(nilRef?.[bump()], undefined, "Optional chaining short-circuits bracket argument evaluation on null");
assert.sameValue(nilRef?.method(bump()), undefined, "Optional chaining short-circuits call argument evaluation on null");
assert.sameValue(sideEffects, 0, "Short-circuited optional chain produced zero side effects");

const liveApi = {
  compute(a, b) {
    return a + b;
  },
};
assert.sameValue(liveApi.compute?.(19, 23), 42, "Optional call invokes existing method with correct receiver");
assert.sameValue(liveApi.nonExistent?.(bump()), undefined, "Optional call on undefined method returns undefined without evaluating args");
assert.sameValue(sideEffects, 0, "Arguments to missing optional method not evaluated");

// 5. Nullish coalescing (`??`) and logical assignment (`??=`, `||=`, `&&=`) setter avoidance
assert.sameValue(0 ?? "fallback", 0, "Nullish coalescing preserves 0");
assert.sameValue("" ?? "fallback", "", "Nullish coalescing preserves empty string");
assert.sameValue(false ?? "fallback", false, "Nullish coalescing preserves false");
assert.sameValue(null ?? "fallback", "fallback", "Nullish coalescing replaces null");
assert.sameValue(undefined ?? "fallback", "fallback", "Nullish coalescing replaces undefined");

let getterCount = 0;
let setterCount = 0;
const trackedBox = {
  _v: "already-set",
  get val() {
    getterCount++;
    return this._v;
  },
  set val(x) {
    setterCount++;
    this._v = x;
  },
};
trackedBox.val ??= "never-written";
trackedBox.val ||= "never-written";
assert.sameValue(getterCount, 2, "Logical assignments read getter");
assert.sameValue(setterCount, 0, "??= and ||= do NOT invoke setter when short-circuited");

trackedBox._v = null;
trackedBox.val ??= "initialized";
assert.sameValue(trackedBox._v, "initialized", "??= writes when value is null");
assert.sameValue(setterCount, 1, "??= invokes setter once when nullish");

// 6. Tagged template literals: frozen template object identity caching & raw escapes
function inspectTag(strings, ...values) {
  return { strings, raw: strings.raw, values };
}
const callSite = (v) => inspectTag`line1\nval=${v}\u0041`;
const t1 = callSite(10);
const t2 = callSite(20);
assert.sameValue(t1.strings, t2.strings, "Tagged template array object is cached identically per AST call site");
assert.sameValue(Object.isFrozen(t1.strings), true, "Tagged template strings array is frozen");
assert.sameValue(Object.isFrozen(t1.raw), true, "Tagged template raw array is frozen");
assert.sameValue(t1.strings[0], "line1\nval=", "Cooked template string interprets \\n");
assert.sameValue(t1.raw[0], "line1\\nval=", "Raw template string preserves literal backslash-n");
assert.sameValue(t1.strings[1], "A", "Cooked template interprets \\u0041");
assert.sameValue(t1.raw[1], "\\u0041", "Raw template preserves \\u0041");
assert.compareArray(t1.values, [10], "Tagged template interpolations");
