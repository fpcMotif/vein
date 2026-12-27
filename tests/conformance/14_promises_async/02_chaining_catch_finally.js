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
let finRan = false;
Promise.resolve(2)
  .then(x => x * 3)
  .then(x => { throw new Error("e:" + x); })
  .catch(e => e.message + "!")
  .finally(() => { finRan = true; return 999; })
  .then(v => {
    eq(finRan, true);
    eq(v, "e:6!");
  });
