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
const fns = [];
for (let i = 0; i < 5; i++) {
  fns.push(() => i);
}
eq(fns.map(f => f()).join(","), "0,1,2,3,4");

const fns2 = [];
for (let i = 0; i < 3; i++) {
  fns2.push(() => i);
  i += 1; // mutates current iteration binding before update
}
eq(fns2.map(f => f()).join(","), "1,3");
