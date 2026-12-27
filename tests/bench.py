#!/usr/bin/env python3
"""Interleaved multi-sample benchmark harness comparing Vein (`eval`/`run`/`html`/`shot`) vs Node.js.

Measures median & p95 latency (wall-clock & internal workload execution), throughput,
and kernel peak RSS memory (via wait4 ru_maxrss) across:
  1. CLI cold startup
  2. JS compute (Richards/DeltaBlue OOP, RayTrace FP64, Splay/GC allocation, Prime/Bitwise)
  3. JSON parse & stringify
  4. Buffer / Base64 / UTF-8 encoding & decoding
  5. Crypto (SHA-256, AES-256-GCM)
  6. Zlib (Gzip / Deflate / Inflate)
  7. SQLite (:memory: transactional inserts + indexed range/point queries)
  8. Browser DOM 5,000-node batch mutation + CSS layout + HTML dump + PNG shot

Usage:
  python3 tests/bench.py --node-only
  python3 tests/bench.py --vein target/ship/vein
  python3 tests/bench.py --vein target/ship/vein --samples 7 --warmup 2 --json logs/bench.json
"""

from __future__ import annotations

import argparse
import dataclasses
import http.server
import json
import math
import os
import pathlib
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from typing import Callable, Dict, List, Optional, Sequence, Tuple

ROOT_DIR = pathlib.Path(__file__).resolve().parent.parent


# ---------------------------------------------------------------------------
# Portable & Node-Runtime Benchmark JavaScript Workloads
# Each workload prints `BENCH_METRIC:<inner_ms>:<units>:<checksum>`
# ---------------------------------------------------------------------------

JS_NOOP = """console.log("BENCH_METRIC:0.001:1:ok");\n"""

JS_OOP_RICHARDS_DELTABLUE = r"""
(function () {
  "use strict";
  const t0 = performance.now();

  // Polymorphic OOP Task Scheduler + Bidirectional Constraint Graph (Richards + DeltaBlue style)
  class Packet {
    constructor(link, id, kind) {
      this.link = link;
      this.id = id;
      this.kind = kind;
      this.a1 = 0;
      this.a2 = [0, 0, 0, 0];
    }
    appendTo(head) {
      this.link = null;
      if (!head) return this;
      let cur = head;
      while (cur.link) cur = cur.link;
      cur.link = this;
      return head;
    }
  }

  class BaseTask {
    constructor(scheduler, id, priority, queue) {
      this.scheduler = scheduler;
      this.id = id;
      this.priority = priority;
      this.queue = queue;
    }
    run(_pkt) {
      return null;
    }
  }

  class WorkerTask extends BaseTask {
    constructor(s, id, prio, q) {
      super(s, id, prio, q);
      this.dest = 2;
      this.n = 0;
    }
    run(pkt) {
      if (!pkt) return this.scheduler.suspendCurrent();
      this.dest = this.dest === 2 ? 3 : 2;
      pkt.id = this.dest;
      pkt.a1 = 0;
      for (let i = 0; i < 4; i++) {
        this.n = (this.n + 1) & 31;
        pkt.a2[i] = this.n;
      }
      return this.scheduler.queue(pkt);
    }
  }

  class HandlerTask extends BaseTask {
    constructor(s, id, prio, q) {
      super(s, id, prio, q);
      this.workIn = null;
      this.devIn = null;
    }
    run(pkt) {
      if (pkt) {
        if (pkt.kind === 1) this.workIn = pkt.appendTo(this.workIn);
        else this.devIn = pkt.appendTo(this.devIn);
      }
      if (this.workIn) {
        const count = this.workIn.a1;
        if (count < 4) {
          if (this.devIn) {
            const dev = this.devIn;
            this.devIn = this.devIn.link;
            dev.a1 = this.workIn.a2[count];
            this.workIn.a1 = count + 1;
            return this.scheduler.queue(dev);
          }
        } else {
          const done = this.workIn;
          this.workIn = this.workIn.link;
          return this.scheduler.queue(done);
        }
      }
      return this.scheduler.suspendCurrent();
    }
  }

  class DeviceTask extends BaseTask {
    constructor(s, id, prio, q) {
      super(s, id, prio, q);
      this.pending = null;
    }
    run(pkt) {
      if (!pkt) {
        if (!this.pending) return this.scheduler.suspendCurrent();
        const v = this.pending;
        this.pending = null;
        return this.scheduler.queue(v);
      }
      this.pending = pkt;
      return this.scheduler.holdCurrent();
    }
  }

  class Tcb {
    constructor(link, id, prio, queue, task) {
      this.link = link;
      this.id = id;
      this.prio = prio;
      this.queue = queue;
      this.task = task;
      this.state = queue ? 1 : 2; // 1=runnable+pkt, 2=waiting, 4=held
    }
    run() {
      let pkt = null;
      if (this.state === 1) {
        pkt = this.queue;
        this.queue = pkt.link;
        this.state = this.queue ? 1 : 0;
      }
      return this.task.run(pkt);
    }
    addInput(pkt, oldTask) {
      if (!this.queue) {
        this.queue = pkt;
        if (this.state === 2) this.state = 1;
        if (this.prio > oldTask.prio) return this;
      } else {
        this.queue = pkt.appendTo(this.queue);
      }
      return oldTask;
    }
  }

  class Scheduler {
    constructor() {
      this.blocks = new Array(6).fill(null);
      this.list = null;
      this.current = null;
      this.queueCount = 0;
      this.holdCount = 0;
    }
    addTask(id, prio, queue, makeTask) {
      const task = makeTask(this, id, prio, queue);
      const tcb = new Tcb(this.list, id, prio, queue, task);
      this.list = tcb;
      this.blocks[id] = tcb;
    }
    suspendCurrent() {
      this.current.state = 2;
      return this.current;
    }
    holdCurrent() {
      this.holdCount++;
      this.current.state |= 4;
      return this.current.link;
    }
    release(id) {
      const t = this.blocks[id];
      t.state &= ~4;
      return t.prio > this.current.prio ? t : this.current;
    }
    queue(pkt) {
      const t = this.blocks[pkt.id];
      this.queueCount++;
      pkt.link = null;
      pkt.id = this.current.id;
      return t.addInput(pkt, this.current);
    }
    schedule(limit) {
      this.current = this.list;
      let steps = 0;
      while (this.current && steps < limit) {
        if ((this.current.state & 4) !== 0 || this.current.state === 2) {
          this.current = this.current.link;
        } else {
          steps++;
          this.current = this.current.run();
        }
      }
    }
  }

  // DeltaBlue-style linear scale/offset chain propagation
  class Variable {
    constructor(v) {
      this.value = v;
    }
  }
  class ScaleOffsetConstraint {
    constructor(src, dst, scale, offset) {
      this.src = src;
      this.dst = dst;
      this.scale = scale;
      this.offset = offset;
    }
    execute() {
      this.dst.value = this.src.value * this.scale + this.offset;
    }
  }

  let totalChecksum = 0;
  const ROUNDS = 45;
  for (let r = 0; r < ROUNDS; r++) {
    const sched = new Scheduler();
    let wkQ = new Packet(new Packet(null, 1, 1), 1, 1);
    sched.addTask(1, 1000, wkQ, (s, id, p, q) => new WorkerTask(s, id, p, q));
    let h1Q = new Packet(new Packet(new Packet(null, 4, 0), 4, 0), 4, 0);
    sched.addTask(2, 2000, h1Q, (s, id, p, q) => new HandlerTask(s, id, p, q));
    let h2Q = new Packet(new Packet(new Packet(null, 5, 0), 5, 0), 5, 0);
    sched.addTask(3, 3000, h2Q, (s, id, p, q) => new HandlerTask(s, id, p, q));
    sched.addTask(4, 4000, null, (s, id, p, q) => new DeviceTask(s, id, p, q));
    sched.addTask(5, 5000, null, (s, id, p, q) => new DeviceTask(s, id, p, q));
    for (let k = 0; k < 120; k++) {
      sched.schedule(80);
      sched.blocks[4].state &= ~4;
      sched.blocks[5].state &= ~4;
    }

    const vars = Array.from({ length: 64 }, (_, i) => new Variable(i + r));
    const constraints = [];
    for (let i = 0; i < 63; i++) {
      constraints.push(new ScaleOffsetConstraint(vars[i], vars[i + 1], 1.0001, (i & 3) - 1));
    }
    for (let step = 0; step < 50; step++) {
      vars[0].value = step + r;
      for (let i = 0; i < constraints.length; i++) constraints[i].execute();
    }
    totalChecksum += sched.queueCount + Math.round(vars[63].value);
  }

  const dt = performance.now() - t0;
  return `BENCH_METRIC:${dt.toFixed(3)}:${ROUNDS}:${totalChecksum}`;
})()
"""

