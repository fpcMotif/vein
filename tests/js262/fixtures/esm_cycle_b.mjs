import { aFn, getAStage, aStage } from "./esm_cycle_a.mjs";

export const bReady = true;

export function bCallsAHoisted() {
  return "b->" + aFn();
}

export function readAFromB() {
  return aStage + ":" + getAStage();
}
