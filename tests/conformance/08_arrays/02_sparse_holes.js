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
const a = [1, , 3, ,];
eq(a.length, 4);
eq(0 in a, true);
eq(1 in a, false);
eq(2 in a, true);
eq(3 in a, false);
const visited = [];
a.forEach((v, i) => visited.push(i + ":" + v));
eq(visited.join(","), "0:1,2:3");
const mapped = a.map(x => x * 2);
eq(1 in mapped, false);
eq(mapped[2], 6);
