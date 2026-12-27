'use strict';
const assert = require('node:assert/strict');
const path = require('node:path');

let checks = 0;
function check(name, val) {
  checks++;
  console.log(`[03_cjs_modules] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
}

// 1. Basic require(), exports, module.exports, extensionless .js, and exports reassignment quirk
const basic = require('./fixtures/cjs_basic.cjs');
assert.equal(basic.greeting, 'hello from cjs_basic');
assert.equal(basic.add(19, 23), 42);

const extless = require('./fixtures/cjs_extless');
assert.equal(extless.tag, 'extless-js');
assert.equal(extless.mul(6, 7), 42);

const quirk = require('./fixtures/cjs_exports_quirk.cjs');
assert.deepStrictEqual(quirk, { kept: 42 });
check('basic_and_exports', { greeting: basic.greeting, sum: basic.add(19, 23), quirk });

// 2. JSON require('./fixtures/data.json')
const data = require('./fixtures/data.json');
assert.deepStrictEqual(data, {
  engine: 'vein',
  fast: true,
  numbers: [10, 20, 30],
  nested: { status: 'ok' },
});
check('json_require', data);

// 3. Directory index.js resolution
const dirMod = require('./fixtures/dir_mod');
assert.deepStrictEqual(dirMod, { source: 'dir_mod/index.js', value: 108 });
check('dir_index', dirMod);

// 4. require.resolve & require.cache invalidation
const counterResolved = require.resolve('./fixtures/cjs_counter.cjs');
assert.ok(path.isAbsolute(counterResolved));
assert.equal(path.basename(counterResolved), 'cjs_counter.cjs');

const firstLoad = require('./fixtures/cjs_counter.cjs');
const secondLoad = require('./fixtures/cjs_counter.cjs');
assert.equal(firstLoad, secondLoad);
assert.equal(firstLoad.loadNumber, 1);
assert.ok(Object.prototype.hasOwnProperty.call(require.cache, counterResolved));

delete require.cache[counterResolved];
const thirdLoad = require('./fixtures/cjs_counter.cjs');
assert.notEqual(thirdLoad, firstLoad);
assert.equal(thirdLoad.loadNumber, 2);
check('resolve_and_cache', {
  first: firstLoad.loadNumber,
  cachedSame: firstLoad === secondLoad,
  reloaded: thirdLoad.loadNumber,
});

// 5. Cyclic require() partial exports during cycle & complete exports after cycle
const cycleA = require('./fixtures/cycle_a.cjs');
const cycleB = require('./fixtures/cycle_b.cjs');
assert.equal(cycleA.loadedA, true);
assert.equal(cycleB.loadedB, true);
assert.deepStrictEqual(cycleB.aSnapshotDuringB, {
  loadedA: false,
  earlyFromA: 'A-early',
});
assert.deepStrictEqual(cycleB.getLatestA(), {
  loadedA: true,
  earlyFromA: 'A-early',
});
check('cyclic_require', {
  duringCycle: cycleB.aSnapshotDuringB,
  afterCycle: cycleB.getLatestA(),
});

// 6. node_modules packages: package.json "main", bare index.js, upward walk, @scope/pkg "exports"
const plainMain = require('plain-main');
assert.deepStrictEqual(plainMain, { pkg: 'plain-main', entry: 'lib/entry.js' });

const dirOnly = require('dir-only');
assert.deepStrictEqual(dirOnly, { pkg: 'dir-only', ok: true });

const deepLeaf = require('./fixtures/subproject/deep/leaf.cjs');
assert.deepStrictEqual(deepLeaf, {
  upward: { found: 'fixtures/node_modules/upward-pkg' },
  plain: { pkg: 'plain-main', entry: 'lib/entry.js' },
  scoped: { pkg: '@scope/pkg', mode: 'require' },
});

const scopedRoot = require('@scope/pkg');
const scopedNodeCond = require('@scope/pkg/node-cond');
const scopedFallback = require('@scope/pkg/fallback');
const scopedWildcard = require('@scope/pkg/features/alpha');
const scopedPkgJson = require('@scope/pkg/package.json');
assert.deepStrictEqual(scopedRoot, { pkg: '@scope/pkg', mode: 'require' });
assert.deepStrictEqual(scopedNodeCond, { cond: 'node-require' });
assert.deepStrictEqual(scopedFallback, { cond: 'default-fallback' });
assert.deepStrictEqual(scopedWildcard, { feature: 'alpha', enabled: true });
assert.equal(scopedPkgJson.name, '@scope/pkg');

// Encapsulation: unexported subpath must throw
assert.throws(() => require('@scope/pkg/src/secret.cjs'));
assert.throws(() => require('@scope/pkg/secret'));

check('node_modules_and_exports', {
  plainMain,
  dirOnly,
  upwardFound: deepLeaf.upward.found,
  scopedRoot,
  scopedNodeCond,
  scopedFallback,
  scopedWildcard,
});

// 7. package.json "imports" (#internal, #sub/*, #dual conditional "require")
const internalHelper = require('#internal');
const internalMath = require('#sub/math');
const internalDual = require('#dual');
assert.deepStrictEqual(internalHelper, { name: '#internal', ok: true });
assert.equal(internalMath.square(9), 81);
assert.deepStrictEqual(internalDual, { format: 'cjs', tag: '#dual' });

check('subpath_imports', {
  internalHelper,
  square9: internalMath.square(9),
  internalDual,
});

console.log(`[03_cjs_modules] PASS (${checks} checks)`);