JS_RAYTRACE_FLOAT = r"""
(function () {
  "use strict";
  const t0 = performance.now();

  const spheres = [
    { cx: 0.0, cy: -0.4, cz: 3.5, r: 0.9, cr: 0.9, cg: 0.2, cb: 0.2, refl: 0.45 },
    { cx: -1.3, cy: 0.3, cz: 4.2, r: 0.85, cr: 0.2, cg: 0.85, cb: 0.35, refl: 0.5 },
    { cx: 1.35, cy: 0.25, cz: 4.0, r: 0.8, cr: 0.25, cg: 0.45, cb: 0.95, refl: 0.55 },
    { cx: 0.0, cy: -1001.2, cz: 4.0, r: 1000.0, cr: 0.75, cg: 0.75, cb: 0.78, refl: 0.25 },
  ];
  const lx = -2.5, ly = 4.0, lz = -1.5;

  function trace(ox, oy, oz, dx, dy, dz, depth) {
    let bestT = 1e30;
    let hit = null;
    for (let i = 0; i < spheres.length; i++) {
      const s = spheres[i];
      const vx = ox - s.cx, vy = oy - s.cy, vz = oz - s.cz;
      const b = vx * dx + vy * dy + vz * dz;
      const c = vx * vx + vy * vy + vz * vz - s.r * s.r;
      const disc = b * b - c;
      if (disc > 0) {
        const sq = Math.sqrt(disc);
        let t = -b - sq;
        if (t <= 1e-4) t = -b + sq;
        if (t > 1e-4 && t < bestT) {
          bestT = t;
          hit = s;
        }
      }
    }
    if (!hit) return 0.15 + 0.25 * Math.max(0.0, dy);

    const px = ox + dx * bestT;
    const py = oy + dy * bestT;
    const pz = oz + dz * bestT;
    const invR = 1.0 / hit.r;
    const nx = (px - hit.cx) * invR;
    const ny = (py - hit.cy) * invR;
    const nz = (pz - hit.cz) * invR;

    let toLx = lx - px, toLy = ly - py, toLz = lz - pz;
    const lLen = 1.0 / Math.sqrt(toLx * toLx + toLy * toLy + toLz * toLz);
    toLx *= lLen; toLy *= lLen; toLz *= lLen;

    // Shadow check
    let inShadow = false;
    for (let i = 0; i < spheres.length; i++) {
      const s = spheres[i];
      const vx = px - s.cx, vy = py - s.cy, vz = pz - s.cz;
      const b = vx * toLx + vy * toLy + vz * toLz;
      const c = vx * vx + vy * vy + vz * vz - s.r * s.r;
      const disc = b * b - c;
      if (disc > 0 && -b - Math.sqrt(disc) > 1e-4) {
        inShadow = true;
        break;
      }
    }

    const diff = inShadow ? 0.1 : Math.max(0.1, nx * toLx + ny * toLy + nz * toLz);
    let lum = (hit.cr * 0.299 + hit.cg * 0.587 + hit.cb * 0.114) * diff;

    if (depth < 2 && hit.refl > 0) {
      const dot2 = 2.0 * (dx * nx + dy * ny + dz * nz);
      const rx = dx - dot2 * nx, ry = dy - dot2 * ny, rz = dz - dot2 * nz;
      lum = lum * (1.0 - hit.refl) + trace(px, py, pz, rx, ry, rz, depth + 1) * hit.refl;
    }
    return lum;
  }

  const W = 120, H = 120, FRAMES = 6;
  let accum = 0.0;
  for (let f = 0; f < FRAMES; f++) {
    spheres[0].cy = -0.4 + 0.05 * f;
    for (let y = 0; y < H; y++) {
      const sy = 1.0 - (2.0 * y) / H;
      for (let x = 0; x < W; x++) {
        const sx = (2.0 * x) / W - 1.0;
        const inv = 1.0 / Math.sqrt(sx * sx + sy * sy + 1.0);
        accum += trace(0.0, 0.0, 0.0, sx * inv, sy * inv, inv, 0);
      }
    }
  }

  const rays = W * H * FRAMES;
  const dt = performance.now() - t0;
  return `BENCH_METRIC:${dt.toFixed(3)}:${rays}:${Math.round(accum)}`;
})()
"""

