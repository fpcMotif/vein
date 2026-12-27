#!/usr/bin/env python3
"""
Vein ECMA-262 / Test262 Conformance Runner.

Implements Test262 INTERPRETING.md semantics:
  - Discovers tests under --test262-dir (default: /tmp/test262), skipping *_FIXTURE*
  - Parses /*--- ... ---*/ restricted YAML frontmatter (flags, includes, features, negative, locale)
  - Executes sloppy + strict variants by default, or single mode for onlyStrict/noStrict/module/raw
  - Evaluates harness/assert.js + harness/sta.js (+ doneprintHandle.js for async) + includes
  - Injects print() and $262 host bindings
  - Validates negative tests on both phase (parse|resolution|runtime) and exact Error constructor name
  - Enforces zero-regression ratchet against tests/test262/expectations.json
  - Emits per-section ES pass-rate scorecard (terminal, JSON, Markdown)

CLI Contract with `vein`:
  1. Native mode (--driver native, for `vein --test262`):
       vein --test262 <test_file> [--strict] [--module] [--raw] [--async]
            [--harness-dir <dir>] [--include <file> ...]
     Expected conventions on failure:
       - Exit 0: test completed normally (for async, stdout contains Test262:AsyncTestComplete)
       - Exit != 0: stderr first line formatted as:
           TEST262_PHASE:parse:<ErrorName>:<msg>
           TEST262_PHASE:resolution:<ErrorName>:<msg>
           TEST262_PHASE:runtime:<ErrorName>:<msg>
         (Fallback parser also recognizes standard `<ErrorName>:` messages.)
  2. Script-driver mode (--driver script, works immediately with `vein run`, `node`, `bun`):
       Synthesizes a self-contained test wrapper (or module + harness) in a temp dir and runs
       `<engine_cmd> <file>`.
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_TEST262_DIR = Path("/tmp/test262")
DEFAULT_MANIFEST = REPO_ROOT / "tests" / "test262" / "expectations.json"
NODE_BIN = "/opt/nvm/current/bin/node"

FRONTMATTER_RE = re.compile(r"/\*---\s*\n(.*?)\n---\*/", re.DOTALL)
PHASE_MARKER_RE = re.compile(r"TEST262_PHASE:(parse|resolution|runtime):([A-Za-z0-9_$]+):(.*)")
ERROR_NAME_RE = re.compile(
    r"\b(SyntaxError|ReferenceError|TypeError|RangeError|URIError|EvalError|AggregateError|Test262Error|Error)\b"
)


@dataclass
class TestMetadata:
    flags: list[str] = field(default_factory=list)
    includes: list[str] = field(default_factory=list)
    features: list[str] = field(default_factory=list)
    locale: list[str] = field(default_factory=list)
    negative_phase: str | None = None
    negative_type: str | None = None


@dataclass
class TestCase:
    rel_path: str
    abs_path: Path
    mode: str  # "sloppy" | "strict" | "module" | "raw"
    meta: TestMetadata

    @property
    def test_id(self) -> str:
        return f"{self.rel_path}#{self.mode}"

    @property
    def section(self) -> str:
        parts = self.rel_path.split("/")
        if len(parts) >= 2:
            return f"{parts[0]}/{parts[1]}"
        return parts[0]


@dataclass
class TestResult:
    test_id: str
    rel_path: str
    section: str
    mode: str
    status: str  # "pass" | "fail" | "skip" | "timeout"
    detail: str = ""
    elapsed_ms: float = 0.0


def _parse_inline_list(val: str) -> list[str]:
    inner = val.strip()
    if inner.startswith("[") and inner.endswith("]"):
        inner = inner[1:-1].strip()
        if not inner:
            return []
        return [item.strip().strip("'\"") for item in inner.split(",") if item.strip()]
    return [inner.strip("'\"")] if inner else []


def parse_frontmatter(source: str) -> TestMetadata:
    """Fast, zero-dependency parser for Test262's restricted YAML frontmatter."""
    meta = TestMetadata()
    m = FRONTMATTER_RE.search(source)
    if not m:
        return meta

    lines = m.group(1).splitlines()
    current_key: str | None = None
    in_negative = False

    for raw_line in lines:
        stripped = raw_line.strip()
        if not stripped or stripped.startswith("#"):
            continue

        indent = len(raw_line) - len(raw_line.lstrip(" "))

        if in_negative and indent > 0 and ":" in stripped:
            k, v = stripped.split(":", 1)
            k = k.strip()
            v = v.strip().strip("'\"")
            if k == "phase":
                meta.negative_phase = v
            elif k == "type":
                meta.negative_type = v
            continue

        if indent > 0 and stripped.startswith("- ") and current_key in (
            "flags",
            "includes",
            "features",
            "locale",
        ):
            item = stripped[2:].strip().strip("'\"")
            if item:
                getattr(meta, current_key).append(item)
            continue

        if indent == 0 and ":" in stripped:
            in_negative = False
            current_key = None
            k, v = stripped.split(":", 1)
            k = k.strip()
            v = v.strip()
            if k in ("flags", "includes", "features", "locale"):
                current_key = k
                if v:
                    getattr(meta, k).extend(_parse_inline_list(v))
            elif k == "negative":
                in_negative = True
                # Handle inline negative: {phase: parse, type: SyntaxError}
                if v.startswith("{") and v.endswith("}"):
                    for part in v[1:-1].split(","):
                        if ":" in part:
                            nk, nv = part.split(":", 1)
                            nk, nv = nk.strip(), nv.strip().strip("'\"")
                            if nk == "phase":
                                meta.negative_phase = nv
                            elif nk == "type":
                                meta.negative_type = nv

    return meta


