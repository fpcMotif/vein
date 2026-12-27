#!/usr/bin/env python3
"""Node.js core compatibility & differential test runner for Vein.

Usage:
  python3 tests/run_node.py --oracle-only [--filter PATTERN] [--verbose]
  python3 tests/run_node.py --vein /path/to/vein [--filter PATTERN] [--verbose]
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import difflib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time

TESTS_DIR = os.path.dirname(os.path.abspath(__file__))
NODE_SUITE_DIR = os.path.join(TESTS_DIR, "node")
TEST_FILE_RE = re.compile(r"^\d\d_.*\.(js|cjs|mjs)$")
CHECKS_RE = re.compile(r"PASS \((\d+) checks\)")

# Extra CLI arguments forwarded to specific test files to verify process.argv forwarding.
EXTRA_FILE_ARGS = {
    "01_process_globals.js": ["--flag", "vein-arg-1"],
}

# Direct CLI differential cases (name, cli_args, expected_exit_code, check_stdout)
DIRECT_CLI_CASES = [
    ("cli:-e_eval", ["-e", 'console.log("cli_eval:" + (19 + 23));'], 0, True),
    ("cli:-p_print", ["-p", '"cli_print:" + Buffer.from("vein").toString("hex")'], 0, True),
    ("cli:exit_code_7", ["-e", "process.exit(7);"], 7, True),
    ("cli:uncaught_exit_1", ["-e", 'throw new Error("cli_uncaught_boom");'], 1, False),
]


def run_cmd(cmd, cwd, env, timeout_sec):
    """Execute cmd in its own process group and return (exit_code, stdout, stderr, elapsed_ms)."""
    t0 = time.monotonic()
    try:
        proc = subprocess.Popen(
            cmd,
            cwd=cwd,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            start_new_session=True,
        )
        try:
            out, err = proc.communicate(timeout=timeout_sec)
            code = proc.returncode
        except subprocess.TimeoutExpired:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except OSError:
                proc.kill()
            out, err = proc.communicate()
            code = -999
    except OSError as exc:
        return -998, "", str(exc), (time.monotonic() - t0) * 1000.0

    elapsed_ms = (time.monotonic() - t0) * 1000.0
    return (
        code,
        out.decode("utf-8", errors="replace").replace("\r\n", "\n"),
        err.decode("utf-8", errors="replace").replace("\r\n", "\n"),
        elapsed_ms,
    )


def discover_test_files(filters):
    if not os.path.isdir(NODE_SUITE_DIR):
        sys.exit(f"Missing test suite directory: {NODE_SUITE_DIR}")
    names = sorted(n for n in os.listdir(NODE_SUITE_DIR) if TEST_FILE_RE.match(n))
    if filters:
        names = [n for n in names if any(f in n for f in filters)]
    return names


def count_checks(stdout):
    m = CHECKS_RE.search(stdout)
    return int(m.group(1)) if m else 1


def format_diff(a_text, b_text, from_label, to_label):
    diff_lines = list(
        difflib.unified_diff(
            a_text.splitlines(keepends=True),
            b_text.splitlines(keepends=True),
            fromfile=from_label,
            tofile=to_label,
        )
    )
    return "".join(diff_lines[:80])


def main():
    parser = argparse.ArgumentParser(description="Vein Node.js compatibility & differential suite")
    parser.add_argument(
        "--oracle-only",
        action="store_true",
        help="Run against system `node --no-warnings` only (with determinism double-check)",
    )
    parser.add_argument(
        "--vein",
        metavar="PATH",
        help="Path to `vein` binary to differentially test (`<vein> run ...`) against `node`",
    )
    parser.add_argument(
        "--node",
        default="node",
        metavar="PATH",
        help="Path to reference `node` oracle binary (default: node)",
    )
    parser.add_argument(
        "--filter",
        action="append",
        default=[],
        help="Only run tests whose name contains this substring (repeatable)",
    )
    parser.add_argument(
        "--jobs",
        type=int,
        default=min(8, os.cpu_count() or 4),
        help="Parallel worker threads (default: min(8, cpu_count))",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=30.0,
        help="Per-test timeout in seconds (default: 30)",
    )
    parser.add_argument(
        "-v",
        "--verbose",
        action="store_true",
        help="Print stdout of passing tests as well",
    )
    parser.add_argument(
        "patterns",
        nargs="*",
        help="Optional positional substring filters",
    )
    args = parser.parse_args()

    node_bin = shutil.which(args.node) if not os.path.isabs(args.node) else args.node
    if not node_bin or not os.path.exists(node_bin):
        sys.exit(f"Oracle `node` binary not found: {args.node}")

    vein_bin = None
    if args.vein:
        vein_bin = os.path.abspath(args.vein)
        if not os.path.exists(vein_bin):
            sys.exit(f"Vein binary not found: {vein_bin}")
    elif not args.oracle_only:
        root = os.path.dirname(TESTS_DIR)
        for candidate in (
            os.path.join(root, "target", "ship", "vein"),
            os.path.join(root, "target", "release", "vein"),
        ):
            if os.path.exists(candidate):
                vein_bin = candidate
                break
        if not vein_bin:
            sys.exit(
                "No `--vein <path>` provided and no built target/{ship,release}/vein found. "
                "Pass `--oracle-only` to verify against `node`, or `--vein <path>`."
            )

    node_ver = subprocess.check_output([node_bin, "-v"], text=True).strip()
    filters = args.filter + args.patterns
    test_files = discover_test_files(filters)
    cli_cases = [
        c for c in DIRECT_CLI_CASES if not filters or any(f in c[0] for f in filters)
    ]

    if not test_files and not cli_cases:
        sys.exit(f"No tests matched filter: {filters}")

    mode_desc = (
        f"oracle-only ({node_bin} {node_ver} + determinism check)"
        if vein_bin is None
        else f"differential ({node_bin} {node_ver} vs {vein_bin} run)"
    )
    print(f"== Vein Node Suite: {len(test_files)} test files + {len(cli_cases)} CLI cases [{mode_desc}]")

    node_prefix = [node_bin, "--no-warnings"]
    vein_prefix = [vein_bin, "run"] if vein_bin else None

    base_env = os.environ.copy()
    base_env.pop("NODE_OPTIONS", None)

    def run_file_case(filename):
        filepath = os.path.join(NODE_SUITE_DIR, filename)
        extra = EXTRA_FILE_ARGS.get(filename, [])

        node_env = base_env.copy()
        node_env["NODE_SUITE_RUNTIME_JSON"] = json.dumps(node_prefix)
        c1, out1, err1, ms1 = run_cmd(
            [*node_prefix, filepath, *extra], NODE_SUITE_DIR, node_env, args.timeout
        )
        if c1 != 0:
            return (
                filename,
                False,
                0,
                ms1,
                f"Node oracle exited with {c1}\nstderr:\n{err1}\nstdout:\n{out1}",
                out1,
            )
        if err1.strip():
            return (
                filename,
                False,
                0,
                ms1,
                f"Node oracle emitted unexpected stderr:\n{err1}",
                out1,
            )
        if not out1.strip():
            return (filename, False, 0, ms1, "Test produced empty stdout", out1)

        n_checks = count_checks(out1)

        if vein_prefix is None:
            # Oracle-only mode: run a second time on Node to prove 100% deterministic stdout!
            c2, out2, err2, ms2 = run_cmd(
                [*node_prefix, filepath, *extra], NODE_SUITE_DIR, node_env, args.timeout
            )
            if c2 != 0 or err2.strip() or out1 != out2:
                diff = format_diff(out1, out2, "node(run1)", "node(run2)")
                return (
                    filename,
                    False,
                    n_checks,
                    ms1 + ms2,
                    f"Non-deterministic output on Node (exit {c2}):\n{diff}\n{err2}",
                    out1,
                )
            return (filename, True, n_checks, ms1, "", out1)

        vein_env = base_env.copy()
        vein_env["NODE_SUITE_RUNTIME_JSON"] = json.dumps(vein_prefix)
        vc, vout, verr, vms = run_cmd(
            [*vein_prefix, filepath, *extra], NODE_SUITE_DIR, vein_env, args.timeout
        )
        if vc != c1 or vout != out1:
            diff = format_diff(out1, vout, "node(stdout)", "vein(stdout)")
            detail = f"exit node={c1} vs vein={vc}"
            if diff:
                detail += f"\n{diff}"
            if verr.strip():
                detail += f"\nvein stderr:\n{verr[-1200:]}"
            return (filename, False, n_checks, vms, detail, vout)

        return (filename, True, n_checks, vms, "", vout)

    def run_direct_cli_case(case):
        name, cli_args, expected_code, check_stdout = case
        node_env = base_env.copy()
        c1, out1, err1, ms1 = run_cmd(
            [*node_prefix, *cli_args], NODE_SUITE_DIR, node_env, args.timeout
        )
        if c1 != expected_code:
            return (
                name,
                False,
                1,
                ms1,
                f"Node oracle exit {c1} != expected {expected_code}\nstderr:{err1}",
                out1,
            )

        if vein_prefix is None:
            c2, out2, _, ms2 = run_cmd(
                [*node_prefix, *cli_args], NODE_SUITE_DIR, node_env, args.timeout
            )
            if c2 != expected_code or (check_stdout and out1 != out2):
                return (
                    name,
                    False,
                    1,
                    ms1 + ms2,
                    f"Non-deterministic CLI output (exit {c2})",
                    out1,
                )
            return (name, True, 1, ms1, "", out1)

        vein_env = base_env.copy()
        vc, vout, verr, vms = run_cmd(
            [*vein_prefix, *cli_args], NODE_SUITE_DIR, vein_env, args.timeout
        )
        if vc != c1 or (check_stdout and vout != out1):
            diff = format_diff(out1, vout, "node(stdout)", "vein(stdout)") if check_stdout else ""
            return (
                name,
                False,
                1,
                vms,
                f"exit node={c1} vs vein={vc}\n{diff}\nvein stderr:{verr[-600:]}",
                vout,
            )
        return (name, True, 1, vms, "", vout)

    t_start = time.monotonic()
    results = []
    with ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        file_futures = [pool.submit(run_file_case, f) for f in test_files]
        cli_futures = [pool.submit(run_direct_cli_case, c) for c in cli_cases]
        for fut in file_futures + cli_futures:
            results.append(fut.result())

    passed = 0
    total_checks = 0
    failures = []
    for name, ok, n_checks, ms, detail, stdout in results:
        status = "PASS" if ok else "FAIL"
        print(f"  [{status}] {name:<36} ({n_checks:>2} checks, {ms:>6.1f} ms)")
        if args.verbose and stdout.strip():
            for line in stdout.rstrip().splitlines():
                print(f"         {line}")
        if ok:
            passed += 1
            total_checks += n_checks
        else:
            failures.append((name, detail))

    wall_s = time.monotonic() - t_start
    print(
        f"\nSummary: {passed}/{len(results)} suites passed "
        f"({total_checks} check groups) in {wall_s:.2f}s"
    )

    if failures:
        print("\nFailures:")
        for name, detail in failures:
            print(f"\n--- {name} ---\n{detail.rstrip()}")
        sys.exit(1)


if __name__ == "__main__":
    main()
