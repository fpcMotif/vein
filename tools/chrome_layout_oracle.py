#!/usr/bin/env python3
"""Chrome Layout Oracle for Vein Browser Engine.

Uses local Google Chrome (/usr/bin/google-chrome) via Playwright to capture
ground-truth getBoundingClientRect() and getComputedStyle() JSON snapshots for
all HTML fixtures in tests/browser/layout_oracle/, and verifies Vein's layout
engine output (`vein dump-rects <file> --size WxH --ahem`) within <= 0.5px.

Modes:
  --generate       Capture ground-truth *.expected.json from headless Chrome.
  --verify-chrome  Re-run Chrome against *.expected.json to verify determinism.
  --verify         Run `vein dump-rects` and diff against *.expected.json.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_FIXTURES_DIR = REPO_ROOT / "tests" / "browser" / "layout_oracle"
DEFAULT_AHEM_PATH = REPO_ROOT / "tests" / "browser" / "assets" / "Ahem.ttf"
DEFAULT_CHROME = "/usr/bin/google-chrome"

EXTRACT_JS = r"""
() => {
  const PROPS = [
    'display', 'position', 'boxSizing',
    'width', 'height',
    'marginTop', 'marginRight', 'marginBottom', 'marginLeft',
    'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft',
    'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth',
    'zIndex', 'opacity', 'visibility', 'overflowX', 'overflowY',
    'flexDirection', 'flexWrap', 'justifyContent', 'alignItems',
    'color', 'backgroundColor'
  ];
  const r3 = (v) => Math.round(v * 1000) / 1000;
  let els = Array.from(document.querySelectorAll('[data-t]'));
  if (els.length === 0) {
    els = Array.from(document.querySelectorAll('[id]'));
  }
  const elements = els.map((el, idx) => {
    const key = el.getAttribute('data-t') || el.id || `el_${idx}`;
    const rect = el.getBoundingClientRect();
    const cs = getComputedStyle(el);
    const style = {};
    for (const p of PROPS) {
      style[p] = cs[p];
    }
    return {
      id: key,
      tag: el.tagName.toLowerCase(),
      rect: {
        x: r3(rect.x),
        y: r3(rect.y),
        width: r3(rect.width),
        height: r3(rect.height),
      },
      style,
    };
  });
  return {
    viewport: { width: window.innerWidth, height: window.innerHeight },
    elements,
  };
}
"""


def parse_viewport(spec: str) -> tuple[int, int]:
    parts = spec.lower().split("x")
    if len(parts) != 2:
        raise ValueError(f"Invalid viewport '{spec}', expected WxH (e.g. 800x600)")
    return int(parts[0]), int(parts[1])


def load_ahem_css(ahem_path: Path) -> str:
    if not ahem_path.is_file():
        return ""
    b64 = base64.b64encode(ahem_path.read_bytes()).decode("ascii")
    return (
        "@font-face {"
        " font-family: 'Ahem';"
        f" src: url(data:font/ttf;base64,{b64}) format('truetype');"
        " font-weight: normal;"
        " font-style: normal;"
        "}\n"
    )


def inject_ahem_into_html(html: str, ahem_css: str) -> str:
    if not ahem_css:
        return html
    style_tag = f"<style data-oracle-ahem>{ahem_css}</style>"
    lower = html.lower()
    head_idx = lower.find("<head>")
    if head_idx != -1:
        pos = head_idx + len("<head>")
        return html[:pos] + style_tag + html[pos:]
    return style_tag + html


def capture_with_chrome(
    fixtures: list[Path],
    chrome_path: str,
    viewport: tuple[int, int],
    ahem_path: Path,
) -> dict[Path, dict[str, Any]]:
    from playwright.sync_api import sync_playwright

    ahem_css = load_ahem_css(ahem_path)
    results: dict[Path, dict[str, Any]] = {}
    with sync_playwright() as p:
        browser = p.chromium.launch(
            executable_path=chrome_path,
            headless=True,
            args=[
                "--no-sandbox",
                "--disable-gpu",
                "--disable-dev-shm-usage",
                "--font-render-hinting=none",
            ],
        )
        context = browser.new_context(
            viewport={"width": viewport[0], "height": viewport[1]},
            device_scale_factor=1,
        )
        page = context.new_page()
        for html_path in fixtures:
            raw_html = html_path.read_text(encoding="utf-8")
            content = inject_ahem_into_html(raw_html, ahem_css)
            page.set_content(content, wait_until="load")
            page.evaluate("() => document.fonts.ready")
            data = page.evaluate(EXTRACT_JS)
            data["fixture"] = html_path.name
            results[html_path] = data
        browser.close()
    return results


def normalize_vein_rects(payload: Any) -> dict[str, dict[str, float]]:
    """Accept multiple ergonomic JSON shapes from `vein dump-rects`."""
    out: dict[str, dict[str, float]] = {}
    if isinstance(payload, dict) and "elements" in payload and isinstance(payload["elements"], list):
        items = payload["elements"]
    elif isinstance(payload, list):
        items = payload
    elif isinstance(payload, dict):
        for k, v in payload.items():
            if isinstance(v, dict) and {"x", "y", "width", "height"} <= set(v.keys()):
                out[str(k)] = {
                    "x": float(v["x"]),
                    "y": float(v["y"]),
                    "width": float(v["width"]),
                    "height": float(v["height"]),
                }
        return out
    else:
        return out

    for item in items:
        if not isinstance(item, dict):
            continue
        key = item.get("id") or item.get("data_t") or item.get("data-t")
        if not key:
            continue
        rect = item.get("rect", item)
        if isinstance(rect, dict) and {"x", "y", "width", "height"} <= set(rect.keys()):
            out[str(key)] = {
                "x": float(rect["x"]),
                "y": float(rect["y"]),
                "width": float(rect["width"]),
                "height": float(rect["height"]),
            }
    return out


def compare_rects(
    expected_doc: dict[str, Any],
    actual_map: dict[str, dict[str, float]],
    tolerance: float,
) -> list[str]:
    diffs: list[str] = []
    for el in expected_doc.get("elements", []):
        key = el["id"]
        exp = el["rect"]
        if key not in actual_map:
            diffs.append(f"missing element '{key}' (expected {exp})")
            continue
        act = actual_map[key]
        for axis in ("x", "y", "width", "height"):
            delta = abs(float(act[axis]) - float(exp[axis]))
            if delta > tolerance:
                diffs.append(
                    f"{key}.{axis}: expected {exp[axis]}, got {act[axis]} (|Δ|={delta:.3f} > {tolerance})"
                )
    return diffs


def run_vein_on_fixture(
    vein_bin: str,
    html_path: Path,
    viewport_spec: str,
    timeout: float,
) -> tuple[bool, dict[str, dict[str, float]], str]:
    cmd = [vein_bin, "dump-rects", str(html_path), "--size", viewport_spec, "--ahem"]
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError:
        return False, {}, f"vein binary not found: {vein_bin}"
    except subprocess.TimeoutExpired:
        return False, {}, f"timeout after {timeout}s"

    if proc.returncode != 0:
        err = (proc.stderr or proc.stdout).strip()[:400]
        return False, {}, f"exit {proc.returncode}: {err}"

    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        return False, {}, f"invalid JSON from vein dump-rects: {exc} (stdout={proc.stdout[:200]!r})"

    return True, normalize_vein_rects(payload), ""


def discover_fixtures(fixtures_dir: Path, name_filter: str | None) -> list[Path]:
    files = sorted(fixtures_dir.glob("*.html"))
    if name_filter:
        files = [f for f in files if name_filter in f.name]
    return files


def main() -> int:
    parser = argparse.ArgumentParser(description="Chrome Layout Oracle for Vein")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--generate", action="store_true", help="Generate *.expected.json via Chrome")
    mode.add_argument("--verify-chrome", action="store_true", help="Verify *.expected.json determinism via Chrome")
    mode.add_argument("--verify", action="store_true", help="Verify Vein dump-rects against *.expected.json")

    parser.add_argument("--vein", default=str(REPO_ROOT / "target" / "vein"), help="Path to vein binary")
    parser.add_argument("--chrome", default=DEFAULT_CHROME, help="Path to google-chrome binary")
    parser.add_argument("--fixtures-dir", type=Path, default=DEFAULT_FIXTURES_DIR)
    parser.add_argument("--ahem", type=Path, default=DEFAULT_AHEM_PATH)
    parser.add_argument("--viewport", default="800x600")
    parser.add_argument("--tolerance", type=float, default=0.5)
    parser.add_argument("--timeout", type=float, default=10.0)
    parser.add_argument("--jobs", type=int, default=max(1, os.cpu_count() or 2))
    parser.add_argument("--filter", dest="name_filter", default=None)
    parser.add_argument("--json-out", type=Path, default=None)
    args = parser.parse_args()

    viewport = parse_viewport(args.viewport)
    fixtures = discover_fixtures(args.fixtures_dir, args.name_filter)
    if not fixtures:
        print(f"No HTML fixtures found in {args.fixtures_dir}", file=sys.stderr)
        return 1

    if args.generate:
        captured = capture_with_chrome(fixtures, args.chrome, viewport, args.ahem)
        total_els = 0
        for html_path, data in captured.items():
            out_path = html_path.with_suffix(".expected.json")
            out_path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
            total_els += len(data["elements"])
        print(
            f"Generated {len(captured)} Chrome oracle expectations "
            f"({total_els} elements) in {args.fixtures_dir}"
        )
        return 0

    if args.verify_chrome:
        captured = capture_with_chrome(fixtures, args.chrome, viewport, args.ahem)
        passed = 0
        failed = 0
        for html_path, data in captured.items():
            exp_path = html_path.with_suffix(".expected.json")
            if not exp_path.is_file():
                print(f"FAIL {html_path.name}: missing {exp_path.name}")
                failed += 1
                continue
            exp = json.loads(exp_path.read_text(encoding="utf-8"))
            act_map = normalize_vein_rects(data)
            diffs = compare_rects(exp, act_map, tolerance=0.05)
            if diffs:
                failed += 1
                print(f"FAIL {html_path.name}: " + "; ".join(diffs[:5]))
            else:
                passed += 1
        print(f"Chrome oracle self-check: {passed}/{len(fixtures)} passed, {failed} failed")
        return 0 if failed == 0 else 1

    # --verify against Vein
    results: list[dict[str, Any]] = []

    def check_one(html_path: Path) -> dict[str, Any]:
        exp_path = html_path.with_suffix(".expected.json")
        if not exp_path.is_file():
            return {"name": html_path.name, "status": "FAIL", "error": f"missing {exp_path.name}", "diffs": []}
        exp = json.loads(exp_path.read_text(encoding="utf-8"))
        ok, act_map, err = run_vein_on_fixture(args.vein, html_path, args.viewport, args.timeout)
        if not ok:
            return {"name": html_path.name, "status": "FAIL", "error": err, "diffs": []}
        diffs = compare_rects(exp, act_map, args.tolerance)
        return {
            "name": html_path.name,
            "status": "PASS" if not diffs else "FAIL",
            "error": "",
            "diffs": diffs,
            "element_count": len(exp.get("elements", [])),
        }

    with ThreadPoolExecutor(max_workers=args.jobs) as ex:
        futs = [ex.submit(check_one, f) for f in fixtures]
        for fut in as_completed(futs):
            results.append(fut.result())

    results.sort(key=lambda r: r["name"])
    passed = sum(1 for r in results if r["status"] == "PASS")
    failed = len(results) - passed
    for r in results:
        if r["status"] != "PASS":
            detail = r["error"] or "; ".join(r["diffs"][:4])
            print(f"FAIL {r['name']}: {detail}")
    print(f"Chrome layout oracle: {passed}/{len(results)} passed (tolerance={args.tolerance}px)")
    if args.json_out:
        args.json_out.write_text(
            json.dumps({"passed": passed, "failed": failed, "total": len(results), "results": results}, indent=2) + "\n",
            encoding="utf-8",
        )
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
