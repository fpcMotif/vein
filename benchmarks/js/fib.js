function fib(n) {
  if (n < 2) return n;
  return fib(n - 1) + fib(n - 2);
}

const r = fib(35);
if (r !== 9227465) throw new Error("unexpected fib(35): " + r);
console.log("RESULT:" + r);