def load_manifest(path: Path | None) -> dict[str, Any]:
    if not path or not path.exists():
        return {"skip_dirs": [], "skip_features": [], "skip_paths": [], "known_failures": []}
    with path.open("r", encoding="utf-8") as f:
        return json.load(f)


def discover_tests(
    test262_dir: Path,
    manifest: dict[str, Any],
    path_filter: str | None = None,
    include_intl: bool = False,
    limit: int | None = None,
) -> tuple[list[TestCase], int]:
    test_root = test262_dir / "test"
    if not test_root.is_dir():
        raise FileNotFoundError(f"Test262 test directory not found: {test_root}")

    skip_dirs = tuple(manifest.get("skip_dirs", []))
    skip_features = set(manifest.get("skip_features", []))
    skip_paths = set(manifest.get("skip_paths", []))

    cases: list[TestCase] = []
    skipped = 0

    for dirpath, dirnames, filenames in os.walk(test_root):
        dirnames.sort()
        rel_dir = os.path.relpath(dirpath, test_root).replace(os.sep, "/")
        if rel_dir == ".":
            rel_dir = ""

        if not include_intl and (rel_dir.startswith("intl402") or rel_dir.startswith("staging/intl402")):
            dirnames.clear()
            continue

        if any(rel_dir == sd or rel_dir.startswith(sd + "/") for sd in skip_dirs):
            dirnames.clear()
            continue

        for fname in sorted(filenames):
            if not fname.endswith(".js") or "_FIXTURE" in fname:
                continue
            rel_path = f"{rel_dir}/{fname}" if rel_dir else fname
            if path_filter and path_filter not in rel_path:
                continue
            if rel_path in skip_paths:
                skipped += 1
                continue

            abs_path = Path(dirpath) / fname
            try:
                src = abs_path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                skipped += 1
                continue

            meta = parse_frontmatter(src)
            if any(feat in skip_features for feat in meta.features):
                skipped += 1
                continue
            if "CanBlockIsFalse" in meta.flags:
                # Standard CLI/Node agents have [[CanBlock]] = true unless configured otherwise
                skipped += 1
                continue

            flags = set(meta.flags)
            if "raw" in flags:
                modes = ["raw"]
            elif "module" in flags:
                modes = ["module"]
            elif "onlyStrict" in flags:
                modes = ["strict"]
            elif "noStrict" in flags:
                modes = ["sloppy"]
            else:
                modes = ["sloppy", "strict"]

            for mode in modes:
                cases.append(TestCase(rel_path=rel_path, abs_path=abs_path, mode=mode, meta=meta))
                if limit and len(cases) >= limit:
                    return cases, skipped

    return cases, skipped


