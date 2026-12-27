#!/usr/bin/env python3
"""TC39 Test262-style ECMAScript conformance runner for Vein and reference engines.

Supports:
  --oracle node              Run full suite against reference `node` engine
  --vein-eval PATH_TO_VEIN   Run full suite in Vein browser JS engine via `vein eval`
  --vein-run  PATH_TO_VEIN   Run full suite in Vein Node runtime via `vein run`
"""

from __future__ import annotations

import argparse
import concurrent.futures
import dataclasses
import http.server
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
from typing import List, Optional, Sequence, Tuple

SUITE_DIR = pathlib.Path(__file__).resolve().parent / "js262"
RESULT_PREFIX = "__JS262_RESULT__:"

HARNESS_JS = r"""
(function (G) {
  "use strict";

  class Test262Error extends Error {
    constructor(message) {
      super(message === undefined ? "" : String(message));
      this.name = "Test262Error";
    }
  }

  const state = {
    assertions: 0,
    isAsync: false,
    doneCalled: 0,
    settled: false,
    ok: false,
    error: null,
    waiters: [],
    printed: false,
  };

  function formatError(err) {
    if (err === null || err === undefined) return String(err);
    if (typeof err === "object") {
      const name = err.name || (err.constructor && err.constructor.name) || "Error";
      const msg = err.message !== undefined ? String(err.message) : "";
      const head = msg ? `${name}: ${msg}` : String(name);
      return err.stack ? `${head}\n${err.stack}` : head;
    }
    return String(err);
  }

  function emitNodeResult() {
    if (state.printed) return;
    if (typeof process !== "undefined" && process && process.stdout && typeof process.stdout.write === "function") {
      state.printed = true;
      const payload = JSON.stringify({
        ok: state.ok,
        assertions: state.assertions,
        error: state.error,
      });
      process.stdout.write("\n__JS262_RESULT__:" + payload + "\n");
      if (!state.ok) {
        process.exitCode = 1;
      }
    }
  }

  function settle(ok, errText) {
    if (state.settled) return;
    state.settled = true;
    state.ok = ok;
    state.error = ok ? null : (errText || "Unknown Test262 failure");
    const list = state.waiters.splice(0);
    const summary = JSON.stringify({
      ok: state.ok,
      assertions: state.assertions,
      error: state.error,
    });
    for (const resolve of list) resolve(summary);
    emitNodeResult();
  }

  function isSameValue(a, b) {
    if (a === b) {
      return a !== 0 || 1 / a === 1 / b;
    }
    return a !== a && b !== b;
  }

  function formatVal(v) {
    if (Object.is(v, -0)) return "-0";
    if (typeof v === "symbol") return String(v);
    if (typeof v === "bigint") return v.toString() + "n";
    if (typeof v === "string") return JSON.stringify(v);
    return String(v);
  }

  function assert(mustBeTrue, message) {
    state.assertions++;
    if (mustBeTrue === true) return;
    throw new Test262Error(
      message || `Expected true but got ${formatVal(mustBeTrue)}`
    );
  }

  assert._isSameValue = isSameValue;

  assert.sameValue = function sameValue(actual, expected, message) {
    state.assertions++;
    if (isSameValue(actual, expected)) return;
    const detail = `Expected SameValue(«${formatVal(actual)}», «${formatVal(expected)}») to be true`;
    throw new Test262Error(message ? `${detail}: ${message}` : detail);
  };

  assert.notSameValue = function notSameValue(actual, unexpected, message) {
    state.assertions++;
    if (!isSameValue(actual, unexpected)) return;
    const detail = `Expected SameValue(«${formatVal(actual)}», «${formatVal(unexpected)}») to be false`;
    throw new Test262Error(message ? `${detail}: ${message}` : detail);
  };

  assert.throws = function throws(expectedErrorConstructor, func, message) {
    state.assertions++;
    if (typeof expectedErrorConstructor !== "function") {
      throw new Test262Error("assert.throws requires an Error constructor");
    }
    if (typeof func !== "function") {
      throw new Test262Error("assert.throws requires a callable target");
    }
    let thrown = null;
    let didThrow = false;
    try {
      func();
    } catch (e) {
      didThrow = true;
      thrown = e;
    }
    if (!didThrow) {
      const detail = `Expected a ${expectedErrorConstructor.name} to be thrown, but no exception was thrown`;
      throw new Test262Error(message ? `${detail}: ${message}` : detail);
    }
    if (thrown === null || typeof thrown !== "object" || thrown.constructor !== expectedErrorConstructor) {
      const gotName = thrown && thrown.constructor ? thrown.constructor.name : formatVal(thrown);
      const detail = `Expected a ${expectedErrorConstructor.name} but got a ${gotName}`;
      throw new Test262Error(message ? `${detail}: ${message}` : detail);
    }
  };

  assert.compareArray = function compareArray(actual, expected, message) {
    state.assertions++;
    if (actual === null || actual === undefined || expected === null || expected === undefined) {
      throw new Test262Error(message || "compareArray received nullish array");
    }
    if (actual.length !== expected.length) {
      const detail = `Expected array length ${expected.length} but got ${actual.length}`;
      throw new Test262Error(message ? `${detail}: ${message}` : detail);
    }
    for (let i = 0; i < expected.length; i++) {
      if (!isSameValue(actual[i], expected[i])) {
        const detail = `Array mismatch at index ${i}: expected ${formatVal(expected[i])}, got ${formatVal(actual[i])}`;
        throw new Test262Error(message ? `${detail}: ${message}` : detail);
      }
    }
  };

  function detachArrayBuffer(ab) {
    if (ab && typeof ab.transfer === "function") {
      ab.transfer();
      return;
    }
    if (typeof G.structuredClone === "function") {
      G.structuredClone(ab, { transfer: [ab] });
      return;
    }
    throw new Test262Error("Host cannot detach ArrayBuffer");
  }

  function createRealm() {
    if (typeof document !== "undefined" && document && typeof document.createElement === "function") {
      const iframe = document.createElement("iframe");
      iframe.style.display = "none";
      (document.body || document.documentElement).appendChild(iframe);
      const w = iframe.contentWindow;
      if (w) {
        return {
          global: w,
          evalScript: (c) => w.eval(c),
          detachArrayBuffer,
        };
      }
    }
    return {
      global: G,
      evalScript: (c) => (0, eval)(c),
      detachArrayBuffer,
    };
  }

  const $262 = {
    global: G,
    createRealm,
    detachArrayBuffer,
    evalScript(code) {
      return (0, eval)(code);
    },
    gc() {
      if (typeof G.gc === "function") G.gc();
    },
    agent: {},
  };

  function $DONE(error) {
    state.doneCalled++;
    if (state.doneCalled > 1) {
      state.settled = false;
      settle(false, "Test262Error: $DONE() was called more than once");
      return;
    }
    if (arguments.length > 0 && error !== undefined && error !== null && error !== false) {
      settle(false, formatError(error));
    } else {
      settle(true, null);
    }
  }

  G.Test262Error = Test262Error;
  G.assert = assert;
  G.$262 = $262;
  G.$DONE = $DONE;

  G.__js262_expect_async = function (flag) {
    state.isAsync = Boolean(flag);
    G.__js262_is_async = state.isAsync;
  };

  G.__js262_report_ok = function () {
    if (!state.isAsync) {
      settle(true, null);
    }
  };

  G.__js262_report_err = function (err) {
    settle(false, formatError(err));
  };

  G.__js262_wait = function () {
    if (state.settled) {
      return Promise.resolve(
        JSON.stringify({ ok: state.ok, assertions: state.assertions, error: state.error })
      );
    }
    return new Promise((resolve) => {
      state.waiters.push(resolve);
    });
  };

  if (typeof G.addEventListener === "function") {
    G.addEventListener("error", (ev) => {
      const err = (ev && ev.error) || (ev && ev.message) || "Uncaught script error";
      settle(false, formatError(err));
    });
    G.addEventListener("unhandledrejection", (ev) => {
      const reason = ev && "reason" in ev ? ev.reason : "Unhandled promise rejection";
      settle(false, formatError(reason));
    });
  }

  if (typeof process !== "undefined" && process && typeof process.on === "function") {
    process.on("uncaughtException", (err) => {
      settle(false, formatError(err));
    });
    process.on("unhandledRejection", (reason) => {
      settle(false, formatError(reason));
    });
    process.on("exit", () => {
      if (!state.settled) {
        if (state.isAsync) {
          state.settled = true;
          state.ok = false;
          state.error = "Test262Error: Async test exited before calling $DONE()";
          emitNodeResult();
        }
      }
    });
  }
})(globalThis);
"""


