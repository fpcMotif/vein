// 1,000,000 closure creations & upvalue mutations
function makeCounter(start) {
  let count = start;
  return function (step) {
    count += step;
    return count;
  };
}

let total = 0;
for (let i = 0; i < 1000000; i++) {
  const c = makeCounter(i & 255);
  total = (total + c(1) + c(2)) | 0;
}
console.log("RESULT:" + total);
