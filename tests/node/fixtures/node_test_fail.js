'use strict';
const { describe, it } = require('node:test');
const assert = require('node:assert/strict');

describe('failing suite', () => {
  it('passes first', () => {
    assert.equal(1, 1);
  });

  it('intentionally fails', () => {
    assert.equal(1, 2);
  });
});
