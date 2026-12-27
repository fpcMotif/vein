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
async function* agen() {
  yield await Promise.resolve(1);
  yield await Promise.resolve(2);
  yield 3;
}
(async () => {
  const out = [];
  for await (const v of agen()) out.push(v);
  eq(out.join(","), "1,2,3");
})().catch(e => { throw e; });
