// META: global=window,worker
"use strict";

test(() => {
  for (const label of ["utf-8", "utf8", "UTF-8", "  utf-8  ", "unicode-1-1-utf-8"]) {
    const d = new TextDecoder(label);
    assert_equals(d.encoding, "utf-8", `Alias "${label}" resolves to canonical "utf-8"`);
  }
}, "WHATWG Encoding standard UTF-8 alias labels canonicalize to 'utf-8'");

test(() => {
  // Per WHATWG Encoding standard, latin1 and iso-8859-1 map to windows-1252!
  for (const label of ["latin1", "iso-8859-1", "ascii", "us-ascii", "windows-1252"]) {
    const d = new TextDecoder(label);
    assert_equals(d.encoding, "windows-1252", `Label "${label}" maps to "windows-1252"`);
  }
}, "WHATWG Encoding standard maps latin1/iso-8859-1/ascii labels to windows-1252");

test(() => {
  const be = new TextDecoder("utf-16be");
  assert_equals(be.encoding, "utf-16be");
  assert_equals(be.decode(Uint8Array.of(0x00, 0x56, 0x00, 0x65, 0x00, 0x69, 0x00, 0x6e)), "Vein");
}, "TextDecoder utf-16be decodes big-endian UTF-16 code units");

test(() => {
  const ucs2 = new TextDecoder("ucs-2");
  assert_equals(ucs2.encoding, "utf-16le");
}, "Label 'ucs-2' canonicalizes to 'utf-16le'");

test(() => {
  const backing = new Uint8Array([0xff, 0xff, 0x56, 0x65, 0x69, 0x6e, 0xff]);
  const sliceView = backing.subarray(2, 6);
  assert_equals(new TextDecoder().decode(sliceView), "Vein");

  const dv = new DataView(backing.buffer, 2, 4);
  assert_equals(new TextDecoder().decode(dv), "Vein");
}, "TextDecoder.decode respects non-zero byteOffset and byteLength on TypedArray and DataView");

test(() => {
  const full = new Uint8Array(10).fill(0x2e);
  const sub = full.subarray(3, 7);
  const res = new TextEncoder().encodeInto("ABCD", sub);
  assert_equals(res.read, 4);
  assert_equals(res.written, 4);
  assert_array_equals(full, [0x2e, 0x2e, 0x2e, 0x41, 0x42, 0x43, 0x44, 0x2e, 0x2e, 0x2e]);
}, "TextEncoder.encodeInto writes strictly within subarray byteOffset bounds");

test(() => {
  const dec = new TextDecoder();
  assert_equals(dec.decode(), "");
  assert_equals(dec.decode(undefined), "");
  assert_equals(dec.decode(new ArrayBuffer(0)), "");
}, "TextDecoder.decode() with omitted or empty buffer returns empty string");

test(() => {
  const d1 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  assert_true(d1.fatal);
  assert_true(d1.ignoreBOM);
  const d2 = new TextDecoder();
  assert_false(d2.fatal);
  assert_false(d2.ignoreBOM);
}, "TextDecoder boolean getters fatal and ignoreBOM reflect constructor options");
