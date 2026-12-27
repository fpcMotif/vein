/*---
esid: sec-symbol-objects
description: >
  Symbol uniqueness, global symbol registry (Symbol.for / Symbol.keyFor), property reflection,
  and well-known symbols (iterator, toPrimitive, toStringTag, hasInstance, species,
  isConcatSpreadable, match/replace/search/split, unscopables).
---*/

// 1. Uniqueness, description, global registry, and coercion guards
const s1 = Symbol("token");
const s2 = Symbol("token");
assert.notSameValue(s1, s2, "Distinct Symbol() calls with identical description produce unique symbols");
assert.sameValue(s1.description, "token", "Symbol.prototype.description returns description string");
assert.sameValue(Symbol().description, undefined, "Symbol() without argument has undefined description");

const g1 = Symbol.for("vein.shared.key");
const g2 = Symbol.for("vein.shared.key");
assert.sameValue(g1, g2, "Symbol.for returns identical symbol across lookups");
assert.sameValue(Symbol.keyFor(g1), "vein.shared.key", "Symbol.keyFor resolves registered symbol key");
assert.sameValue(Symbol.keyFor(s1), undefined, "Symbol.keyFor returns undefined for local symbol");

assert.throws(TypeError, () => {
  new Symbol("bad");
}, "Symbol is not a constructor");
assert.throws(TypeError, () => {
  "" + s1;
}, "Implicit string concatenation of Symbol throws TypeError");
assert.sameValue(String(s1), "Symbol(token)", "Explicit String(sym) succeeds");

// 2. Visibility in reflection & JSON omission
const symKey = Symbol("k");
const host = { visible: 1, [symKey]: 2 };
assert.compareArray(Object.keys(host), ["visible"], "Object.keys omits symbols");
assert.compareArray(Object.getOwnPropertyNames(host), ["visible"], "getOwnPropertyNames omits symbols");
assert.compareArray(Object.getOwnPropertySymbols(host), [symKey], "getOwnPropertySymbols returns symbol keys");
assert.compareArray(Reflect.ownKeys(host), ["visible", symKey], "Reflect.ownKeys lists string keys then symbol keys");
assert.sameValue(JSON.stringify(host), '{"visible":1}', "JSON.stringify omits symbol-keyed properties");
assert.sameValue(JSON.stringify([s1]), "[null]", "JSON.stringify serializes Symbol in array as null");
assert.sameValue(JSON.stringify(s1), undefined, "JSON.stringify on bare Symbol returns undefined");

// 3. Symbol.toPrimitive hints ("number", "string", "default")
const hints = [];
const morph = {
  [Symbol.toPrimitive](hint) {
    hints.push(hint);
    if (hint === "number") return 100;
    if (hint === "string") return "hundred";
    return "default-100";
  },
};
assert.sameValue(+morph, 100, "Unary plus passes 'number' hint");
assert.sameValue(`${morph}`, "hundred", "Template literal passes 'string' hint");
assert.sameValue(morph + "!", "default-100!", "Binary + passes 'default' hint");
assert.compareArray(hints, ["number", "string", "default"], "Exact Symbol.toPrimitive hints recorded");

// 4. Symbol.toStringTag & Symbol.hasInstance
class TaggedBox {
  get [Symbol.toStringTag]() {
    return "VeinBox";
  }
  static [Symbol.hasInstance](v) {
    return Boolean(v && v.isVeinBox === true);
  }
}
assert.sameValue(Object.prototype.toString.call(new TaggedBox()), "[object VeinBox]", "Custom Symbol.toStringTag formats Object.prototype.toString");
assert.sameValue({ isVeinBox: true } instanceof TaggedBox, true, "Custom Symbol.hasInstance controls instanceof");
assert.sameValue(new TaggedBox() instanceof TaggedBox, false, "Custom Symbol.hasInstance overrides default prototype check");

// 5. Symbol.species on Array subclass
class PlainSpeciesArray extends Array {
  static get [Symbol.species]() {
    return Array;
  }
}
const subArr = PlainSpeciesArray.from([1, 2, 3]);
assert.sameValue(subArr instanceof PlainSpeciesArray, true, "PlainSpeciesArray.from creates subclass instance");
const mapped = subArr.map((x) => x * 2);
assert.sameValue(mapped instanceof PlainSpeciesArray, false, "map() uses Symbol.species constructor (Array)");
assert.sameValue(Array.isArray(mapped), true, "Mapped result is standard Array");
assert.compareArray(mapped, [2, 4, 6], "Mapped contents preserved");

// 6. Symbol.isConcatSpreadable
const arrayLikeSpreadable = { 0: "b", 1: "c", length: 2, [Symbol.isConcatSpreadable]: true };
const nonSpreadableArr = ["d", "e"];
nonSpreadableArr[Symbol.isConcatSpreadable] = false;
const concatted = ["a"].concat(arrayLikeSpreadable, nonSpreadableArr);
assert.sameValue(concatted.length, 4, "isConcatSpreadable flattens array-like and keeps disabled array nested");
assert.sameValue(concatted[1], "b", "Flattened index 0");
assert.sameValue(concatted[2], "c", "Flattened index 1");
assert.compareArray(concatted[3], ["d", "e"], "Non-spreadable array kept as single element");

// 7. String protocol well-known symbols: match, replace, search, split
const customMatcher = {
  [Symbol.match](str) { return ["matched:" + str.length]; },
  [Symbol.replace](str, rep) { return `${rep}<${str}>`; },
  [Symbol.search](str) { return str.indexOf(":"); },
  [Symbol.split](str) { return str.split(":"); },
};
assert.compareArray("abcd".match(customMatcher), ["matched:4"], "String.prototype.match delegates to Symbol.match");
assert.sameValue("core".replace(customMatcher, "JS"), "JS<core>", "String.prototype.replace delegates to Symbol.replace");
assert.sameValue("ab:cd".search(customMatcher), 2, "String.prototype.search delegates to Symbol.search");
assert.compareArray("x:y:z".split(customMatcher), ["x", "y", "z"], "String.prototype.split delegates to Symbol.split");

// 8. Built-in Array.prototype[Symbol.unscopables]
const unscopables = Array.prototype[Symbol.unscopables];
assert.sameValue(Object.getPrototypeOf(unscopables), null, "Array.prototype[Symbol.unscopables] has null prototype");
assert.sameValue(unscopables.includes, true, "includes is marked unscopable");
assert.sameValue(unscopables.flat, true, "flat is marked unscopable");
