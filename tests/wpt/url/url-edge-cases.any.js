// META: global=window,worker
"use strict";

test(() => {
  // WHATWG special schemes treat backslashes `\` as path separators `/`
  const u = new URL("https://example.com\\a\\b\\..\\c");
  assert_equals(u.pathname, "/a/c");
  assert_equals(u.href, "https://example.com/a/c");
}, "Special-scheme URLs normalize backslashes to forward slashes");

test(() => {
  const dataUrl = new URL("data:text/plain;base64,SGVsbG8=");
  assert_equals(dataUrl.protocol, "data:");
  assert_equals(dataUrl.origin, "null", "Non-special data: URL has opaque 'null' origin");

  const customUrl = new URL("custom+proto://host/path?x=1");
  assert_equals(customUrl.protocol, "custom+proto:");
  assert_equals(customUrl.origin, "null", "Non-special custom scheme has opaque 'null' origin");
}, "Opaque 'null' origin for data: and non-special schemes");

test(() => {
  const idn = new URL("https://bücher.example/shop");
  assert_equals(idn.hostname, "xn--bcher-kva.example");
  assert_equals(idn.origin, "https://xn--bcher-kva.example");
}, "IDNA Punycode ToASCII host serialization on special URLs");

test(() => {
  const fileUrl = new URL("file:///var/log/vein.log");
  assert_equals(fileUrl.protocol, "file:");
  assert_equals(fileUrl.hostname, "");
  assert_equals(fileUrl.pathname, "/var/log/vein.log");
}, "file:/// URL empty host and pathname parsing");

test(() => {
  const u = new URL("https://example.com/item?id=9");
  assert_equals(u.toJSON(), u.href);
  assert_equals(JSON.stringify({ url: u }), '{"url":"https://example.com/item?id=9"}');
}, "URL.prototype.toJSON serializes href in JSON.stringify");

test(() => {
  const params = new URLSearchParams("x=10&y=20&z=30");
  assert_array_equals([...params.keys()], ["x", "y", "z"]);
  assert_array_equals([...params.values()], ["10", "20", "30"]);
  assert_array_equals([...params.entries()].map(([k, v]) => `${k}:${v}`), ["x:10", "y:20", "z:30"]);
}, "URLSearchParams keys(), values(), and entries() iterators");

test(() => {
  const params = new URLSearchParams("a=1&b=2&c=3");
  assert_equals(params.size, 3);
  params.delete("b");
  assert_equals(params.size, 2);
}, "URLSearchParams.prototype.size reflects current tuple count");

test(() => {
  const u = new URL("https://alice:secret@example.com/dashboard");
  u.username = "bob";
  u.password = "p@ss:1";
  assert_equals(u.username, "bob");
  assert_equals(u.password, "p%40ss%3A1");
  u.username = "";
  u.password = "";
  assert_equals(u.href, "https://example.com/dashboard");
}, "URL username and password setters percent-encode and clear credentials");
