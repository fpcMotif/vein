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
const o = {};
for (let i = 0; i < 100; i++) o["k" + i] = i;
for (let i = 0; i < 100; i += 2) delete o["k" + i];
let sum = 0;
for (let i = 0; i < 100; i++) {
  if (i % 2 === 0) eq(o["k" + i], undefined);
  else { eq(o["k" + i], i); sum += o["k" + i]; }
}
eq(sum, 2500);