JS_SPLAY_GC = r"""
(function () {
  "use strict";
  const t0 = performance.now();

  class SplayNode {
    constructor(key, value) {
      this.key = key;
      this.value = value;
      this.left = null;
      this.right = null;
    }
  }

  class SplayTree {
    constructor() {
      this.root = null;
    }
    splay(key) {
      if (!this.root) return;
      const dummy = new SplayNode(0, null);
      let left = dummy, right = dummy, current = this.root;
      for (;;) {
        if (key < current.key) {
          if (!current.left) break;
          if (key < current.left.key) {
            const tmp = current.left;
            current.left = tmp.right;
            tmp.right = current;
            current = tmp;
            if (!current.left) break;
          }
          right.left = current;
          right = current;
          current = current.left;
        } else if (key > current.key) {
          if (!current.right) break;
          if (key > current.right.key) {
            const tmp = current.right;
            current.right = tmp.left;
            tmp.left = current;
            current = tmp;
            if (!current.right) break;
          }
          left.right = current;
          left = current;
          current = current.right;
        } else {
          break;
        }
      }
      left.right = current.left;
      right.left = current.right;
      current.left = dummy.right;
      current.right = dummy.left;
      this.root = current;
    }
    insert(key, value) {
      if (!this.root) {
        this.root = new SplayNode(key, value);
        return;
      }
      this.splay(key);
      if (this.root.key === key) {
        this.root.value = value;
        return;
      }
      const node = new SplayNode(key, value);
      if (key < this.root.key) {
        node.left = this.root.left;
        node.right = this.root;
        this.root.left = null;
      } else {
        node.right = this.root.right;
        node.left = this.root;
        this.root.right = null;
      }
      this.root = node;
    }
    remove(key) {
      if (!this.root) return null;
      this.splay(key);
      if (this.root.key !== key) return null;
      const removed = this.root;
      if (!this.root.left) {
        this.root = this.root.right;
      } else {
        const right = this.root.right;
        this.root = this.root.left;
        this.splay(key);
        this.root.right = right;
      }
      return removed;
    }
  }

  function makePayload(seed) {
    return {
      tag: "node-" + (seed & 255),
      nums: [seed, seed ^ 0x5a5a, (seed * 31) | 0, (seed >>> 3) | 0],
      child: { a: seed & 15, b: (seed >> 4) & 15 },
    };
  }

  let rng = 0x12345678;
  const nextKey = () => {
    rng ^= rng << 13;
    rng ^= rng >>> 17;
    rng ^= rng << 5;
    return (rng >>> 0) % 16384;
  };

  const tree = new SplayTree();
  const INITIAL = 4000;
  const CHURN = 16000;
  for (let i = 0; i < INITIAL; i++) {
    const k = nextKey();
    tree.insert(k, makePayload(k));
  }
  let hits = 0;
  for (let i = 0; i < CHURN; i++) {
    const k = nextKey();
    const gone = tree.remove(k);
    if (gone) hits += gone.value.nums[0] & 7;
    tree.insert((k + 137) % 16384, makePayload(i));
  }

  const ops = INITIAL + CHURN;
  const dt = performance.now() - t0;
  return `BENCH_METRIC:${dt.toFixed(3)}:${ops}:${tree.root.key + hits}`;
})()
"""

JS_PRIME_BITWISE = r"""
(function () {
  "use strict";
  const t0 = performance.now();

  const LIMIT = 600000;
  const flags = new Uint8Array(LIMIT + 1);
  let primeCount = 0;
  const maxRoot = Math.sqrt(LIMIT) | 0;
  for (let p = 2; p <= maxRoot; p++) {
    if (flags[p] === 0) {
      for (let m = p * p; m <= LIMIT; m += p) flags[m] = 1;
    }
  }
  let crc = 0xffffffff | 0;
  for (let i = 2; i <= LIMIT; i++) {
    if (flags[i] === 0) {
      primeCount++;
      crc ^= i;
      for (let b = 0; b < 8; b++) {
        crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
      }
    }
  }

  let x = 0x9e3779b9 | 0;
  for (let i = 0; i < 2000000; i++) {
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    crc = (crc + Math.imul(x, 0x85ebca6b)) | 0;
  }

  const dt = performance.now() - t0;
  return `BENCH_METRIC:${dt.toFixed(3)}:2600000:${primeCount}:${crc >>> 0}`;
})()
"""

JS_JSON_PARSE_STRINGIFY = r"""
(function () {
  "use strict";
  const records = [];
  for (let i = 0; i < 1200; i++) {
    records.push({
      id: i,
      uuid: `550e8400-e29b-41d4-a716-${String(i).padStart(12, "0")}`,
      active: (i & 1) === 0,
      score: i * 1.61803398875,
      tags: ["browser", "jsc", "blood", `shard-${i & 15}`],
      metrics: { latencyMs: (i % 97) * 0.42, ok: true, retries: i % 3 },
      note: "Vein structured JSON benchmark payload — UTF-8 café 🚀",
    });
  }
  const doc = { version: 2, generatedBy: "vein-bench", count: records.length, records };
  const baselineJson = JSON.stringify(doc);
  const bytesPerRound = baselineJson.length * 2; // stringify + parse
  const ROUNDS = 18;

  const t0 = performance.now();
  let sum = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const encoded = JSON.stringify(doc);
    const decoded = JSON.parse(encoded);
    sum += decoded.records[(r * 53) % decoded.count].id + encoded.length;
  }
  const dt = performance.now() - t0;
  const mbProcessed = (bytesPerRound * ROUNDS) / (1024 * 1024);
  return `BENCH_METRIC:${dt.toFixed(3)}:${mbProcessed.toFixed(4)}:${sum}`;
})()
"""

JS_CODEC_NODE = r"""
"use strict";
const chunk = "Vein Blood SIMD Codec Benchmark — UTF-8 hé€😀 Base64! ".repeat(8500);
const ROUNDS = 18;
const t0 = performance.now();
let check = 0;
let totalBytes = 0;
for (let i = 0; i < ROUNDS; i++) {
  const utf8Buf = Buffer.from(chunk, "utf8");
  const b64 = utf8Buf.toString("base64");
  const decodedBuf = Buffer.from(b64, "base64");
  const restored = decodedBuf.toString("utf8");
  totalBytes += utf8Buf.byteLength * 2;
  check += restored.length + decodedBuf[i & 63];
}
const dt = performance.now() - t0;
console.log(`BENCH_METRIC:${dt.toFixed(3)}:${(totalBytes / (1024 * 1024)).toFixed(4)}:${check}`);
"""

