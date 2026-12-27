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
async function compute() {
  const a = await Promise.resolve(10);
  const b = await 20;
  return a + b;
}
compute().then(v => eq(v, 30));

async function failAndCatch() {
  try {
    await Promise.reject(new TypeError("nope"));
    return "unreachable";
  } catch (e) {
    ok(e instanceof TypeError);
    return "recovered:" + e.message;
  }
}
failAndCatch().then(v => eq(v, "recovered:nope"));
