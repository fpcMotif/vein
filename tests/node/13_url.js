const assert = require("node:assert/strict");
const url = require("node:url");

const u = new url.URL("https://user:pass@example.com:8443/a/b?k=1&k=2#sec");
assert.equal(u.protocol, "https:");
assert.equal(u.username, "user");
assert.equal(u.password, "pass");
assert.equal(u.hostname, "example.com");
assert.equal(u.port, "8443");
assert.equal(u.pathname, "/a/b");
assert.equal(u.hash, "#sec");
assert.deepStrictEqual(u.searchParams.getAll("k"), ["1", "2"]);
u.searchParams.append("z", "hi there");
assert.equal(u.search, "?k=1&k=2&z=hi+there");

const fUrl = url.pathToFileURL("/tmp/hello world.txt");
assert.equal(fUrl.protocol, "file:");
assert.equal(url.fileURLToPath(fUrl), "/tmp/hello world.txt");
console.log("url:ok");
