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
const m = "a1b22c333".match(/\d+/g);
eq(m.join(","), "1,22,333");
const all = [... "a1b22".matchAll(/([a-z])(\d+)/g)].map(x => x[1] + ":" + x[2]);
eq(all.join(","), "a:1,b:22");
eq("hello 123".search(/\d+/), 6);
eq("hello".search(/\d+/), -1);
