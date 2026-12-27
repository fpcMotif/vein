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
function testSwitch(v) {
  let out = "";
  switch (v) {
    case 1: out += "1";
    case 2: out += "2"; break;
    default: out += "D";
    case 3: out += "3"; break;
    case "1": out += "S1"; break;
  }
  return out;
}
eq(testSwitch(1), "12");
eq(testSwitch(2), "2");
eq(testSwitch("1"), "S1");
eq(testSwitch(99), "D3");
eq(testSwitch(3), "3");
