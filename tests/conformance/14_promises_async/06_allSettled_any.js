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
Promise.allSettled([Promise.resolve(10), Promise.reject("err")]).then(res => {
  eq(res[0].status, "fulfilled"); eq(res[0].value, 10);
  eq(res[1].status, "rejected"); eq(res[1].reason, "err");
});
Promise.any([Promise.reject("a"), Promise.resolve("ok"), Promise.reject("b")]).then(v => eq(v, "ok"));
Promise.any([Promise.reject("e1"), Promise.reject("e2")]).catch(err => {
  ok(err instanceof AggregateError);
  eq(err.errors.join(","), "e1,e2");
});
