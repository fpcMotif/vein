/*---
esid: sec-numbers-and-dates
description: >
  JSON.parse (reviver, __proto__ own property) & well-formed JSON.stringify (lone surrogates,
  toJSON, replacer, circular/BigInt TypeError), BigInt arithmetic/bitwise/asIntN, Math & Number edge cases.
features: [BigInt, well-formed-json-stringify]
---*/

// 1. JSON.parse reviver & `__proto__` own data property safety
const parsedProto = JSON.parse('{"__proto__":{"polluted":true},"x":10}');
assert.sameValue(({}).polluted, undefined, "JSON.parse does not pollute Object.prototype");
assert.sameValue(Object.hasOwn(parsedProto, "__proto__"), true, "JSON.parse creates own data property '__proto__'");
assert.sameValue(parsedProto.__proto__.polluted, true, "Own '__proto__' property holds parsed object");

const revived = JSON.parse('{"a":2,"b":5,"drop":99}', (key, val) => {
  if (key === "drop") return undefined;
  return typeof val === "number" ? val * 10 : val;
});
assert.sameValue(revived.a, 20, "JSON.parse reviver transforms numeric leaves bottom-up");
assert.sameValue(revived.b, 50, "JSON.parse reviver transforms sibling leaf");
assert.sameValue("drop" in revived, false, "Returning undefined from reviver deletes property");

// 2. Well-formed JSON.stringify (RFC 8259 lone surrogates), toJSON, replacer, circular & BigInt errors
assert.sameValue(JSON.stringify("\uD800"), '"\\ud800"', "Well-formed JSON.stringify escapes lone high surrogate");
assert.sameValue(JSON.stringify("\uDEAD"), '"\\udead"', "Well-formed JSON.stringify escapes lone low surrogate");
assert.sameValue(JSON.stringify("\uD83D\uDE80"), '"🚀"', "Valid surrogate pair serializes as UTF-8 character");

const customJson = {
  raw: 12,
  toJSON(key) {
    return `key=${key}:${this.raw}`;
  },
};
assert.sameValue(JSON.stringify({ nested: customJson }), '{"nested":"key=nested:12"}', "toJSON receives property key");
assert.sameValue(JSON.stringify({ b: 1, a: 2, c: 3 }, ["c", "a"]), '{"c":3,"a":2}', "Array replacer filters and orders keys");

const cyc = { name: "loop" };
cyc.self = cyc;
assert.throws(TypeError, () => {
  JSON.stringify(cyc);
}, "JSON.stringify throws TypeError on circular object graph");

assert.throws(TypeError, () => {
  JSON.stringify({ id: 42n });
}, "JSON.stringify throws TypeError on unreplaced BigInt");

// 3. BigInt arbitrary precision arithmetic, truncating division, bitwise ops, asIntN/asUintN, comparisons
const bigA = (1n << 128n) + 12345678901234567890n;
const bigB = (1n << 128n) - 1n;
assert.sameValue(bigA - bigB, 12345678901234567891n, "128-bit+ BigInt exact subtraction");
assert.sameValue(-7n / 2n, -3n, "BigInt division truncates toward zero");
assert.sameValue(-7n % 2n, -1n, "BigInt remainder sign matches dividend");
assert.sameValue(2n ** 64n, 18446744073709551616n, "BigInt exponentiation 2n ** 64n");
assert.sameValue(0xFF00n ^ 0x0FF0n, 0xF0F0n, "BigInt bitwise XOR");
assert.sameValue(~0n, -1n, "BigInt bitwise NOT ~0n === -1n");
assert.sameValue(BigInt.asIntN(8, 255n), -1n, "BigInt.asIntN(8, 255n) wraps to -1n");
assert.sameValue(BigInt.asIntN(8, 128n), -128n, "BigInt.asIntN(8, 128n) wraps to -128n");
assert.sameValue(BigInt.asUintN(8, -1n), 255n, "BigInt.asUintN(8, -1n) masks to 255n");

assert.sameValue(10n == 10, true, "Abstract equality 10n == 10 is true");
assert.sameValue(10n === 10, false, "Strict equality 10n === 10 is false");
assert.sameValue(9007199254740993n > Number.MAX_SAFE_INTEGER, true, "Cross-type relational BigInt > Number is exact");

assert.throws(TypeError, () => {
  void (1n + 1);
}, "Mixing BigInt and Number in binary + throws TypeError");
assert.throws(TypeError, () => {
  void (8n >>> 1n);
}, "Unsigned right shift >>> on BigInt throws TypeError");
assert.throws(RangeError, () => {
  void (1n / 0n);
}, "BigInt division by 0n throws RangeError");

// 4. Math & Number IEEE-754 invariants
assert.sameValue(Math.imul(0xffffffff, 5), -5, "Math.imul 32-bit signed wraparound multiplication");
assert.sameValue(Math.clz32(1), 31, "Math.clz32(1) has 31 leading zero bits");
assert.sameValue(Math.clz32(0), 32, "Math.clz32(0) is 32");
assert.sameValue(Math.hypot(3, 4), 5, "Math.hypot(3, 4) === 5");
assert.sameValue(Math.hypot(Infinity, NaN), Infinity, "Math.hypot(Infinity, NaN) is Infinity per IEEE-754");
assert.sameValue(Object.is(Math.sign(-0), -0), true, "Math.sign(-0) preserves -0");
assert.sameValue(Object.is(Math.trunc(-0.5), -0), true, "Math.trunc(-0.5) produces -0");
assert.sameValue(Math.fround(1.337), new Float32Array([1.337])[0], "Math.fround matches Float32Array rounding");

assert.sameValue(Number.isNaN(NaN), true, "Number.isNaN(NaN)");
assert.sameValue(Number.isNaN("NaN"), false, "Number.isNaN does not coerce strings");
assert.sameValue(Number.isSafeInteger(Number.MAX_SAFE_INTEGER), true, "MAX_SAFE_INTEGER is safe");
assert.sameValue(Number.isSafeInteger(Number.MAX_SAFE_INTEGER + 1), false, "MAX_SAFE_INTEGER + 1 is not safe");
assert.sameValue(1 + Number.EPSILON > 1, true, "1 + Number.EPSILON is distinguishable from 1");
assert.sameValue(1 + Number.EPSILON / 2 === 1, true, "1 + Number.EPSILON / 2 rounds back to 1");