@dataclasses.dataclass(frozen=True)
class TestCase:
    rel_path: str
    abs_path: pathlib.Path
    mode: str  # "sloppy" | "strict" | "module"
    is_async: bool
    description: str


@dataclasses.dataclass
class CaseResult:
    case: TestCase
    ok: bool
    assertions: int
    duration_ms: float
    error: Optional[str] = None


def parse_frontmatter(source: str) -> Tuple[List[str], str]:
    m = re.search(r"/\*---(.*?)---\*/", source, re.S)
    if not m:
        return [], ""
    block = m.group(1)
    flags: List[str] = []
    fm = re.search(r"flags\s*:\s*\[([^\]]*)\]", block)
    if fm:
        flags = [tok.strip().strip("'\"") for tok in fm.group(1).split(",") if tok.strip()]
    dm = re.search(r"description\s*:\s*>?\s*(.+)", block)
    desc = dm.group(1).strip() if dm else ""
    return flags, desc


def discover_cases(suite_dir: pathlib.Path, filters: Sequence[str], dup_strict: bool = True) -> List[TestCase]:
    cases: List[TestCase] = []
    for path in sorted(suite_dir.iterdir()):
        if not path.is_file():
            continue
        if path.suffix not in (".js", ".mjs"):
            continue
        rel = path.name
        if filters and not any(f in rel for f in filters):
            continue
        source = path.read_text(encoding="utf-8")
        flags, desc = parse_frontmatter(source)
        is_async = "async" in flags
        is_module = "module" in flags or path.suffix == ".mjs"
        if is_module:
            cases.append(TestCase(rel, path, "module", is_async, desc))
        elif "onlyStrict" in flags:
            cases.append(TestCase(rel, path, "strict", is_async, desc))
        elif "noStrict" in flags or "raw" in flags:
            cases.append(TestCase(rel, path, "sloppy", is_async, desc))
        else:
            cases.append(TestCase(rel, path, "sloppy", is_async, desc))
            if dup_strict:
                cases.append(TestCase(rel, path, "strict", is_async, desc))
    return cases


