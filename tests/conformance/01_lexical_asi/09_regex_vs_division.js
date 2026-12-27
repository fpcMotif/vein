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
let a = 10, b = 2, g = 5;
eq(a / b / g, 1);
const r = /abc/g;
eq(r.test("xabcy"), true);
function retRegex() { return /foo/i; }
eq(retRegex().test("FOO"), true);
const arr = [/a/, /b/];
eq(arr[0].source, "a");
eq(arr[1].source, "b");
let x = (10) / 2;
eq(x, 5);