SCRIPT_PRELUDE = """\
var print = typeof print === 'function' ? print : function(msg) {
  if (typeof console !== 'undefined' && console.log) console.log(String(msg));
};
var $262 = {
  global: globalThis,
  evalScript: function(code) { return (0, eval)(code); },
  createRealm: function() { throw new Error('createRealm unsupported in script driver'); },
  detachArrayBuffer: function(buf) {
    if (typeof structuredClone === 'function') {
      try { structuredClone(buf, { transfer: [buf] }); return; } catch (_) {}
    }
    throw new Error('detachArrayBuffer unsupported');
  },
  gc: function() { if (typeof gc === 'function') gc(); }
};
"""


def _classify_error(stderr: str, stdout: str) -> tuple[str | None, str | None]:
    """Return (phase, error_type) extracted from engine stderr/stdout."""
    m = PHASE_MARKER_RE.search(stderr)
    if m:
        return m.group(1), m.group(2)

    combined = stderr + "\n" + stdout
    m2 = ERROR_NAME_RE.search(combined)
    err_type = m2.group(1) if m2 else None

    if err_type == "SyntaxError":
        return "parse", "SyntaxError"
    if "ERR_MODULE_NOT_FOUND" in combined or "Cannot find module" in combined or "does not provide an export" in combined:
        return "resolution", err_type or "SyntaxError"
    return "runtime", err_type


def _run_native(
    case: TestCase,
    vein_bin: str,
    harness_dir: Path,
    timeout: float,
) -> TestResult:
    t0 = time.perf_counter()
    cmd = [vein_bin, "--test262", str(case.abs_path), "--harness-dir", str(harness_dir)]
    if case.mode == "strict":
        cmd.append("--strict")
    elif case.mode == "module":
        cmd.append("--module")
    elif case.mode == "raw":
        cmd.append("--raw")
    if "async" in case.meta.flags:
        cmd.append("--async")
    for inc in case.meta.includes:
        cmd.extend(["--include", inc])

    try:
        proc = subprocess.run(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=timeout,
            cwd=str(case.abs_path.parent),
        )
    except subprocess.TimeoutExpired:
        return TestResult(
            case.test_id, case.rel_path, case.section, case.mode, "timeout",
            f"exceeded {timeout}s", (time.perf_counter() - t0) * 1000.0
        )

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return _evaluate_outcome(case, proc.returncode, proc.stdout, proc.stderr, elapsed_ms)


