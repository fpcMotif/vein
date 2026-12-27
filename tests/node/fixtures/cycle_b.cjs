'use strict';
exports.loadedB = false;
const a = require('./cycle_a.cjs');
// At this exact point, cycle_a.cjs has NOT finished executing yet!
exports.aSnapshotDuringB = {
  loadedA: a.loadedA,
  earlyFromA: a.earlyFromA,
};
exports.loadedB = true;
exports.getLatestA = () => ({ loadedA: a.loadedA, earlyFromA: a.earlyFromA });
