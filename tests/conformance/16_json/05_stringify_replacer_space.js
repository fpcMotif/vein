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
eq(JSON.stringify({ a: 1, b: 2, c: 3 }, ["c", "a"]), '{"c":3,"a":1}');
eq(JSON.stringify({ a: 1, b: 2 }, (k, v) => k === "b" ? undefined : v), '{"a":1}');
eq(JSON.stringify({ a: 1 }, null, 2), '{\n  "a": 1\n}');
eq(JSON.stringify([1, 2], null, "--"), '[\n--1,\n--2\n]');
