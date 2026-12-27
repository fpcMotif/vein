function tak(x, y, z) {
  if (y >= x) return z;
  return tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y));
}

let sum = 0;
for (let i = 0; i < 40; i++) {
  sum += tak(24, 16, 8);
}
if (sum !== 360) throw new Error("unexpected tak sum: " + sum);
console.log("RESULT:" + sum);
