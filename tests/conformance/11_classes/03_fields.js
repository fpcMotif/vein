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
class Counter {
  count = 10;
  static total = 0;
  constructor(step = 1) {
    this.step = step;
    Counter.total++;
  }
  inc() { this.count += this.step; return this.count; }
}
const c1 = new Counter(2);
const c2 = new Counter(5);
eq(c1.inc(), 12);
eq(c2.inc(), 15);
eq(Counter.total, 2);
