// META: global=window,worker
"use strict";

test(() => {
  const h = new Headers({ "X-Custom": "one", "Content-Type": "text/plain" });
  assert_true(h.has("x-custom"));
  assert_equals(h.get("X-CUSTOM"), "one");

  h.append("x-custom", "two");
  assert_equals(h.get("x-custom"), "one, two");

  h.set("X-Custom", "replaced");
  assert_equals(h.get("x-custom"), "replaced");

  h.delete("content-type");
  assert_false(h.has("Content-Type"));

  assert_throws_js(TypeError, () => {
    h.set("Bad Header Name", "1");
  }, "Whitespace in header name throws TypeError");
  assert_throws_js(TypeError, () => {
    h.set("X-Newline", "line1\nline2");
  }, "Newline in header value throws TypeError");
}, "Headers case-insensitive operations, comma combining, and validation");

promise_test(async () => {
  const b = new Blob(["Hello ", Uint8Array.of(0x57, 0x6f, 0x72, 0x6c, 0x64), "!"], {
    type: "Text/Plain; charset=utf-8",
  });
  assert_equals(b.size, 12);
  assert_equals(b.type, "text/plain; charset=utf-8", "Blob lowercases MIME type");
  assert_equals(await b.text(), "Hello World!");

  const sliced = b.slice(6, -1, "application/octet-stream");
  assert_equals(sliced.size, 5);
  assert_equals(sliced.type, "application/octet-stream");
  assert_equals(await sliced.text(), "World");

  const ab = await sliced.arrayBuffer();
  assert_array_equals(new Uint8Array(ab), [0x57, 0x6f, 0x72, 0x6c, 0x64]);
}, "Blob construction, MIME normalization, negative slice(), text(), and arrayBuffer()");

promise_test(async () => {
  const f = new File(["vein-file-body"], "report.txt", { type: "text/plain", lastModified: 1700000000000 });
  assert_true(f instanceof Blob);
  assert_equals(f.name, "report.txt");
  assert_equals(f.lastModified, 1700000000000);
  assert_equals(await f.text(), "vein-file-body");
}, "File inherits from Blob and preserves name and lastModified");

test(() => {
  const fd = new FormData();
  fd.append("tag", "alpha");
  fd.append("tag", "beta");
  fd.append("count", 42);
  assert_true(fd.has("tag"));
  assert_equals(fd.get("tag"), "alpha");
  assert_array_equals(fd.getAll("tag"), ["alpha", "beta"]);
  assert_equals(fd.get("count"), "42");

  const blobVal = new Blob(["abc"], { type: "text/plain" });
  fd.append("upload", blobVal, "custom.txt");
  const gotFile = fd.get("upload");
  assert_true(gotFile instanceof Blob);
  if (typeof File === "function" && gotFile instanceof File) {
    assert_equals(gotFile.name, "custom.txt");
  }

  fd.set("tag", "only");
  assert_array_equals(fd.getAll("tag"), ["only"]);
  fd.delete("count");
  assert_false(fd.has("count"));
}, "FormData append, get, getAll, set, delete, and Blob entry wrapping");

promise_test(async () => {
  const req = new Request("https://example.com/api/items", {
    method: "post",
    headers: { "X-Token": "secret" },
    body: JSON.stringify({ item: "book" }),
  });
  assert_equals(req.method, "POST", "Standard HTTP method uppercased");
  assert_equals(req.url, "https://example.com/api/items");
  assert_equals(req.headers.get("x-token"), "secret");
  assert_false(req.bodyUsed);

  const cloned = req.clone();
  const parsed1 = await req.json();
  assert_true(req.bodyUsed);
  assert_equals(parsed1.item, "book");

  const text2 = await cloned.text();
  assert_equals(text2, '{"item":"book"}');

  assert_throws_js(TypeError, () => {
    new Request("https://example.com/get", { method: "GET", body: "disallowed" });
  }, "GET Request with body throws TypeError");
}, "Request normalization, clone() dual consumption, bodyUsed, and GET body guard");

promise_test(async () => {
  const res = new Response('{"status":"ready","n":7}', {
    status: 201,
    statusText: "Created",
    headers: { "Content-Type": "application/json" },
  });
  assert_equals(res.status, 201);
  assert_true(res.ok);
  assert_equals(res.statusText, "Created");

  const copy = res.clone();
  const obj = await res.json();
  assert_equals(obj.status, "ready");
  assert_equals(obj.n, 7);
  assert_true(res.bodyUsed);

  await promise_rejects_js(null, TypeError, res.text(), "Reading already-consumed Response body rejects with TypeError");
  assert_equals(await copy.text(), '{"status":"ready","n":7}');
}, "Response status, ok, clone(), json(), and single-consumption bodyUsed rejection");

promise_test(async () => {
  const jsonRes = Response.json({ hello: "vein" }, { status: 202 });
  assert_equals(jsonRes.status, 202);
  assert_true(jsonRes.headers.get("content-type").includes("application/json"));
  assert_equals((await jsonRes.json()).hello, "vein");

  const redir = Response.redirect("https://example.com/next", 302);
  assert_equals(redir.status, 302);
  assert_equals(redir.headers.get("location"), "https://example.com/next");
}, "Response.json() and Response.redirect() static helpers");
