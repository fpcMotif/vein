/*---
esid: sec-promise-objects
description: >
  Promises, thenable assimilation, strict FIFO microtask job-queue ordering interleaved with
  queueMicrotask and async/await, Promise combinators (all, allSettled, race, any, withResolvers),
  and finally semantics.
flags: [async]
features: [Promise.any, Promise.allSettled, Promise.withResolvers, AggregateError]
---*/

(async () => {
  // 1. Strict FIFO microtask job-queue ordering across Promise.then, queueMicrotask, and async/await
  const seq = [];
  const pRoot = Promise.resolve();

  pRoot
    .then(() => {
      seq.push("then-A1");
    })
    .then(() => {
      seq.push("then-A2");
    });

  queueMicrotask(() => {
    seq.push("qmt-1");
    queueMicrotask(() => {
      seq.push("qmt-2");
    });
  });

  (async () => {
    seq.push("async-sync-start");
    await pRoot;
    seq.push("async-after-await-1");
    await null;
    seq.push("async-after-await-2");
  })();

  pRoot
    .then(() => {
      seq.push("then-B1");
    })
    .then(() => {
      seq.push("then-B2");
    });

  seq.push("sync-end");

  // Wait enough microtask ticks for all 3 chains to drain
  for (let i = 0; i < 6; i++) {
    await Promise.resolve();
  }

  assert.compareArray(
    seq,
    [
      "async-sync-start",
      "sync-end",
      "then-A1",
      "qmt-1",
      "async-after-await-1",
      "then-B1",
      "then-A2",
      "qmt-2",
      "async-after-await-2",
      "then-B2",
    ],
    "Microtask job queue obeys strict FIFO interleaved turn order"
  );

  // 2. Self-resolution TypeError & custom Thenable assimilation (takes extra microtask tick per spec)
  let resolveSelf;
  const selfPromise = new Promise((r) => {
    resolveSelf = r;
  });
  resolveSelf(selfPromise);
  let selfErr = null;
  try {
    await selfPromise;
  } catch (e) {
    selfErr = e;
  }
  assert.sameValue(selfErr instanceof TypeError, true, "Resolving a promise with itself rejects with TypeError");

  const customThenable = {
    then(resolve, reject) {
      resolve("assimilated-42");
      resolve("ignored-second");
      reject(new Error("ignored-reject"));
    },
  };
  assert.sameValue(await Promise.resolve(customThenable), "assimilated-42", "Custom thenable assimilated once, ignoring subsequent settle calls");

  // 3. Promise.withResolvers
  const { promise: wrPromise, resolve: wrResolve, reject: wrReject } = Promise.withResolvers();
  assert.sameValue(typeof wrResolve, "function", "withResolvers provides resolve function");
  assert.sameValue(typeof wrReject, "function", "withResolvers provides reject function");
  wrResolve("wr-ok");
  assert.sameValue(await wrPromise, "wr-ok", "Promise.withResolvers resolves cleanly");

  // 4. Promise.all & Promise.allSettled
  const allVals = await Promise.all([Promise.resolve(10), 20, Promise.resolve(30)]);
  assert.compareArray(allVals, [10, 20, 30], "Promise.all preserves input index order");

  const settled = await Promise.allSettled([
    Promise.resolve("yes"),
    Promise.reject("no-reason"),
  ]);
  assert.sameValue(settled[0].status, "fulfilled", "allSettled fulfilled entry status");
  assert.sameValue(settled[0].value, "yes", "allSettled fulfilled entry value");
  assert.sameValue(settled[1].status, "rejected", "allSettled rejected entry status");
  assert.sameValue(settled[1].reason, "no-reason", "allSettled rejected entry reason");

  // 5. Promise.any: fulfills with first fulfillment, rejects with AggregateError when all reject
  const firstGood = await Promise.any([
    Promise.reject("err-1"),
    Promise.resolve("winner"),
    Promise.resolve("runner-up"),
  ]);
  assert.sameValue(firstGood, "winner", "Promise.any fulfills with first fulfilled value");

  let agg = null;
  try {
    await Promise.any([Promise.reject("bad-1"), Promise.reject("bad-2")]);
  } catch (e) {
    agg = e;
  }
  assert.sameValue(agg instanceof AggregateError, true, "Promise.any rejects with AggregateError when all inputs reject");
  assert.compareArray(agg.errors, ["bad-1", "bad-2"], "AggregateError.errors preserves rejection reasons in order");

  // Empty iterable to Promise.any rejects with AggregateError([])
  let emptyAgg = null;
  try {
    await Promise.any([]);
  } catch (e) {
    emptyAgg = e;
  }
  assert.sameValue(emptyAgg instanceof AggregateError, true, "Promise.any([]) rejects with AggregateError");
  assert.sameValue(emptyAgg.errors.length, 0, "Promise.any([]) AggregateError has empty errors array");

  // 6. Promise.race
  const raced = await Promise.race([Promise.resolve("fast"), new Promise(() => {})]);
  assert.sameValue(raced, "fast", "Promise.race settles with first settled promise");

  // 7. Promise.prototype.finally value pass-through and abrupt override
  let finallySideEffect = 0;
  const keptValue = await Promise.resolve("original").finally(() => {
    finallySideEffect++;
    return "ignored-return-from-finally";
  });
  assert.sameValue(finallySideEffect, 1, "finally callback executed");
  assert.sameValue(keptValue, "original", "finally normal return preserves original fulfillment value");

  let overriddenErr = null;
  try {
    await Promise.resolve("ok").finally(() => {
      throw new RangeError("finally-override");
    });
  } catch (e) {
    overriddenErr = e;
  }
  assert.sameValue(overriddenErr instanceof RangeError, true, "Throwing inside finally overrides fulfillment with rejection");
})().then(() => $DONE(), $DONE);
