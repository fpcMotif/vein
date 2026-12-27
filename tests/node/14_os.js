const assert = require("node:assert/strict");
const os = require("node:os");

assert.equal(os.platform(), process.platform);
assert.equal(os.arch(), process.arch);
assert.ok(os.EOL === "\n" || os.EOL === "\r\n");
assert.ok(os.endianness() === "LE" || os.endianness() === "BE");
assert.ok(typeof os.homedir() === "string" && os.homedir().length > 0);
assert.ok(typeof os.tmpdir() === "string" && os.tmpdir().length > 0);
assert.ok(typeof os.hostname() === "string" && os.hostname().length > 0);
assert.ok(Array.isArray(os.cpus()) && os.cpus().length >= 1);
assert.ok(os.totalmem() > 0 && os.freemem() >= 0);
assert.ok(typeof os.type() === "string" && os.uptime() >= 0);
console.log("os:ok");