JS_CODEC_WEB = r"""
(function () {
  "use strict";
  const chunk = "Vein Blood SIMD Codec Benchmark — UTF-8 hé€😀 Base64! ".repeat(8500);
  const enc = new TextEncoder();
  const dec = new TextDecoder();
  const ROUNDS = 18;
  const t0 = performance.now();
  let check = 0;
  let totalBytes = 0;
  for (let i = 0; i < ROUNDS; i++) {
    const utf8 = enc.encode(chunk);
    let bin = "";
    const step = 0x8000;
    for (let j = 0; j < utf8.length; j += step) {
      bin += String.fromCharCode.apply(null, utf8.subarray(j, j + step));
    }
    const b64 = btoa(bin);
    const rawBin = atob(b64);
    const outBytes = new Uint8Array(rawBin.length);
    for (let j = 0; j < rawBin.length; j++) outBytes[j] = rawBin.charCodeAt(j);
    const restored = dec.decode(outBytes);
    totalBytes += utf8.byteLength * 2;
    check += restored.length + outBytes[i & 63];
  }
  const dt = performance.now() - t0;
  return `BENCH_METRIC:${dt.toFixed(3)}:${(totalBytes / (1024 * 1024)).toFixed(4)}:${check}`;
})()
"""

JS_CRYPTO_SHA256_NODE = r"""
"use strict";
const crypto = require("node:crypto");
const payload = Buffer.alloc(1024 * 1024);
for (let i = 0; i < payload.length; i++) payload[i] = (i * 131 + 17) & 0xff;
const ROUNDS = 48;
const t0 = performance.now();
let acc = 0;
for (let r = 0; r < ROUNDS; r++) {
  payload[0] = r & 0xff;
  const digest = crypto.createHash("sha256").update(payload).digest();
  acc ^= digest[0] | (digest[1] << 8);
}
const dt = performance.now() - t0;
const mb = (payload.length * ROUNDS) / (1024 * 1024);
console.log(`BENCH_METRIC:${dt.toFixed(3)}:${mb.toFixed(4)}:${acc}`);
"""

JS_CRYPTO_SHA256_WEB = r"""
(async function () {
  const payload = new Uint8Array(1024 * 1024);
  for (let i = 0; i < payload.length; i++) payload[i] = (i * 131 + 17) & 0xff;
  const ROUNDS = 48;
  const t0 = performance.now();
  let acc = 0;
  for (let r = 0; r < ROUNDS; r++) {
    payload[0] = r & 0xff;
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", payload));
    acc ^= digest[0] | (digest[1] << 8);
  }
  const dt = performance.now() - t0;
  const mb = (payload.length * ROUNDS) / (1024 * 1024);
  return `BENCH_METRIC:${dt.toFixed(3)}:${mb.toFixed(4)}:${acc}`;
})()
"""

JS_CRYPTO_AES_GCM_NODE = r"""
"use strict";
const crypto = require("node:crypto");
const key = Buffer.alloc(32, 0x42);
const iv = Buffer.alloc(12, 0x07);
const aad = Buffer.from("vein-bench-aad-header", "utf8");
const plain = Buffer.alloc(512 * 1024);
for (let i = 0; i < plain.length; i++) plain[i] = (i * 73 + 9) & 0xff;
const ROUNDS = 24;

const t0 = performance.now();
let check = 0;
for (let r = 0; r < ROUNDS; r++) {
  iv[11] = r & 0xff;
  const cipher = crypto.createCipheriv("aes-256-gcm", key, iv);
  cipher.setAAD(aad);
  const ct = Buffer.concat([cipher.update(plain), cipher.final()]);
  const tag = cipher.getAuthTag();

  const decipher = crypto.createDecipheriv("aes-256-gcm", key, iv);
  decipher.setAAD(aad);
  decipher.setAuthTag(tag);
  const pt = Buffer.concat([decipher.update(ct), decipher.final()]);
  check += pt[0] + pt[pt.length - 1];
}
const dt = performance.now() - t0;
const mb = (plain.length * 2 * ROUNDS) / (1024 * 1024);
console.log(`BENCH_METRIC:${dt.toFixed(3)}:${mb.toFixed(4)}:${check}`);
"""

JS_CRYPTO_AES_GCM_WEB = r"""
(async function () {
  const rawKey = new Uint8Array(32).fill(0x42);
  const iv = new Uint8Array(12).fill(0x07);
  const aad = new TextEncoder().encode("vein-bench-aad-header");
  const plain = new Uint8Array(512 * 1024);
  for (let i = 0; i < plain.length; i++) plain[i] = (i * 73 + 9) & 0xff;
  const key = await crypto.subtle.importKey("raw", rawKey, "AES-GCM", false, ["encrypt", "decrypt"]);
  const ROUNDS = 24;

  const t0 = performance.now();
  let check = 0;
  for (let r = 0; r < ROUNDS; r++) {
    iv[11] = r & 0xff;
    const ct = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: aad }, key, plain);
    const pt = new Uint8Array(
      await crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData: aad }, key, ct)
    );
    check += pt[0] + pt[pt.length - 1];
  }
  const dt = performance.now() - t0;
  const mb = (plain.length * 2 * ROUNDS) / (1024 * 1024);
  return `BENCH_METRIC:${dt.toFixed(3)}:${mb.toFixed(4)}:${check}`;
})()
"""

JS_ZLIB_NODE = r"""
"use strict";
const zlib = require("node:zlib");
const lines = [];
for (let i = 0; i < 4000; i++) {
  lines.push(`<div class="row item-${i & 31}" data-id="${i}"><span>Vein Zlib Gzip/Inflate payload ${i * 17}</span></div>`);
}
const corpus = Buffer.from(lines.join("\n"), "utf8");
const ROUNDS = 8;

const t0 = performance.now();
let check = 0;
for (let r = 0; r < ROUNDS; r++) {
  const gz = zlib.gzipSync(corpus);
  const ungz = zlib.gunzipSync(gz);
  const def = zlib.deflateSync(corpus);
  const inf = zlib.inflateSync(def);
  check += ungz.length + inf.length + gz[0];
}
const dt = performance.now() - t0;
const mb = (corpus.length * 2 * ROUNDS) / (1024 * 1024);
console.log(`BENCH_METRIC:${dt.toFixed(3)}:${mb.toFixed(4)}:${check}`);
"""

