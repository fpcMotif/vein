/*---
esid: sec-moduleevaluation
description: >
  ES Modules dynamic `import()`, `import.meta.url` resolution invariants, and top-level `await`
  (TLA) deterministic dependency evaluation ordering.
flags: [module, async]
features: [dynamic-import, import.meta, top-level-await]
---*/

import { tlaLog, record } from "./fixtures/esm_tla_log.mjs";

// 1. Validate `import.meta` and `import.meta.url`
assert.sameValue(typeof import.meta, "object", "import.meta is an object");
assert.notSameValue(import.meta, null, "import.meta is non-null");
assert.sameValue(typeof import.meta.url, "string", "import.meta.url is a string");
assert.sameValue(
  import.meta.url.endsWith("/16_esm_dynamic_meta_tla.mjs"),
  true,
  "import.meta.url ends with current module filename"
);
assert.sameValue(
  /^(file|https?):\/\//.test(import.meta.url),
  true,
  "import.meta.url has valid file: or http(s): URL scheme"
);

// Relative URL resolution against import.meta.url
const siblingUrl = new URL("./fixtures/esm_tla_parent.mjs", import.meta.url).href;
assert.sameValue(
  siblingUrl.endsWith("/fixtures/esm_tla_parent.mjs"),
  true,
  "URL resolution against import.meta.url locates fixture module"
);

// 2. Top-level `await` inside entry module + dynamic `import()` of TLA dependency graph
record("entry:before-top-await");
const tickVal = await Promise.resolve(100);
assert.sameValue(tickVal, 100, "Top-level await resolves value in entry module");
record("entry:before-dynamic-import");

const parentNs = await import("./fixtures/esm_tla_parent.mjs");
record("entry:after-dynamic-import");

assert.sameValue(Object.getPrototypeOf(parentNs), null, "Dynamically imported namespace has null [[Prototype]]");
assert.sameValue(parentNs.combinedValue, 42, "TLA parent awaited TLA child (17) + async bonus (25) === 42");
assert.sameValue(parentNs.default(8), 50, "Dynamically imported default function uses TLA-computed binding");

// Second dynamic import() returns cached evaluated module without re-executing top-level body
const parentNsAgain = await import("./fixtures/esm_tla_parent.mjs");
assert.sameValue(parentNsAgain.combinedValue, 42, "Cached dynamic import preserves exported value");

const childNs = await import("./fixtures/esm_tla_child_a.mjs");
assert.sameValue(
  childNs.childAMetaUrl.endsWith("/fixtures/esm_tla_child_a.mjs"),
  true,
  "Child module receives its own distinct import.meta.url"
);
assert.notSameValue(childNs.childAMetaUrl, import.meta.url, "Child import.meta.url differs from entry import.meta.url");

assert.compareArray(
  tlaLog,
  [
    "entry:before-top-await",
    "entry:before-dynamic-import",
    "child-a:start",
    "child-a:after-await",
    "parent:start:17",
    "parent:done",
    "entry:after-dynamic-import",
  ],
  "Top-level await evaluates child to completion before dependent parent resumes"
);

// Dynamic import() of non-existent module rejects cleanly
let missingRejected = false;
try {
  await import("./fixtures/__does_not_exist_js262__.mjs");
} catch (err) {
  missingRejected = typeof err === "object" && err !== null;
}
assert.sameValue(missingRejected, true, "Dynamic import() of missing module rejects");

$DONE();
