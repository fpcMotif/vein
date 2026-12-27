import { record } from "./esm_tla_log.mjs";
import { childAValue } from "./esm_tla_child_a.mjs";

record("parent:start:" + childAValue);
const bonus = await Promise.resolve(25);
record("parent:done");

export const combinedValue = childAValue + bonus;
export default function dynamicFn(x) {
  return x + combinedValue;
}
