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
const proto = { p1: 1, p2: 2 };
const obj = Object.create(proto);
obj.b = 10;
obj[2] = 20;
obj.a = 30;
obj[0] = 40;
Object.defineProperty(obj, "hidden", { value: 99, enumerable: false });
const keys = [];
for (const k in obj) keys.push(k);
eq(keys.join(","), "0,2,b,a,p1,p2");

// Null/undefined do not throw
let count = 0;
for (const k in null) count++;
for (const k in undefined) count++;
eq(count, 0);
