// In-place deterministic quicksort on 50,000 integers x 5
function quicksort(arr, lo, hi) {
  if (lo >= hi) return;
  const pivot = arr[(lo + hi) >> 1];
  let i = lo;
  let j = hi;
  while (i <= j) {
    while (arr[i] < pivot) i++;
    while (arr[j] > pivot) j--;
    if (i <= j) {
      const tmp = arr[i];
      arr[i] = arr[j];
      arr[j] = tmp;
      i++;
      j--;
    }
  }
  if (lo < j) quicksort(arr, lo, j);
  if (i < hi) quicksort(arr, i, hi);
}

const N = 50000;
let checksum = 0;
for (let iter = 0; iter < 5; iter++) {
  const arr = new Array(N);
  let seed = 1234567 + iter;
  for (let i = 0; i < N; i++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) | 0;
    arr[i] = seed;
  }
  quicksort(arr, 0, N - 1);
  for (let i = 1; i < N; i++) {
    if (arr[i - 1] > arr[i]) throw new Error("not sorted at " + i);
  }
  checksum = (checksum + arr[0] + arr[N >> 1] + arr[N - 1]) | 0;
}
console.log("RESULT:" + checksum);
