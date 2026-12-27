/*---
esid: sec-strict-mode-of-ecmascript
description: >
  Strict mode invariants, `this` binding, unmapped arguments, eval lexical isolation,
  block-scoped bindings, per-iteration for-let closures, and Temporal Dead Zone (TDZ).
flags: [onlyStrict]
---*/

// 1. Strict `this` binding is undefined (no primitive boxing to global/Boolean/Number)
function strictThis() {
  return this;
}
assert.sameValue(strictThis(), undefined, "Unqualified call in strict mode has undefined `this`");
assert.sameValue(strictThis.call(42), 42, "Primitive `this` is not boxed in strict mode");
assert.sameValue(strictThis.call(null), null, "null `this` preserved in strict mode");
assert.sameValue(strictThis.call("ok"), "ok", "string `this` preserved in strict mode");

// 2. Assignment to read-only, getter-only, and non-extensible properties throws TypeError
const ro = Object.defineProperty({}, "x", { value: 7, writable: false });
assert.throws(TypeError, () => {
  ro.x = 8;
}, "Assigning to non-writable data property throws TypeError in strict mode");

const getterOnly = { get val() { return 1; } };
assert.throws(TypeError, () => {
  getterOnly.val = 2;
}, "Assigning to getter-only accessor throws TypeError in strict mode");

const sealed = Object.preventExtensions({ a: 1 });
assert.throws(TypeError, () => {
  sealed.b = 2;
}, "Adding property to non-extensible object throws TypeError in strict mode");

assert.throws(TypeError, () => {
  delete Object.prototype;
}, "Deleting non-configurable property throws TypeError in strict mode");

// 3. Assignment to undeclared identifier throws ReferenceError
assert.throws(ReferenceError, () => {
  eval("__js262_undeclared_strict_var_xyz = 123;");
}, "Assigning to undeclared variable throws ReferenceError");

// 4. Unmapped `arguments` in strict mode
function unmappedArgs(a, b) {
  a = 99;
  arguments[1] = 88;
  return [a, arguments[0], b, arguments[1]];
}
assert.compareArray(unmappedArgs(1, 2), [99, 1, 2, 88], "Strict mode arguments do not alias parameters");

// 5. Direct strict `eval` uses isolated lexical/variable environment
const outerShadow = "outer";
const evalResult = eval("var outerShadow = 'inner-var'; let innerLet = 'inner-let'; [outerShadow, innerLet]");
assert.compareArray(evalResult, ["inner-var", "inner-let"], "Direct strict eval evaluates bindings");
assert.sameValue(outerShadow, "outer", "Strict eval var does not leak into enclosing scope");
assert.sameValue(typeof innerLet, "undefined", "Strict eval let does not leak");

// 6. Temporal Dead Zone (TDZ) for let, const, and class
assert.throws(ReferenceError, () => {
  void tdzLet;
  let tdzLet = 1;
}, "Reading `let` before initialization throws ReferenceError");

assert.throws(ReferenceError, () => {
  // typeof is NOT exempt from TDZ!
  void typeof tdzTypeof;
  const tdzTypeof = "ready";
}, "typeof on uninitialized const in TDZ throws ReferenceError");

assert.throws(ReferenceError, () => {
  new TdzClass();
  class TdzClass {}
}, "Instantiating class in TDZ throws ReferenceError");

// 7. Parameter default expression TDZ (left-to-right initialization)
function leftToRight(a = 10, b = a * 2) {
  return a + b;
}
assert.sameValue(leftToRight(), 30, "Earlier parameter visible in later default expression");

assert.throws(ReferenceError, () => {
  (function badDefault(a = b, b = 1) { return a + b; })();
}, "Referencing later parameter in earlier default throws TDZ ReferenceError");

assert.throws(ReferenceError, () => {
  let x = 5;
  (function selfTdz(x = x) { return x; })();
}, "Parameter default shadows outer binding and hits own TDZ");

// 8. Per-iteration lexical environment in `for (let ...)`
const getters = [];
for (let i = 0; i < 5; i++) {
  getters.push(() => i);
}
assert.compareArray(getters.map((fn) => fn()), [0, 1, 2, 3, 4], "for-let creates fresh binding per iteration");

// Mutating `i` inside body carries into update expression while keeping distinct closure cells
const mutatedSteps = [];
for (let i = 0; i < 6; i++) {
  const captured = i;
  mutatedSteps.push(() => captured);
  if (i === 1) i = 3;
}
assert.compareArray(mutatedSteps.map((fn) => fn()), [0, 1, 4, 5], "for-let copies mutated loop variable into next iteration");

// 9. Block-scoped function declarations in strict mode
let blockFnOuter = "none";
{
  assert.sameValue(hoistedInBlock(), "inside-block", "Function declaration hoisted to top of block");
  function hoistedInBlock() {
    return "inside-block";
  }
  blockFnOuter = hoistedInBlock();
}
assert.sameValue(blockFnOuter, "inside-block", "Block function callable inside block");
assert.sameValue(typeof hoistedInBlock, "undefined", "Block function does not leak outside block in strict mode");

// 10. Switch statement single lexical block TDZ across cases
assert.throws(ReferenceError, () => {
  const tag = 2;
  switch (tag) {
    case 1:
      let sharedSwitchLet = "one";
      break;
    case 2:
      void sharedSwitchLet;
      break;
  }
}, "Switch cases share a single block scope so bypassed let remains in TDZ");