def extract_json_result(stdout: str, stderr: str, returncode: int) -> Tuple[bool, int, Optional[str]]:
    for line in reversed(stdout.splitlines()):
        idx = line.find(RESULT_PREFIX)
        if idx != -1:
            raw = line[idx + len(RESULT_PREFIX):].strip()
            try:
                data = json.loads(raw)
                ok = bool(data.get("ok")) and returncode == 0
                err = data.get("error")
                if not ok and not err:
                    err = stderr.strip() or f"Process exited with code {returncode}"
                return ok, int(data.get("assertions", 0)), err
            except json.JSONDecodeError:
                pass
    # Direct JSON payload (used by vein eval __js262_wait())
    stripped = stdout.strip()
    if stripped.startswith("{") and stripped.endswith("}"):
        try:
            data = json.loads(stripped)
            ok = bool(data.get("ok")) and returncode == 0
            err = data.get("error")
            if not ok and not err:
                err = stderr.strip() or f"Process exited with code {returncode}"
            return ok, int(data.get("assertions", 0)), err
        except json.JSONDecodeError:
            pass
    msg = (stderr.strip() or stdout.strip() or f"Process exited with code {returncode}")[:600]
    return False, 0, msg


def run_cli_backend(
    label: str,
    cmd_prefix: List[str],
    cases: Sequence[TestCase],
    jobs: int,
    timeout: float,
) -> List[CaseResult]:
    with tempfile.TemporaryDirectory(prefix="vein_js262_") as tmp:
        tmp_dir = pathlib.Path(tmp)
        (tmp_dir / "package.json").write_text('{"type":"commonjs"}\n', encoding="utf-8")
        (tmp_dir / "__harness.cjs").write_text(HARNESS_JS, encoding="utf-8")
        (tmp_dir / "__harness.mjs").write_text(HARNESS_JS + "\nexport default globalThis.$262;\n", encoding="utf-8")

        def run_one(idx_case: Tuple[int, TestCase]) -> CaseResult:
            idx, case = idx_case
            t0 = time.perf_counter()
            if case.mode == "module":
                file_url = case.abs_path.as_uri()
                runner = tmp_dir / f"case_{idx}.mjs"
                async_lit = "true" if case.is_async else "false"
                runner.write_text(
                    f'import "./__harness.mjs";\n'
                    f"globalThis.__js262_expect_async({async_lit});\n"
                    f"try {{\n"
                    f"  await import({json.dumps(file_url)});\n"
                    f"  if (!{async_lit}) globalThis.__js262_report_ok();\n"
                    f"}} catch (err) {{\n"
                    f"  globalThis.__js262_report_err(err);\n"
                    f"}}\n",
                    encoding="utf-8",
                )
            else:
                source = case.abs_path.read_text(encoding="utf-8")
                runner = tmp_dir / f"case_{idx}.cjs"
                directive = '"use strict";\n' if case.mode == "strict" else ""
                async_lit = "true" if case.is_async else "false"
                runner.write_text(
                    f"{directive}"
                    f'require("./__harness.cjs");\n'
                    f"globalThis.__js262_expect_async({async_lit});\n"
                    f"{source}\n"
                    f";if (!{async_lit}) globalThis.__js262_report_ok();\n",
                    encoding="utf-8",
                )

            try:
                proc = subprocess.run(
                    [*cmd_prefix, str(runner)],
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    timeout=timeout,
                    cwd=str(case.abs_path.parent),
                )
                elapsed = (time.perf_counter() - t0) * 1000.0
                ok, assertions, err = extract_json_result(proc.stdout, proc.stderr, proc.returncode)
                return CaseResult(case, ok, assertions, elapsed, err)
            except subprocess.TimeoutExpired:
                elapsed = (time.perf_counter() - t0) * 1000.0
                return CaseResult(case, False, 0, elapsed, f"Timed out after {timeout:.1f}s ({label})")

        with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
            return list(pool.map(run_one, enumerate(cases)))


