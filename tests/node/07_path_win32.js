const assert = require("node:assert/strict");
const w = require("node:path").win32;

assert.equal(w.sep, "\\");
assert.equal(w.delimiter, ";");
assert.equal(w.basename("C:\\temp\\myfile.html"), "myfile.html");
assert.equal(w.dirname("C:\\temp\\myfile.html"), "C:\\temp");
assert.equal(w.isAbsolute("C:\\foo"), true);
assert.equal(w.isAbsolute("foo\\bar"), false);
assert.equal(w.join("C:\\a", "b", "..", "c"), "C:\\a\\c");
console.log("path_win32:ok");
