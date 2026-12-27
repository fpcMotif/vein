#!/usr/bin/env python3
"""
Vein Performance Benchmark Suite Runner.

Compares `vein`, `node` (/opt/nvm/current/bin/node), and `bun` (/usr/local/bun/bin/bun)
across 17 micro- and macro-benchmarks (startup, recursion, numeric loops, shapes/ICs/GC,
arrays, closures, JSON, strings, RegExp, Node FS, Node CJS module loading).

Features:
  - Configurable warmups (default 2) and measured runs (default 7)
  - Computes median, min, p95 wall-clock ms, and peak RSS (via /usr/bin/time -f or ru_maxrss)
  - Verifies deterministic `RESULT:<checksum>` across all engines so speedups are never bogus
  - Outputs Markdown comparison table + JSON artifact
"""

from __future__ import annotations

import argparse
import json
import os
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
BENCH_DIR = REPO_ROOT / "benchmarks" / "js"
NODE_BIN = "/opt/nvm/current/bin/node"
BUN_BIN = "/usr/local/bun/bin/bun"

BENCHMARKS: list[tuple[str, str, str]] = [
    ("startup", "startup.js", "Cold process startup (-e '0')"),
    ("fib", "fib.js", "Recursive fib(35)"),
    ("tak", "tak.js", "Takeuchi tak(24,16,8)"),
    ("sieve", "sieve.js", "Prime sieve to 1,000,000"),
    ("mandelbrot", "mandelbrot.js", "Mandelbrot 500x500 float loop"),
    ("nbody", "nbody.js", "N-body simulation 50,000 steps"),
    ("richards", "richards.js", "V8 Richards task scheduler"),
    ("deltablue", "deltablue.js", "V8 DeltaBlue constraint solver"),
    ("binary_trees", "binary_trees.js", "Binary trees depth 14 (GC)"),
    ("array_ops", "array_ops.js", "Array map/filter/reduce 100k"),
    ("quicksort", "quicksort.js", "In-place quicksort 50k ints"),
    ("closures", "closures.js", "1M closure allocations + calls"),
    ("json_parse_stringify", "json_parse_stringify.js", "1MB JSON parse+stringify"),
    ("string_ops", "string_ops.js", "String concat/slice/split/replace"),
    ("regexp_dna", "regexp_dna.js", "RegExp DNA pattern matching"),
    ("node_fs_1000", "node_fs_1000.js", "Node FS 1000 file write/read/rm"),
    ("node_require_100", "node_require_100.js", "Node CJS require 100 modules"),
]


def _engine_cmd(engine: str, vein_bin: str, bench_name: str, bench_path: Path) -> list[str]:
    if bench_name == "startup":
        if engine == "node":
            return [NODE_BIN, "-e", "0"]
        if engine == "bun":
            return [BUN_BIN, "-e", "0"]
        return [vein_bin, "run", "-e", "0"]

    if engine == "node":
        return [NODE_BIN, str(bench_path)]
    if engine == "bun":
        return [BUN_BIN, "run", str(bench_path)]
    return [vein_bin, "run", str(bench_path)]


def _extract_result(stdout: str) -> str:
    for line in reversed(stdout.splitlines()):
        if line.startswith("RESULT:"):
            return line.strip()
    return ""


def _measure_one(cmd: list[str], cwd: str, timeout: float) -> tuple[float, int, str, int, str]:
    """Return (elapsed_ms, maxrss_kb, result_line, returncode, stderr)."""
    t0 = time.perf_counter()
    # Use GNU time if available for accurate per-child max RSS, else fallback to wall-only
    gnu_time = shutil.which("/usr/bin/time") or shutil.which("time")
    rss_kb = 0
    if gnu_time and Path(gnu_time).exists() and os.path.basename(gnu_time) == "time":
        with tempfile.NamedTemporaryFile(prefix="bench_rss_", delete=False) as tf:
            rss_file = tf.name
        try:
            proc = subprocess.run(
                [gnu_time, "-f", "%M", "-o", rss_file] + cmd,
                cwd=cwd,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                timeout=timeout,
            )
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            try:
                rss_txt = Path(rss_file).read_text().strip().splitlines()[-1]
                rss_kb = int(rss_txt)
            except Exception:
                rss_kb = 0
        finally:
            try:
                os.unlink(rss_file)
            except OSError:
                pass
    else:
        proc = subprocess.run(
            cmd,
            cwd=cwd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=timeout,
        )
        elapsed_ms = (time.perf_counter() - t0) * 1000.0

    return elapsed_ms, rss_kb, _extract_result(proc.stdout), proc.returncode, proc.stderr


