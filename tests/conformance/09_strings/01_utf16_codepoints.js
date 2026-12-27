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
const s = "A😀B";
eq(s.length, 4);
eq(s.charAt(0), "A");
eq(s.charCodeAt(0), 65);
eq(s.charCodeAt(1), 0xD83D);
eq(s.charCodeAt(2), 0xDE00);
eq(s.codePointAt(1), 0x1F600);
eq(String.fromCharCode(65, 66, 67), "ABC");
eq(String.fromCodePoint(65, 0x1F600, 66), "A😀B");
throws(RangeError, () => String.fromCodePoint(0x110000));
