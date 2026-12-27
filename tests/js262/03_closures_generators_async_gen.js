/*---
esid: sec-generator-function-definitions
description: >
  Lexical closures, parameter environment isolation, synchronous generators
  (next, return, throw, yield* delegation), and async generators (for-await-of, finally cleanup).
flags: [async]
---*/

// 1. Multi-level lexical closures & shared mutable state isolation
function makeCounterPair(seed) {
  let n = seed;
  return {
    inc: (d = 1) => (n += d),
    dec: (d = 1) => (n -= d),
    snapshot: () => {
      const snap = n;
      return () => snap;
    },
  };
}
const c1 = makeCounterPair(10);
const c2 = makeCounterPair(100);
const snap10 = c1.snapshot();
assert.sameValue(c1.inc(5), 15, "Closure mutates captured binding");
assert.sameValue(c1.dec(2), 13, "Second closure shares same lexical environment");
assert.sameValue(c2.inc(1), 101, "Separate invocation has isolated lexical environment");
assert.sameValue(snap10(), 10, "Nested snapshot closure preserves value at capture time");

// 2. Default parameter closure captures parameter scope, isolated from body `var`
function paramScopeClosure(a, probe = () => a) {
  var a = "body-var";
  return [a, probe()];
}
assert.compareArray(paramScopeClosure("arg-val"), ["body-var", "arg-val"], "Parameter default closure captures parameter environment, not body var");

// 3. Synchronous generators: bidirectional `next(v)`, `throw(e)`, `return(v)` and `finally`
const genEvents = [];
function* dialogGen() {
  try {
    const first = yield "hello";
    genEvents.push("got:" + first);
    const second = yield first * 2;
    genEvents.push("got:" + second);
    return "natural-end";
  } catch (err) {
    genEvents.push("caught:" + err.message);
    return "recovered";
  } finally {
    genEvents.push("finally");
  }
}

const g1 = dialogGen();
assert.sameValue(g1.next("ignored-first-arg").value, "hello", "First next() runs to first yield");
assert.sameValue(g1.next(21).value, 42, "Second next(21) resumes yield with 21");
const g1Throw = g1.throw(new Error("boom"));
assert.sameValue(g1Throw.done, true, "Generator completes after catch returns");
assert.sameValue(g1Throw.value, "recovered", "Catch return value delivered");
assert.compareArray(genEvents, ["got:21", "caught:boom", "finally"], "Generator lifecycle order with catch+finally");

// Abrupt `.return()` runs `finally`
const returnLog = [];
function* cleanupGen() {
  try {
    yield 1;
    yield 2;
  } finally {
    returnLog.push("cleaned");
  }
}
const g2 = cleanupGen();
assert.sameValue(g2.next().value, 1, "cleanupGen first yield");
const retRes = g2.return("early-exit");
assert.sameValue(retRes.done, true, "return() finishes generator");
assert.sameValue(retRes.value, "early-exit", "return() value propagated");
assert.compareArray(returnLog, ["cleaned"], "return() executes active finally block");
assert.sameValue(g2.next().done, true, "Subsequent next() stays done");

// 4. `yield*` delegation: return value capture & abrupt return forwarding to inner iterator
let innerReturned = false;
function* innerGen() {
  try {
    yield "a";
    yield "b";
    return 77;
  } finally {
    innerReturned = true;
  }
}
let capturedInnerReturn = null;
function* outerGen() {
  yield "start";
  capturedInnerReturn = yield* innerGen();
  yield "end:" + capturedInnerReturn;
}
assert.compareArray([...outerGen()], ["start", "a", "b", "end:77"], "yield* delegates yields and evaluates to inner return value");
assert.sameValue(capturedInnerReturn, 77, "Inner generator return value captured by yield*");
assert.sameValue(innerReturned, true, "Inner generator completed");

// Abrupt break from outer yield* forwards `.return()` to inner custom iterator
let customReturnCalledWith = 0;
const customIterable = {
  [Symbol.iterator]() {
    let step = 0;
    return {
      next() {
        return { value: ++step, done: false };
      },
      return(v) {
        customReturnCalledWith++;
        return { value: v, done: true };
      },
    };
  },
};
function* delegatingOuter() {
  yield* customIterable;
}
for (const v of delegatingOuter()) {
  if (v === 2) break;
}
assert.sameValue(customReturnCalledWith, 1, "Breaking out of yield* forwards return() to delegated iterator");

// 5. Async generators & `for await...of` with queued requests & early break cleanup
let asyncCleanupRan = false;
async function* asyncStream(limit) {
  try {
    for (let i = 1; i <= limit; i++) {
      const awaited = await Promise.resolve(i * 10);
      const sent = yield awaited;
      if (sent === "stop") return "stopped";
    }
  } finally {
    await Promise.resolve();
    asyncCleanupRan = true;
  }
}

(async () => {
  // Concurrent next() queueing on async generator
  const ag = asyncStream(3);
  const [r1, r2, r3, r4] = await Promise.all([ag.next(), ag.next(), ag.next(), ag.next()]);
  assert.compareArray([r1.value, r2.value, r3.value, r4.value], [10, 20, 30, undefined], "Queued asyncGenerator.next() resolves in FIFO order");
  assert.compareArray([r1.done, r2.done, r3.done, r4.done], [false, false, false, true], "Queued asyncGenerator completion flags");
  assert.sameValue(asyncCleanupRan, true, "Async generator finally ran on natural completion");

  // Early break in `for await...of` awaits async finally block before continuing!
  asyncCleanupRan = false;
  const collected = [];
  for await (const item of asyncStream(5)) {
    collected.push(item);
    if (item === 20) break;
  }
  assert.compareArray(collected, [10, 20], "for-await-of collected items before break");
  assert.sameValue(asyncCleanupRan, true, "for-await-of break awaited async generator finally cleanup");
})().then(() => $DONE(), $DONE);
