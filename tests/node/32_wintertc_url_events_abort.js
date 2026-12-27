const assert = require("node:assert/strict");

const u = new URL("/path?a=1", "https://vein.dev");
assert.equal(u.href, "https://vein.dev/path?a=1");
const sp = new URLSearchParams("x=1&y=2");
sp.set("x", "9");
assert.equal(sp.toString(), "x=9&y=2");

const et = new EventTarget();
let received = null;
et.addEventListener("ping", (e) => { received = e.detail; });
et.dispatchEvent(new CustomEvent("ping", { detail: 42 }));
assert.equal(received, 42);

const ac = new AbortController();
let aborted = false;
ac.signal.addEventListener("abort", () => { aborted = true; });
assert.equal(ac.signal.aborted, false);
ac.abort("cancelled");
assert.equal(ac.signal.aborted, true);
assert.equal(ac.signal.reason, "cancelled");
assert.equal(aborted, true);

const de = new DOMException("bad", "AbortError");
assert.equal(de.name, "AbortError");
assert.equal(de.message, "bad");
console.log("wintertc_events_abort:ok");
