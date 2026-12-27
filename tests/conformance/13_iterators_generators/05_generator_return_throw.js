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
let cleaned = false;
function* g() {
  try {
    yield 1;
    yield 2;
  } catch (e) {
    yield "caught:" + e.message;
  } finally {
    cleaned = true;
  }
}
const it1 = g();
eq(it1.next().value, 1);
eq(it1.throw(new Error("boom")).value, "caught:boom");
eq(it1.next().done, true);
eq(cleaned, true);

cleaned = false;
const it2 = g();
eq(it2.next().value, 1);
const r = it2.return("early");
eq(r.value, "early");
eq(r.done, true);
eq(cleaned, true);
