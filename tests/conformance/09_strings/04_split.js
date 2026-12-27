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
eq("a,b,c".split(",").join("|"), "a|b|c");
eq("a,b,c".split(",", 2).join("|"), "a|b");
eq("abc".split("").join("-"), "a-b-c");
eq("".split("").length, 0);
eq("".split(",").length, 1);
eq("a1b2c".split(/\d/).join("-"), "a-b-c");
eq("a1b2c".split(/(\d)/).join("-"), "a-1-b-2-c");
