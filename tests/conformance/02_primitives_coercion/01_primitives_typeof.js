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
eq(typeof undefined, "undefined");
eq(typeof null, "object");
eq(typeof true, "boolean");
eq(typeof 0, "number");
eq(typeof NaN, "number");
eq(typeof 1n, "bigint");
eq(typeof "hi", "string");
eq(typeof Symbol(), "symbol");
eq(typeof {}, "object");
eq(typeof [], "object");
eq(typeof function() {}, "function");
eq(typeof (() => {}), "function");
eq(typeof class {}, "function");
eq(typeof undeclaredIdentifier999, "undefined");
