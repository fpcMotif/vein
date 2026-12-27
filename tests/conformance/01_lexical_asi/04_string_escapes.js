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
eq("\n".charCodeAt(0), 10);
eq("\r".charCodeAt(0), 13);
eq("\t".charCodeAt(0), 9);
eq("\b".charCodeAt(0), 8);
eq("\f".charCodeAt(0), 12);
eq("\v".charCodeAt(0), 11);
eq("\0".charCodeAt(0), 0);
eq("\x41", "A");
eq("\u0042", "B");
eq("\u{1F600}".length, 2);
eq("\u{1F600}".codePointAt(0), 0x1F600);
eq("a\
b", "ab");
eq('single\'quote', "single'quote");
eq("double\"quote", 'double"quote');
