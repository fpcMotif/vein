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
eq("  \t\nhi \r ".trim(), "hi");
eq("  hi  ".trimStart(), "hi  ");
eq("  hi  ".trimEnd(), "  hi");
eq("5".padStart(4, "0"), "0005");
eq("5".padEnd(4, "ab"), "5aba");
eq("ab".repeat(3), "ababab");
eq("ab".repeat(0), "");
throws(RangeError, () => "a".repeat(-1));
