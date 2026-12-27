function sieve(limit) {
  const flags = new Uint8Array(limit + 1);
  let count = 0;
  for (let i = 2; i <= limit; i++) {
    if (flags[i] === 0) {
      count++;
      for (let j = i * 2; j <= limit; j += i) {
        flags[j] = 1;
      }
    }
  }
  return count;
}

let total = 0;
for (let iter = 0; iter < 5; iter++) {
  total += sieve(1000000);
}
if (total !== 78498 * 5) throw new Error("unexpected sieve count: " + total);
console.log("RESULT:" + total);
