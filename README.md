# Vein

A small, fast browser engine.

- **JavaScript** is JavaScriptCore. macOS has it already, so nothing ships with the app.
- **The DOM** is written in JavaScript (`src/dom.js`), so page code and DOM code are compiled together. The native side gets one batch of changes per frame.
- **Styles, layout and text** come from [Blitz](https://github.com/DioxusLabs/blitz), which uses Servo's CSS engine.
- **Node programs** are handed to Bun, or else Node. Vein has no Node API of its own.

```
vein [URL]             open a browser window
vein shot URL [FILE]   draw the page to a PNG
vein html URL          print the page after its scripts have run
vein eval URL CODE     run JavaScript in the page
vein run FILE [ARGS]   run a Node program
```

On a Mac, open `Install Vein.command`. On Linux, install `libjavascriptcoregtk-6.0-dev` and run `cargo build --profile ship`.
`tests/run.sh` checks the engine.

In the window: ⌘T new tab, ⌘W close tab, ⌘L address, ⌘R reload, ⌘[ back, ⌘] forward, ⌥⌘I or F12 console.

## How it is built

- The browser process owns the window, the network, the disk, the cookies and the speakers. Every page runs in a process of its own (`src/child.rs`) that has no access to any of them and can only ask (`src/wire.rs`, `src/broker.rs`).
- The page process is locked down before any page code runs (`src/sandbox.rs`): Landlock and seccomp on Linux, a sandbox profile on macOS. If that fails, no page opens.
- Workers are threads with a JavaScript heap of their own (`src/worker.rs`). Video and audio are decoded in the page process (`src/media.rs`), and only sound samples go to the browser process.
- When nobody does anything for 20 seconds, the process that waits for the next page ends. A tab that was hidden for 5 minutes goes to sleep: its process ends, and the page is loaded again at the same place when you open it. Tabs you typed in, tabs with sound and tabs with an open WebSocket stay awake.
- `blood/` is written in [Blood](https://github.com/anomalyco/blood): the loops that touch every pixel of the window, of videos and of canvases. `build.rs` builds it with the `blood` command, so that has to be installed.
- `vendor/` holds seven libraries with changes that are marked "for Vein", and a header that the published `rav1d` lacks.

## Checks

- `tests/run.sh` checks the engine in a few seconds. `cargo test --release` checks the sandbox, the module reader and the media readers.
- `Check Vein.command` measures memory, tests the sandbox on this Mac and opens a few sites. The results go into `logs`.
- `tests/wpt.py WPT_FOLDER TEST_FOLDER...` runs the official web platform tests from a checkout of [wpt](https://github.com/web-platform-tests/wpt).

## Not there yet

- Scripts cannot reach into frames: an `iframe` has no `contentWindow`.
- WebGL, Web Audio, IndexedDB, service workers, shared workers and full screen.
- VP8 and HEVC video. `MediaSource` takes MP4 only.
- `crypto.subtle` has hashes, HMAC, AES-GCM (128 and 256 bits), PBKDF2 and HKDF, and no RSA or elliptic curves.
- `backdrop-filter`.

The sandbox is new and nobody else has reviewed it, so do not use Vein for banking.
