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
function sum(first, ...rest) {
  return rest.reduce((a, b) => a + b, first);
}
eq(sum(1, 2, 3, 4), 10);
eq(sum(5), 5);
eq(sum.length, 1);

const nums = [3, 1, 4, 1, 5];
eq(Math.max(...nums), 5);
eq(Math.min(10, ...nums, -2), -2);
eq([0, ...nums, 9].join(","), "0,3,1,4,1,5,9");
