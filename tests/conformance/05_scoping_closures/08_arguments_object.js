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
function sloppy(a, b) {
  a = 10;
  eq(arguments[0], 10, "sloppy mapped arguments");
  arguments[1] = 20;
  eq(b, 20);
  eq(arguments.length, 2);
}
sloppy(1, 2);

function strictFn(a, b) {
  "use strict";
  a = 10;
  eq(arguments[0], 1, "strict unmapped arguments");
  arguments[1] = 20;
  eq(b, 2);
}
strictFn(1, 2);

function withDefault(a = 5) {
  a = 99;
  eq(arguments[0], 1, "non-simple params unmapped");
}
withDefault(1);
