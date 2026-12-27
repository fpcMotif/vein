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
const s1 = Symbol("s1"), s2 = Symbol("s2");
const o = {};
o[s1] = 1;
o.z = 2;
o["10"] = 3;
o.a = 4;
o["2"] = 5;
o[s2] = 6;
o["0"] = 7;
eq(Reflect.ownKeys(o).map(String).join(","), "0,2,10,z,a,Symbol(s1),Symbol(s2)");
