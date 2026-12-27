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
eq("100px 200em".match(/\d+(?=px)/)[0], "100");
eq("100px 200em".match(/\d+(?!px)/g).join(","), "10,200");
eq("$42 €99".match(/(?<=\$)\d+/)[0], "42");
eq("$42 99".match(/(?<!\$)\b\d+/)[0], "99");
