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
function f1() {
  return
  42
}
eq(f1(), undefined, "return ASI");

function f2() {
  let a = 1
  let b = 2
  a
  ++
  b
  return [a, b]
}
eq(f2()[0], 1);
eq(f2()[1], 3);

let sum = 0
for (let i = 0; i < 5; i++) {
  if (i === 2)
    continue
  if (i === 4)
    break
  sum += i
}
eq(sum, 4);

throws(SyntaxError, () => Function("throw\\nnew Error('x')"));
function f3() {
  let x = 1
  ;({ x } = { x: 9 })
  return x
}
eq(f3(), 9);
