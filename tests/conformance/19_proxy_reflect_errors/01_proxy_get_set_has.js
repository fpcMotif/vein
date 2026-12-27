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
const target = { a: 1 };
const p = new Proxy(target, {
  get(t, k, r) { log.push("get:" + String(k)); return k in t ? t[k] * 10 : 0; },
  set(t, k, v) { log.push("set:" + String(k)); t[k] = v + 1; return true; },
  has(t, k) { log.push("has:" + String(k)); return k === "magic" || k in t; },
  deleteProperty(t, k) { log.push("del:" + String(k)); return delete t[k]; }
});
eq(p.a, 10);
eq(p.missing, 0);
p.b = 5;
eq(target.b, 6);
eq("magic" in p, true);
delete p.b;
eq("b" in target, false);
eq(log.join(","), "get:a,get:missing,set:b,has:magic,del:b");
