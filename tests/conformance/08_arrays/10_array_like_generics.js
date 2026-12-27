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
const al = { 0: "a", 1: "b", 2: "c", length: 3 };
eq(Array.prototype.join.call(al, "-"), "a-b-c");
eq(Array.prototype.map.call(al, s => s.toUpperCase()).join(""), "ABC");
eq(Array.prototype.push.call(al, "d"), 4);
eq(al[3], "d");
eq(al.length, 4);
