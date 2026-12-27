'use strict';
const { describe, it, test, before, after, beforeEach, afterEach } = require('node:test');
const assert = require('node:assert/strict');

const events = [];

describe('math suite', () => {
  before(() => {
    events.push('before');
  });
  after(() => {
    events.push('after');
  });
  beforeEach(() => {
    events.push('beforeEach');
  });
  afterEach(() => {
    events.push('afterEach');
  });

  it('adds numbers synchronously', () => {
    events.push('it:add');
    assert.equal(2 + 3, 5);
  });

  it('awaits async promises', async () => {
    await new Promise((resolve) => setTimeout(resolve, 5));
    events.push('it:async');
    assert.deepStrictEqual([1, 2], [1, 2]);
  });
});

test('standalone test()', async () => {
  events.push('test:standalone');
  assert.equal('vein'.toUpperCase(), 'VEIN');
});

process.on('exit', () => {
  console.log('NODE_TEST_EVENTS:' + JSON.stringify(events));
});
