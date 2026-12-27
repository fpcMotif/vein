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
const a = [1, 2];
eq(a.push(3, 4), 4);
eq(a.pop(), 4);
eq(a.unshift(0), 4);
eq(a.shift(), 0);
eq(a.join(","), "1,2,3");
eq(a.reverse().join(","), "3,2,1");
const removed = a.splice(1, 1, 9, 8);
eq(removed.join(","), "2");
eq(a.join(","), "3,9,8,1");
a.fill(7, 1, 3);
eq(a.join(","), "3,7,7,1");
a.copyWithin(0, 2, 4);
eq(a.join(","), "7,1,7,1");
