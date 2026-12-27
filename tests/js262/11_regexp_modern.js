/*---
esid: sec-regexp-regular-expression-objects
description: >
  Modern RegExp conformance: named capture groups & \k<name> backreferences, positive/negative
  lookahead and lookbehind, Unicode property escapes (\p{...} with u and v set-notation flags),
  dotAll (s), sticky (y), match indices (d), and matchAll.
features: [regexp-named-groups, regexp-lookbehind, regexp-unicode-property-escapes, regexp-match-indices, regexp-v-flag]
---*/

// 1. Named capture groups, groups null-prototype object, backreference \k<name>, and $<name> replacement
const isoDateRe = /^(?<year>\d{4})-(?<month>\d{2})-(?<day>\d{2})$/;
const dateMatch = isoDateRe.exec("2026-12-27");
assert.notSameValue(dateMatch, null, "Named capture regex matched ISO date");
assert.sameValue(Object.getPrototypeOf(dateMatch.groups), null, "match.groups has null [[Prototype]]");
assert.sameValue(dateMatch.groups.year, "2026", "Named group year");
assert.sameValue(dateMatch.groups.month, "12", "Named group month");
assert.sameValue(dateMatch.groups.day, "27", "Named group day");
assert.sameValue(
  "2026-12-27".replace(isoDateRe, "$<day>/$<month>/$<year>"),
  "27/12/2026",
  "String.prototype.replace supports $<name> substitution"
);

// Duplicate word detector via named backreference \k<word>
const dupWord = /\b(?<word>[a-z]+)\s+\k<word>\b/i;
assert.sameValue(dupWord.test("the THE"), true, "Named backreference \\k<word> matches case-insensitively");
assert.sameValue(dupWord.test("the cat"), false, "Named backreference rejects distinct words");

// 2. Positive & negative lookahead and variable-length lookbehind
const priceInUsd = /(?<=\$)\d+(?:\.\d{2})?(?![\d.]|\s*CAD)/g;
assert.compareArray(
  "$19.99 and $45.00 CAD and €10 and $7".match(priceInUsd),
  ["19.99", "7"],
  "Combined positive lookbehind (?<=\\$) and negative lookahead (?![\\d.]|\\s*CAD)"
);

const negLookbehind = /(?<!un|non-)deterministic/;
assert.sameValue(negLookbehind.test("fully deterministic"), true, "Negative lookbehind allows unmatched prefix");
assert.sameValue(negLookbehind.test("nondeterministic"), true, "'non' without hyphen allowed");
assert.sameValue(negLookbehind.test("non-deterministic"), false, "Negative lookbehind rejects 'non-'");
assert.sameValue(negLookbehind.test("undeterministic"), false, "Negative lookbehind rejects 'un'");

// 3. Unicode property escapes (\p{...} and \P{...}) with `u` and `v` flags
const greekRe = /\p{Script=Greek}+/gu;
assert.compareArray("alpha αβγ omega Ω".match(greekRe), ["αβγ", "Ω"], "\\p{Script=Greek} matches Greek runs");

const emojiCheck = /\p{Emoji_Presentation}/u;
assert.sameValue(emojiCheck.test("🚀"), true, "\\p{Emoji_Presentation} matches rocket emoji");
assert.sameValue(emojiCheck.test("A"), false, "\\p{Emoji_Presentation} rejects ASCII letter");

// RegExp `v` flag (unicodeSets): set subtraction [--] and intersection [&&]
const asciiNonDigits = /^[\p{ASCII}--\p{Decimal_Number}]+$/v;
assert.sameValue(asciiNonDigits.test("Hello_World!"), true, "RegExp /v set subtraction allows ASCII non-digits");
assert.sameValue(asciiNonDigits.test("Hello42"), false, "RegExp /v set subtraction excludes digits");
assert.sameValue(asciiNonDigits.unicodeSets, true, "RegExp.prototype.unicodeSets getter is true");

// 4. `s` (dotAll), `y` (sticky), and `d` (hasIndices) flags
assert.sameValue(/^a.b$/.test("a\nb"), false, "Without /s, dot does not match newline");
assert.sameValue(/^a.b$/s.test("a\nb"), true, "With /s (dotAll), dot matches newline");

const stickyTok = /[a-z]+/y;
stickyTok.lastIndex = 3;
assert.sameValue(stickyTok.exec("123abc456")[0], "abc", "Sticky /y matches anchored at exact lastIndex");
assert.sameValue(stickyTok.lastIndex, 6, "Sticky /y advances lastIndex to end of match");
assert.sameValue(stickyTok.exec("123abc456"), null, "Sticky /y fails when next char at lastIndex does not match");
assert.sameValue(stickyTok.lastIndex, 0, "Failed sticky match resets lastIndex to 0");

const idxRe = /(?<key>[a-z]+)=(?<val>\d+)/d;
const idxMatch = idxRe.exec("  port=8080 ");
assert.compareArray(idxMatch.indices[0], [2, 11], "hasIndices /d full match span");
assert.compareArray(idxMatch.indices.groups.key, [2, 6], "hasIndices /d named group 'key' span");
assert.compareArray(idxMatch.indices.groups.val, [7, 11], "hasIndices /d named group 'val' span");

// 5. String.prototype.matchAll does not mutate source RegExp.lastIndex
const scanRe = /(\w+):(\d+)/g;
scanRe.lastIndex = 0;
const pairs = [...("a:1 b:22 c:333".matchAll(scanRe))].map((m) => `${m[1]}=${m[2]}`);
assert.compareArray(pairs, ["a=1", "b=22", "c=333"], "matchAll yields all global match results");
assert.sameValue(scanRe.lastIndex, 0, "matchAll clones RegExp and leaves original lastIndex intact");
