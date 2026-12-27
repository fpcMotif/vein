"use strict";

promise_test(async () => {
  const res = await fetch("/fetch/support/payload.json");
  assert_equals(res.status, 200);
  assert_true(res.ok);
  const data = await res.json();
  assert_equals(data.engine, "vein");
  assert_true(data.ok);
  assert_array_equals(data.items, [10, 20, 30]);
}, "Same-origin fetch() loads JSON payload with status 200");

promise_test(async () => {
  const res = await fetch("/fetch/support/payload.json");
  const chunks = [];
  for await (const chunk of res.body) {
    chunks.push(chunk);
  }
  const total = chunks.reduce((s, c) => s + c.byteLength, 0);
  assert_greater_than(total, 10);
}, "Same-origin fetch() Response.body streams Uint8Array chunks");

promise_test(async () => {
  const missing = await fetch("/fetch/support/does-not-exist-404.json");
  assert_equals(missing.status, 404);
  assert_false(missing.ok);
}, "Same-origin fetch() resolves with ok=false and status=404 for missing resource");

promise_test(async (t) => {
  const ac = new AbortController();
  ac.abort();
  await promise_rejects_dom(
    t,
    "AbortError",
    fetch("/fetch/support/payload.json", { signal: ac.signal }),
    "fetch() with pre-aborted AbortSignal rejects with AbortError"
  );
}, "fetch() rejects with AbortError when passed an aborted AbortSignal");