JS_SQLITE_NODE = r"""
"use strict";
const { DatabaseSync } = require("node:sqlite");

const t0 = performance.now();
const db = new DatabaseSync(":memory:");
db.exec(`
  CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    bucket TEXT NOT NULL,
    score REAL NOT NULL,
    payload TEXT NOT NULL
  );
  CREATE INDEX idx_events_bucket_score ON events(bucket, score);
`);

const insertStmt = db.prepare("INSERT INTO events (id, bucket, score, payload) VALUES (?, ?, ?, ?)");
const ROWS = 5000;
const QUERIES = 1500;

db.exec("BEGIN");
for (let i = 1; i <= ROWS; i++) {
  insertStmt.run(i, "b-" + (i & 15), (i * 1.25) % 500, "event-payload-" + i);
}
db.exec("COMMIT");

const pointStmt = db.prepare("SELECT score, payload FROM events WHERE id = ?");
const rangeStmt = db.prepare("SELECT COUNT(*) AS cnt, SUM(score) AS total FROM events WHERE bucket = ? AND score >= ?");

let check = 0;
for (let q = 0; q < QUERIES; q++) {
  const id = ((q * 37) % ROWS) + 1;
  const row = pointStmt.get(id);
  check += Math.round(row.score);
  if ((q & 3) === 0) {
    const agg = rangeStmt.get("b-" + (q & 15), (q * 7) % 250);
    check += Number(agg.cnt);
  }
}
db.close();
const dt = performance.now() - t0;
const totalOps = ROWS + QUERIES;
console.log(`BENCH_METRIC:${dt.toFixed(3)}:${totalOps}:${check}`);
"""

DOM_5K_HTML_PAGE = r"""<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<title>Vein 5,000-Node Batch DOM + Layout Benchmark</title>
<style>
  body { margin: 0; font-family: sans-serif; background: #0f172a; color: #e2e8f0; }
  #grid { display: flex; flex-wrap: wrap; gap: 4px; padding: 8px; width: 1160px; }
  .card {
    box-sizing: border-box;
    width: 110px;
    height: 26px;
    padding: 3px 6px;
    border: 1px solid #334155;
    background: #1e293b;
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 11px;
  }
  .card.hot { background: #1d4ed8; border-color: #60a5fa; color: #ffffff; }
  .badge { font-weight: bold; color: #38bdf8; }
</style>
</head>
<body>
<div id="grid"></div>
<pre id="bench-out"></pre>
<script>
"use strict";
window.__runDom5k = function () {
  const t0 = performance.now();
  const grid = document.getElementById("grid");
  grid.replaceChildren();

  // Create 5,000 DOM nodes (1,250 .card * 4 nodes each: div.card + span.lbl + text + span.badge + text = 6,250 nodes!)
  const CARDS = 1250; // 1,250 * (div + 2 spans + 2 text nodes) = 6,250 DOM nodes (>= 5,000 nodes)
  const frag = document.createDocumentFragment();
  for (let i = 0; i < CARDS; i++) {
    const card = document.createElement("div");
    card.className = (i & 7) === 0 ? "card hot" : "card";
    card.dataset.idx = String(i);

    const lbl = document.createElement("span");
    lbl.textContent = "N" + i;
    const badge = document.createElement("span");
    badge.className = "badge";
    badge.textContent = String((i * 17) & 99);

    card.appendChild(lbl);
    card.appendChild(badge);
    frag.appendChild(card);
  }
  grid.appendChild(frag);

  // Batch mutate classes, text nodes, swap siblings, and query selectors
  const children = grid.children;
  for (let i = 0; i < CARDS; i += 5) {
    const c = children[i];
    c.classList.toggle("hot");
    c.lastChild.firstChild.data = "99";
  }
  for (let i = 10; i < 200; i += 20) {
    const a = children[i];
    const b = children[CARDS - 1 - i];
    grid.insertBefore(a, b);
  }
  const hotCount = grid.querySelectorAll("div.card.hot > span.badge").length;

  // Force CSS cascade + layout box calculation
  const rect = grid.lastElementChild.getBoundingClientRect();
  const totalNodes = 1 + CARDS * 5;
  const dt = performance.now() - t0;
  const metric = `BENCH_METRIC:${dt.toFixed(3)}:${totalNodes}:${hotCount}:${Math.round(rect.width + rect.height)}`;
  document.getElementById("bench-out").textContent = metric;
  return metric;
};
window.__initialMetric = window.__runDom5k();
</script>
</body>
</html>
"""


# ---------------------------------------------------------------------------
# Process Runner with Kernel wait4 Peak RSS & Statistical Aggregation
# ---------------------------------------------------------------------------

@dataclasses.dataclass
class Sample:
    wall_ms: float
    inner_ms: float
    units: float
    rss_mb: float


@dataclasses.dataclass
class TargetStats:
    target: str
    unit_name: str
    samples: List[Sample]

    @property
    def wall_median(self) -> float:
        return percentile([s.wall_ms for s in self.samples], 50.0)

    @property
    def wall_p95(self) -> float:
        return percentile([s.wall_ms for s in self.samples], 95.0)

    @property
    def inner_median(self) -> float:
        return percentile([s.inner_ms for s in self.samples], 50.0)

    @property
    def inner_p95(self) -> float:
        return percentile([s.inner_ms for s in self.samples], 95.0)

    @property
    def rss_median(self) -> float:
        return percentile([s.rss_mb for s in self.samples], 50.0)

    @property
    def throughput_median(self) -> float:
        # Use inner workload latency when > 0.05ms, else wall latency (e.g. cold CLI startup / shot)
        rates = []
        for s in self.samples:
            denom_s = (s.inner_ms if s.inner_ms >= 0.05 else s.wall_ms) / 1000.0
            if denom_s > 0:
                rates.append(s.units / denom_s)
        return percentile(rates, 50.0) if rates else 0.0


