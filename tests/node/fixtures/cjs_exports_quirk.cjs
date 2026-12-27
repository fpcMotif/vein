'use strict';
exports.kept = 42;
// Reassigning local `exports` variable must not replace `module.exports`
// eslint-disable-next-line no-ex-assign
exports = { ignored: 999 };
