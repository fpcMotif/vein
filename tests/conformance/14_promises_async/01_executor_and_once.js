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
const p = new Promise((resolve, reject) => {
  log.push("exec");
  resolve(1);
  resolve(2);
  reject(new Error("ignored"));
});
log.push("after");
eq(log.join(","), "exec,after");
p.then(v => { eq(v, 1); });
