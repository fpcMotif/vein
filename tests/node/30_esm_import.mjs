import assert from "node:assert/strict";
import path from "node:path";
import { fileURLToPath } from "node:url";

assert.ok(import.meta.url.startsWith("file://"));
const thisFile = fileURLToPath(import.meta.url);
assert.equal(path.basename(thisFile), "30_esm_import.mjs");

const osMod = await import("node:os");
assert.equal(osMod.platform(), process.platform);
console.log("esm_import:ok");
