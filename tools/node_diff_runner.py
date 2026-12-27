#!/usr/bin/env python3
"""
Vein Differential & Conformance Test Runner.

Runs `tests/conformance/` (pure ES2024) and `tests/node/` (Node.js + WinterTC) in:
  - --mode oracle : Verify every test passes cleanly under `/opt/nvm/current/bin/node` (exit 0).
  - --mode diff   : Run every test under BOTH `vein run` and `node` in isolated temp dirs,
                    asserting matching exit code, normalized stdout, and stderr error class.
  - --mode vein   : Fast inner-loop run under `vein run` only (assert exit 0).

CLI Contract with `vein`:
  - `vein run <file.js|file.mjs> [args...]`
  - `vein run -e <code>`
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
NODE_BIN = "/opt/nvm/current/bin/node"
ERROR_CLASS_RE = re.compile(
    r"\b(SyntaxError|ReferenceError|TypeError|RangeError|URIError|EvalError|AggregateError|AssertionError|Error)\b"
)


@dataclass
class RunResult:
    rel_path: str
    category: str
    status: str  # "pass" | "fail" | "timeout"
    detail: str = ""
    elapsed_ms: float = 0.0


def normalize_output(text: str, workdir: str) -> str:
    out = text.replace("\r\n", "\n")
    out = out.replace(workdir, "<TMPDIR>")
    # Normalize realpath variants if /tmp is symlinked
    real_wd = os.path.realpath(workdir)
    if real_wd != workdir:
        out = out.replace(real_wd, "<TMPDIR>")
    return out


def discover_suite(paths: list[Path], path_filter: str | None = None) -> list[Path]:
    files: list[Path] = []
    for p in paths:
        if p.is_file():
            files.append(p)
        elif p.is_dir():
            for root, dirs, fnames in os.walk(p):
                dirs.sort()
                # Skip helper fixture directories named fixtures/ or node_modules/
                dirs[:] = [d for d in dirs if d not in ("fixtures", "node_modules", "__pycache__")]
                for fn in sorted(fnames):
                    if not (fn.endswith(".js") or fn.endswith(".mjs") or fn.endswith(".cjs")):
                        continue
                    if "_fixture" in fn.lower():
                        continue
                    full = Path(root) / fn
                    rel = str(full.relative_to(REPO_ROOT)).replace(os.sep, "/")
                    if path_filter and path_filter not in rel:
                        continue
                    files.append(full)
    return files


def _run_one_engine(cmd: list[str], cwd: str, env: dict[str, str], timeout: float) -> tuple[int, str, str, bool]:
    try:
        proc = subprocess.run(
            cmd,
            cwd=cwd,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=timeout,
        )
        return proc.returncode, proc.stdout, proc.stderr, False
    except subprocess.TimeoutExpired:
        return -1, "", f"timeout after {timeout}s", True


def run_test(
    test_file: Path,
    mode: str,
    vein_bin: str,
    node_bin: str,
    timeout: float,
) -> RunResult:
    t0 = time.perf_counter()
    rel = str(test_file.relative_to(REPO_ROOT)).replace(os.sep, "/")
    parts = rel.split("/")
    category = "/".join(parts[:3]) if (len(parts) >= 3 and parts[1] == "conformance") else "/".join(parts[:2])

    base_env = os.environ.copy()
    base_env["VEIN_TEST"] = "1"
    base_env["NODE_NO_WARNINGS"] = "1"

    if mode == "oracle":
        with tempfile.TemporaryDirectory(prefix="vein_oracle_") as td:
            rc, out, err, timed_out = _run_one_engine([node_bin, str(test_file)], td, base_env, timeout)
        ms = (time.perf_counter() - t0) * 1000.0
        if timed_out:
            return RunResult(rel, category, "timeout", err, ms)
        if rc != 0:
            err_lines = [ln.strip() for ln in (err or out).splitlines() if ln.strip()]
            key_line = next((ln for ln in err_lines if ERROR_CLASS_RE.search(ln)), err_lines[0] if err_lines else "exit != 0")
            return RunResult(rel, category, "fail", f"node exit={rc}: {key_line[:220]}", ms)
        return RunResult(rel, category, "pass", "", ms)

    if mode == "vein":
        with tempfile.TemporaryDirectory(prefix="vein_run_") as td:
            rc, out, err, timed_out = _run_one_engine([vein_bin, "run", str(test_file)], td, base_env, timeout)
        ms = (time.perf_counter() - t0) * 1000.0
        if timed_out:
            return RunResult(rel, category, "timeout", err, ms)
        if rc != 0:
            err_lines = [ln.strip() for ln in (err or out).splitlines() if ln.strip()]
            key_line = next((ln for ln in err_lines if ERROR_CLASS_RE.search(ln)), err_lines[0] if err_lines else "exit != 0")
            return RunResult(rel, category, "fail", f"vein exit={rc}: {key_line[:220]}", ms)
        return RunResult(rel, category, "pass", "", ms)

    # Differential mode: run in separate fresh temp dirs
    with tempfile.TemporaryDirectory(prefix="vein_diff_node_") as td_node, \
         tempfile.TemporaryDirectory(prefix="vein_diff_vein_") as td_vein:
        n_rc, n_out, n_err, n_to = _run_one_engine([node_bin, str(test_file)], td_node, base_env, timeout)
        v_rc, v_out, v_err, v_to = _run_one_engine([vein_bin, "run", str(test_file)], td_vein, base_env, timeout)

        ms = (time.perf_counter() - t0) * 1000.0
        if n_to:
            return RunResult(rel, category, "fail", f"oracle (node) timed out: {n_err}", ms)
        if v_to:
            return RunResult(rel, category, "timeout", f"vein timed out: {v_err}", ms)

        n_out_norm = normalize_output(n_out, td_node)
        v_out_norm = normalize_output(v_out, td_vein)

        if n_rc != v_rc:
            return RunResult(
                rel, category, "fail",
                f"exit mismatch: node={n_rc}, vein={v_rc}; vein stderr={v_err.strip()[:180]}", ms
            )
        if n_out_norm != v_out_norm:
            return RunResult(
                rel, category, "fail",
                f"stdout mismatch:\n  node: {n_out_norm[:140]!r}\n  vein: {v_out_norm[:140]!r}", ms
            )
        if n_rc != 0:
            nm = ERROR_CLASS_RE.search(n_err)
            vm = ERROR_CLASS_RE.search(v_err)
            if nm and (not vm or nm.group(1) != vm.group(1)):
                return RunResult(
                    rel, category, "fail",
                    f"error type mismatch: node={nm.group(1)}, vein={vm.group(1) if vm else None}", ms
                )
        return RunResult(rel, category, "pass", "", ms)


def main() -> int:
    ap = argparse.ArgumentParser(description="Vein Conformance & Node.js Differential Test Runner")
    ap.add_argument("--suite", choices=["conformance", "node", "all"], default="all")
    ap.add_argument("--mode", choices=["oracle", "diff", "vein"], default="diff")
    ap.add_argument("--vein-bin", default="vein")
    ap.add_argument("--node-bin", default=NODE_BIN)
    ap.add_argument("--filter", default=None)
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--timeout", type=float, default=10.0)
    ap.add_argument("--json-out", type=Path, default=None)
    ap.add_argument("--show-failures", type=int, default=30)
    args = ap.parse_args()

    roots: list[Path] = []
    if args.suite in ("conformance", "all"):
        roots.append(REPO_ROOT / "tests" / "conformance")
    if args.suite in ("node", "all"):
        roots.append(REPO_ROOT / "tests" / "node")

    files = discover_suite(roots, args.filter)
    if not files:
        print("No tests found.", file=sys.stderr)
        return 1

    t0 = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        results = list(
            pool.map(lambda f: run_test(f, args.mode, args.vein_bin, args.node_bin, args.timeout), files)
        )
    wall = time.perf_counter() - t0

    by_cat: dict[str, dict[str, int]] = collections.defaultdict(lambda: {"pass": 0, "fail": 0, "timeout": 0, "total": 0})
    passed = sum(1 for r in results if r.status == "pass")
    failed = [r for r in results if r.status != "pass"]

    for r in results:
        c = by_cat[r.category]
        c["total"] += 1
        c[r.status] += 1

    pct = 100.0 * passed / len(results)
    print(f"[{args.mode.upper()} | suite={args.suite}] {passed}/{len(results)} passed ({pct:.1f}%) in {wall:.2f}s\n")
    print("| Category | Pass | Fail | Timeout | Total |")
    print("|---|---:|---:|---:|---:|")
    for cat in sorted(by_cat):
        c = by_cat[cat]
        print(f"| `{cat}` | {c['pass']} | {c['fail']} | {c['timeout']} | {c['total']} |")

    if failed:
        print(f"\nFailures ({len(failed)}):")
        for r in failed[: args.show_failures]:
            print(f"  [{r.status.upper()}] {r.rel_path}: {r.detail}")

    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(
            json.dumps(
                {
                    "mode": args.mode,
                    "suite": args.suite,
                    "passed": passed,
                    "total": len(results),
                    "wall_seconds": round(wall, 3),
                    "categories": dict(by_cat),
                    "failures": [{"file": r.rel_path, "status": r.status, "detail": r.detail} for r in failed],
                },
                indent=2,
            ) + "\n",
            encoding="utf-8",
        )

    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
