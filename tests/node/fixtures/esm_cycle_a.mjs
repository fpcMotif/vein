import { fromB, bReady } from './esm_cycle_b.mjs';

export let aReady = false;
export function fromA() {
  return 'A-hoisted';
}
export const seenInA = { fromB: fromB(), bReadyAtAInit: bReady };
aReady = true;
