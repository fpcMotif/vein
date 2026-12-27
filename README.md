# Vein

A small, fast browser and Node-compatible JavaScript engine.

- **JavaScript** is JavaScriptCore. macOS has it already, so nothing ships with the app. ES module live-binding compilation and Node package resolution are written in Blood (`blood/`).
- **The DOM** is written in JavaScript (`src/dom.js`), so page code and DOM code are compiled together. The native side gets one batch of changes per frame, reconciled in Blood.
- **Styles, layout and text** come from [Blitz](https://github.com/DioxusLabs/blitz), which uses Servo's CSS engine.
- **Node programs** run natively in Vein (`src/node.js`, `src/node.rs`), with CommonJS `require()` and ES modules, `process`, `Buffer`, `node:fs`, `node:http`/`https`/`net`, `node:stream`, `node:child_process`, `node:test`, and Blood-backed `node:crypto`, `node:zlib` and `node:sqlite`.

```
vein [URL]             open a browser window
vein shot URL [FILE]   draw the page to a PNG
vein html URL          print the page after its scripts have run
vein eval URL CODE     run JavaScript in the page
vein run FILE [ARGS]   run a Node program (also -e CODE, -p EXPR)
vein test [FILES]      run Node tests
```

On a Mac, open `Install Vein.command`. On Linux, install `libjavascriptcoregtk-6.0-dev` and `nasm`, and run `cargo build --release` (or `--profile ship`).
`tests/run.sh` checks the engine.

In the window: ⌘T new tab, ⌘W close tab, ⌘L address, ⌘R reload, ⌘[ back, ⌘] forward, ⌥⌘I or F12 console.

## How it is built

- The browser process owns the window, the network, the disk, the cookies and the speakers. Every page runs in a process of its own (`src/child.rs`) that has no access to any of them and can only ask (`src/wire.rs`, `src/broker.rs`).
- The page process is locked down before any page code runs (`src/sandbox.rs`): Landlock (or an unprivileged mount/network namespace jail when Landlock is absent) and seccomp on Linux, a sandbox profile on macOS. If that fails, no page opens.
- Workers are threads with a JavaScript heap of their own (`src/worker.rs`). Video and audio are decoded in the page process (`src/media.rs`), and only sound samples go to the browser process.
- When nobody does anything for 20 seconds, the process that waits for the next page ends. A tab that was hidden for 5 minutes goes to sleep: its process ends, and the page is loaded again at the same place when you open it. Tabs you typed in, tabs with sound and tabs with an open WebSocket stay awake.
- `blood/` is written in [Blood](https://github.com/anomalyco/blood) (`veinkit`): SIMD pixel, compositing and YUV video loops, multi-format image and SVG decoding/encoding (`pkg/image`, `pkg/svg`), zero-trust MP4 and fragmented-MP4 demuxing, cryptography (`std.crypto`, `std.hash`), compression (`std.compress`, `pkg/brotli`), SIMD Base64/Hex and UTS-46 IDNA (`std.enc`, `std.url`), DOM child reconciliation, SQLite 3 (`pkg/bsqlite`), and the JS/ESM module transformer and Node `package.json` resolver. `build.rs` builds it with the `blood` command (`VEIN_PORTABLE=1` selects `BLOOD_CPU=generic`).
- `vendor/` holds seven libraries with changes that are marked "for Vein", and a header that the published `rav1d` lacks.

## Checks

- `tests/run.sh` checks the browser and Node engine in a few seconds. `cargo test --release` and `blood test --all-reaching` (in `blood/`) check the Blood subsystems, FFI, sandbox, module compiler and media readers.
- `python3 tests/run_js262.py --vein-run target/release/vein` and `--vein-eval target/release/vein` run the TC39 Test262 conformance suite.
- `python3 tests/run_node.py --vein target/release/vein` runs the Node.js differential compatibility suite against `node`.
- `python3 tests/wpt.py target/release/vein tests/wpt dom events url encoding streams fetch crypto workers canvas html css` runs the bundled Web Platform Tests (or any checkout of [wpt](https://github.com/web-platform-tests/wpt)).
- `python3 tests/bench.py --vein target/release/vein` benchmarks Vein against Node across startup, JS compute, JSON, codecs, crypto, zlib, SQLite and 5,000-node DOM layout.
- `Check Vein.command` measures memory, tests the sandbox on this Mac and opens a few sites. The results go into `logs`.

## Not there yet

- Scripts cannot reach into frames: an `iframe` has no `contentWindow`.
- WebGL, Web Audio, IndexedDB, service workers, shared workers and full screen.
- VP8 and HEVC video. `MediaSource` takes MP4 only.
- `crypto.subtle` has hashes, HMAC, AES-GCM (128 and 256 bits), PBKDF2, HKDF, Ed25519 and X25519, and no RSA or NIST P-curves.
- `backdrop-filter`.

The sandbox is new and nobody else has reviewed it, so do not use Vein for banking.
