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
let x = 10;
x += 5; eq(x, 15);
x -= 3; eq(x, 12);
x *= 2; eq(x, 24);
x /= 4; eq(x, 6);
x %= 4; eq(x, 2);
x **= 5; eq(x, 32);
x >>= 2; eq(x, 8);
x <<= 1; eq(x, 16);
x |= 3; eq(x, 19);
x &= 7; eq(x, 3);
x ^= 5; eq(x, 6);
// Key evaluated once
let k = 0;
const arr = [10, 20];
arr[k++] += 5;
eq(k, 1);
eq(arr[0], 15);
eq(arr[1], 20);