class Js262HttpServer(http.server.ThreadingHTTPServer):
    request_queue_size = 256
    allow_reuse_address = True

    def handle_error(self, *args) -> None:
        pass


def make_eval_handler(suite_dir: pathlib.Path):
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args) -> None:
            pass

        def _send(self, status: int, content_type: str, body: bytes) -> None:
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self) -> None:
            parsed = urllib.parse.urlsplit(self.path)
            path = urllib.parse.unquote(parsed.path)

            if path == "/__harness.js":
                self._send(200, "text/javascript; charset=utf-8", HARNESS_JS.encode("utf-8"))
                return

            if path.startswith("/__case/"):
                # /__case/<mode>/<is_async>/<rel_path>.html
                parts = path[len("/__case/"):].split("/", 2)
                if len(parts) != 3 or not parts[2].endswith(".html"):
                    self._send(404, "text/plain; charset=utf-8", b"Not found")
                    return
                mode, async_flag, rel_html = parts
                rel_js = rel_html[:-5]
                async_lit = "true" if async_flag == "1" else "false"
                if mode == "module":
                    html = (
                        "<!DOCTYPE html><meta charset=utf-8>"
                        '<script src="/__harness.js"></script>'
                        f"<script>globalThis.__js262_expect_async({async_lit});</script>"
                        '<script type="module">'
                        f'import({json.dumps("/" + rel_js)}).then(() => {{'
                        f"  if (!{async_lit}) globalThis.__js262_report_ok();"
                        "}, (err) => globalThis.__js262_report_err(err));"
                        "</script>"
                    )
                else:
                    html = (
                        "<!DOCTYPE html><meta charset=utf-8>"
                        '<script src="/__harness.js"></script>'
                        f"<script>globalThis.__js262_expect_async({async_lit});</script>"
                        f'<script src="/__wrap/{mode}/{async_flag}/{rel_js}"></script>'
                    )
                self._send(200, "text/html; charset=utf-8", html.encode("utf-8"))
                return

            if path.startswith("/__wrap/"):
                parts = path[len("/__wrap/"):].split("/", 2)
                if len(parts) != 3:
                    self._send(404, "text/plain; charset=utf-8", b"Not found")
                    return
                mode, async_flag, rel_js = parts
                target = (suite_dir / rel_js).resolve()
                if not str(target).startswith(str(suite_dir.resolve())) or not target.is_file():
                    self._send(404, "text/plain; charset=utf-8", b"Not found")
                    return
                src = target.read_text(encoding="utf-8")
                directive = '"use strict";\n' if mode == "strict" else ""
                async_lit = "true" if async_flag == "1" else "false"
                wrapped = (
                    f"{directive}{src}\n"
                    f";if (!{async_lit}) globalThis.__js262_report_ok();\n"
                )
                self._send(200, "text/javascript; charset=utf-8", wrapped.encode("utf-8"))
                return

            rel = path.lstrip("/")
            target = (suite_dir / rel).resolve()
            if not str(target).startswith(str(suite_dir.resolve())) or not target.is_file():
                self._send(404, "text/plain; charset=utf-8", b"Not found")
                return
            ctype = "text/javascript; charset=utf-8" if target.suffix in (".js", ".mjs") else "application/octet-stream"
            self._send(200, ctype, target.read_bytes())

    return Handler


