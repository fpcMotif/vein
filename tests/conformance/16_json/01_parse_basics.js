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
const obj = JSON.parse('{"a":1,"b":true,"c":null,"d":[1,"x\\u0041\\n"],"e":-3.5e2}');
eq(obj.a, 1);
eq(obj.b, true);
eq(obj.c, null);
eq(obj.d[1], "xA\n");
eq(obj.e, -350);
eq(JSON.parse("true"), true);
eq(JSON.parse("null"), null);
eq(JSON.parse('"hi"'), "hi");
