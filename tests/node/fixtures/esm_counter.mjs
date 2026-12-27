export let count = 0;
export function inc(by = 1) {
  count += by;
  return count;
}
export function checkThis() {
  return this;
}
