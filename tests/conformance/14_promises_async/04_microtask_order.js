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
const order = [];
order.push("sync1");
Promise.resolve().then(() => {
  order.push("m1");
  Promise.resolve().then(() => order.push("m3"));
});
Promise.resolve().then(() => order.push("m2"));
order.push("sync2");
Promise.resolve().then(() => Promise.resolve().then(() => {
  eq(order.join(","), "sync1,sync2,m1,m2,m3");
}));
