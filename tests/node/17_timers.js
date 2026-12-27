const assert = require("node:assert/strict");

let cancelled = false;
const tCancel = setTimeout(() => { cancelled = true; }, 10);
clearTimeout(tCancel);

let ticks = 0;
const iv = setInterval((step) => {
  ticks += step;
  if (ticks >= 6) {
    clearInterval(iv);
    assert.equal(cancelled, false);
    assert.equal(ticks, 6);
    console.log("timers:ok");
  }
}, 5, 2);

const unrefTimer = setTimeout(() => {}, 60000);
if (typeof unrefTimer.unref === "function") unrefTimer.unref();
