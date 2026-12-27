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
const out = [];
for (const x of [10, 20, 30]) out.push(x);
eq(out.join(","), "10,20,30");

// Surrogate pair iteration over string
const chars = [];
for (const ch of "A😀B") chars.push(ch);
eq(chars.length, 3);
eq(chars[1], "😀");

// Early break calls iterator.return()
let closed = false;
const iterable = {
  [Symbol.iterator]() {
    let i = 0;
    return {
      next() { return { value: i++, done: false }; },
      return() { closed = true; return { done: true }; }
    };
  }
};
for (const v of iterable) {
  if (v === 2) break;
}
eq(closed, true);
