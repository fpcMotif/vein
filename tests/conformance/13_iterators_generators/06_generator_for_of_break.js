function eq(a, b, msg) {
  if (!Object.is(a, b)) throw new Error((msg || "eq") + ": got " + String(a) + ", expected " + String(b));
}
function ok(v, msg) {
  if (!v) throw new Error(msg || "assertion failed");
}
function throws(Ctor, fn, msg) {
  try { fn(); } catch (e) {
    if (!(e instanceof Ctor)) throw new Error((msg || "throws") + ": got " + (e && e.name) + ", expected " + Ctor.name);
    return;
  }
  throw new Error((msg || "throws") + ": did not throw " + Ctor.name);
}
let finalized = false;
function* nums() {
  try {
    yield 10; yield 20; yield 30;
  } finally {
    finalized = true;
  }
}
let sum = 0;
for (const n of nums()) {
  sum += n;
  if (n === 20) break;
}
eq(sum, 30);
eq(finalized, true);