def _run_script_driver(
    case: TestCase,
    engine_cmd: list[str],
    harness_dir: Path,
    timeout: float,
) -> TestResult:
    t0 = time.perf_counter()
    src = case.abs_path.read_text(encoding="utf-8", errors="replace")
    is_async = "async" in case.meta.flags

    # Module tests need relative ./ fixture resolution, so keep them in a temp file alongside fixtures or use native mode.
    if case.mode == "module":
        # Create temporary runner file inside a temp dir with symlinks to sibling fixtures
        with tempfile.TemporaryDirectory(prefix="t262_mod_") as td:
            td_path = Path(td)
            for sib in case.abs_path.parent.iterdir():
                if "_FIXTURE" in sib.name or sib.suffix == ".json":
                    try:
                        os.symlink(sib, td_path / sib.name)
                    except OSError:
                        shutil.copy2(sib, td_path / sib.name)

            harness_parts = [SCRIPT_PRELUDE]
            for hname in ("assert.js", "sta.js"):
                harness_parts.append((harness_dir / hname).read_text(encoding="utf-8"))
            if is_async:
                harness_parts.append((harness_dir / "doneprintHandle.js").read_text(encoding="utf-8"))
            for inc in case.meta.includes:
                inc_path = harness_dir / inc
                if inc_path.exists():
                    harness_parts.append(inc_path.read_text(encoding="utf-8"))

            harness_file = td_path / "__harness.cjs"
            harness_file.write_text("\n".join(harness_parts), encoding="utf-8")
            mod_file = td_path / case.abs_path.with_suffix(".mjs").name
            mod_file.write_text(src, encoding="utf-8")

            # For Node, preload harness via -r; for vein run, pass harness + module
            if Path(engine_cmd[0]).name == "node":
                cmd = [engine_cmd[0], "-r", str(harness_file), str(mod_file)]
            else:
                cmd = engine_cmd + [str(mod_file)]

            try:
                proc = subprocess.run(
                    cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                    text=True, timeout=timeout, cwd=str(td_path),
                )
            except subprocess.TimeoutExpired:
                return TestResult(
                    case.test_id, case.rel_path, case.section, case.mode, "timeout",
                    f"exceeded {timeout}s", (time.perf_counter() - t0) * 1000.0
                )
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            return _evaluate_outcome(case, proc.returncode, proc.stdout, proc.stderr, elapsed_ms)

    # Script / raw / strict / sloppy modes
    with tempfile.TemporaryDirectory(prefix="t262_") as td:
        td_path = Path(td)
        test_file = td_path / "test.js"

        if case.mode == "raw":
            test_file.write_text(src, encoding="utf-8")
            cmd = engine_cmd + [str(test_file)]
        else:
            harness_parts = [SCRIPT_PRELUDE]
            for hname in ("assert.js", "sta.js"):
                harness_parts.append((harness_dir / hname).read_text(encoding="utf-8"))
            if is_async:
                harness_parts.append((harness_dir / "doneprintHandle.js").read_text(encoding="utf-8"))
            for inc in case.meta.includes:
                inc_path = harness_dir / inc
                if inc_path.exists():
                    harness_parts.append(inc_path.read_text(encoding="utf-8"))

            test_body = ('"use strict";\n' + src) if case.mode == "strict" else src

            # Use Node -r harness for exact sloppy/strict separation + clean parse-phase errors
            if Path(engine_cmd[0]).name == "node":
                harness_file = td_path / "__harness.js"
                # Bind harness vars onto globalThis so strict test script sees them
                harness_code = (
                    "\n".join(harness_parts)
                    + "\nglobalThis.print = print; globalThis.$262 = $262;"
                    + "\nglobalThis.Test262Error = Test262Error; globalThis.$DONOTEVALUATE = $DONOTEVALUATE;"
                    + "\nglobalThis.assert = assert; globalThis.compareArray = compareArray;"
                    + ("\nglobalThis.$DONE = $DONE; globalThis.__consolePrintHandle__ = __consolePrintHandle__;" if is_async else "")
                    + "\n"
                )
                # Also export any extra `defines` from includes onto globalThis via vm.runInThisContext
                loader_code = (
                    "const vm = require('vm');\n"
                    f"vm.runInThisContext({json.dumps(chr(10).join(harness_parts))});\n"
                )
                harness_file.write_text(loader_code, encoding="utf-8")
                test_file.write_text(test_body, encoding="utf-8")
                cmd = [engine_cmd[0], "-r", str(harness_file), str(test_file)]
            else:
                # For `vein run`, concatenate harness + test (note: strict mode wraps only test via eval or preamble)
                if case.mode == "strict":
                    combined = (
                        "\n".join(harness_parts)
                        + "\n$262.evalScript("
                        + json.dumps('"use strict";\n' + src)
                        + ");\n"
                    )
                else:
                    combined = "\n".join(harness_parts) + "\n;\n" + src
                test_file.write_text(combined, encoding="utf-8")
                cmd = engine_cmd + [str(test_file)]

        try:
            proc = subprocess.run(
                cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                text=True, timeout=timeout, cwd=str(td_path),
            )
        except subprocess.TimeoutExpired:
            return TestResult(
                case.test_id, case.rel_path, case.section, case.mode, "timeout",
                f"exceeded {timeout}s", (time.perf_counter() - t0) * 1000.0
            )

        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        return _evaluate_outcome(case, proc.returncode, proc.stdout, proc.stderr, elapsed_ms)