def run_benchmark(
    engine: str,
    vein_bin: str,
    name: str,
    bench_path: Path,
    warmups: int,
    runs: int,
    timeout: float,
) -> dict[str, Any]:
    cmd = _engine_cmd(engine, vein_bin, name, bench_path)
    times: list[float] = []
    rss_vals: list[int] = []
    result_sig = ""

    with tempfile.TemporaryDirectory(prefix=f"bench_{name}_") as td:
        for i in range(warmups + runs):
            try:
                ms, rss, res, rc, err = _measure_one(cmd, td, timeout)
            except subprocess.TimeoutExpired:
                return {"status": "timeout", "error": f"exceeded {timeout}s"}
            if rc != 0:
                return {"status": "error", "error": f"exit={rc}: {err.strip()[:200]}"}
            if i == 0:
                result_sig = res
            elif res != result_sig:
                return {"status": "error", "error": f"nondeterministic result: {res!r} != {result_sig!r}"}
            if i >= warmups:
                times.append(ms)
                if rss > 0:
                    rss_vals.append(rss)

    times_sorted = sorted(times)
    p95_idx = min(len(times_sorted) - 1, int(0.95 * len(times_sorted)))
    return {
        "status": "ok",
        "result": result_sig,
        "median_ms": round(statistics.median(times_sorted), 2),
        "min_ms": round(times_sorted[0], 2),
        "p95_ms": round(times_sorted[p95_idx], 2),
        "maxrss_mb": round(max(rss_vals) / 1024.0, 1) if rss_vals else None,
        "samples_ms": [round(x, 2) for x in times],
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Vein JS/Node Benchmark Runner")
    ap.add_argument("--engines", default="node,bun", help="Comma-separated: vein,node,bun")
    ap.add_argument("--vein-bin", default="vein")
    ap.add_argument("--filter", default=None, help="Substring filter on benchmark name")
    ap.add_argument("--warmups", type=int, default=2)
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--timeout", type=float, default=30.0)
    ap.add_argument("--json-out", type=Path, default=None)
    ap.add_argument("--md-out", type=Path, default=None)
    args = ap.parse_args()

    engines = [e.strip() for e in args.engines.split(",") if e.strip()]
    selected = [b for b in BENCHMARKS if not args.filter or args.filter in b[0]]
    if not selected:
        print("No benchmarks matched filter.", file=sys.stderr)
        return 1

    all_data: dict[str, Any] = {"engines": engines, "warmups": args.warmups, "runs": args.runs, "benchmarks": {}}
    checksum_mismatches = 0

    header = ["Benchmark"] + [f"{e} median (ms)" for e in engines]
    if "vein" in engines and "node" in engines:
        header.append("vein/node")
    if "vein" in engines and "bun" in engines:
        header.append("vein/bun")
    header.append("Checksum")

    md_lines = [
        "| " + " | ".join(header) + " |",
        "|" + "|".join(["---"] + ["---:" for _ in header[1:]]) + "|",
    ]

    for name, fname, desc in selected:
        bench_path = BENCH_DIR / fname
        row_data: dict[str, Any] = {"description": desc, "results": {}}
        sigs: set[str] = set()

        for eng in engines:
            res = run_benchmark(eng, args.vein_bin, name, bench_path, args.warmups, args.runs, args.timeout)
            row_data["results"][eng] = res
            if res["status"] == "ok" and res.get("result"):
                sigs.add(res["result"])

        sig_ok = len(sigs) <= 1
        if not sig_ok:
            checksum_mismatches += 1

        all_data["benchmarks"][name] = row_data

        cols = [f"`{name}`"]
        for eng in engines:
            r = row_data["results"][eng]
            if r["status"] == "ok":
                rss_s = f" ({r['maxrss_mb']}MB)" if r["maxrss_mb"] else ""
                cols.append(f"{r['median_ms']:.2f}{rss_s}")
            else:
                cols.append(f"ERR ({r['status']})")

        if "vein" in engines and "node" in engines:
            vr, nr = row_data["results"]["vein"], row_data["results"]["node"]
            if vr["status"] == "ok" and nr["status"] == "ok" and nr["median_ms"] > 0:
                cols.append(f"{vr['median_ms'] / nr['median_ms']:.2f}x")
            else:
                cols.append("-")
        if "vein" in engines and "bun" in engines:
            vr, br = row_data["results"]["vein"], row_data["results"]["bun"]
            if vr["status"] == "ok" and br["status"] == "ok" and br["median_ms"] > 0:
                cols.append(f"{vr['median_ms'] / br['median_ms']:.2f}x")
            else:
                cols.append("-")

        sig_disp = next(iter(sigs), "OK") if sig_ok else f"MISMATCH({sigs})"
        cols.append(f"`{sig_disp}`")
        md_lines.append("| " + " | ".join(cols) + " |")

    md_text = "\n".join(md_lines)
    print(md_text)

    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json.dumps(all_data, indent=2) + "\n", encoding="utf-8")
    if args.md_out:
        args.md_out.parent.mkdir(parents=True, exist_ok=True)
        args.md_out.write_text(md_text + "\n", encoding="utf-8")

    has_err = any(
        r["status"] != "ok"
        for b in all_data["benchmarks"].values()
        for r in b["results"].values()
    )
    return 0 if (not has_err and checksum_mismatches == 0) else 1


if __name__ == "__main__":
    sys.exit(main())