def percentile(values: Sequence[float], pct: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    if len(ordered) == 1:
        return ordered[0]
    pos = (pct / 100.0) * (len(ordered) - 1)
    lo = int(math.floor(pos))
    hi = int(math.ceil(pos))
    if lo == hi:
        return ordered[lo]
    frac = pos - lo
    return ordered[lo] * (1.0 - frac) + ordered[hi] * frac


def run_process_wait4(cmd: Sequence[str], timeout: float = 30.0) -> Tuple[int, float, float, str, str]:
    """Spawns `cmd`, drains pipes concurrently, and reaps via `os.wait4` for exact peak RSS."""
    t0 = time.perf_counter()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    err_chunks: List[bytes] = []

    def drain_stderr() -> None:
        assert proc.stderr is not None
        err_chunks.append(proc.stderr.read())

    err_thread = threading.Thread(target=drain_stderr, daemon=True)
    err_thread.start()

    timed_out = [False]

    def on_timeout() -> None:
        timed_out[0] = True
        try:
            proc.kill()
        except OSError:
            pass

    timer = threading.Timer(timeout, on_timeout)
    timer.start()
    try:
        assert proc.stdout is not None
        out_bytes = proc.stdout.read()
        err_thread.join(timeout=2.0)
        _, status, rusage = os.wait4(proc.pid, 0)
        wall_ms = (time.perf_counter() - t0) * 1000.0
        code = os.waitstatus_to_exitcode(status)
        proc.returncode = code
    finally:
        timer.cancel()
        if proc.stdout:
            proc.stdout.close()
        if proc.stderr:
            proc.stderr.close()

    if timed_out[0]:
        raise TimeoutError(f"Command timed out after {timeout}s: {' '.join(cmd)}")

    rss_divisor = 1024.0 * 1024.0 if sys.platform == "darwin" else 1024.0
    rss_mb = rusage.ru_maxrss / rss_divisor
    stdout_text = out_bytes.decode("utf-8", "replace")
    stderr_text = b"".join(err_chunks).decode("utf-8", "replace")
    return code, wall_ms, rss_mb, stdout_text, stderr_text


def parse_metric(text: str, default_wall_ms: float, default_units: float) -> Tuple[float, float]:
    m = None
    for match in (line for line in text.splitlines() if "BENCH_METRIC:" in line):
        idx = match.find("BENCH_METRIC:")
        parts = match[idx + len("BENCH_METRIC:"):].strip().split(":")
        if len(parts) >= 2:
            try:
                m = (float(parts[0]), float(parts[1]))
            except ValueError:
                pass
    return m if m is not None else (default_wall_ms, default_units)


# ---------------------------------------------------------------------------
# Ephemeral HTTP Server for Browser / Eval Benchmarks
# ---------------------------------------------------------------------------

class BenchHttpServer(http.server.ThreadingHTTPServer):
    request_queue_size = 128
    allow_reuse_address = True

    def handle_error(self, *args) -> None:
        pass


def start_bench_server() -> Tuple[BenchHttpServer, str]:
    blank_bytes = b"<!DOCTYPE html><meta charset=utf-8><p>bench</p>"
    dom5k_bytes = DOM_5K_HTML_PAGE.encode("utf-8")

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args) -> None:
            pass

        def do_GET(self) -> None:
            body = dom5k_bytes if self.path.startswith("/dom5k") else blank_bytes
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    srv = BenchHttpServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv, f"http://127.0.0.1:{srv.server_port}"


# ---------------------------------------------------------------------------
# Benchmark Suite Definitions & Interleaved Runner
# ---------------------------------------------------------------------------

@dataclasses.dataclass
class TargetRunner:
    name: str
    invoke: Callable[[], Sample]


@dataclasses.dataclass
class BenchmarkDef:
    name: str
    category: str
    unit_label: str
    use_wall_primary: bool
    targets: List[TargetRunner]


