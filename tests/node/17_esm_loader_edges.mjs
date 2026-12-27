import assert from 'node:assert/strict';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { count, inc, checkThis } from './fixtures/esm_counter.mjs';
import { aReady, seenInA } from './fixtures/esm_cycle_a.mjs';
import { bReady, fromB } from './fixtures/esm_cycle_b.mjs';
import { p1, p2, combine, part1Ns, renamedGreet } from './fixtures/esm_barrel.mjs';
import jsonFixture from './fixtures/data.json' with { type: 'json' };

let checks = 0;
function check(name, val) {
  checks++;
  console.log(
    `[17_esm_loader_edges] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`
  );
}

// 1. Live bindings, object shorthand over live binding, and `this === undefined` on direct imported call
assert.equal(count, 0);
assert.equal(inc(), 1);
assert.equal(count, 1);
assert.equal(inc(4), 5);
assert.equal(count, 5);
const snap = { count };
assert.deepStrictEqual(snap, { count: 5 });
assert.equal(checkThis(), undefined);
check('live_bindings_and_this', { count, snap, thisIsUndefined: checkThis() === undefined });

// 2. Circular ESM imports with hoisted function declarations
assert.equal(aReady, true);
assert.equal(bReady, true);
assert.equal(seenInA.fromB, 'B-sees-A-hoisted');
assert.equal(seenInA.bReadyAtAInit, true);
assert.equal(fromB(), 'B-sees-A-hoisted');
check('circular_esm', { aReady, bReady, seenInA });

// 3. Barrel `export *`, `export * as ns`, and renamed re-exports
assert.equal(p1, 11);
assert.equal(p2, 22);
assert.equal(combine(p1, p2), 33);
assert.equal(part1Ns.p1, 11);
assert.equal(part1Ns.sharedName, 'part1');
assert.equal(renamedGreet('barrel'), 'hi barrel');
check('barrel_reexports', {
  combined: combine(p1, p2),
  nsShared: part1Ns.sharedName,
  greet: renamedGreet('barrel'),
});

// 4. JSON module import with `{ type: 'json' }`
assert.deepStrictEqual(jsonFixture, {
  engine: 'vein',
  fast: true,
  numbers: [10, 20, 30],
  nested: { status: 'ok' },
});
check('json_import_attribute', jsonFixture.engine);

// 5. Dynamic import via file:// URL & missing module rejection
const fileUrlHref = pathToFileURL(
  path.join(import.meta.dirname, 'fixtures', 'esm_mod.mjs')
).href;
const viaFileUrl = await import(fileUrlHref);
assert.equal(viaFileUrl.greet('url'), 'hi url');

await assert.rejects(import('./fixtures/nonexistent_module_xyz.mjs'));
check('file_url_and_missing_import', viaFileUrl.greet('url'));

console.log(`[17_esm_loader_edges] PASS (${checks} checks)`);
