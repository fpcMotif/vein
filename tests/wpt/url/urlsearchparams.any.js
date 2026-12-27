// META: global=window,worker
"use strict";

test(() => {
  const fromQuery = new URLSearchParams("?a=1&b=two+words&a=3");
  assert_array_equals(fromQuery.getAll("a"), ["1", "3"]);
  assert_equals(fromQuery.get("b"), "two words");
  assert_equals(fromQuery.get("missing"), null);

  const fromPairs = new URLSearchParams([["k", "v1"], ["k", "v2"]]);
  assert_array_equals(fromPairs.getAll("k"), ["v1", "v2"]);

  const fromRecord = new URLSearchParams({ lang: "en", page: "4" });
  assert_equals(fromRecord.toString(), "lang=en&page=4");
}, "URLSearchParams constructor overloads: query string, pair sequence, and record");

test(() => {
  const p = new URLSearchParams("a=1&b=2&a=3");
  p.append("c", "4");
  assert_true(p.has("a"));
  p.set("a", "single");
  assert_array_equals(p.getAll("a"), ["single"]);
  assert_equals(p.toString(), "a=single&b=2&c=4");
  p.delete("b");
  assert_false(p.has("b"));
  assert_equals(p.toString(), "a=single&c=4");
}, "URLSearchParams append, set, has, and delete");

test(() => {
  const p = new URLSearchParams();
  p.append("q", "hello world");
  p.append("sym", "a&b=c+é");
  const encoded = p.toString();
  assert_equals(encoded, "q=hello+world&sym=a%26b%3Dc%2B%C3%A9");

  const round = new URLSearchParams(encoded);
  assert_equals(round.get("q"), "hello world");
  assert_equals(round.get("sym"), "a&b=c+é");
}, "application/x-www-form-urlencoded space-as-plus and UTF-8 percent-encoding roundtrip");

test(() => {
  const p = new URLSearchParams("z=1&a=first&m=2&a=second");
  p.sort();
  assert_equals(p.toString(), "a=first&a=second&m=2&z=1", "sort() orders by UTF-16 code units and preserves relative duplicate stability");
}, "URLSearchParams.prototype.sort() stable code-unit ordering");

test(() => {
  const u = new URL("https://example.com/search?q=rust");
  u.searchParams.append("tag", "browser");
  assert_equals(u.href, "https://example.com/search?q=rust&tag=browser");

  u.search = "?replaced=true";
  assert_equals(u.searchParams.get("q"), null);
  assert_equals(u.searchParams.get("replaced"), "true");
}, "Live bidirectional synchronization between URL.search and URL.searchParams");
