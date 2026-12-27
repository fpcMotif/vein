# Vein — Pure-Blood Browser, ES2024 JavaScript Engine & Node.js Runtime

**Vein** is a web browser, ES2024 JavaScript engine, WebAssembly 1.0 MVP runtime, and Node.js / WinterTC runtime written in Blood.

- **`vein`** is the command-line program: one **7.3 MB** binary, all Blood, with no `unsafe` blocks and no C or C++.
- **`vein-window`** is the same browser in a window. It uses Blood's `ui` package, which reaches the operating system through C (Linux, Windows) or Objective-C (macOS), so only this program is not pure Blood.

> **Not ready for everyday browsing.** Blood's TLS code is new and unaudited, so do not enter passwords or other secrets. See [What works and what does not](#what-works-and-what-does-not).

---

## Architecture

| Package | Namespace | Files | LOC | Responsibilities |
|---|---|---:|---:|---|
| `pkg/core` | `vein_core` | 7 | 1,788 | Arena IDs, interned `AtomTable`, RGBA colors, UTF-8/UTF-16, Base64/Hex, `Vec`/`Bytes` helpers |
| `pkg/dom` | `vein_dom` | 7 | 3,385 | Arena-backed WHATWG DOM tree, doubly-linked mutation invariants, bitmask dirty flags (`STYLE`/`LAYOUT`/`PAINT`/`SUBTREE_*`) |
| `pkg/html` | `vein_html` | 12 | 13,006 | WHATWG HTML5 80-state tokenizer, 23-mode tree builder (AAA 8×3, Noah's Ark 3, foster parenting, `<template>`, SVG/MathML foreign content), fragment parser, serializer |
| `pkg/css` | `vein_css` | 14 | 10,458 | CSS Syntax Level 3 tokenizer/parser, Selectors Level 4, Cascade & Specificity, `@media`/`@supports`/`@keyframes`/`@font-face`/`@layer`, `var()`/`calc()`/`min()`/`max()`/`clamp()`, computed style engine |
| `pkg/assets` | `vein_assets` | 7 | 945 | TrueType/TTC font reader, anti-aliased glyph rasterizer, font fallback, picture decoding (PNG, JPEG, WebP, GIF, SVG) |
| `pkg/layout` | `vein_layout` | 12 | 5,790 | Box tree & anonymous boxes, Block/Inline/Float formatting contexts, Flexbox, CSS Grid, Tables (`border-collapse`), `position: relative/absolute/fixed/sticky`, `z-index` stacking contexts |
| `pkg/render` | `vein_render` | 11 | 3,465 | Display list builder, SIMD-accelerated 2D software rasterizer (alpha blending, rounded borders, box shadows, gradients, clipping, 8×16 bitmap font), hit testing, pure-Blood PNG/PPM encoder |
| `pkg/js_ast` | `vein_js_ast` | 8 | 6,975 | ES2024 lexer (lossless UTF-16 lone surrogates, regex/template lexing, ASI) & recursive-descent + Pratt parser |
| `pkg/js_vm` | `vein_js_vm` | 28 | 31,529 | NaN-boxed 64-bit `JsValue`, register-window bytecode compiler & L1-I-cache hot/cold dispatch VM, Hidden-Class Shapes + 4-entry inline caches, stop-the-world iterative mark-and-sweep GC, full HostCall-transparent trampoline, ES2024 builtins |
| `pkg/node_rt` | `vein_node_rt` | 15 | 9,867 | Node.js event loop (`nextTick` → microtasks → timers → poll/I/O → check → close), CJS + ESM module loader, `fs`, `path`, `os`, `process`, `buffer`, `events`, `stream`, `url`, `crypto`, `zlib`, `net`, `http`, `timers`, `util`, `assert`, plus full WinterTC (`fetch`, `Request`/`Response`/`Headers`, `FormData`, `Blob`, `ReadableStream`/`WritableStream`/`TransformStream`, `CompressionStream`/`DecompressionStream`, `TextEncoder`/`TextDecoder`, `crypto.subtle`) |
| `pkg/browser` | `vein_browser` | 16 | 7,936 | End-to-end `BrowserPage` pipeline (`file://`/`data:`/`http://`/`https://` fetch, cookies, redirects, external CSS/JS, pictures, installed and web fonts), DOM/CSSOM JS bindings (`EventTarget`, `MutationObserver`, live collections, `getComputedStyle`, `getBoundingClientRect`), pure-Blood WebAssembly 1.0 MVP decoder & stack interpreter |
| `app` | `vein` | 5 | 361 | Unified CLI (`run`, `repl`, `open`, `shot`, `html`, `dump-layout`, `dump-rects`, `dump-display-list`, `eval`, `test262`, `test-html5-tok`, `test-html5-tree`, `test-css-parse`) |
| `window` | `vein_window` | 4 | 453 | The browser window: address bar, back, forward, reload, scrolling, links, clicks |

---

## Building & Running

Requires the Blood toolchain (`blood` CLI on `PATH`).

```bash
# Type-check & lint the entire 13-package workspace (0 findings)
blood check
blood lint

# Run all 185 unit & property tests
blood test --release     # 179 native release tests
blood test --engine vm   # includes 6 randomized property tests

# Build the command-line program
blood build vein.main --release --opt 3 --lto thin -o /tmp/vein

# Build the window (macOS: Xcode Command Line Tools 16.3 or newer)
blood build vein_window.main --release --opt 3 --lto thin -o /tmp/vein-window
/tmp/vein-window https://example.com
```

On Linux the window also needs Clang 19, a Vulkan driver, `wgpu-native` v29 in `/usr/local`, and the development packages for Wayland, XCB, xkbcommon, FreeType, HarfBuzz and Fontconfig. If `clang` is older, set `BLOOD_CC=/usr/bin/clang-19`.

| Window keys (Cmd on macOS, Ctrl elsewhere) | |
|---|---|
| Cmd+L, Cmd+R | go to the address bar, reload |
| Cmd+[ and Cmd+] | back, forward |
| Arrows, Page Up, Page Down, Cmd+Up, Cmd+Down | scroll |
| Cmd+W, Cmd+Q | close |

### CLI Usage

```bash
# Run a JS/ESM/Node.js script or inline expression
/tmp/vein run script.js
/tmp/vein run -e 'console.log([1, 2, 3].map(x => x * 2))'

# Interactive JavaScript REPL (with persistent let/const/var & .gc/.stats/.help)
/tmp/vein repl

# Headless Browser commands
/tmp/vein shot  https://example.com out.png --size 1200x800
/tmp/vein html  page.html --html5lib
/tmp/vein eval  page.html "document.querySelector('h1').textContent"
/tmp/vein shot  page.html long.png --full --scale 2   # the whole page, at 2x
/tmp/vein dump-layout       page.html
/tmp/vein dump-rects        page.html
/tmp/vein dump-display-list page.html
```

---

## What works and what does not

**Safety rules**

- A web page cannot load or open local files, by link, script or redirect.
- A public page cannot reach servers on this computer or the home network. A person typing such an address can.
- Scripts and timers stop when `--wait` runs out (10 seconds by default). So does a server that never answers.
- Script errors and files that failed to load are printed to stderr, or shown in the window's status line.

**Not supported yet**

- **Sites that only offer TLS 1.2.** Blood's TLS client speaks 1.3 only.
- **Forms:** fields are drawn, but typing into them and sending a form do not work in the window.
- **Page APIs:** `fetch`, `XMLHttpRequest`, `URL` and `Image` are missing from page scripts.
- **CSS:** `background-image: url()`, `@import`, `unicode-range`, `srcset`. Fixed elements scroll with the page in the window.
- **Text:** `.otf` fonts with PostScript outlines, kerning, ligatures, and right-to-left order for Arabic and Hebrew.
- The window stops responding while a page loads, for at most the `--wait` time.

---

## Conformance & Verification Results

### 1. Browser Standards (`tools/browser_conformance.py --suite all --vein /tmp/vein --fail-on-unexpected-pass`)

**17,215 / 17,221 (99.97%)** — **7 of 8 suites at 100.0%**, locked ratchet (`tests/browser/expectations.json`, 0 regressions, 0 drift):

| Suite | Passed | Failed | Total | Pass Rate | Time |
|---|---:|---:|---:|---:|---:|
| `html5-tok` (official html5lib) | **6,820** | 0 | 6,820 | **100.0%** | 0.05s |
| `css-parse` (official SimonSapin) | **8,366** | 0 | 8,366 | **100.0%** | 0.06s |
| `layout-golden` (Ladybird dumps) | **4** | 0 | 4 | **100.0%** | 0.01s |
| `chrome-layout` (Headless Chrome oracle, 212 elements, ≤ 0.5px) | **48** | 0 | 48 | **100.0%** | 0.11s |
| `reftest` (visual PNG pixel diffs) | **14** | 0 | 14 | **100.0%** | 22.41s |
| `dom-text` (live HTML5 + CSS + JS) | **14** | 0 | 14 | **100.0%** | 0.06s |
| `vein-compat` (`page.html` 42/42 incl. Wasm MVP, `bench.html` 2.4s, `web.js` 25/25 vs Node) | **3** | 0 | 3 | **100.0%** | 5.47s |
| `html5-tree` (official WPT `.dat` — 100% of all 1,946 non-scripted) | **1,946** | 6 | 1,952 | **99.7%** | 0.10s |
| **TOTAL** | **17,215** | **6** | **17,221** | **99.97%** | |

### 2. ES2024, Node.js, WinterTC & Official Test262

- **ES2024 + Node.js / WinterTC Differential Suite** (`tools/node_diff_runner.py --suite all --mode diff`): **210 / 210 (100.0%)** in **3.48s** bit-exact vs Node.js v22 (**175/175** across all 20 ES2024 categories + **35/35** Node.js & WinterTC).
- **Official TC39 Test262 Native Sweep** (`tools/test262_runner.py --driver native -j 4`):
  - **Every section** (all but the runner's own skip list): **58,073 / 83,966 (69.2%)**, 121 timeouts. The two lines below cover chosen sections only.
  - **Primary 18 ES2024 sections**: **2,396 / 2,621 (91.4%)** in **7.48s** (`language/block-scope` 100%, `language/literals` 100%, `built-ins/Promise` 100%, `built-ins/Error` 100%, `language/statements` 99.3%, `language/types` 97.3%, `built-ins/String` 96.2%, `built-ins/Math` 96.0%, `built-ins/Number` 94.7%, `built-ins/JSON` 94.7%, `built-ins/Set` 94.7%, `built-ins/Reflect` 93.3%).
  - **All 29 audited Test262 sections**: **3,120 / 3,553 (87.8%)** in **9.77s**, **0 timeouts, 0 crashes**.

### 3. Formal Verification (`formal/REPORT.md`, `tools/verify_formal.py --audit-impl --strict-audit --blood-verify`)

- **TLA+ / TLC Exhaustive Model Checking**: **6 / 6 PASS** — **1,129,238 states generated**, **278,589 distinct states**, **33 safety invariants**, **8 temporal/liveness properties**, **0 violations**:
  - `GcMarkSweep.tla`, `HiddenClassIC.tla`, `EventLoopOrder.tla`, `DomTreeInvariants.tla`, `Html5ParserSafety.tla`, `VmTrampoline.tla`.
- **Blood Native `verify` Executable Models (`formal/verify_models/`)**: **5 / 5 PASS** (0 lint findings, all 5 fail-first mutation gates caught).
- **Implementation-to-Spec Invariant Audit**: **28 / 28 PASS** (0 FAIL, 0 WARN, 0 PENDING).

### 4. Benchmarks (`benchmarks/run.py --engines vein,node,bun --vein-bin /tmp/vein --warmups 1 --runs 5`)

All **17 / 17 benchmarks** match Node.js v22 & Bun checksums **100% bit-for-bit** (pure safe interpreter, no JIT):

| Benchmark | Vein (ms) | Node v22 (ms) | Bun (ms) | Vein / Node | Vein / Bun | Checksum |
|---|---:|---:|---:|---:|---:|---|
| `startup` | **14.24** | 31.36 | 15.94 | **0.45×** | **0.89×** | `OK` |
| `node_require_100` | **20.71** | 53.33 | 35.39 | **0.39×** | **0.59×** | `RESULT:5050` |
| `node_fs_1000` | **65.68** | 87.02 | 65.18 | **0.75×** | 1.01× | `RESULT:67780` |
| `json_parse_stringify` | 162.40 | 86.28 | 44.36 | 1.88× | 3.66× | `RESULT:3194350` |
| `array_ops` | 140.58 | 60.45 | 36.56 | 2.33× | 3.85× | `RESULT:375250000` |
| `string_ops` | 129.55 | 43.90 | 24.99 | 2.95× | 5.18× | `RESULT:847200` |
| `deltablue` | 190.41 | 62.49 | 35.27 | 3.05× | 5.40× | `RESULT:142400` |
| `quicksort` | 447.33 | 88.92 | 52.38 | 5.03× | 8.54× | `RESULT:-9160436` |
| `regexp_dna` | 476.61 | 74.95 | 40.49 | 6.36× | 11.77× | `RESULT:184:256902` |
| `richards` | 408.05 | 54.94 | 32.51 | 7.43× | 12.55× | `RESULT:130000` |
| `nbody` | 405.81 | 50.96 | 29.68 | 7.96× | 13.67× | `RESULT:-0.169078` |
| `closures` | 776.78 | 64.60 | 53.01 | 12.02× | 14.65× | `RESULT:258987712` |
| `mandelbrot` | 881.73 | 67.97 | 44.09 | 12.97× | 20.00× | `RESULT:3165191` |
| `sieve` | 1253.35 | 72.45 | 48.44 | 17.30× | 25.87× | `RESULT:392490` |
| `binary_trees` | 2036.09 | 101.49 | 89.20 | 20.06× | 22.83× | `RESULT:3222190` |
| `fib` | 4024.95 | 142.93 | 107.10 | 28.16× | 37.58× | `RESULT:9227465` |
| `tak` | 12611.03 | 388.15 | 351.00 | 32.49× | 35.93× | `RESULT:360` |
