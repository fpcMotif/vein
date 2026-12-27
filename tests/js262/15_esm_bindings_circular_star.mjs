/*---
esid: sec-modules
description: >
  ES Modules static conformance: live bindings across mutating exports, strict-mode by default,
  hoisted `export default function`, circular module imports, `export * from`, `export * as ns`,
  and explicit named export shadowing star exports.
flags: [module]
---*/

import hoistedDefault, { count, label, preHoistCheck, increment, reset } from "./fixtures/esm_live.mjs";
import * as liveNs from "./fixtures/esm_live.mjs";
import { sawBReady, sawBCallsA, bSawInitialStage, bSawUpdatedStage, aFn } from "./fixtures/esm_cycle_a.mjs";
import * as starHub from "./fixtures/esm_star_hub.mjs";

// 1. Modules execute in strict mode automatically
const moduleTopThis = this;
assert.sameValue(moduleTopThis, undefined, "Top-level `this` in an ES module is undefined");
assert.sameValue((function () { return this; })(), undefined, "Functions inside ES modules are implicitly strict");

// 2. Hoisted `export default function`
assert.sameValue(preHoistCheck, 42, "Hoisted export default function was callable before its declaration inside exporter");
assert.sameValue(hoistedDefault(10), 30, "Imported default function evaluates normally");
assert.sameValue(liveNs.default, hoistedDefault, "Module namespace `.default` matches default import");

// 3. Live bindings: mutations inside exporting module reflect immediately in imported bindings & namespace
reset(1);
assert.sameValue(count, 1, "Initial live binding count === 1");
assert.sameValue(liveNs.count, 1, "Namespace property reflects count === 1");
assert.sameValue(label, "initial", "Constant export value");

assert.sameValue(increment(4), 5, "Exporter increment(4) returns 5");
assert.sameValue(count, 5, "Imported live binding updated to 5");
assert.sameValue(liveNs.count, 5, "Module namespace getter reflects updated binding 5");

reset(100);
assert.sameValue(count, 100, "Imported live binding updated to 100 after reset");

// Namespace exotic object properties are read-only
assert.throws(TypeError, () => {
  liveNs.count = 999;
}, "Assigning to module namespace property throws TypeError");

// 4. Circular ES module imports (esm_cycle_a <-> esm_cycle_b)
assert.sameValue(sawBReady, true, "Cycle A observed B's initialized constant export");
assert.sameValue(sawBCallsA, "b->from-a-hoisted", "Cycle B called Cycle A's hoisted exported function");
assert.sameValue(bSawInitialStage, "evaluating-a:evaluating-a", "Cycle B observed A's live binding mid-evaluation");
assert.sameValue(bSawUpdatedStage, "done-a:done-a", "Cycle B observed A's live binding after mutation");
assert.sameValue(aFn(), "from-a-hoisted", "Direct call to A's exported function");

// 5. `export * from`, `export * as ns from`, `default` exclusion, and explicit shadowing
assert.sameValue(Object.getPrototypeOf(starHub), null, "Module namespace object has null [[Prototype]]");
assert.sameValue(starHub.alpha, "left-alpha", "Star re-export from left module");
assert.sameValue(starHub.beta, "right-beta", "Star re-export from right module");
assert.sameValue(starHub.gamma, 99, "Numeric star re-export from right module");
assert.sameValue(starHub.shared, "hub-override", "Explicit export shadows `export *` binding of same name");
assert.sameValue("default" in starHub, false, "`export *` does NOT re-export `default` bindings");
assert.sameValue(starHub.rightNs.beta, "right-beta", "`export * as rightNs` exposes nested namespace");
assert.sameValue(starHub.rightNs.default, "right-default-ignored-by-star", "`export * as rightNs` includes target module default");
