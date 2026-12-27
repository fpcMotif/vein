// META: global=window,worker
"use strict";

test(() => {
  const enc = new TextEncoder();
  assert_equals(enc.encoding, "utf-8");
  assert_array_equals(enc.encode(""), []);
  assert_array_equals(enc.encode("ABC"), [0x41, 0x42, 0x43]);
  assert_array_equals(enc.encode("é"), [0xc3, 0xa9]);
  assert_array_equals(enc.encode("€"), [0xe2, 0x82, 0xac]);
  assert_array_equals(enc.encode("😀"), [0xf0, 0x9f, 0x98, 0x80]);
}, "TextEncoder.encode handles ASCII, 2-byte Latin, 3-byte BMP, and 4-byte astral code points");

test(() => {
  const enc = new TextEncoder();
  // Lone surrogates are replaced with UTF-8 U+FFFD (EF BF BD)
  assert_array_equals(enc.encode("\uD800"), [0xef, 0xbf, 0xbd]);
  assert_array_equals(enc.encode("a\uDC00b"), [0x61, 0xef, 0xbf, 0xbd, 0x62]);
}, "TextEncoder.encode replaces unpaired surrogates with U+FFFD");

test(() => {
  const enc = new TextEncoder();
  const dest = new Uint8Array(5);
  // "a" (1B) + "é" (2B) + "€" (needs 3B -> won't fit in remaining 2B!)
  const res = enc.encodeInto("aé€", dest);
  assert_equals(res.read, 2);
  assert_equals(res.written, 3);
  assert_array_equals(dest, [0x61, 0xc3, 0xa9, 0, 0]);

  // Astral emoji (2 UTF-16 code units, 4 UTF-8 bytes) will not split when only 3 bytes remain
  const tight = new Uint8Array(3);
  const resAstral = enc.encodeInto("😀", tight);
  assert_equals(resAstral.read, 0);
  assert_equals(resAstral.written, 0);
}, "TextEncoder.encodeInto respects destination capacity without writing partial sequences");

test(() => {
  const dec = new TextDecoder();
  assert_equals(dec.encoding, "utf-8");
  const withBom = Uint8Array.of(0xef, 0xbb, 0xbf, 0x68, 0x69);
  assert_equals(dec.decode(withBom), "hi", "Default TextDecoder strips leading UTF-8 BOM");

  const keepBom = new TextDecoder("utf-8", { ignoreBOM: true });
  assert_equals(keepBom.decode(withBom), "\uFEFFhi", "ignoreBOM: true preserves U+FEFF");
}, "TextDecoder UTF-8 BOM stripping and ignoreBOM option");

test(() => {
  const nonFatal = new TextDecoder("utf-8", { fatal: false });
  assert_equals(nonFatal.decode(Uint8Array.of(0x61, 0xff, 0x62)), "a\uFFFDb");

  const fatalDec = new TextDecoder("utf-8", { fatal: true });
  assert_throws_js(TypeError, () => {
    fatalDec.decode(Uint8Array.of(0xc3, 0x28));
  });
  assert_throws_js(TypeError, () => {
    fatalDec.decode(Uint8Array.of(0xf0, 0x9f, 0x98)); // Truncated 4-byte sequence at EOF
  });
}, "TextDecoder fatal: false U+FFFD replacement vs fatal: true TypeError");

test(() => {
  const dec = new TextDecoder("utf-8");
  const bytes = new TextEncoder().encode("hé€😀!");
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += dec.decode(bytes.subarray(i, i + 1), { stream: true });
  }
  out += dec.decode();
  assert_equals(out, "hé€😀!");
}, "TextDecoder { stream: true } reassembles 1-byte chunks across multi-byte boundaries");

test(() => {
  const u16le = new TextDecoder("utf-16le");
  assert_equals(u16le.decode(Uint8Array.of(0x68, 0x00, 0x69, 0x00)), "hi");

  const win1252 = new TextDecoder("windows-1252");
  assert_equals(win1252.decode(Uint8Array.of(0x80, 0x41)), "€A", "windows-1252 maps 0x80 to Euro sign");

  assert_throws_js(RangeError, () => {
    new TextDecoder("totally-unknown-encoding-xyz");
  });
}, "TextDecoder legacy encodings (utf-16le, windows-1252) and unknown label RangeError");
