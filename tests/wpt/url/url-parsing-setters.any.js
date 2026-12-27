// META: global=window,worker
"use strict";

test(() => {
  const u = new URL("https://user:pass@Example.COM:8443/a/b/../c?x=1&y=2#frag");
  assert_equals(u.protocol, "https:");
  assert_equals(u.username, "user");
  assert_equals(u.password, "pass");
  assert_equals(u.hostname, "example.com");
  assert_equals(u.port, "8443");
  assert_equals(u.host, "example.com:8443");
  assert_equals(u.origin, "https://example.com:8443");
  assert_equals(u.pathname, "/a/c");
  assert_equals(u.search, "?x=1&y=2");
  assert_equals(u.hash, "#frag");
}, "WHATWG URL basic parsing, dot-segment normalization, and lowercase host");

test(() => {
  assert_equals(new URL("http://example.com:80/path").port, "", "Default HTTP port 80 is elided");
  assert_equals(new URL("https://example.com:443/path").href, "https://example.com/path", "Default HTTPS port 443 is elided");
  assert_equals(new URL("ws://example.com:80/chat").port, "", "Default WS port 80 is elided");
  assert_equals(new URL("wss://example.com:443/chat").port, "", "Default WSS port 443 is elided");
  assert_equals(new URL("https://example.com:80/path").port, "80", "Non-default port 80 on HTTPS is retained");
}, "Special scheme default port elision");

test(() => {
  const base = "https://vein.dev/docs/v1/guide/intro.html?old=1#top";
  assert_equals(new URL("../api.html", base).href, "https://vein.dev/docs/v1/api.html");
  assert_equals(new URL("/root.js", base).href, "https://vein.dev/root.js");
  assert_equals(new URL("?new=2", base).href, "https://vein.dev/docs/v1/guide/intro.html?new=2");
  assert_equals(new URL("#section", base).href, "https://vein.dev/docs/v1/guide/intro.html?old=1#section");
  assert_equals(new URL("//cdn.vein.dev/app.js", base).href, "https://cdn.vein.dev/app.js");
}, "Relative URL resolution against base URL");

test(() => {
  const ipv6 = new URL("http://[2001:db8::1]:9000/status");
  assert_equals(ipv6.hostname, "[2001:db8::1]");
  assert_equals(ipv6.port, "9000");
  assert_equals(ipv6.origin, "http://[2001:db8::1]:9000");
}, "IPv6 literal host parsing");

test(() => {
  const u = new URL("https://example.com/start");
  u.pathname = "nested/space here/é";
  assert_equals(u.pathname, "/nested/space%20here/%C3%A9");
  u.port = "443";
  assert_equals(u.port, "");
  u.port = "3000";
  assert_equals(u.host, "example.com:3000");
  u.search = "a=1";
  assert_equals(u.search, "?a=1");
  u.hash = "anchor";
  assert_equals(u.hash, "#anchor");
  u.hash = "";
  assert_false(u.href.endsWith("#"));
}, "URL component setters update href with proper percent-encoding");

test(() => {
  assert_throws_js(TypeError, () => {
    new URL("/relative/without/base");
  });
  assert_throws_js(TypeError, () => {
    new URL("http://exa mple.com");
  });
  if (typeof URL.canParse === "function") {
    assert_true(URL.canParse("https://example.org/ok"));
    assert_false(URL.canParse("/missing-base"));
    assert_true(URL.canParse("/with-base", "https://example.org"));
  }
}, "Invalid URL throws TypeError and URL.canParse matches parser verdict");
