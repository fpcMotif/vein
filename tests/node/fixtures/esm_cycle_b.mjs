import { fromA } from './esm_cycle_a.mjs';

export let bReady = false;
export function fromB() {
  return `B-sees-${fromA()}`;
}
bReady = true;
