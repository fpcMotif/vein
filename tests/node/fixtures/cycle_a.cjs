'use strict';
exports.loadedA = false;
exports.earlyFromA = 'A-early';
const b = require('./cycle_b.cjs');
exports.loadedA = true;
exports.bSeenByA = b;