def build_suite(
    tmp_dir: pathlib.Path,
    base_url: str,
    node_bin: Optional[str],
    vein_bin: Optional[str],
) -> Tuple[List[BenchmarkDef], List[str]]:
    skipped: List[str] = []
    suite: List[BenchmarkDef] = []

    def write_script(filename: str, body: str) -> str:
        p = tmp_dir / filename
        p.write_text(body, encoding="utf-8")
        return str(p)

    def make_cli_runner(label: str, cmd: List[str], default_units: float = 1.0, use_wall: bool = False) -> TargetRunner:
        def _run() -> Sample:
            code, wall_ms, rss_mb, out, err = run_process_wait4(cmd)
            if code != 0:
                raise RuntimeError(f"[{label}] exited {code}: {(err or out).strip()[:300]}")
            inner_ms, units = parse_metric(out, wall_ms, default_units)
            if use_wall:
                inner_ms = wall_ms
            return Sample(wall_ms=wall_ms, inner_ms=inner_ms, units=units, rss_mb=rss_mb)
        return TargetRunner(label, _run)

    # 1. Cold CLI Startup
    noop_file = write_script("noop.js", JS_NOOP)
    startup_targets: List[TargetRunner] = []
    if node_bin:
        startup_targets.append(make_cli_runner("node", [node_bin, "--no-warnings", noop_file], 1.0, use_wall=True))
    if vein_bin:
        startup_targets.append(make_cli_runner("vein-run", [vein_bin, "run", noop_file], 1.0, use_wall=True))
        startup_targets.append(
            make_cli_runner("vein-eval", [vein_bin, "eval", "data:text/html,", '"BENCH_METRIC:0:1:ok"', "--quiet"], 1.0, use_wall=True)
        )
    suite.append(BenchmarkDef("startup/cli_cold", "CLI Startup", "spawns/s", True, startup_targets))

    # 2. Pure JS Compute + 3. JSON Parse/Stringify (portable across node, vein run, and vein eval!)
    portable_workloads = [
        ("js/oop_richards_deltablue", "JS Compute", "rounds/s", "oop.js", JS_OOP_RICHARDS_DELTABLUE),
        ("js/raytrace_float", "JS Compute", "rays/s", "raytrace.js", JS_RAYTRACE_FLOAT),
        ("js/splay_gc", "JS Compute", "ops/s", "splay.js", JS_SPLAY_GC),
        ("js/prime_bitwise", "JS Compute", "ops/s", "prime.js", JS_PRIME_BITWISE),
        ("json/parse_stringify", "JSON", "MB/s", "json_bench.js", JS_JSON_PARSE_STRINGIFY),
    ]
    for bname, cat, unit, fname, expr_code in portable_workloads:
        cli_file = write_script(fname, f"console.log({expr_code.strip()});\n")
        targets: List[TargetRunner] = []
        if node_bin:
            targets.append(make_cli_runner("node", [node_bin, "--no-warnings", cli_file]))
        if vein_bin:
            targets.append(make_cli_runner("vein-run", [vein_bin, "run", cli_file]))
            targets.append(make_cli_runner("vein-eval", [vein_bin, "eval", f"{base_url}/blank", expr_code, "--quiet"]))
        suite.append(BenchmarkDef(bname, cat, unit, False, targets))

    # 4. Buffer / Base64 / UTF-8
    codec_file = write_script("codec_node.js", JS_CODEC_NODE)
    codec_targets: List[TargetRunner] = []
    if node_bin:
        codec_targets.append(make_cli_runner("node", [node_bin, "--no-warnings", codec_file]))
    if vein_bin:
        codec_targets.append(make_cli_runner("vein-run", [vein_bin, "run", codec_file]))
        codec_targets.append(make_cli_runner("vein-eval", [vein_bin, "eval", f"{base_url}/blank", JS_CODEC_WEB, "--quiet"]))
    suite.append(BenchmarkDef("codec/buffer_base64_utf8", "Buffer/UTF8", "MB/s", False, codec_targets))

    # 5. Crypto: SHA-256 & AES-256-GCM
    sha_file = write_script("sha256_node.js", JS_CRYPTO_SHA256_NODE)
    sha_targets: List[TargetRunner] = []
    if node_bin:
        sha_targets.append(make_cli_runner("node", [node_bin, "--no-warnings", sha_file]))
    if vein_bin:
        sha_targets.append(make_cli_runner("vein-run", [vein_bin, "run", sha_file]))
        sha_targets.append(make_cli_runner("vein-eval", [vein_bin, "eval", f"{base_url}/blank", JS_CRYPTO_SHA256_WEB, "--quiet"]))
    suite.append(BenchmarkDef("crypto/sha256", "Crypto", "MB/s", False, sha_targets))

    aes_file = write_script("aes_gcm_node.js", JS_CRYPTO_AES_GCM_NODE)
    aes_targets: List[TargetRunner] = []
    if node_bin:
        aes_targets.append(make_cli_runner("node", [node_bin, "--no-warnings", aes_file]))
    if vein_bin:
        aes_targets.append(make_cli_runner("vein-run", [vein_bin, "run", aes_file]))
        aes_targets.append(make_cli_runner("vein-eval", [vein_bin, "eval", f"{base_url}/blank", JS_CRYPTO_AES_GCM_WEB, "--quiet"]))
    suite.append(BenchmarkDef("crypto/aes_256_gcm", "Crypto", "MB/s", False, aes_targets))

    # 6. Zlib (Gzip / Inflate)
    zlib_file = write_script("zlib_node.js", JS_ZLIB_NODE)
    zlib_targets: List[TargetRunner] = []
    if node_bin:
        zlib_targets.append(make_cli_runner("node", [node_bin, "--no-warnings", zlib_file]))
    if vein_bin:
        zlib_targets.append(make_cli_runner("vein-run", [vein_bin, "run", zlib_file]))
    suite.append(BenchmarkDef("zlib/gzip_inflate", "Zlib", "MB/s", False, zlib_targets))

    # 7. SQLite (:memory: transactional inserts + indexed queries)
    sqlite_file = write_script("sqlite_node.js", JS_SQLITE_NODE)
    sqlite_targets: List[TargetRunner] = []
    if node_bin:
        sqlite_targets.append(make_cli_runner("node", [node_bin, "--no-warnings", sqlite_file]))
    if vein_bin:
        sqlite_targets.append(make_cli_runner("vein-run", [vein_bin, "run", sqlite_file]))
    suite.append(BenchmarkDef("sqlite/memory_tx_query", "SQLite", "ops/s", False, sqlite_targets))

    # 8. Browser DOM 5,000-node batch mutation + layout + HTML dump + PNG shot
    if vein_bin:
        chrome_bin = shutil.which("google-chrome") or shutil.which("chromium") or shutil.which("chromium-browser")
        shot_png = str(tmp_dir / "dom5k_shot.png")
        chrome_png = str(tmp_dir / "dom5k_chrome.png")
        suite.append(
            BenchmarkDef(
                "browser/dom_5k_eval_layout",
                "Browser DOM",
                "nodes/s",
                False,
                [make_cli_runner("vein-eval", [vein_bin, "eval", f"{base_url}/dom5k", "window.__runDom5k()", "--quiet"], 6251.0)],
            )
        )

        html_targets: List[TargetRunner] = []
        if chrome_bin:
            html_targets.append(
                make_cli_runner(
                    "chrome",
                    [chrome_bin, "--headless", "--no-sandbox", "--disable-gpu", "--dump-dom", f"{base_url}/dom5k"],
                    6251.0,
                    use_wall=True,
                )
            )
        html_targets.append(make_cli_runner("vein-html", [vein_bin, "html", f"{base_url}/dom5k", "--quiet"], 6251.0, use_wall=True))
        suite.append(
            BenchmarkDef(
                "browser/dom_5k_html_dump",
                "Browser DOM",
                "nodes/s",
                True,
                html_targets,
            )
        )

        shot_targets: List[TargetRunner] = []
        if chrome_bin:
            def _run_chrome_shot() -> Sample:
                if os.path.exists(chrome_png):
                    os.unlink(chrome_png)
                code, wall_ms, rss_mb, out, err = run_process_wait4(
                    [chrome_bin, "--headless", "--no-sandbox", "--disable-gpu", "--window-size=1200,800", f"--screenshot={chrome_png}", f"{base_url}/dom5k"]
                )
                if code != 0 or not os.path.exists(chrome_png) or os.path.getsize(chrome_png) < 64:
                    raise RuntimeError(f"[chrome-shot] failed ({code}): {(err or out).strip()[:300]}")
                return Sample(wall_ms=wall_ms, inner_ms=wall_ms, units=6251.0, rss_mb=rss_mb)

            shot_targets.append(TargetRunner("chrome", _run_chrome_shot))

        def _run_shot() -> Sample:
            if os.path.exists(shot_png):
                os.unlink(shot_png)
            code, wall_ms, rss_mb, out, err = run_process_wait4([vein_bin, "shot", f"{base_url}/dom5k", shot_png, "--quiet"])
            if code != 0 or not os.path.exists(shot_png) or os.path.getsize(shot_png) < 64:
                raise RuntimeError(f"[vein-shot] failed ({code}): {(err or out).strip()[:300]}")
            return Sample(wall_ms=wall_ms, inner_ms=wall_ms, units=6251.0, rss_mb=rss_mb)

        shot_targets.append(TargetRunner("vein-shot", _run_shot))
        suite.append(
            BenchmarkDef(
                "browser/dom_5k_png_shot",
                "Browser DOM",
                "nodes/s",
                True,
                shot_targets,
            )
        )
    else:
        skipped.extend([
            "browser/dom_5k_eval_layout (requires --vein; skipped in --node-only mode)",
            "browser/dom_5k_html_dump   (requires --vein; skipped in --node-only mode)",
            "browser/dom_5k_png_shot    (requires --vein; skipped in --node-only mode)",
        ])

    return suite, skipped


