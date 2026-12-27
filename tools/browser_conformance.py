#!/usr/bin/env python3
"""Unified Browser Engine Conformance, Golden Layout, Differential Oracle & Reftest Runner.

Supports:
  --suite html5-tok      html5lib-tests tokenizer JSON suite (14 files, 6,824 cases)
  --suite html5-tree     WPT HTML5 tree-construction .dat suite (62 files, 1,952 cases)
  --suite css-parse      SimonSapin/css-parsing-tests CSS Syntax L3/Color suite (23 files, 8,366 cases)
  --suite layout-golden  Ladybird-style dump-layout-tree golden text tests
  --suite chrome-layout  Chrome-oracle differential bounding-rect tests (<= 0.5px)
  --suite reftest        WPT-style visual <link rel="match|mismatch"> pixel reftests
  --suite dom-text       Ladybird-style HTML+JS DOM/Events/WebAPI text assertion tests
  --suite vein-compat    Ported parity tests from vein main (page.html, bench.html, web.js)
  --suite all            Run all suites above

Vein CLI contract expected by this harness:
  vein test-html5-tok <path.test>                -> JSON {"results":[{"id":str,"pass":bool,"error":str}]}
  vein test-html5-tree <path.dat>                -> JSON {"results":[{"id":str,"pass":bool,"error":str}]}
       (or fallback: vein dump-dom --html5lib [--fragment <ctx>] [--no-js] -   via stdin)
  vein test-css-parse <path.json>                -> JSON {"results":[{"id":str,"pass":bool,"error":str}]}
  vein dump-layout <file.html> --size WxH --ahem -> deterministic layout-tree text
  vein dump-rects  <file.html> --size WxH --ahem -> JSON {"elements":[{"id":str,"rect":{x,y,width,height}}]}
  vein shot <file.html> <out.png> --size WxH --ahem -> PNG or PPM framebuffer image
  vein eval <file.html> <js>                     -> load page + run page scripts + print console/eval

Use `--oracle-chrome` to run `chrome-layout`, `reftest`, `dom-text`, and `vein-compat`
directly against local Google Chrome (/usr/bin/google-chrome) + Node (/opt/nvm/current/bin/node)
to validate that the test suite itself has zero authoring bugs.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

# Allow importing sibling chrome_layout_oracle
TOOLS_DIR = Path(__file__).resolve().parent
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import chrome_layout_oracle as oracle  # noqa: E402

REPO_ROOT = TOOLS_DIR.parent
TESTS_DIR = REPO_ROOT / "tests" / "browser"
DEFAULT_EXPECTATIONS = TESTS_DIR / "expectations.json"
DEFAULT_HTML5_TOK_DIR = Path("/tmp/html5lib-tests/tokenizer")
DEFAULT_HTML5_TREE_DIR = Path("/tmp/wpt-html-tree/html/syntax/parsing/resources")
DEFAULT_CSS_PARSE_DIR = Path("/tmp/css-parsing-tests")
DEFAULT_CHROME = "/usr/bin/google-chrome"
DEFAULT_NODE = "/opt/nvm/current/bin/node"
ALL_SUITES = [
    "html5-tok",
    "html5-tree",
    "css-parse",
    "layout-golden",
    "chrome-layout",
    "reftest",
    "dom-text",
    "vein-compat",
]


@dataclass
class CaseResult:
    case_id: str
    status: str  # PASS | FAIL | SKIP
    error: str = ""


@dataclass
class SuiteSummary:
    suite: str
    results: list[CaseResult] = field(default_factory=list)
    duration_s: float = 0.0
    note: str = ""

    @property
    def total(self) -> int:
        return len(self.results)

    @property
    def passed(self) -> int:
        return sum(1 for r in self.results if r.status == "PASS")

    @property
    def failed(self) -> int:
        return sum(1 for r in self.results if r.status == "FAIL")

    @property
    def skipped(self) -> int:
        return sum(1 for r in self.results if r.status == "SKIP")


# ---------------------------------------------------------------------------
# Pure-Python PNG & PPM Decoder + PNG Writer (Zero external image deps)
# ---------------------------------------------------------------------------

def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_image_rgba(path: Path) -> tuple[int, int, bytes]:
    """Decode PNG (8-bit RGB/RGBA/Gray/GrayA, non-interlaced) or P6 PPM into (w, h, rgba_bytes)."""
    raw = path.read_bytes()
    if raw[:2] == b"P6":
        # Binary PPM
        idx = 2
        tokens: list[bytes] = []
        n = len(raw)
        while len(tokens) < 3 and idx < n:
            while idx < n and raw[idx] in b" \t\r\n":
                idx += 1
            if idx < n and raw[idx] == ord("#"):
                while idx < n and raw[idx] != ord("\n"):
                    idx += 1
                continue
            start = idx
            while idx < n and raw[idx] not in b" \t\r\n":
                idx += 1
            tokens.append(raw[start:idx])
        w, h, maxval = int(tokens[0]), int(tokens[1]), int(tokens[2])
        idx += 1  # single whitespace after maxval
        rgb = raw[idx : idx + w * h * 3]
        out = bytearray(w * h * 4)
        out[0::4] = rgb[0::3]
        out[1::4] = rgb[1::3]
        out[2::4] = rgb[2::3]
        out[3::4] = b"\xff" * (w * h)
        return w, h, bytes(out)

    if raw[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"Unsupported image format in {path}")

    pos = 8
    w = h = bit_depth = color_type = 0
    idat_chunks: list[bytes] = []
    palette: bytes = b""
    trns: bytes = b""
    while pos + 8 <= len(raw):
        length, ctype = struct.unpack(">I4s", raw[pos : pos + 8])
        pos += 8
        cdata = raw[pos : pos + length]
        pos += length + 4  # skip CRC
        if ctype == b"IHDR":
            w, h, bit_depth, color_type, comp, flt, interlace = struct.unpack(">IIBBBBB", cdata)
            if bit_depth != 8 or interlace != 0:
                raise ValueError(f"Unsupported PNG IHDR bit_depth={bit_depth} interlace={interlace}")
        elif ctype == b"PLTE":
            palette = cdata
        elif ctype == b"tRNS":
            trns = cdata
        elif ctype == b"IDAT":
            idat_chunks.append(cdata)
        elif ctype == b"IEND":
            break

    bpp_map = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    if color_type not in bpp_map:
        raise ValueError(f"Unsupported PNG color_type={color_type}")
    bpp = bpp_map[color_type]
    stride = w * bpp
    decompressed = zlib.decompress(b"".join(idat_chunks))

    recon = bytearray(h * stride)
    src_off = 0
    for y in range(h):
        ftype = decompressed[src_off]
        src_off += 1
        row_start = y * stride
        prev_start = (y - 1) * stride
        for x in range(stride):
            v = decompressed[src_off + x]
            a = recon[row_start + x - bpp] if x >= bpp else 0
            b = recon[prev_start + x] if y > 0 else 0
            c = recon[prev_start + x - bpp] if (y > 0 and x >= bpp) else 0
            if ftype == 0:
                r = v
            elif ftype == 1:
                r = (v + a) & 0xFF
            elif ftype == 2:
                r = (v + b) & 0xFF
            elif ftype == 3:
                r = (v + ((a + b) >> 1)) & 0xFF
            elif ftype == 4:
                r = (v + _paeth(a, b, c)) & 0xFF
            else:
                raise ValueError(f"Unknown PNG filter {ftype}")
            recon[row_start + x] = r
        src_off += stride

    if color_type == 6:
        return w, h, bytes(recon)

    rgba = bytearray(w * h * 4)
    if color_type == 2:
        rgba[0::4] = recon[0::3]
        rgba[1::4] = recon[1::3]
        rgba[2::4] = recon[2::3]
        rgba[3::4] = b"\xff" * (w * h)
    elif color_type == 0:
        rgba[0::4] = recon
        rgba[1::4] = recon
        rgba[2::4] = recon
        rgba[3::4] = b"\xff" * (w * h)
    elif color_type == 4:
        rgba[0::4] = recon[0::2]
        rgba[1::4] = recon[0::2]
        rgba[2::4] = recon[0::2]
        rgba[3::4] = recon[1::2]
    elif color_type == 3:
        for i, pidx in enumerate(recon):
            p = pidx * 3
            rgba[i * 4] = palette[p]
            rgba[i * 4 + 1] = palette[p + 1]
            rgba[i * 4 + 2] = palette[p + 2]
            rgba[i * 4 + 3] = trns[pidx] if pidx < len(trns) else 255
    return w, h, bytes(rgba)


def encode_png_rgba(w: int, h: int, rgba: bytes) -> bytes:
    """Minimal pure-Python RGBA PNG encoder for reftest diff artifacts."""
    def chunk(ctype: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + ctype
            + data
            + struct.pack(">I", zlib.crc32(ctype + data) & 0xFFFFFFFF)
        )

    stride = w * 4
    raw_rows = bytearray()
    for y in range(h):
        raw_rows.append(0)  # Filter None
        raw_rows.extend(rgba[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw_rows), level=6))
        + chunk(b"IEND", b"")
    )


def compare_rgba_images(
    actual: tuple[int, int, bytes],
    expected: tuple[int, int, bytes],
    max_diff_allowed: int = 0,
    max_pixels_allowed: int = 0,
) -> tuple[bool, int, int, bytes | None]:
    """Compare two RGBA8 buffers. Returns (matched, diff_pixels, max_channel_diff, diff_rgba)."""
    w1, h1, b1 = actual
    w2, h2, b2 = expected
    if (w1, h1) != (w2, h2):
        return False, w1 * h1, 255, None
    if b1 == b2:
        return True, 0, 0, None

    diff_pixels = 0
    max_delta = 0
    diff_buf = bytearray(len(b1))
    mv1 = memoryview(b1)
    mv2 = memoryview(b2)
    for i in range(0, len(b1), 4):
        dr = abs(mv1[i] - mv2[i])
        dg = abs(mv1[i + 1] - mv2[i + 1])
        db = abs(mv1[i + 2] - mv2[i + 2])
        da = abs(mv1[i + 3] - mv2[i + 3])
        d = max(dr, dg, db, da)
        if d > 0:
            diff_pixels += 1
            if d > max_delta:
                max_delta = d
            # Highlight mismatch in bright magenta
            diff_buf[i] = 255
            diff_buf[i + 1] = 0
            diff_buf[i + 2] = 255
            diff_buf[i + 3] = 255
        else:
            # Dim matching pixel for context
            diff_buf[i] = mv1[i] >> 2
            diff_buf[i + 1] = mv1[i + 1] >> 2
            diff_buf[i + 2] = mv1[i + 2] >> 2
            diff_buf[i + 3] = 255

    matched = (max_delta <= max_diff_allowed) and (diff_pixels <= max_pixels_allowed)
    return matched, diff_pixels, max_delta, bytes(diff_buf)


# ---------------------------------------------------------------------------
# WPT HTML5 Tree Construction .dat Parser
# ---------------------------------------------------------------------------

def parse_html5_dat_file(path: Path) -> list[dict[str, Any]]:
    """Parse a WPT/html5lib tree-construction .dat file into structured test dicts."""
    raw = path.read_text(encoding="utf-8", errors="surrogateescape")
    tests: list[dict[str, Any]] = []
    if not raw.startswith("#data\n"):
        return tests

    # Split on test separator "\n\n#data\n"
    blocks = raw.split("\n\n#data\n")
    blocks[0] = blocks[0][len("#data\n") :]

    for idx, block in enumerate(blocks):
        lines = block.split("\n")
        # Strip single trailing newline at EOF if present
        if idx == len(blocks) - 1 and lines and lines[-1] == "":
            lines.pop()

        section = "data"
        data_lines: list[str] = []
        error_lines: list[str] = []
        fragment: str | None = None
        script_mode: str = "both"  # both | on | off
        doc_lines: list[str] = []

        for line in lines:
            if line in ("#errors", "#new-errors", "#document-fragment", "#script-off", "#script-on", "#document"):
                if line == "#errors":
                    section = "errors"
                elif line == "#new-errors":
                    section = "new-errors"
                elif line == "#document-fragment":
                    section = "fragment"
                elif line == "#script-off":
                    script_mode = "off"
                    section = "flag"
                elif line == "#script-on":
                    script_mode = "on"
                    section = "flag"
                elif line == "#document":
                    section = "document"
                continue

            if section == "data":
                data_lines.append(line)
            elif section in ("errors", "new-errors"):
                if line:
                    error_lines.append(line)
            elif section == "fragment":
                fragment = line
            elif section == "document":
                doc_lines.append(line)

        tests.append(
            {
                "index": idx,
                "id": f"{path.name}#{idx}",
                "data": "\n".join(data_lines),
                "errors_count": len(error_lines),
                "fragment": fragment,
                "script_mode": script_mode,
                "expected_document": "\n".join(doc_lines),
            }
        )
    return tests


# ---------------------------------------------------------------------------
# Suite Runners
# ---------------------------------------------------------------------------

def _run_batch_json_cmd(cmd: list[str], timeout: float) -> tuple[bool, list[dict[str, Any]], str]:
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
    except FileNotFoundError:
        return False, [], f"binary not found: {cmd[0]}"
    except subprocess.TimeoutExpired:
        return False, [], f"timeout after {timeout}s"

    if proc.returncode != 0 and not proc.stdout.strip().startswith("{"):
        return False, [], f"exit {proc.returncode}: {(proc.stderr or proc.stdout).strip()[:300]}"

    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        return False, [], f"invalid JSON output: {exc}"

    results = payload.get("results", [])
    if not isinstance(results, list):
        return False, [], "JSON missing 'results' list"
    return True, results, ""


def run_html5_tok(
    vein_bin: str,
    tok_dir: Path,
    name_filter: str | None,
    include_xml_violation: bool,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="html5-tok")
    if not tok_dir.is_dir():
        summary.note = f"missing {tok_dir}"
        return summary

    files = sorted(tok_dir.glob("*.test"))
    if not include_xml_violation:
        files = [f for f in files if f.name != "xmlViolation.test"]
    if name_filter:
        files = [f for f in files if name_filter in f.name]

    def run_file(fpath: Path) -> list[CaseResult]:
        data = json.loads(fpath.read_text(encoding="utf-8"))
        tests = data.get("tests", data.get("xmlViolationTests", []))
        ok, res, err = _run_batch_json_cmd([vein_bin, "test-html5-tok", str(fpath)], timeout=timeout)
        if not ok:
            return [CaseResult(f"{fpath.name}#{i}", "FAIL", err) for i in range(len(tests))]
        out: list[CaseResult] = []
        by_id = {str(r.get("id", f"{fpath.name}#{i}")): r for i, r in enumerate(res)}
        for i in range(len(tests)):
            cid = f"{fpath.name}#{i}"
            r = by_id.get(cid) or (res[i] if i < len(res) else None)
            if r is None:
                out.append(CaseResult(cid, "FAIL", "missing result from runner"))
            elif r.get("pass"):
                out.append(CaseResult(cid, "PASS"))
            else:
                out.append(CaseResult(cid, "FAIL", str(r.get("error", "mismatch"))))
        return out

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        for f_res in ex.map(run_file, files):
            summary.results.extend(f_res)
    summary.duration_s = time.monotonic() - t0
    return summary


def run_html5_tree(
    vein_bin: str,
    tree_dir: Path,
    name_filter: str | None,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="html5-tree")
    if not tree_dir.is_dir():
        summary.note = f"missing {tree_dir}"
        return summary

    files = sorted(tree_dir.glob("*.dat"))
    if name_filter:
        files = [f for f in files if name_filter in f.name]

    def run_file(fpath: Path) -> list[CaseResult]:
        parsed = parse_html5_dat_file(fpath)
        ok, res, err = _run_batch_json_cmd([vein_bin, "test-html5-tree", str(fpath)], timeout=timeout)
        if ok:
            out: list[CaseResult] = []
            by_id = {str(r.get("id", f"{fpath.name}#{i}")): r for i, r in enumerate(res)}
            for i, tc in enumerate(parsed):
                cid = tc["id"]
                r = by_id.get(cid) or (res[i] if i < len(res) else None)
                if r is None:
                    out.append(CaseResult(cid, "FAIL", "missing result from runner"))
                elif r.get("pass"):
                    out.append(CaseResult(cid, "PASS"))
                else:
                    out.append(CaseResult(cid, "FAIL", str(r.get("error", "tree mismatch"))))
            return out
        return [CaseResult(tc["id"], "FAIL", err) for tc in parsed]

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        for f_res in ex.map(run_file, files):
            summary.results.extend(f_res)
    summary.duration_s = time.monotonic() - t0
    return summary


def run_css_parse(
    vein_bin: str,
    css_dir: Path,
    name_filter: str | None,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="css-parse")
    if not css_dir.is_dir():
        summary.note = f"missing {css_dir}"
        return summary

    files = sorted(css_dir.glob("*.json"))
    if name_filter:
        files = [f for f in files if name_filter in f.name]

    def run_file(fpath: Path) -> list[CaseResult]:
        arr = json.loads(fpath.read_text(encoding="utf-8"))
        count = len(arr) // 2
        ok, res, err = _run_batch_json_cmd([vein_bin, "test-css-parse", str(fpath)], timeout=timeout)
        if not ok:
            return [CaseResult(f"{fpath.name}#{i}", "FAIL", err) for i in range(count)]
        out: list[CaseResult] = []
        by_id = {str(r.get("id", f"{fpath.name}#{i}")): r for i, r in enumerate(res)}
        for i in range(count):
            cid = f"{fpath.name}#{i}"
            r = by_id.get(cid) or (res[i] if i < len(res) else None)
            if r is None:
                out.append(CaseResult(cid, "FAIL", "missing result from runner"))
            elif r.get("pass"):
                out.append(CaseResult(cid, "PASS"))
            else:
                out.append(CaseResult(cid, "FAIL", str(r.get("error", "mismatch"))))
        return out

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        for f_res in ex.map(run_file, files):
            summary.results.extend(f_res)
    summary.duration_s = time.monotonic() - t0
    return summary


def run_layout_golden(
    vein_bin: str,
    golden_dir: Path,
    viewport: str,
    name_filter: str | None,
    update_golden: bool,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="layout-golden")
    in_dir = golden_dir / "input"
    exp_dir = golden_dir / "expected"
    if not in_dir.is_dir():
        summary.note = f"missing {in_dir}"
        return summary

    files = sorted(in_dir.glob("*.html"))
    if name_filter:
        files = [f for f in files if name_filter in f.name]

    def run_one(fpath: Path) -> CaseResult:
        cid = fpath.name
        exp_path = exp_dir / (fpath.stem + ".txt")
        cmd = [vein_bin, "dump-layout", str(fpath), "--size", viewport, "--ahem"]
        try:
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
        except FileNotFoundError:
            return CaseResult(cid, "FAIL", f"binary not found: {vein_bin}")
        except subprocess.TimeoutExpired:
            return CaseResult(cid, "FAIL", f"timeout after {timeout}s")

        if proc.returncode != 0:
            return CaseResult(cid, "FAIL", f"exit {proc.returncode}: {(proc.stderr or proc.stdout).strip()[:250]}")

        actual = proc.stdout.replace("\r\n", "\n").rstrip() + "\n"
        if update_golden:
            exp_dir.mkdir(parents=True, exist_ok=True)
            exp_path.write_text(actual, encoding="utf-8")
            return CaseResult(cid, "PASS")

        if not exp_path.is_file():
            return CaseResult(cid, "FAIL", f"missing expected golden: {exp_path}")
        expected = exp_path.read_text(encoding="utf-8").replace("\r\n", "\n").rstrip() + "\n"
        if actual == expected:
            return CaseResult(cid, "PASS")
        return CaseResult(cid, "FAIL", "layout tree dump differs from golden")

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        summary.results.extend(ex.map(run_one, files))
    summary.duration_s = time.monotonic() - t0
    return summary


def run_chrome_layout(
    vein_bin: str,
    oracle_dir: Path,
    viewport: str,
    tolerance: float,
    name_filter: str | None,
    oracle_chrome: bool,
    chrome_bin: str,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="chrome-layout")
    fixtures = oracle.discover_fixtures(oracle_dir, name_filter)
    if oracle_chrome:
        vp = oracle.parse_viewport(viewport)
        captured = oracle.capture_with_chrome(fixtures, chrome_bin, vp, oracle.DEFAULT_AHEM_PATH)
        for fpath in fixtures:
            exp_path = fpath.with_suffix(".expected.json")
            if not exp_path.is_file():
                summary.results.append(CaseResult(fpath.name, "FAIL", "missing .expected.json"))
                continue
            exp = json.loads(exp_path.read_text(encoding="utf-8"))
            act_map = oracle.normalize_vein_rects(captured[fpath])
            diffs = oracle.compare_rects(exp, act_map, tolerance=0.05)
            summary.results.append(
                CaseResult(fpath.name, "PASS" if not diffs else "FAIL", "; ".join(diffs[:3]))
            )
        summary.duration_s = time.monotonic() - t0
        return summary

    def run_one(fpath: Path) -> CaseResult:
        exp_path = fpath.with_suffix(".expected.json")
        if not exp_path.is_file():
            return CaseResult(fpath.name, "FAIL", "missing .expected.json")
        exp = json.loads(exp_path.read_text(encoding="utf-8"))
        ok, act_map, err = oracle.run_vein_on_fixture(vein_bin, fpath, viewport, timeout)
        if not ok:
            return CaseResult(fpath.name, "FAIL", err)
        diffs = oracle.compare_rects(exp, act_map, tolerance)
        if not diffs:
            return CaseResult(fpath.name, "PASS")
        return CaseResult(fpath.name, "FAIL", "; ".join(diffs[:3]))

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        summary.results.extend(ex.map(run_one, fixtures))
    summary.duration_s = time.monotonic() - t0
    return summary


_LINK_RE = re.compile(
    r'<link\b[^>]*rel=["\']?(match|mismatch)["\']?[^>]*href=["\']([^"\']+)["\']',
    re.IGNORECASE,
)
_LINK_RE_ALT = re.compile(
    r'<link\b[^>]*href=["\']([^"\']+)["\'][^>]*rel=["\']?(match|mismatch)["\']?',
    re.IGNORECASE,
)
_FUZZY_RE = re.compile(
    r'<meta\b[^>]*name=["\']?fuzzy["\']?[^>]*content=["\']([^"\']+)["\']',
    re.IGNORECASE,
)


def parse_reftest_meta(html_path: Path) -> tuple[str, Path | None, int, int]:
    """Return (rel_kind, ref_path, max_diff, max_pixels)."""
    text = html_path.read_text(encoding="utf-8")
    rel_kind = "match"
    ref_href: str | None = None
    m = _LINK_RE.search(text)
    if m:
        rel_kind, ref_href = m.group(1).lower(), m.group(2)
    else:
        m2 = _LINK_RE_ALT.search(text)
        if m2:
            ref_href, rel_kind = m2.group(1), m2.group(2).lower()

    ref_path = (html_path.parent / ref_href).resolve() if ref_href else None
    max_diff = 0
    max_pixels = 0
    fm = _FUZZY_RE.search(text)
    if fm:
        content = fm.group(1)
        md = re.search(r"maxDifference\s*=\s*(?:\d+\s*-\s*)?(\d+)", content)
        tp = re.search(r"totalPixels\s*=\s*(?:\d+\s*-\s*)?(\d+)", content)
        if md:
            max_diff = int(md.group(1))
        if tp:
            max_pixels = int(tp.group(1))
    return rel_kind, ref_path, max_diff, max_pixels


def run_reftests(
    vein_bin: str,
    reftest_dir: Path,
    viewport: str,
    name_filter: str | None,
    oracle_chrome: bool,
    chrome_bin: str,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="reftest")
    if not reftest_dir.is_dir():
        summary.note = f"missing {reftest_dir}"
        return summary

    tests = sorted(reftest_dir.glob("*-test.html"))
    if name_filter:
        tests = [f for f in tests if name_filter in f.name]

    fail_dir = REPO_ROOT / "target" / "reftest-failures"
    vp = oracle.parse_viewport(viewport)

    if oracle_chrome:
        from playwright.sync_api import sync_playwright

        ahem_css = oracle.load_ahem_css(oracle.DEFAULT_AHEM_PATH)
        with sync_playwright() as p, tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            browser = p.chromium.launch(
                executable_path=chrome_bin,
                headless=True,
                args=["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--font-render-hinting=none"],
            )
            ctx = browser.new_context(viewport={"width": vp[0], "height": vp[1]}, device_scale_factor=1)
            page = ctx.new_page()
            for tpath in tests:
                rel_kind, ref_path, max_diff, max_px = parse_reftest_meta(tpath)
                if not ref_path or not ref_path.is_file():
                    summary.results.append(CaseResult(tpath.name, "FAIL", "missing <link rel=match> ref"))
                    continue
                act_png = tmp_path / f"{tpath.stem}-actual.png"
                exp_png = tmp_path / f"{tpath.stem}-expected.png"
                for src, dst in ((tpath, act_png), (ref_path, exp_png)):
                    content = oracle.inject_ahem_into_html(src.read_text(encoding="utf-8"), ahem_css)
                    page.set_content(content, wait_until="load")
                    page.evaluate("() => document.fonts.ready")
                    page.screenshot(path=str(dst), full_page=False)
                a_img = decode_image_rgba(act_png)
                e_img = decode_image_rgba(exp_png)
                matched, diff_px, max_d, diff_rgba = compare_rgba_images(a_img, e_img, max_diff, max_px)
                ok = matched if rel_kind == "match" else (not matched)
                if ok:
                    summary.results.append(CaseResult(tpath.name, "PASS"))
                else:
                    fail_dir.mkdir(parents=True, exist_ok=True)
                    (fail_dir / f"{tpath.stem}-actual.png").write_bytes(act_png.read_bytes())
                    (fail_dir / f"{tpath.stem}-expected.png").write_bytes(exp_png.read_bytes())
                    if diff_rgba:
                        (fail_dir / f"{tpath.stem}-diff.png").write_bytes(
                            encode_png_rgba(a_img[0], a_img[1], diff_rgba)
                        )
                    summary.results.append(
                        CaseResult(tpath.name, "FAIL", f"rel={rel_kind} diff_pixels={diff_px} max_delta={max_d}")
                    )
            browser.close()
        summary.duration_s = time.monotonic() - t0
        return summary

    def run_one(tpath: Path) -> CaseResult:
        rel_kind, ref_path, max_diff, max_px = parse_reftest_meta(tpath)
        if not ref_path or not ref_path.is_file():
            return CaseResult(tpath.name, "FAIL", "missing <link rel=match> ref")
        with tempfile.TemporaryDirectory() as tmp:
            act_png = Path(tmp) / "actual.png"
            exp_png = Path(tmp) / "expected.png"
            for src, dst in ((tpath, act_png), (ref_path, exp_png)):
                cmd = [vein_bin, "shot", str(src), str(dst), "--size", viewport, "--ahem"]
                try:
                    proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
                except FileNotFoundError:
                    return CaseResult(tpath.name, "FAIL", f"binary not found: {vein_bin}")
                except subprocess.TimeoutExpired:
                    return CaseResult(tpath.name, "FAIL", f"timeout after {timeout}s")
                if proc.returncode != 0 or not dst.is_file():
                    return CaseResult(
                        tpath.name, "FAIL", f"vein shot failed: {(proc.stderr or proc.stdout).strip()[:200]}"
                    )
            a_img = decode_image_rgba(act_png)
            e_img = decode_image_rgba(exp_png)
            matched, diff_px, max_d, diff_rgba = compare_rgba_images(a_img, e_img, max_diff, max_px)
            ok = matched if rel_kind == "match" else (not matched)
            if ok:
                return CaseResult(tpath.name, "PASS")
            fail_dir.mkdir(parents=True, exist_ok=True)
            (fail_dir / f"{tpath.stem}-actual.png").write_bytes(act_png.read_bytes())
            (fail_dir / f"{tpath.stem}-expected.png").write_bytes(exp_png.read_bytes())
            if diff_rgba:
                (fail_dir / f"{tpath.stem}-diff.png").write_bytes(encode_png_rgba(a_img[0], a_img[1], diff_rgba))
            return CaseResult(tpath.name, "FAIL", f"rel={rel_kind} diff_pixels={diff_px} max_delta={max_d}")

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        summary.results.extend(ex.map(run_one, tests))
    summary.duration_s = time.monotonic() - t0
    return summary


def _check_dom_text_output(cid: str, raw_out: str, exp_path: Path) -> CaseResult:
    lines = [ln.rstrip() for ln in raw_out.replace("\r\n", "\n").splitlines() if ln.strip() != ""]
    fails = [ln for ln in lines if ln.startswith("FAIL:")]
    if fails:
        return CaseResult(cid, "FAIL", "; ".join(fails[:3]))
    if exp_path.is_file():
        expected = [ln.rstrip() for ln in exp_path.read_text(encoding="utf-8").splitlines() if ln.strip() != ""]
        if lines == expected:
            return CaseResult(cid, "PASS")
        return CaseResult(cid, "FAIL", f"expected {len(expected)} lines, got {len(lines)}: {lines[:3]!r}")
    if "DONE" in lines and any(ln.startswith("PASS:") for ln in lines):
        return CaseResult(cid, "PASS")
    return CaseResult(cid, "FAIL", f"missing DONE/PASS output: {lines[:3]!r}")


def run_dom_text(
    vein_bin: str,
    dom_dir: Path,
    name_filter: str | None,
    oracle_chrome: bool,
    chrome_bin: str,
    jobs: int,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="dom-text")
    if not dom_dir.is_dir():
        summary.note = f"missing {dom_dir}"
        return summary

    files = sorted(dom_dir.glob("*.html"))
    if name_filter:
        files = [f for f in files if name_filter in f.name]

    if oracle_chrome:
        from playwright.sync_api import sync_playwright

        ahem_css = oracle.load_ahem_css(oracle.DEFAULT_AHEM_PATH)
        with sync_playwright() as p:
            browser = p.chromium.launch(
                executable_path=chrome_bin,
                headless=True,
                args=["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage"],
            )
            ctx = browser.new_context(viewport={"width": 800, "height": 600}, device_scale_factor=1)
            for fpath in files:
                page = ctx.new_page()
                logs: list[str] = []
                errors: list[str] = []
                page.on("console", lambda msg: logs.append(msg.text))
                page.on("pageerror", lambda err: errors.append(str(err)))
                content = oracle.inject_ahem_into_html(fpath.read_text(encoding="utf-8"), ahem_css)
                # Use http-like base URL so history.pushState works in Chrome
                page.route("http://vein.test/**", lambda route: route.fulfill(body=content, content_type="text/html"))
                page.goto(f"http://vein.test/{fpath.name}", wait_until="load")
                # Wait briefly for async tests (MutationObserver / rAF / setTimeout) to emit DONE
                deadline = time.monotonic() + min(timeout, 5.0)
                while "DONE" not in logs and time.monotonic() < deadline:
                    page.wait_for_timeout(20)
                page.close()
                if errors:
                    summary.results.append(CaseResult(fpath.name, "FAIL", f"pageerror: {errors[0]}"))
                else:
                    summary.results.append(
                        _check_dom_text_output(fpath.name, "\n".join(logs), fpath.with_suffix(".expected.txt"))
                    )
            browser.close()
        summary.duration_s = time.monotonic() - t0
        return summary

    def run_one(fpath: Path) -> CaseResult:
        cmd = [vein_bin, "eval", str(fpath), "''", "--size", "800x600", "--wait", "2000"]
        try:
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
        except FileNotFoundError:
            return CaseResult(fpath.name, "FAIL", f"binary not found: {vein_bin}")
        except subprocess.TimeoutExpired:
            return CaseResult(fpath.name, "FAIL", f"timeout after {timeout}s")
        if proc.returncode != 0:
            return CaseResult(fpath.name, "FAIL", f"exit {proc.returncode}: {(proc.stderr or proc.stdout).strip()[:200]}")
        return _check_dom_text_output(fpath.name, proc.stdout, fpath.with_suffix(".expected.txt"))

    with ThreadPoolExecutor(max_workers=jobs) as ex:
        summary.results.extend(ex.map(run_one, files))
    summary.duration_s = time.monotonic() - t0
    return summary


def run_vein_compat(
    vein_bin: str,
    compat_dir: Path,
    name_filter: str | None,
    oracle_chrome: bool,
    chrome_bin: str,
    node_bin: str,
    timeout: float,
) -> SuiteSummary:
    t0 = time.monotonic()
    summary = SuiteSummary(suite="vein-compat")
    if not compat_dir.is_dir():
        summary.note = f"missing {compat_dir}"
        return summary

    def want(name: str) -> bool:
        return (not name_filter) or (name_filter in name)

    # 1. page.html (HTML5/DOM/CSSOM/WebAPI parity test from vein main)
    if want("page.html") and (compat_dir / "page.html").is_file():
        if oracle_chrome:
            from playwright.sync_api import sync_playwright

            with sync_playwright() as p:
                b = p.chromium.launch(executable_path=chrome_bin, headless=True, args=["--no-sandbox", "--disable-gpu"])
                ctx = b.new_context()
                page = ctx.new_page()
                logs: list[str] = []
                page.on("console", lambda m: logs.append(m.text))
                html = (compat_dir / "page.html").read_text(encoding="utf-8")
                page.route("http://vein.test/page.html", lambda r: r.fulfill(body=html, content_type="text/html"))
                page.goto("http://vein.test/page.html", wait_until="load")
                title = page.title()
                b.close()
                ok = title == "0" and any("all ok" in l for l in logs)
                summary.results.append(CaseResult("page.html", "PASS" if ok else "FAIL", f"title={title} logs={logs}"))
        else:
            cmd = [vein_bin, "eval", str(compat_dir / "page.html"), "document.title"]
            try:
                proc = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
                ok = proc.returncode == 0 and ("all ok" in proc.stdout or proc.stdout.strip().endswith("0"))
                summary.results.append(
                    CaseResult("page.html", "PASS" if ok else "FAIL", (proc.stderr or proc.stdout).strip()[:200])
                )
            except (FileNotFoundError, subprocess.TimeoutExpired) as exc:
                summary.results.append(CaseResult("page.html", "FAIL", str(exc)))

    # 2. bench.html (DOM microbenchmark smoke from vein main)
    if want("bench.html") and (compat_dir / "bench.html").is_file():
        if oracle_chrome:
            from playwright.sync_api import sync_playwright

            with sync_playwright() as p:
                b = p.chromium.launch(executable_path=chrome_bin, headless=True, args=["--no-sandbox", "--disable-gpu"])
                page = b.new_page()
                page.set_content((compat_dir / "bench.html").read_text(encoding="utf-8"), wait_until="load")
                title = page.title()
                out_text = page.eval_on_selector("#out", "el => el.textContent")
                b.close()
                parsed = json.loads(out_text)
                ok = title == "done" and "create 1k" in parsed and "events 10k" in parsed
                summary.results.append(CaseResult("bench.html", "PASS" if ok else "FAIL", f"title={title}"))
        else:
            cmd = [vein_bin, "eval", str(compat_dir / "bench.html"), "document.title"]
            try:
                proc = subprocess.run(cmd, capture_output=True, text=True, timeout=max(timeout, 30.0), check=False)
                ok = proc.returncode == 0 and "done" in proc.stdout
                summary.results.append(
                    CaseResult("bench.html", "PASS" if ok else "FAIL", (proc.stderr or proc.stdout).strip()[:200])
                )
            except (FileNotFoundError, subprocess.TimeoutExpired) as exc:
                summary.results.append(CaseResult("bench.html", "FAIL", str(exc)))

    # 3. web.js (WinterTC Streams/Fetch/URL/Encoding/Compression differential vs Node)
    if want("web.js") and (compat_dir / "web.js").is_file():
        node_proc = subprocess.run(
            [node_bin, str(compat_dir / "web.js")], capture_output=True, text=True, timeout=timeout, check=False
        )
        if oracle_chrome:
            ok = node_proc.returncode == 0 and "FAILED" not in node_proc.stdout and len(node_proc.stdout.splitlines()) >= 18
            summary.results.append(
                CaseResult("web.js", "PASS" if ok else "FAIL", (node_proc.stderr or node_proc.stdout).strip()[:200])
            )
        else:
            try:
                v_proc = subprocess.run(
                    [vein_bin, "run", str(compat_dir / "web.js")],
                    capture_output=True,
                    text=True,
                    timeout=timeout,
                    check=False,
                )
                ok = v_proc.returncode == 0 and v_proc.stdout == node_proc.stdout
                summary.results.append(
                    CaseResult("web.js", "PASS" if ok else "FAIL", (v_proc.stderr or v_proc.stdout).strip()[:200])
                )
            except (FileNotFoundError, subprocess.TimeoutExpired) as exc:
                summary.results.append(CaseResult("web.js", "FAIL", str(exc)))

    summary.duration_s = time.monotonic() - t0
    return summary


# ---------------------------------------------------------------------------
# Ratchet Manifest & Reporting
# ---------------------------------------------------------------------------

def evaluate_ratchet(
    summaries: list[SuiteSummary],
    expectations: dict[str, Any],
) -> tuple[list[str], list[str]]:
    """Return (regressions, unexpected_passes)."""
    regressions: list[str] = []
    unexpected_passes: list[str] = []
    suites_cfg = expectations.get("suites", {})
    for s in summaries:
        cfg = suites_cfg.get(s.suite, {})
        known_fails = set(cfg.get("known_failures", []))
        skips = set(cfg.get("skip", []))
        for r in s.results:
            if r.case_id in skips:
                continue
            if r.status == "FAIL" and r.case_id not in known_fails:
                regressions.append(f"{s.suite}::{r.case_id}: {r.error}")
            elif r.status == "PASS" and r.case_id in known_fails:
                unexpected_passes.append(f"{s.suite}::{r.case_id}")
    return regressions, unexpected_passes


def render_markdown(summaries: list[SuiteSummary], regressions: list[str], unexpected_passes: list[str]) -> str:
    lines = [
        "# Vein Browser Conformance Scorecard",
        "",
        "| Suite | Passed | Failed | Skipped | Total | Pass Rate | Time |",
        "|---|---:|---:|---:|---:|---:|---:|",
    ]
    tot_p = tot_f = tot_s = tot_n = 0
    for s in summaries:
        rate = (100.0 * s.passed / s.total) if s.total else 0.0
        lines.append(
            f"| `{s.suite}` | {s.passed} | {s.failed} | {s.skipped} | {s.total} | {rate:.1f}% | {s.duration_s:.2f}s |"
        )
        tot_p += s.passed
        tot_f += s.failed
        tot_s += s.skipped
        tot_n += s.total
    tot_rate = (100.0 * tot_p / tot_n) if tot_n else 0.0
    lines.append(f"| **TOTAL** | **{tot_p}** | **{tot_f}** | **{tot_s}** | **{tot_n}** | **{tot_rate:.1f}%** | |")
    lines.append("")
    lines.append(f"- Regressions (new failures): **{len(regressions)}**")
    lines.append(f"- Unexpected passes (ready to promote): **{len(unexpected_passes)}**")
    if regressions:
        lines.append("")
        lines.append("## Sample Regressions")
        for item in regressions[:25]:
            lines.append(f"- `{item}`")
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Vein Browser Conformance Harness")
    parser.add_argument("--vein", default=str(REPO_ROOT / "target" / "vein"))
    parser.add_argument(
        "--suite",
        default="all",
        help=f"Comma-separated list from {ALL_SUITES + ['all']}",
    )
    parser.add_argument("--jobs", type=int, default=max(1, os.cpu_count() or 2))
    parser.add_argument("--filter", dest="name_filter", default=None)
    parser.add_argument("--viewport", default="800x600")
    parser.add_argument("--tolerance", type=float, default=0.5)
    parser.add_argument("--timeout", type=float, default=15.0)
    parser.add_argument("--expectations", type=Path, default=DEFAULT_EXPECTATIONS)
    parser.add_argument("--update-expectations", action="store_true")
    parser.add_argument("--update-golden", action="store_true")
    parser.add_argument("--fail-on-unexpected-pass", action="store_true")
    parser.add_argument("--include-xml-violation", action="store_true")
    parser.add_argument("--oracle-chrome", action="store_true", help="Validate suites against Chrome + Node oracles")
    parser.add_argument("--chrome", default=DEFAULT_CHROME)
    parser.add_argument("--node", default=DEFAULT_NODE)
    parser.add_argument("--html5-tok-dir", type=Path, default=DEFAULT_HTML5_TOK_DIR)
    parser.add_argument("--html5-tree-dir", type=Path, default=DEFAULT_HTML5_TREE_DIR)
    parser.add_argument("--css-parse-dir", type=Path, default=DEFAULT_CSS_PARSE_DIR)
    parser.add_argument("--json-out", type=Path, default=None)
    parser.add_argument("--md-out", type=Path, default=None)
    args = parser.parse_args()

    requested = ALL_SUITES if args.suite == "all" else [s.strip() for s in args.suite.split(",") if s.strip()]
    unknown = [s for s in requested if s not in ALL_SUITES]
    if unknown:
        print(f"Unknown suite(s): {unknown}. Valid: {ALL_SUITES}", file=sys.stderr)
        return 2

    summaries: list[SuiteSummary] = []
    for suite in requested:
        if suite == "html5-tok":
            summaries.append(
                run_html5_tok(
                    args.vein, args.html5_tok_dir, args.name_filter, args.include_xml_violation, args.jobs, args.timeout
                )
            )
        elif suite == "html5-tree":
            summaries.append(run_html5_tree(args.vein, args.html5_tree_dir, args.name_filter, args.jobs, args.timeout))
        elif suite == "css-parse":
            summaries.append(run_css_parse(args.vein, args.css_parse_dir, args.name_filter, args.jobs, args.timeout))
        elif suite == "layout-golden":
            summaries.append(
                run_layout_golden(
                    args.vein,
                    TESTS_DIR / "layout_golden",
                    args.viewport,
                    args.name_filter,
                    args.update_golden,
                    args.jobs,
                    args.timeout,
                )
            )
        elif suite == "chrome-layout":
            summaries.append(
                run_chrome_layout(
                    args.vein,
                    TESTS_DIR / "layout_oracle",
                    args.viewport,
                    args.tolerance,
                    args.name_filter,
                    args.oracle_chrome,
                    args.chrome,
                    args.jobs,
                    args.timeout,
                )
            )
        elif suite == "reftest":
            summaries.append(
                run_reftests(
                    args.vein,
                    TESTS_DIR / "reftests",
                    args.viewport,
                    args.name_filter,
                    args.oracle_chrome,
                    args.chrome,
                    args.jobs,
                    args.timeout,
                )
            )
        elif suite == "dom-text":
            summaries.append(
                run_dom_text(
                    args.vein,
                    TESTS_DIR / "dom_text",
                    args.name_filter,
                    args.oracle_chrome,
                    args.chrome,
                    args.jobs,
                    args.timeout,
                )
            )
        elif suite == "vein-compat":
            summaries.append(
                run_vein_compat(
                    args.vein,
                    TESTS_DIR / "vein_compat",
                    args.name_filter,
                    args.oracle_chrome,
                    args.chrome,
                    args.node,
                    args.timeout,
                )
            )

    expectations: dict[str, Any] = {}
    if args.expectations.is_file():
        expectations = json.loads(args.expectations.read_text(encoding="utf-8"))

    if args.update_expectations:
        expectations.setdefault("schema_version", 1)
        suites_cfg = expectations.setdefault("suites", {})
        for s in summaries:
            entry = suites_cfg.setdefault(s.suite, {})
            entry["passed"] = s.passed
            entry["total"] = s.total
            entry["known_failures"] = sorted(r.case_id for r in s.results if r.status == "FAIL")
        args.expectations.write_text(json.dumps(expectations, indent=2) + "\n", encoding="utf-8")

    regressions, unexpected_passes = evaluate_ratchet(summaries, expectations)
    md = render_markdown(summaries, regressions, unexpected_passes)
    print(md, end="")

    if args.md_out:
        args.md_out.write_text(md, encoding="utf-8")
    if args.json_out:
        payload = {
            "suites": [
                {
                    "suite": s.suite,
                    "passed": s.passed,
                    "failed": s.failed,
                    "skipped": s.skipped,
                    "total": s.total,
                    "duration_s": round(s.duration_s, 3),
                    "note": s.note,
                    "failures": [{"id": r.case_id, "error": r.error} for r in s.results if r.status == "FAIL"][:200],
                }
                for s in summaries
            ],
            "regressions": regressions[:200],
            "unexpected_passes": unexpected_passes[:200],
        }
        args.json_out.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")

    if regressions:
        return 1
    if args.fail_on_unexpected_pass and unexpected_passes:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
