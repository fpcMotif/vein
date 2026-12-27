import { readAFromB, bReady, bCallsAHoisted } from "./esm_cycle_b.mjs";

// Call hoisted aFn via cyclic module B BEFORE aStage is mutated
export let aStage = "evaluating-a";
export const sawBReady = bReady;
export const sawBCallsA = bCallsAHoisted();
export const bSawInitialStage = readAFromB();

export function aFn() {
  return "from-a-hoisted";
}

export function getAStage() {
  return aStage;
}

aStage = "done-a";
export const bSawUpdatedStage = readAFromB();