def _evaluate_outcome(
    case: TestCase,
    returncode: int,
    stdout: str,
    stderr: str,
    elapsed_ms: float,
) -> TestResult:
    is_async = "async" in case.meta.flags
    neg_phase = case.meta.negative_phase
    neg_type = case.meta.negative_type

    if neg_phase is not None:
        if returncode == 0:
            return TestResult(
                case.test_id, case.rel_path, case.section, case.mode, "fail",
                f"expected negative {neg_phase}:{neg_type}, but exited 0", elapsed_ms
            )
        actual_phase, actual_type = _classify_error(stderr, stdout)
        if neg_type and actual_type != neg_type:
            return TestResult(
                case.test_id, case.rel_path, case.section, case.mode, "fail",
                f"expected error {neg_type} (phase={neg_phase}), got {actual_type} (phase={actual_phase}): {stderr.strip()[:160]}",
                elapsed_ms,
            )
        # Enforce phase when explicit TEST262_PHASE marker is present or parse vs runtime clearly mismatched
        if actual_phase and actual_phase != neg_phase and not (neg_phase == "resolution" and actual_phase == "parse"):
            return TestResult(
                case.test_id, case.rel_path, case.section, case.mode, "fail",
                f"wrong phase: expected {neg_phase}, got {actual_phase} ({actual_type})",
                elapsed_ms,
            )
        return TestResult(case.test_id, case.rel_path, case.section, case.mode, "pass", "", elapsed_ms)

    # Positive test
    if returncode != 0:
        msg = (stderr.strip() or stdout.strip()).splitlines()[-1:] or ["non-zero exit"]
        return TestResult(
            case.test_id, case.rel_path, case.section, case.mode, "fail",
            f"exit={returncode}: {msg[0][:180]}", elapsed_ms
        )

    if is_async:
        if "Test262:AsyncTestFailure:" in stdout:
            return TestResult(
                case.test_id, case.rel_path, case.section, case.mode, "fail",
                stdout.strip()[:180], elapsed_ms
            )
        if "Test262:AsyncTestComplete" not in stdout:
            return TestResult(
                case.test_id, case.rel_path, case.section, case.mode, "fail",
                "async test completed without Test262:AsyncTestComplete", elapsed_ms
            )

    return TestResult(case.test_id, case.rel_path, case.section, case.mode, "pass", "", elapsed_ms)


