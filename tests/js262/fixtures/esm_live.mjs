export let count = 1;
export const label = "initial";

// Call hoisted default function BEFORE its declaration line
export const preHoistCheck = hoistedDefault(14);

export function increment(step = 1) {
  count += step;
  return count;
}

export function reset(val = 0) {
  count = val;
}

export default function hoistedDefault(n) {
  return n * 3;
}
