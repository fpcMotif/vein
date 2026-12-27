// META: global=window,worker
"use strict";

test(() => {
  const ac = new AbortController();
  assert_false(ac.signal.aborted);
  assert_equals(ac.signal.reason, undefined);

  let fired = 0;
  let onabortFired = 0;
  ac.signal.onabort = () => onabortFired++;
  ac.signal.addEventListener("abort", () => fired++);

  ac.abort();
  ac.abort("second-reason-ignored");

  assert_true(ac.signal.aborted);
  assert_equals(fired, 1, "abort event fires exactly once");
  assert_equals(onabortFired, 1, "onabort handler fires once");
  assert_equals(ac.signal.reason.name, "AbortError", "Default abort reason is AbortError DOMException");
}, "AbortController default abort() fires once with AbortError DOMException");

test(() => {
  const ac = new AbortController();
  const customReason = { code: "E_USER_CANCEL" };
  ac.abort(customReason);
  assert_true(ac.signal.aborted);
  assert_equals(ac.signal.reason, customReason);
  assert_throws_exactly(customReason, () => {
    ac.signal.throwIfAborted();
  });
}, "AbortController preserves custom reason and throwIfAborted() rethrows exact reason");

test(() => {
  const preAborted = AbortSignal.abort("instant-stop");
  assert_true(preAborted.aborted);
  assert_equals(preAborted.reason, "instant-stop");

  const defaultAborted = AbortSignal.abort();
  assert_true(defaultAborted.aborted);
  assert_equals(defaultAborted.reason.name, "AbortError");
}, "AbortSignal.abort() static factory");

promise_test(async (t) => {
  const keepAlive = setTimeout(() => {}, 2000);
  t.add_cleanup(() => clearTimeout(keepAlive));
  const sig = AbortSignal.timeout(15);
  assert_false(sig.aborted);
  await new Promise((resolve) => sig.addEventListener("abort", resolve, { once: true }));
  assert_true(sig.aborted);
  assert_equals(sig.reason.name, "TimeoutError");
}, "AbortSignal.timeout() aborts asynchronously with TimeoutError DOMException");

test(() => {
  if (typeof AbortSignal.any !== "function") return;
  const a = new AbortController();
  const b = new AbortController();
  const combined = AbortSignal.any([a.signal, b.signal]);
  assert_false(combined.aborted);
  b.abort("from-b");
  assert_true(combined.aborted);
  assert_equals(combined.reason, "from-b");
}, "AbortSignal.any() propagates first aborting source signal reason");
