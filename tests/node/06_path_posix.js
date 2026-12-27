const assert = require("node:assert/strict");
const p = require("node:path").posix;

assert.equal(p.sep, "/");
assert.equal(p.delimiter, ":");
assert.equal(p.join("/foo", "bar", "baz/asdf", "quux", ".."), "/foo/bar/baz/asdf");
assert.equal(p.normalize("/foo/bar//baz/asdf/quux/.."), "/foo/bar/baz/asdf");
assert.equal(p.resolve("/a/b", "../c", "d"), "/a/c/d");
assert.equal(p.dirname("/a/b/c.txt"), "/a/b");
assert.equal(p.basename("/a/b/c.txt"), "c.txt");
assert.equal(p.basename("/a/b/c.txt", ".txt"), "c");
assert.equal(p.extname("index.tar.gz"), ".gz");
assert.equal(p.extname(".hidden"), "");
assert.equal(p.isAbsolute("/a/b"), true);
assert.equal(p.isAbsolute("a/b"), false);
assert.equal(p.relative("/data/orandea/test/aaa", "/data/orandea/impl/bbb"), "../../impl/bbb");

const parsed = p.parse("/home/user/dir/file.txt");
assert.deepStrictEqual(parsed, {
  root: "/", dir: "/home/user/dir", base: "file.txt", ext: ".txt", name: "file"
});
assert.equal(p.format(parsed), "/home/user/dir/file.txt");
console.log("path_posix:ok");