def format_scorecard(results: list[TestResult], skipped: int, wall_s: float) -> tuple[str, dict[str, Any]]:
    by_section: dict[str, dict[str, int]] = collections.defaultdict(
        lambda: {"pass": 0, "fail": 0, "timeout": 0, "total": 0}
    )
    totals = {"pass": 0, "fail": 0, "timeout": 0, "total": 0}

    for r in results:
        totals["total"] += 1
        totals[r.status] += 1
        sec = by_section[r.section]
        sec["total"] += 1
        sec[r.status] += 1

    pct = (100.0 * totals["pass"] / totals["total"]) if totals["total"] else 0.0
    lines = [
        f"Test262 Scorecard ({totals['pass']}/{totals['total']} passed = {pct:.2f}%, "
        f"{totals['fail']} fail, {totals['timeout']} timeout, {skipped} skipped, {wall_s:.2f}s)",
        "",
        "| Section | Pass | Fail | Timeout | Total | Pass % |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for sec_name in sorted(by_section):
        s = by_section[sec_name]
        sp = (100.0 * s["pass"] / s["total"]) if s["total"] else 0.0
        lines.append(f"| `{sec_name}` | {s['pass']} | {s['fail']} | {s['timeout']} | {s['total']} | {sp:.1f}% |")

    report = {
        "totals": totals,
        "skipped": skipped,
        "pass_rate_pct": round(pct, 2),
        "wall_seconds": round(wall_s, 3),
        "sections": {k: by_section[k] for k in sorted(by_section)},
    }
    return "\n".join(lines), report


def main() -> int:
    ap = argparse.ArgumentParser(description="Vein Test262 Conformance Runner")
    ap.add_argument("--test262-dir", type=Path, default=DEFAULT_TEST262_DIR)
    ap.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    ap.add_argument("--engine", choices=["vein", "node", "bun"], default="vein")
    ap.add_argument("--vein-bin", default="vein", help="Path to vein executable")
    ap.add_argument("--driver", choices=["native", "script"], default="script",
                    help="'native' calls `vein --test262`; 'script' runs via `vein run` / `node` / `bun`")
    ap.add_argument("--filter", default=None, help="Substring filter on relative test path")
    ap.add_argument("--include-intl", action="store_true")
    ap.add_argument("--limit", type=int, default=None)
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--timeout", type=float, default=5.0)
    ap.add_argument("--ratchet", action="store_true", help="Fail on regression or unexpected pass vs manifest")
    ap.add_argument("--update-manifest", action="store_true", help="Write current failures into manifest known_failures")
    ap.add_argument("--json-out", type=Path, default=None)
    ap.add_argument("--md-out", type=Path, default=None)
    ap.add_argument("--show-failures", type=int, default=20)
    args = ap.parse_args()

    manifest = load_manifest(args.manifest)
    cases, skipped = discover_tests(
        args.test262_dir, manifest, path_filter=args.filter,
        include_intl=args.include_intl, limit=args.limit
    )

    if not cases:
        print("No Test262 cases matched.", file=sys.stderr)
        return 1

    harness_dir = args.test262_dir / "harness"
    if args.engine == "node":
        engine_cmd = [NODE_BIN]
        driver = "script"
    elif args.engine == "bun":
        engine_cmd = ["/usr/local/bun/bin/bun", "run"]
        driver = "script"
    else:
        engine_cmd = [args.vein_bin, "run"]
        driver = args.driver

    t0 = time.perf_counter()
    results: list[TestResult] = []

    def _exec(tc: TestCase) -> TestResult:
        if driver == "native":
            return _run_native(tc, args.vein_bin, harness_dir, args.timeout)
        return _run_script_driver(tc, engine_cmd, harness_dir, args.timeout)

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for res in pool.map(_exec, cases):
            results.append(res)

    wall_s = time.perf_counter() - t0
    md_text, report = format_scorecard(results, skipped, wall_s)
    print(md_text)

    failures = [r for r in results if r.status != "pass"]
    if failures and args.show_failures > 0:
        print(f"\nFirst {min(len(failures), args.show_failures)} failures:")
        for r in failures[: args.show_failures]:
            print(f"  [{r.status.upper()}] {r.test_id}: {r.detail}")

    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        report["failures"] = [{"id": r.test_id, "status": r.status, "detail": r.detail} for r in failures]
        args.json_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if args.md_out:
        args.md_out.parent.mkdir(parents=True, exist_ok=True)
        args.md_out.write_text(md_text + "\n", encoding="utf-8")

    if args.update_manifest:
        manifest["known_failures"] = sorted(r.test_id for r in failures)
        args.manifest.parent.mkdir(parents=True, exist_ok=True)
        args.manifest.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        print(f"\nUpdated {args.manifest} with {len(failures)} known_failures.")
        return 0

    if args.ratchet:
        known = set(manifest.get("known_failures", []))
        executed_ids = {r.test_id for r in results}
        failed_ids = {r.test_id for r in failures}
        regressions = sorted(failed_ids - known)
        unexpected_passes = sorted((known & executed_ids) - failed_ids)
        if regressions:
            print(f"\nRATCHET FAILED: {len(regressions)} regression(s):", file=sys.stderr)
            for tid in regressions[:30]:
                print(f"  REGRESSION: {tid}", file=sys.stderr)
        if unexpected_passes:
            print(f"\nRATCHET FAILED: {len(unexpected_passes)} unexpected pass(es) — run --update-manifest:", file=sys.stderr)
            for tid in unexpected_passes[:30]:
                print(f"  UNEXPECTED PASS: {tid}", file=sys.stderr)
        if regressions or unexpected_passes:
            return 2
        print("\nRATCHET OK: 0 regressions, 0 unexpected passes.")
        return 0

    return 0 if not failures else 1


if __name__ == "__main__":
    sys.exit(main())
