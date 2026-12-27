import { record } from "./esm_tla_log.mjs";

record("child-a:start");
await Promise.resolve();
record("child-a:after-await");

export const childAValue = 17;
export const childAMetaUrl = import.meta.url;
