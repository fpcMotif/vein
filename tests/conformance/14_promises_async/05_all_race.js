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
Promise.all([Promise.resolve(1), 2, Promise.resolve(3)]).then(arr => {
  eq(arr.join(","), "1,2,3");
});
Promise.all([]).then(arr => eq(arr.length, 0));
Promise.all([Promise.resolve(1), Promise.reject("bad")]).catch(r => eq(r, "bad"));
Promise.race([Promise.resolve("first"), Promise.reject("second")]).then(v => eq(v, "first"));
