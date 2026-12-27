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
const log = [];
function f1() {
  try {
    log.push("try");
    return "from-try";
  } finally {
    log.push("finally");
  }
}
eq(f1(), "from-try");
eq(log.join(","), "try,finally");

function f2() {
  try { return 1; } finally { return 2; }
}
eq(f2(), 2, "finally return overrides try return");

function f3() {
  try { throw new Error("boom"); } finally { return 3; }
}
eq(f3(), 3, "finally return suppresses exception");

// Optional catch binding (ES2019)
let okCaught = false;
try { throw "err"; } catch { okCaught = true; }
eq(okCaught, true);

// Catch parameter destructuring & shadowing
let e = "outer";
try { throw { code: 404 }; } catch ({ code }) { eq(code, 404); }
eq(e, "outer");
