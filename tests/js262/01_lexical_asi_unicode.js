/*---
esid: sec-ecmascript-language-lexical-grammar
description: >
  Lexical grammar, Automatic Semicolon Insertion (ASI), numeric literals and separators,
  Unicode identifiers, astral escapes, normalization, and UTF-16 well-formedness.
features: [numeric-separator-literal, String.prototype.isWellFormed, String.prototype.toWellFormed]
---*/

// 1. Automatic Semicolon Insertion (ASI) after restricted productions
function asiReturn() {
  return
  42;
}
assert.sameValue(asiReturn(), undefined, "ASI after return before newline");

let asiA = 10;
let asiB = 20;
let asiC = asiA
++asiB;
assert.sameValue(asiC, 10, "ASI before pre-increment on next line");
assert.sameValue(asiB, 21, "Pre-increment applied to second line variable");

const arrowAsi = () => {
  let status = "before";
  (() => {
    status = "ran";
  })();
  return status;
};
assert.sameValue(arrowAsi(), "ran", "Block statement followed by IIFE");

// ASI with break / continue in labeled loop
let loopHits = 0;
outer: for (let i = 0; i < 3; i++) {
  for (let j = 0; j < 3; j++) {
    loopHits++;
    break
    outer;
  }
}
assert.sameValue(loopHits, 3, "ASI after break ignores label on next line");

// 2. Numeric literals: binary, octal, hex, scientific, numeric separators
assert.sameValue(0b1010_0101, 165, "Binary literal with separator");
assert.sameValue(0B1111_0000, 240, "Uppercase binary literal");
assert.sameValue(0o7_5_5, 493, "Octal literal with separators");
assert.sameValue(0O10, 8, "Uppercase octal literal");
assert.sameValue(0xDEAD_BEEF, 3735928559, "Hex literal with separator");
assert.sameValue(1_000_000.50_25, 1000000.5025, "Decimal float with separators");
assert.sameValue(1_2e3, 12000, "Scientific notation with separator");
assert.sameValue(1_000_000n, 1000000n, "BigInt literal with separators");

// 3. Division vs RegExp lexical goal disambiguation
const divCheck = (10 + 20) / 5 / 2;
assert.sameValue(divCheck, 3, "Division following parenthesized expression");
function returnRegex() {
  return /ab+c/i.test("ABBC");
}
assert.sameValue(returnRegex(), true, "RegExp literal after return keyword");

// 4. Unicode identifiers & escape sequences in identifiers
const \u03c0 = 3.141592653589793;
assert.sameValue(π, 3.141592653589793, "Unicode escape identifier matches literal Greek pi");

const café = "espresso";
assert.sameValue(caf\u00e9, "espresso", "Identifier with accented Latin character");

const $var_\u{03A9} = 999;
assert.sameValue($var_Ω, 999, "Identifier with braced codepoint escape");

// 5. Astral code points, surrogate pairs, codePointAt, fromCodePoint, iteration
const rocket = "\u{1F680}";
assert.sameValue(rocket.length, 2, "Astral symbol UTF-16 length is 2 code units");
assert.sameValue(rocket, "\uD83D\uDE80", "Braced codepoint matches UTF-16 surrogate pair");
assert.sameValue(rocket.codePointAt(0), 0x1F680, "codePointAt(0) decodes full surrogate pair");
assert.sameValue(rocket.codePointAt(1), 0xDE80, "codePointAt(1) returns trail surrogate");
assert.sameValue(String.fromCodePoint(0x1F680, 0x0041), "🚀A", "String.fromCodePoint constructs astral + ASCII");
assert.compareArray([...("A" + rocket + "B")], ["A", "🚀", "B"], "String iterator yields full code points");

// 6. Unicode normalization (NFC, NFD, NFKC, NFKD)
const precomposed = "\u00E9";       // é (U+00E9)
const decomposed = "e\u0301";       // e + combining acute (U+0065 U+0301)
assert.notSameValue(precomposed, decomposed, "NFC and NFD sequences differ in UTF-16");
assert.sameValue(decomposed.normalize("NFC"), precomposed, "NFD normalizes to NFC");
assert.sameValue(precomposed.normalize("NFD"), decomposed, "NFC normalizes to NFD");
assert.sameValue("\uFB01".normalize("NFKD"), "fi", "Ligature fi normalizes under NFKD");

// 7. Lone surrogates & String.prototype.isWellFormed / toWellFormed
const well = "hello 🚀 world";
const loneHigh = "ab\uD800cd";
const loneLow = "\uDC00xyz";
assert.sameValue(well.isWellFormed(), true, "Valid astral string is well-formed");
assert.sameValue(loneHigh.isWellFormed(), false, "Unpaired high surrogate is ill-formed");
assert.sameValue(loneLow.isWellFormed(), false, "Unpaired low surrogate is ill-formed");
assert.sameValue(loneHigh.toWellFormed(), "ab\uFFFDcd", "toWellFormed replaces lone high surrogate with U+FFFD");
assert.sameValue(loneLow.toWellFormed(), "\uFFFDxyz", "toWellFormed replaces lone low surrogate with U+FFFD");

// 8. Line terminators in string & template literals (U+2028 / U+2029 JSON superset)
const lsPs = eval('"\u2028\u2029"');
assert.sameValue(lsPs.length, 2, "ES2019 allows raw U+2028 and U+2029 inside string literals");
assert.sameValue(lsPs.charCodeAt(0), 0x2028, "U+2028 preserved");
assert.sameValue(lsPs.charCodeAt(1), 0x2029, "U+2029 preserved");
