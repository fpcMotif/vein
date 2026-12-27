import assert from 'node:assert/strict';
import * as nodePath from 'node:path';
import barePath from 'path';
import { EventEmitter } from 'events';
import { Buffer as BareBuffer } from 'buffer';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

import cjsFromEsm from './fixtures/cjs_for_esm.cjs';
import esmDefault, { label as esmLabel, greet } from './fixtures/esm_mod.mjs';
import tlaDefault, { tlaValue } from './fixtures/esm_tla.mjs';
import scopedEsm, { mode as scopedMode } from '@scope/pkg';
import scopedNodeCond from '@scope/pkg/node-cond';
import dualEsm, { format as dualFormat } from '#dual';

let checks = 0;
function check(name, val) {
  checks++;
  console.log(`[04_esm_interop] ${name}: ${typeof val === 'string' ? val : JSON.stringify(val)}`);
}

// 1. node:* and bare core module imports
assert.equal(nodePath.join('a', 'b'), barePath.join('a', 'b'));
const ee = new EventEmitter();
let pinged = false;
ee.once('ping', () => {
  pinged = true;
});
ee.emit('ping');
assert.equal(pinged, true);
assert.equal(BareBuffer.from('ok').toString('hex'), '6f6b');
check('core_imports', { pathEq: nodePath.sep === barePath.sep, pinged });

// 2. import.meta.url, import.meta.dirname, import.meta.filename
assert.equal(typeof import.meta.url, 'string');
assert.ok(import.meta.url.startsWith('file://'));
const selfPath = fileURLToPath(import.meta.url);
assert.equal(nodePath.basename(selfPath), '04_esm_interop.mjs');
assert.equal(import.meta.filename, selfPath);
assert.equal(import.meta.dirname, nodePath.dirname(selfPath));
assert.equal(pathToFileURL(selfPath).href, import.meta.url);
check('import_meta', {
  base: nodePath.basename(import.meta.filename),
  dirMatches: import.meta.dirname === nodePath.dirname(selfPath),
});

// 3. Static import of CJS and ESM + conditional "import" exports & #dual imports
assert.equal(cjsFromEsm.kind, 'cjs-imported-from-esm');
assert.equal(cjsFromEsm.answer, 42);
assert.equal(cjsFromEsm.compute(10), 21);

assert.equal(esmLabel, 'esm_mod');
assert.equal(greet('vein'), 'hi vein');
assert.equal(esmDefault(23), 123);

assert.equal(scopedMode, 'import');
assert.deepStrictEqual(scopedEsm, { pkg: '@scope/pkg', mode: 'import' });
assert.deepStrictEqual(scopedNodeCond, { cond: 'node-import' });
assert.equal(dualFormat, 'esm');
assert.deepStrictEqual(dualEsm, { format: 'esm', tag: '#dual' });
check('static_cjs_and_conditional_esm', {
  cjsKind: cjsFromEsm.kind,
  esmDefault: esmDefault(23),
  scopedMode,
  scopedNodeCond,
  dualFormat,
});

// 4. createRequire(import.meta.url)
const req = createRequire(import.meta.url);
const jsonData = req('./fixtures/data.json');
const scopedViaReq = req('@scope/pkg');
const dualViaReq = req('#dual');
assert.equal(jsonData.engine, 'vein');
// Requiring from createRequire uses the "require" condition, whereas ESM import used "import"!
assert.deepStrictEqual(scopedViaReq, { pkg: '@scope/pkg', mode: 'require' });
assert.deepStrictEqual(dualViaReq, { format: 'cjs', tag: '#dual' });
check('createRequire', {
  engine: jsonData.engine,
  scopedViaReqMode: scopedViaReq.mode,
  dualViaReqFormat: dualViaReq.format,
});

// 5. Dynamic import() + Top-level await
assert.equal(tlaValue, 'tla-ready');
assert.deepStrictEqual(tlaDefault, { tlaValue: 'tla-ready' });

const [dynEsm, dynCjs, dynCrypto] = await Promise.all([
  import('./fixtures/esm_mod.mjs'),
  import('./fixtures/cjs_for_esm.cjs'),
  import('node:crypto'),
]);
assert.equal(dynEsm.greet('dynamic'), 'hi dynamic');
assert.equal(dynEsm.default(5), 105);
assert.equal(dynCjs.default.answer, 42);
const digest = dynCrypto.createHash('sha256').update('esm-tla').digest('hex');
assert.equal(digest.length, 64);

const awaitedTick = await new Promise((resolve) => {
  setTimeout(() => resolve('top-level-await-done'), 5);
});
assert.equal(awaitedTick, 'top-level-await-done');

check('dynamic_import_and_tla', {
  tlaValue,
  dynGreet: dynEsm.greet('dynamic'),
  dynCjsAnswer: dynCjs.default.answer,
  sha256Prefix: digest.slice(0, 16),
  awaitedTick,
});

console.log(`[04_esm_interop] PASS (${checks} checks)`);