def run_interleaved_benchmark(bdef: BenchmarkDef, warmup: int, samples: int) -> List[TargetStats]:
    """Executes warmup rounds followed by interleaved measurement rounds rotating target order."""
    n_targets = len(bdef.targets)
    if n_targets == 0:
        return []

    collected: Dict[str, List[Sample]] = {t.name: [] for t in bdef.targets}
    total_rounds = warmup + samples
    for r in range(total_rounds):
        # Rotate target execution order every round to eliminate temporal/thermal drift bias
        shift = r % n_targets
        rotated = bdef.targets[shift:] + bdef.targets[:shift]
        for t in rotated:
            s = t.invoke()
            if r >= warmup:
                collected[t.name].append(s)

    return [TargetStats(t.name, bdef.unit_label, collected[t.name]) for t in bdef.targets]


def format_rate(val: float, unit: str) -> str:
    if val >= 1_000_000:
        return f"{val / 1_000_000:7.2f} M {unit}"
    if val >= 10_000:
        return f"{val / 1_000:7.2f} k {unit}"
    return f"{val:9.2f} {unit}"


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Interleaved multi-sample Vein vs Node.js benchmark harness.")
    parser.add_argument("--node-only", action="store_true", help="Benchmark system `node` only (skip Vein targets)")
    parser.add_argument("--vein", metavar="PATH", help="Path to `vein` executable")
    parser.add_argument("--node", metavar="PATH", default="node", help="Path to `node` executable (default: node)")
    parser.add_argument("--samples", type=int, default=5, help="Measured interleaved samples per target (default: 5)")
    parser.add_argument("--warmup", type=int, default=1, help="Warmup rounds per target before sampling (default: 1)")
    parser.add_argument("--filter", metavar="SUBSTR", help="Run only benchmarks matching substring")
    parser.add_argument("--json", metavar="FILE", help="Write structured JSON benchmark report to FILE")
    args = parser.parse_args(argv)

    if args.samples < 1:
        parser.error("--samples must be >= 1")

    node_bin: Optional[str] = shutil.which(args.node) if not os.path.sep in args.node else os.path.abspath(args.node)
    if not node_bin or not os.path.exists(node_bin):
        sys.exit(f"Node executable not found: {args.node}")

    vein_bin: Optional[str] = None
    if not args.node_only:
        if args.vein:
            vein_bin = os.path.abspath(args.vein)
            if not os.path.exists(vein_bin):
                sys.exit(f"Vein executable not found: {vein_bin}")
        else:
            for candidate in (ROOT_DIR / "target/ship/vein", ROOT_DIR / "target/release/vein"):
                if candidate.exists():
                    vein_bin = str(candidate)
                    break
            if not vein_bin:
                sys.exit("Vein binary not built yet (pass --node-only or --vein PATH_TO_VEIN).")

    node_ver = subprocess.run([node_bin, "--version"], capture_output=True, text=True).stdout.strip()
    print("======================================================================================================")
    print(f" Vein Interleaved Multi-Sample Benchmark Suite  (samples={args.samples}, warmup={args.warmup})")
    print(f" Node: {node_bin} ({node_ver})" + (f"  |  Vein: {vein_bin}" if vein_bin else "  |  Mode: --node-only"))
    print("======================================================================================================")
    print(
        f"{'Benchmark':<30} {'Target':<11} {'Work Med':>10} {'Work p95':>10} "
        f"{'Wall Med':>10} {'Wall p95':>10} {'Throughput':>18} {'Peak RSS':>10} {'vs Node':>9}"
    )
    print("-" * 124)

    srv, base_url = start_bench_server()
    report_json = {
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "samples": args.samples,
        "warmup": args.warmup,
        "node": {"path": node_bin, "version": node_ver},
        "vein": vein_bin,
        "benchmarks": [],
        "skipped": [],
    }

    failures = 0
    try:
        with tempfile.TemporaryDirectory(prefix="vein_bench_") as tmp:
            suite, skipped = build_suite(pathlib.Path(tmp), base_url, node_bin, vein_bin)
            report_json["skipped"] = skipped

            for bdef in suite:
                if args.filter and args.filter not in bdef.name:
                    continue
                try:
                    stats_list = run_interleaved_benchmark(bdef, args.warmup, args.samples)
                except Exception as exc:
                    failures += 1
                    print(f"{bdef.name:<30} [ERROR] {exc}")
                    continue

                base_stat = next((s for s in stats_list if s.target in ("node", "chrome")), None)
                base_name = base_stat.target if base_stat else None
                base_ref_ms = (
                    (base_stat.wall_median if bdef.use_wall_primary else base_stat.inner_median)
                    if base_stat
                    else None
                )

                bench_entry = {"name": bdef.name, "category": bdef.category, "unit": bdef.unit_label, "targets": []}
                for st in stats_list:
                    cur_ms = st.wall_median if bdef.use_wall_primary else st.inner_median
                    ratio_str = "   1.00x" if (base_name and st.target == base_name) else "     n/a"
                    speedup = None
                    if base_ref_ms and base_ref_ms > 0 and st.target != base_name and cur_ms > 0:
                        speedup = base_ref_ms / cur_ms
                        ratio_str = f"{speedup:7.2f}x"

                    print(
                        f"{bdef.name:<30} {st.target:<11} "
                        f"{st.inner_median:7.2f} ms {st.inner_p95:7.2f} ms "
                        f"{st.wall_median:7.2f} ms {st.wall_p95:7.2f} ms "
                        f"{format_rate(st.throughput_median, st.unit_name):>18} "
                        f"{st.rss_median:6.1f} MB "
                        f"{ratio_str:>9}"
                    )
                    bench_entry["targets"].append({
                        "target": st.target,
                        "work_median_ms": round(st.inner_median, 3),
                        "work_p95_ms": round(st.inner_p95, 3),
                        "wall_median_ms": round(st.wall_median, 3),
                        "wall_p95_ms": round(st.wall_p95, 3),
                        "throughput_median": round(st.throughput_median, 2),
                        "rss_median_mb": round(st.rss_median, 2),
                        "speedup_vs_baseline": round(speedup, 3) if speedup is not None else (1.0 if (base_name and st.target == base_name) else None),
                    })
                report_json["benchmarks"].append(bench_entry)

            if skipped and not args.filter:
                print("-" * 124)
                for msg in skipped:
                    print(f"  [SKIP] {msg}")
    finally:
        srv.shutdown()
        srv.server_close()

    if args.json:
        out_path = pathlib.Path(args.json)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(report_json, indent=2) + "\n", encoding="utf-8")
        print(f"\nSaved JSON benchmark results to {out_path}")

    print("======================================================================================================")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