def run_vein_eval_backend(
    vein_bin: str,
    suite_dir: pathlib.Path,
    cases: Sequence[TestCase],
    jobs: int,
    timeout: float,
) -> List[CaseResult]:
    server = Js262HttpServer(("127.0.0.1", 0), make_eval_handler(suite_dir))
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    base_url = f"http://127.0.0.1:{server.server_port}"
    wait_ms = str(int(max(2000, timeout * 1000)))

    try:
        def run_one(case: TestCase) -> CaseResult:
            t0 = time.perf_counter()
            async_flag = "1" if case.is_async else "0"
            url = f"{base_url}/__case/{case.mode}/{async_flag}/{case.rel_path}.html"
            try:
                proc = subprocess.run(
                    [vein_bin, "eval", url, "globalThis.__js262_wait()", "--quiet", "--wait", wait_ms],
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    timeout=timeout + 5.0,
                )
                elapsed = (time.perf_counter() - t0) * 1000.0
                ok, assertions, err = extract_json_result(proc.stdout, proc.stderr, proc.returncode)
                return CaseResult(case, ok, assertions, elapsed, err)
            except subprocess.TimeoutExpired:
                elapsed = (time.perf_counter() - t0) * 1000.0
                return CaseResult(case, False, 0, elapsed, f"Timed out after {timeout:.1f}s (vein eval)")

        with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
            return list(pool.map(run_one, cases))
    finally:
        server.shutdown()
        server.server_close()


