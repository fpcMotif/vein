// META: global=window,worker
"use strict";

test(() => {
  const src = {
    num: -0,
    nan: NaN,
    big: 9007199254740993n,
    date: new Date(1700000000000),
    re: /vein-[0-9]+/gi,
    map: new Map([["k", { nested: true }]]),
    set: new Set(["a", "b"]),
    bytes: new Uint16Array([513, 1027]),
    err: new RangeError("out of bounds"),
    sparse: [1, , 3],
  };
  src.self = src;

  const copy = structuredClone(src);
  assert_not_equals(copy, src);
  assert_equals(copy.self, copy, "Cyclic self-reference preserved");
  assert_true(Object.is(copy.num, -0), "-0 preserved across structuredClone");
  assert_true(Number.isNaN(copy.nan), "NaN preserved across structuredClone");
  assert_equals(copy.big, 9007199254740993n);
  assert_equals(copy.date.getTime(), 1700000000000);
  assert_equals(copy.re.source, "vein-[0-9]+");
  assert_equals(copy.re.flags, "gi");
  assert_true(copy.map.get("k").nested);
  assert_not_equals(copy.map.get("k"), src.map.get("k"));
  assert_true(copy.set.has("b"));
  assert_array_equals(copy.bytes, [513, 1027]);
  assert_true(copy.err instanceof RangeError);
  assert_equals(copy.err.message, "out of bounds");
  assert_false(1 in copy.sparse, "Sparse array hole preserved");
}, "structuredClone deep-clones cyclic graphs, collections, TypedArrays, Dates, RegExps, and Errors");

test(() => {
  const ab = new Uint8Array([9, 8, 7, 6]).buffer;
  const moved = structuredClone({ payload: ab }, { transfer: [ab] });
  assert_equals(ab.byteLength, 0, "Source ArrayBuffer detached after transfer");
  assert_equals(moved.payload.byteLength, 4);
  assert_array_equals(new Uint8Array(moved.payload), [9, 8, 7, 6]);
}, "structuredClone with transfer detaches source ArrayBuffer");

test(() => {
  assert_throws_dom("DataCloneError", () => {
    structuredClone(() => 1);
  }, "Cloning a Function throws DataCloneError");

  assert_throws_dom("DataCloneError", () => {
    structuredClone({ sym: Symbol("no") });
  }, "Cloning a Symbol throws DataCloneError");
}, "structuredClone throws DataCloneError for non-cloneable functions and symbols");

promise_test(async (t) => {
  const ch = new MessageChannel();
  t.add_cleanup(() => {
    ch.port1.close();
    ch.port2.close();
  });

  // Queue messages BEFORE attaching listener / starting port2
  ch.port1.postMessage({ seq: 1 });
  ch.port1.postMessage({ seq: 2 });

  const received = await new Promise((resolve) => {
    const acc = [];
    ch.port2.onmessage = (e) => {
      acc.push(e.data.seq);
      if (acc.length === 2) resolve(acc);
    };
  });
  assert_array_equals(received, [1, 2]);
}, "MessageChannel buffers messages posted prior to onmessage attachment in FIFO order");

promise_test(async (t) => {
  const chName = "wpt-bc-" + Math.random().toString(36).slice(2);
  const sender = new BroadcastChannel(chName);
  const rx1 = new BroadcastChannel(chName);
  const rx2 = new BroadcastChannel(chName);
  let senderEchoedToSelf = false;
  sender.onmessage = () => {
    senderEchoedToSelf = true;
  };
  t.add_cleanup(() => {
    sender.close();
    rx1.close();
    rx2.close();
  });

  const waitMsg = (bc) =>
    new Promise((resolve) => {
      bc.addEventListener("message", (e) => resolve(e.data), { once: true });
    });

  const p1 = waitMsg(rx1);
  const p2 = waitMsg(rx2);
  sender.postMessage({ topic: "fanout", ok: true });

  const [m1, m2] = await Promise.all([p1, p2]);
  assert_equals(m1.topic, "fanout");
  assert_equals(m2.topic, "fanout");
  assert_false(senderEchoedToSelf, "BroadcastChannel does not deliver message to posting instance itself");

  rx2.close();
  assert_throws_dom("InvalidStateError", () => {
    rx2.postMessage("closed");
  }, "Posting to closed BroadcastChannel throws InvalidStateError");
}, "BroadcastChannel fanout delivery, non-self-echo, and close() InvalidStateError");
