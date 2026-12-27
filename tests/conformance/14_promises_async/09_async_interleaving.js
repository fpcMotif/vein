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
const log = [];
async function a() {
  log.push("a1");
  await Promise.resolve();
  log.push("a2");
}
async function b() {
  log.push("b1");
  await Promise.resolve();
  log.push("b2");
}
Promise.all([a(), b()]).then(() => {
  eq(log.join(","), "a1,b1,a2,b2");
});
