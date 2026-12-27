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
function strictFn() {
  "use strict";
  return this;
}
eq(strictFn(), undefined);

function notStrictBecauseParen() {
  ("use strict");
  return this !== undefined;
}
ok(notStrictBecauseParen());

function strictThrowsAssign() {
  "use strict";
  undeclaredVarXYZ123 = 1;
}
throws(ReferenceError, strictThrowsAssign);