def print_report(label: str, results: Sequence[CaseResult], verbose: bool) -> bool:
    print(f"\n=== Test262 Conformance Report [{label}] ===")
    by_file = {}
    for r in results:
        entry = by_file.setdefault(r.case.rel_path, {"cases": [], "ok": True, "assertions": 0, "ms": 0.0})
        entry["cases"].append(r)
        entry["ok"] = entry["ok"] and r.ok
        entry["assertions"] = max(entry["assertions"], r.assertions)
        entry["ms"] += r.duration_ms

    for fname, info in sorted(by_file.items()):
        modes = ",".join(c.case.mode for c in info["cases"])
        status = "PASS" if info["ok"] else "FAIL"
        print(f"  [{status}] {fname:<40} modes={modes:<14} assertions={info['assertions']:>3}  ({info['ms']:6.1f} ms)")
        if verbose or not info["ok"]:
            for c in info["cases"]:
                if not c.ok:
                    print(f"         -> ({c.case.mode}) {c.error}")

    passed_cases = sum(1 for r in results if r.ok)
    total_cases = len(results)
    passed_files = sum(1 for v in by_file.values() if v["ok"])
    total_files = len(by_file)
    unique_assertions = sum(v["assertions"] for v in by_file.values())
    executed_assertions = sum(r.assertions for r in results)

    print(
        f"Summary [{label}]: {passed_files}/{total_files} files passed, "
        f"{passed_cases}/{total_cases} execution cases passed, "
        f"{unique_assertions} unique assertions ({executed_assertions} executed across modes)."
    )
    return passed_cases == total_cases and total_cases > 0


def resolve_binary(spec: str) -> str:
    if os.path.sep in spec or os.path.exists(spec):
        p = os.path.abspath(spec)
        if not os.path.exists(p):
            sys.exit(f"Binary not found: {spec}")
        return p
    found = shutil.which(spec)
    if not found:
        sys.exit(f"Executable not found on PATH: {spec}")
    return found


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Run TC39 Test262 ECMAScript conformance suite.")
    parser.add_argument("--oracle", metavar="ENGINE", help="Reference JS engine binary (e.g., 'node')")
    parser.add_argument("--vein-eval", metavar="PATH_TO_VEIN", help="Run via `vein eval` browser runtime")
    parser.add_argument("--vein-run", metavar="PATH_TO_VEIN", help="Run via `vein run` Node runtime")
    parser.add_argument("--dir", default=str(SUITE_DIR), help="Path to js262 test directory")
    parser.add_argument("--jobs", type=int, default=min(8, os.cpu_count() or 4), help="Parallel workers")
    parser.add_argument("--timeout", type=float, default=20.0, help="Per-test timeout in seconds")
    parser.add_argument("--no-strict-dup", action="store_true", help="Run unflagged scripts once instead of sloppy+strict")
    parser.add_argument("-v", "--verbose", action="store_true", help="Verbose failure/case output")
    parser.add_argument("filters", nargs="*", help="Optional filename substring filters")
    args = parser.parse_args(argv)

    if not (args.oracle or args.vein_eval or args.vein_run):
        parser.error("Specify at least one target: --oracle node, --vein-eval PATH, or --vein-run PATH")

    suite_dir = pathlib.Path(args.dir).resolve()
    if not suite_dir.is_dir():
        sys.exit(f"Suite directory does not exist: {suite_dir}")

    cases = discover_cases(suite_dir, args.filters, dup_strict=not args.no_strict_dup)
    if not cases:
        sys.exit("No Test262 test files matched.")

    all_green = True

    if args.oracle:
        bin_path = resolve_binary(args.oracle)
        cmd = [bin_path, "--no-warnings"] if os.path.basename(bin_path).startswith("node") else [bin_path]
        res = run_cli_backend(f"oracle:{args.oracle}", cmd, cases, args.jobs, args.timeout)
        all_green = print_report(f"oracle:{args.oracle}", res, args.verbose) and all_green

    if args.vein_run:
        vein_bin = resolve_binary(args.vein_run)
        res = run_cli_backend(f"vein-run:{vein_bin}", [vein_bin, "run"], cases, args.jobs, args.timeout)
        all_green = print_report("vein-run", res, args.verbose) and all_green

    if args.vein_eval:
        vein_bin = resolve_binary(args.vein_eval)
        res = run_vein_eval_backend(vein_bin, suite_dir, cases, args.jobs, args.timeout)
        all_green = print_report("vein-eval", res, args.verbose) and all_green

    return 0 if all_green else 1


if __name__ == "__main__":
    sys.exit(main())
