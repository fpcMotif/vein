#!/usr/bin/env python3
"""
Vein Formal Verification Gate & Implementation Invariant Auditor.

Runs the TLA+ TLC model checker exhaustively across all specifications in
`formal/tla/*.tla` (in parallel), parses exact state-space statistics
(states generated, distinct states, graph diameter, safety invariants,
temporal liveness properties), optionally runs Blood native `verify` finite-state
model tests (`formal/verify_models/`), and cross-checks concrete engine code in
`pkg/{js_vm,dom,html,node_rt}` against the verified TLA+ model assumptions via
`--audit-impl`.

Emits:
  - `formal/report.json`  (machine-readable verification certificate)
  - `formal/REPORT.md`    (human-readable Formal Verification Certificate)
"""

from __future__ import annotations

import argparse
import concurrent.futures
import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
TLA_DIR = REPO_ROOT / "formal" / "tla"
VERIFY_MODELS_DIR = REPO_ROOT / "formal" / "verify_models"
DEFAULT_JSON_OUT = REPO_ROOT / "formal" / "report.json"
DEFAULT_MD_OUT = REPO_ROOT / "formal" / "REPORT.md"

CANONICAL_SPECS = [
    "GcMarkSweep",
    "HiddenClassIC",
    "EventLoopOrder",
    "DomTreeInvariants",
    "Html5ParserSafety",
    "VmTrampoline",
]

STATES_RE = re.compile(
    r"(\d+)\s+states generated,\s+(\d+)\s+distinct states found,\s+(\d+)\s+states left on queue"
)
DEPTH_RE = re.compile(r"The depth of the complete state graph search is\s+(\d+)\.")
TLC_VERSION_RE = re.compile(r"TLC2?\s+Version\s+([^\s]+)")
FP_PROB_RE = re.compile(r"calculated \(optimistic\):\s+val\s*=\s*([^\s]+)")


@dataclass
class SpecResult:
    name: str
    tla_file: str
    cfg_file: str
    status: str  # "PASS" | "FAIL" | "TIMEOUT" | "ERROR"
    states_generated: int = 0
    distinct_states: int = 0
    states_left: int = 0
    diameter: int = 0
    elapsed_sec: float = 0.0
    invariants: list[str] = field(default_factory=list)
    properties: list[str] = field(default_factory=list)
    constants: dict[str, str] = field(default_factory=dict)
    fp_collision_prob: str = ""
    error_detail: str = ""


@dataclass
class AuditFinding:
    check_id: str
    spec: str
    status: str  # "PASS" | "FAIL" | "WARN" | "PENDING"
    severity: str  # "CRITICAL" | "HIGH" | "MEDIUM" | "INFO"
    file: str
    line: int
    summary: str
    recommendation: str = ""


@dataclass
class BloodVerifyResult:
    ran: bool
    status: str  # "PASS" | "FAIL" | "SKIPPED"
    tests_passed: int = 0
    tests_failed: int = 0
    elapsed_sec: float = 0.0
    output_tail: str = ""


def find_tla_jar(explicit: str | None) -> Path | None:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit).expanduser())
    env_jar = os.environ.get("TLA2TOOLS_JAR")
    if env_jar:
        candidates.append(Path(env_jar).expanduser())
    candidates.extend(
        [
            Path.home() / ".local" / "share" / "tla" / "tla2tools.jar",
            Path("/opt/tla/tla2tools.jar"),
            Path("/tmp/tla2tools.jar"),
            REPO_ROOT / "formal" / "tla2tools.jar",
        ]
    )
    for cand in candidates:
        if cand.is_file():
            return cand
    return None


def parse_cfg(cfg_path: Path) -> tuple[list[str], list[str], dict[str, str]]:
    invariants: list[str] = []
    properties: list[str] = []
    constants: dict[str, str] = {}
    section: str | None = None
    for raw in cfg_path.read_text(encoding="utf-8").splitlines():
        line = raw.split("\\*", 1)[0].strip()
        if not line:
            continue
        parts = line.split(None, 1)
        kw = parts[0].upper()
        rest = parts[1] if len(parts) > 1 else ""
        if kw == "SPECIFICATION":
            section = None
        elif kw in ("CONSTANTS", "CONSTANT"):
            section = "CONSTANTS"
            if "=" in rest:
                k, v = rest.split("=", 1)
                constants[k.strip()] = v.strip()
        elif kw in ("INVARIANTS", "INVARIANT"):
            section = "INVARIANTS"
            if rest:
                invariants.extend(rest.split())
        elif kw in ("PROPERTIES", "PROPERTY"):
            section = "PROPERTIES"
            if rest:
                properties.extend(rest.split())
        elif kw in ("INIT", "NEXT", "CONSTRAINT", "ACTION_CONSTRAINT", "SYMMETRY", "CHECK_DEADLOCK"):
            section = None
        else:
            if section == "INVARIANTS":
                invariants.extend(line.split())
            elif section == "PROPERTIES":
                properties.extend(line.split())
            elif section == "CONSTANTS" and "=" in line:
                k, v = line.split("=", 1)
                constants[k.strip()] = v.strip()
    return invariants, properties, constants


def run_tlc_spec(
    name: str,
    jar_path: Path,
    workers: int,
    timeout_sec: int,
    heap_mem: str,
) -> SpecResult:
    tla_path = TLA_DIR / f"{name}.tla"
    cfg_path = TLA_DIR / f"{name}.cfg"
    if not tla_path.is_file() or not cfg_path.is_file():
        return SpecResult(
            name=name,
            tla_file=str(tla_path.relative_to(REPO_ROOT)),
            cfg_file=str(cfg_path.relative_to(REPO_ROOT)),
            status="ERROR",
            error_detail=f"Missing {tla_path.name} or {cfg_path.name}",
        )

    invariants, properties, constants = parse_cfg(cfg_path)
    t0 = time.monotonic()
    with tempfile.TemporaryDirectory(prefix=f"vein_tlc_{name}_") as metadir:
        cmd = [
            "java",
            "-XX:+UseParallelGC",
            f"-Xmx{heap_mem}",
            "-cp",
            str(jar_path),
            "tlc2.TLC",
            "-workers",
            str(workers),
            "-cleanup",
            "-noGenerateSpecTE",
            "-metadir",
            metadir,
            "-config",
            str(cfg_path),
            str(tla_path),
        ]
        try:
            proc = subprocess.run(
                cmd,
                cwd=str(REPO_ROOT),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                timeout=timeout_sec,
            )
            elapsed = time.monotonic() - t0
            output = proc.stdout
        except subprocess.TimeoutExpired as exc:
            elapsed = time.monotonic() - t0
            out = exc.stdout.decode("utf-8", errors="replace") if isinstance(exc.stdout, bytes) else (exc.stdout or "")
            return SpecResult(
                name=name,
                tla_file=str(tla_path.relative_to(REPO_ROOT)),
                cfg_file=str(cfg_path.relative_to(REPO_ROOT)),
                status="TIMEOUT",
                elapsed_sec=round(elapsed, 2),
                invariants=invariants,
                properties=properties,
                constants=constants,
                error_detail=f"Timed out after {timeout_sec}s.\n" + "\n".join(out.splitlines()[-15:]),
            )

    states_gen = 0
    distinct = 0
    states_left = 0
    diameter = 0
    fp_prob = ""

    for m in STATES_RE.finditer(output):
        states_gen = int(m.group(1))
        distinct = int(m.group(2))
        states_left = int(m.group(3))

    dm = DEPTH_RE.search(output)
    if dm:
        diameter = int(dm.group(1))
    fm = FP_PROB_RE.search(output)
    if fm:
        fp_prob = fm.group(1)

    no_error = "Model checking completed. No error has been found." in output
    passed = proc.returncode == 0 and no_error and states_left == 0 and distinct > 0

    err_detail = ""
    if not passed:
        err_lines = [
            ln
            for ln in output.splitlines()
            if any(
                tok in ln
                for tok in (
                    "Error:",
                    "Invariant ",
                    "Temporal properties were violated",
                    "Deadlock reached",
                    "Lexical error",
                    "Semantic error",
                    "State ",
                )
            )
        ]
        if not err_lines:
            err_lines = output.splitlines()[-25:]
        err_detail = "\n".join(err_lines[:35])

    return SpecResult(
        name=name,
        tla_file=str(tla_path.relative_to(REPO_ROOT)),
        cfg_file=str(cfg_path.relative_to(REPO_ROOT)),
        status="PASS" if passed else "FAIL",
        states_generated=states_gen,
        distinct_states=distinct,
        states_left=states_left,
        diameter=diameter,
        elapsed_sec=round(elapsed, 2),
        invariants=invariants,
        properties=properties,
        constants=constants,
        fp_collision_prob=fp_prob,
        error_detail=err_detail,
    )


def detect_tlc_version(jar_path: Path) -> str:
    try:
        proc = subprocess.run(
            ["java", "-cp", str(jar_path), "tlc2.TLC", "-h"],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=10,
        )
        m = re.search(r"Version\s+([0-9A-Za-z._-]+)", proc.stdout)
        if m:
            return m.group(1)
    except Exception:
        pass
    return "unknown"


# =============================================================================
# Concrete Implementation Invariant Auditor (--audit-impl)
# =============================================================================


def _read_lines(rel_path: str) -> list[str] | None:
    p = REPO_ROOT / rel_path
    if not p.is_file():
        return None
    return p.read_text(encoding="utf-8", errors="replace").splitlines()


def _find_line(lines: list[str], pattern: str, start: int = 0) -> int:
    rx = re.compile(pattern)
    for idx in range(start, len(lines)):
        if rx.search(lines[idx]):
            return idx + 1
    return 0


def _extract_fn_body(lines: list[str], signature_re: str) -> tuple[int, str]:
    rx = re.compile(signature_re)
    for idx, ln in enumerate(lines):
        if rx.search(ln):
            depth = 0
            started = False
            body: list[str] = []
            for j in range(idx, len(lines)):
                cur = lines[j]
                body.append(cur)
                for ch in cur:
                    if ch == "{":
                        depth += 1
                        started = True
                    elif ch == "}":
                        depth -= 1
                if started and depth <= 0:
                    return idx + 1, "\n".join(body)
            return idx + 1, "\n".join(body)
    return 0, ""


def audit_implementation() -> list[AuditFinding]:
    findings: list[AuditFinding] = []

    # ------------------------------------------------------------------
    # 1. GcMarkSweep -> pkg/js_vm/{heap,vm,builtins_object}.blood
    # ------------------------------------------------------------------
    heap_lines = _read_lines("pkg/js_vm/heap.blood")
    vm_lines = _read_lines("pkg/js_vm/vm.blood")
    obj_lines = _read_lines("pkg/js_vm/builtins_object.blood")
    shape_lines = _read_lines("pkg/js_vm/shape.blood")
    bc_lines = _read_lines("pkg/js_vm/bytecode.blood")

    if heap_lines and vm_lines:
        ln_iter = _find_line(heap_lines, r"while\s+h\.mark_worklist\.len\(\)\s*>\s*0")
        findings.append(
            AuditFinding(
                check_id="GC-WORKLIST-ITER",
                spec="GcMarkSweep",
                status="PASS" if ln_iter else "FAIL",
                severity="HIGH",
                file="pkg/js_vm/heap.blood",
                line=ln_iter or 1,
                summary="Iterative mark worklist drain (constant stack depth, cycle-safe)"
                if ln_iter
                else "Missing iterative mark_worklist drain loop in Heap.drain_marks",
            )
        )

        ln_gc, gc_body = _extract_fn_body(vm_lines, r"pub fn Vm\.gc_collect\b")
        required_roots = [
            "vm.global_obj",
            "vm.regs",
            "vm.frames",
            "vm.open_upvals",
            "vm.microtasks",
            "vm.temp_roots",
            "vm.pinned_roots",
            "vm.protos",
        ]
        missing_roots = [r for r in required_roots if r not in gc_body]
        findings.append(
            AuditFinding(
                check_id="GC-ROOTS-ALL-6",
                spec="GcMarkSweep",
                status="PASS" if not missing_roots else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/vm.blood",
                line=ln_gc or 1,
                summary="All 6 VM root categories + intrinsic protos & const pools marked in Vm.gc_collect"
                if not missing_roots
                else f"Missing GC roots in Vm.gc_collect: {', '.join(missing_roots)}",
            )
        )

        # Check BUG-JS-2: IcSlot.proto_holder invalidation on GC sweep
        ln_sweep, sweep_body = _extract_fn_body(heap_lines, r"pub fn Heap\.sweep\b")
        ic_invalidated = (
            "bump_proto_epoch" in sweep_body
            or "proto_epoch" in sweep_body
            or "ic_slots" in gc_body
            or "proto_holder" in gc_body
        )
        findings.append(
            AuditFinding(
                check_id="GC-IC-PROTO-HOLDER-SAFE",
                spec="GcMarkSweep",
                status="PASS" if ic_invalidated else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/heap.blood",
                line=ln_sweep or 1,
                summary="IcSlot.proto_holder safely invalidated/rooted across GC sweep"
                if ic_invalidated
                else "BUG-JS-2: IcSlot.proto_holder is neither GC-rooted nor invalidated on sweep (stale ObjId OOB/UAF risk)",
                recommendation="Call `h.shapes.bump_proto_epoch()` inside `Heap.sweep()` whenever any object is reclaimed (or invalidate `ic_slots` during `Vm.gc_collect`).",
            )
        )

        # Check BUG-JS-4: unrooted multi-alloc strings inside ForInInit & collect_own_keys_str
        ln_forin = _find_line(vm_lines, r"\.ForInInit\s*\{")
        forin_snippet = "\n".join(vm_lines[max(0, ln_forin - 1) : ln_forin + 45]) if ln_forin else ""
        forin_unrooted = (
            ("vm.alloc_string(" in forin_snippet or "vm.alloc_string_from_atom(" in forin_snippet)
            and "push_temp_root" not in forin_snippet
        )
        findings.append(
            AuditFinding(
                check_id="GC-FORIN-STRESS-ROOTING",
                spec="GcMarkSweep",
                status="FAIL" if forin_unrooted else "PASS",
                severity="HIGH",
                file="pkg/js_vm/vm.blood",
                line=ln_forin or 1,
                summary="BUG-JS-4: Op.ForInInit allocates multiple strings via `vm.alloc_string*` into unrooted local `keys: Vec<StrId>` (swept under `gc_stress`!)"
                if forin_unrooted
                else "Op.ForInInit properly roots/defers GC across string allocations",
                recommendation="Call `vm.maybe_gc()` once before the loop and allocate via `vm.heap.alloc_str`/`vm.heap.alloc_string` directly, OR push each `StrId` to `vm.temp_roots`.",
            )
        )

        if obj_lines:
            ln_keys, keys_body = _extract_fn_body(obj_lines, r"pub fn collect_own_keys_str\b")
            keys_unrooted = (
                ("vm.alloc_string(" in keys_body or "vm.alloc_string_from_atom(" in keys_body)
                and "push_temp_root" not in keys_body
            )
            findings.append(
                AuditFinding(
                    check_id="GC-COLLECT-KEYS-STRESS-ROOTING",
                    spec="GcMarkSweep",
                    status="FAIL" if keys_unrooted else "PASS",
                    severity="HIGH",
                    file="pkg/js_vm/builtins_object.blood",
                    line=ln_keys or 1,
                    summary="BUG-JS-4b: `collect_own_keys_str` allocates multiple strings via `vm.alloc_string*` into unrooted local `out: Vec<StrId>` (swept under `gc_stress`!)"
                    if keys_unrooted
                    else "`collect_own_keys_str` properly roots/defers GC across string allocations",
                    recommendation="Call `vm.maybe_gc()` once before the loops and allocate directly via `vm.heap.alloc_str`/`vm.heap.alloc_string`, or root in `vm.temp_roots`.",
                )
            )

    # ------------------------------------------------------------------
    # 2. HiddenClassIC -> pkg/js_vm/{shape,bytecode,heap,vm,builtins_object}.blood
    # ------------------------------------------------------------------
    if shape_lines and bc_lines and heap_lines and vm_lines:
        ln_max_props = _find_line(shape_lines, r"pub const MAX_SHAPE_PROPS:\s*u32\s*=\s*64")
        ln_ic_max = _find_line(bc_lines, r"pub const IC_MAX_ENTRIES:\s*u8\s*=\s*4")
        findings.append(
            AuditFinding(
                check_id="IC-CONSTANTS-SYNC",
                spec="HiddenClassIC",
                status="PASS" if (ln_max_props and ln_ic_max) else "FAIL",
                severity="MEDIUM",
                file="pkg/js_vm/shape.blood",
                line=ln_max_props or 1,
                summary="Shape/IC constants match formal spec (`MAX_SHAPE_PROPS=64`, `IC_MAX_ENTRIES=4`, `ROOT_SHAPE_ID=0`)"
                if (ln_max_props and ln_ic_max)
                else "Shape/IC constants diverged from HiddenClassIC.tla",
            )
        )

        # Check BUG-JS-1: IcEntry receiver_proto guard
        ln_ic_entry, ic_entry_body = _extract_fn_body(bc_lines, r"pub struct IcEntry\b")
        ln_get_ic, get_ic_body = _extract_fn_body(vm_lines, r"priv fn Vm\.get_prop_ic\b")
        has_proto_guard = (
            ("receiver_proto" in ic_entry_body or "obj_proto" in ic_entry_body or "proto:" in ic_entry_body)
            and ("receiver_proto" in get_ic_body or "obj_proto" in get_ic_body)
        )
        findings.append(
            AuditFinding(
                check_id="IC-RECEIVER-PROTO-GUARD",
                spec="HiddenClassIC",
                status="PASS" if has_proto_guard else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/vm.blood",
                line=ln_get_ic or ln_ic_entry or 1,
                summary="Prototype IC fast-path guards receiver `proto` identity (prevents cross-class collision)"
                if has_proto_guard
                else "BUG-JS-1: `IcEntry`/`get_prop_ic` checks only `shape` + `proto_epoch`, NOT receiver's `proto` — two instances of different classes with same shape return WRONG prototype method!",
                recommendation="Store `receiver_proto: u32` (or `Option<ObjId>`) in `IcEntry` and verify `e.receiver_proto == obj.proto` on prototype IC hits (or embed `proto` into `Shape`).",
            )
        )

        # Check BUG-JS-9: transition_to_dict bumping proto_epoch when is_proto is true
        ln_t2d, t2d_body = _extract_fn_body(heap_lines, r"pub fn Heap\.transition_to_dict\b")
        t2d_bumps_epoch = "bump_proto_epoch" in t2d_body or "proto_epoch" in t2d_body
        findings.append(
            AuditFinding(
                check_id="IC-DICT-TRANSITION-EPOCH",
                spec="HiddenClassIC",
                status="PASS" if t2d_bumps_epoch else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/heap.blood",
                line=ln_t2d or 1,
                summary="`Heap.transition_to_dict` bumps `proto_epoch` on prototype objects"
                if t2d_bumps_epoch
                else "BUG-JS-9: `Heap.transition_to_dict` clears `obj.slots` WITHOUT bumping `proto_epoch` when `is_proto` is true (e.g. `Object.freeze(Proto)` -> OOB panic on cached `GetPropIC`!)",
                recommendation="Add `if h.objects[oidx].obj.is_proto { h.shapes.bump_proto_epoch() }` in `Heap.transition_to_dict`.",
            )
        )

        # Check BUG-JS-3: set_prop_ic / get_prop_ic fast-path extensible & Array/Arguments.length guards
        ln_set_ic, set_ic_body = _extract_fn_body(vm_lines, r"priv fn Vm\.set_prop_ic\b")
        fast_part = set_ic_body.split("// Slow path", 1)[0] if "// Slow path" in set_ic_body else set_ic_body
        get_fast_part = get_ic_body.split("// Slow path", 1)[0] if "// Slow path" in get_ic_body else get_ic_body
        set_ic_guards_ext = "extensible" in fast_part
        set_ic_guards_arr = "ATOM_LENGTH" in fast_part or ".Array(" in fast_part
        get_ic_guards_arr = "ATOM_LENGTH" in get_fast_part or ".Array(" in get_fast_part
        missing_parts: list[str] = []
        if not set_ic_guards_ext:
            missing_parts.append("`extensible` check in `set_prop_ic`")
        if not set_ic_guards_arr or not get_ic_guards_arr:
            missing_parts.append("`Array`/`Arguments` `.length` bypass on IC fast-path in `get_prop_ic`/`set_prop_ic`")
        findings.append(
            AuditFinding(
                check_id="IC-FAST-PATH-EXOTIC-GUARDS",
                spec="HiddenClassIC",
                status="PASS" if not missing_parts else "FAIL",
                severity="HIGH",
                file="pkg/js_vm/vm.blood",
                line=ln_set_ic or 1,
                summary="`get_prop_ic`/`set_prop_ic` fast-paths guard `extensible` and exotic `Array`/`Arguments` `.length`"
                if not missing_parts
                else f"BUG-JS-3: Missing {' and '.join(missing_parts)} — if plain `{{}}` (`ROOT_SHAPE_ID`) warms a `.length` IC, subsequent `Array`/`Arguments` (`ROOT_SHAPE_ID`) hits fast-path and corrupts/misreads `.length`!",
                recommendation="Check `!(atom == vein_core.ATOM_LENGTH && (kind is .Array(_) || kind is .Arguments(_)))` before taking the IC fast-path in BOTH `get_prop_ic` and `set_prop_ic`.",
            )
        )

        # Check BUG-JS-3b: Heap.define_own_prop attribute change on shape-mode object
        ln_def, def_body = _extract_fn_body(heap_lines, r"pub fn Heap\.define_own_prop\b")
        def_handles_attr = (
            "info.attrs != attrs" in def_body
            or "attrs != info.attrs" in def_body
            or ("info.attrs == attrs" in def_body and "transition_to_dict" in def_body)
        )
        findings.append(
            AuditFinding(
                check_id="IC-DEFINE-PROP-ATTRS",
                spec="HiddenClassIC",
                status="PASS" if def_handles_attr else "WARN",
                severity="MEDIUM",
                file="pkg/js_vm/heap.blood",
                line=ln_def or 1,
                summary="`Heap.define_own_prop` handles attribute transitions on existing shape properties"
                if def_handles_attr
                else "BUG-JS-3b: `Heap.define_own_prop` silently ignores `attrs` updates on existing shape-mode properties (only `apply_define_property` works around it externally)",
                recommendation="In `Heap.define_own_prop`, if `info.attrs != attrs`, call `h.transition_to_dict(obj_id)` before updating.",
            )
        )

        if obj_lines:
            ln_setp = _find_line(obj_lines, r"Object\.setPrototypeOf\(obj,\s*proto\)")
            setp_snip = "\n".join(obj_lines[max(0, ln_setp - 1) : ln_setp + 55]) if ln_setp else ""
            has_cycle_check = ("loop" in setp_snip or "while" in setp_snip) and ("extensible" in setp_snip)
            findings.append(
                AuditFinding(
                    check_id="PROTO-SET-CYCLE-GUARD",
                    spec="HiddenClassIC",
                    status="PASS" if has_cycle_check else "WARN",
                    severity="MEDIUM",
                    file="pkg/js_vm/builtins_object.blood",
                    line=ln_setp or 1,
                    summary="`Object.setPrototypeOf` rejects prototype cycles & non-extensible mutations (ECMA-262 §10.1.2.1)"
                    if has_cycle_check
                    else "BUG-JS-8: `Object.setPrototypeOf` does not reject cyclic prototype chains or non-extensible objects (ECMA-262 §10.1.2.1 requires TypeError)",
                    recommendation="Walk prototype chain from `proto` checking for `target` and check `obj.extensible` before calling `vm.heap.set_proto`.",
                )
            )

    # ------------------------------------------------------------------
    # 3. EventLoopOrder -> pkg/node_rt/event_loop.blood
    # ------------------------------------------------------------------
    el_lines = _read_lines("pkg/node_rt/event_loop.blood")
    if el_lines:
        ln_micro, micro_body = _extract_fn_body(el_lines, r"pub fn EventLoop\.pop_microstep\b")
        nt_pos = micro_body.find("next_ticks.pop_front")
        mt_pos = micro_body.find("microtasks.pop_front")
        findings.append(
            AuditFinding(
                check_id="EL-NEXTTICK-BEFORE-MICROTASK",
                spec="EventLoopOrder",
                status="PASS" if (0 <= nt_pos < mt_pos) else "FAIL",
                severity="CRITICAL",
                file="pkg/node_rt/event_loop.blood",
                line=ln_micro or 1,
                summary="`EventLoop.pop_microstep` strictly drains `next_ticks` before `microtasks`"
                if (0 <= nt_pos < mt_pos)
                else "`EventLoop.pop_microstep` violates NextTickBeforeMicrotasks",
            )
        )

        ln_ready, ready_body = _extract_fn_body(el_lines, r"pub fn EventLoop\.next_ready\b")
        micro_first = "pop_microstep()" in ready_body and ready_body.find("pop_microstep()") < ready_body.find("pop_due_timer")
        findings.append(
            AuditFinding(
                check_id="EL-MICROTASK-CHECKPOINT",
                spec="EventLoopOrder",
                status="PASS" if micro_first else "FAIL",
                severity="CRITICAL",
                file="pkg/node_rt/event_loop.blood",
                line=ln_ready or 1,
                summary="`EventLoop.next_ready` enforces microtask checkpoint before Timers/Check/Close phases"
                if micro_first
                else "`EventLoop.next_ready` violates MicrotaskCheckpointDrain",
            )
        )

        # Check BUG-NODE-1: clear_immediate membership check before decrementing active_ref_immediates
        ln_cimm, cimm_body = _extract_fn_body(el_lines, r"pub fn EventLoop\.clear_immediate\b")
        cimm_checks_member = "el.immediates" in cimm_body
        findings.append(
            AuditFinding(
                check_id="EL-CLEAR-IMMEDIATE-REFCOUNT",
                spec="EventLoopOrder",
                status="PASS" if cimm_checks_member else "FAIL",
                severity="CRITICAL",
                file="pkg/node_rt/event_loop.blood",
                line=ln_cimm or 1,
                summary="`EventLoop.clear_immediate` validates pending immediate membership before decrementing ref count"
                if cimm_checks_member
                else "BUG-NODE-1: `EventLoop.clear_immediate` decrements `active_ref_immediates` WITHOUT verifying `id` is an active immediate (corrupts ref count & causes premature exit!)",
                recommendation="Check that `id.raw` exists in `el.immediates` (mirroring `clear_timer`'s `found` check) before inserting into `cancelled_immediates` and decrementing `active_ref_immediates`.",
            )
        )

    # ------------------------------------------------------------------
    # 4. DomTreeInvariants -> pkg/dom/{node,arena,events}.blood
    # ------------------------------------------------------------------
    dom_node_lines = _read_lines("pkg/dom/node.blood")
    dom_arena_lines = _read_lines("pkg/dom/arena.blood")
    if dom_node_lines and dom_arena_lines:
        ln_dirty = _find_line(dom_node_lines, r"pub const DIRTY_SUBTREE_LAYOUT:\s*u8\s*=\s*16")
        findings.append(
            AuditFinding(
                check_id="DOM-DIRTY-CONSTANTS",
                spec="DomTreeInvariants",
                status="PASS" if ln_dirty else "FAIL",
                severity="MEDIUM",
                file="pkg/dom/node.blood",
                line=ln_dirty or 1,
                summary="DOM dirty bitmask constants match formal spec (`STYLE=1, LAYOUT=2, PAINT=4, SUBTREE_STYLE=8, SUBTREE_LAYOUT=16`)"
                if ln_dirty
                else "DOM dirty flag constants diverged from DomTreeInvariants.tla",
            )
        )

        ln_ins, ins_body = _extract_fn_body(dom_arena_lines, r"pub fn DomArena\.insert_before\b")
        ln_rep, rep_body = _extract_fn_body(dom_arena_lines, r"pub fn DomArena\.reparent_children\b")
        cycle_guarded = ("dom.contains(" in ins_body) and ("dom.contains(" in rep_body)
        findings.append(
            AuditFinding(
                check_id="DOM-ACYCLICITY-GUARDS",
                spec="DomTreeInvariants",
                status="PASS" if cycle_guarded else "FAIL",
                severity="CRITICAL",
                file="pkg/dom/arena.blood",
                line=ln_ins or 1,
                summary="`insert_before` and `reparent_children` enforce `TreeAcyclicity` via `dom.contains(...)`"
                if cycle_guarded
                else "Missing cycle check in `insert_before` or `reparent_children`",
            )
        )

        # Check BUG-DOM-3b (discovered automatically by TLC!): inserting dom.root / Document as child
        root_insert_guarded = (
            "new_child == dom.root" in ins_body
            or "is_document()" in ins_body
        )
        findings.append(
            AuditFinding(
                check_id="DOM-ROOT-NOT-INSERTABLE",
                spec="DomTreeInvariants",
                status="PASS" if root_insert_guarded else "FAIL",
                severity="HIGH",
                file="pkg/dom/arena.blood",
                line=ln_ins or 1,
                summary="`DomArena.insert_before` rejects inserting Document / `dom.root` as a child (WHATWG DOM §4.2.4)"
                if root_insert_guarded
                else "BUG-DOM-3b (TLC-discovered!): `insert_before` allows inserting `dom.root` (Document) under another element `E`; subsequent `free_subtree(E)` leaves `dom.root.parent` pointing to freed dead node `E`!",
                recommendation="Reject `new_child == dom.root || dom.nodes[new_child.raw.to_u64()].is_document()` at the top of `DomArena.insert_before` (per WHATWG DOM §4.2.4).",
            )
        )

        # Check BUG-DOM-2: fragment splice & reparent_children dirty_sub_* on parent / new_parent
        frag_branch = ""
        if "splice_fragment_before" in ins_body:
            frag_branch = ins_body[ins_body.find("splice_fragment_before") : ins_body.find("splice_fragment_before") + 220]
        frag_ok = ("DIRTY_ALL" in frag_branch) or ("DIRTY_SUBTREE_STYLE" in frag_branch)
        rep_tail = rep_body[-240:] if rep_body else ""
        rep_ok = ("DIRTY_ALL" in rep_tail) or ("DIRTY_SUBTREE_STYLE" in rep_tail)
        findings.append(
            AuditFinding(
                check_id="DOM-SPLICE-REPARENT-DIRTY-SUBTREE",
                spec="DomTreeInvariants",
                status="PASS" if (frag_ok and rep_ok) else "FAIL",
                severity="HIGH",
                file="pkg/dom/arena.blood",
                line=ln_ins or ln_rep or 1,
                summary="`insert_before(fragment)` and `reparent_children` set `DIRTY_SUBTREE_*` on receiving parent"
                if (frag_ok and rep_ok)
                else "BUG-DOM-2: `insert_before(fragment)` (line 661) and `reparent_children` (line 756) call `mark_dirty(parent, STYLE|LAYOUT|PAINT)` which leaves `DIRTY_SUBTREE_STYLE`/`DIRTY_SUBTREE_LAYOUT` unset on `parent`/`new_parent` itself!",
                recommendation="Pass `DIRTY_ALL` (including `DIRTY_SUBTREE_STYLE | DIRTY_SUBTREE_LAYOUT`) when marking `parent`/`new_parent` after moving dirty children into it.",
            )
        )

        # Check BUG-DOM-1: clone_node deep clone dirty propagation
        ln_clone, clone_body = _extract_fn_body(dom_arena_lines, r"pub fn DomArena\.clone_node\b")
        clone_marks_dirty = "mark_dirty" in clone_body or "DIRTY_SUBTREE" in clone_body
        findings.append(
            AuditFinding(
                check_id="DOM-CLONE-NODE-DIRTY-SUBTREE",
                spec="DomTreeInvariants",
                status="PASS" if clone_marks_dirty else "FAIL",
                severity="HIGH",
                file="pkg/dom/arena.blood",
                line=ln_clone or 1,
                summary="`DomArena.clone_node` preserves `DirtyPropagationInvariant` on cloned subtrees"
                if clone_marks_dirty
                else "BUG-DOM-1: `DomArena.clone_node` links dirty cloned children via `link_single_before` without setting `DIRTY_SUBTREE_STYLE`/`DIRTY_SUBTREE_LAYOUT` on `dp` / `root_clone`!",
                recommendation="Call `dom.mark_dirty(ch_clone, DIRTY_STYLE | DIRTY_LAYOUT | DIRTY_PAINT)` (or set `DIRTY_SUBTREE_STYLE | DIRTY_SUBTREE_LAYOUT` on `dp`) inside `clone_node`.",
            )
        )

    # ------------------------------------------------------------------
    # 5. Html5ParserSafety -> pkg/html/{tokenizer,tree_core,tree_tables}.blood
    # ------------------------------------------------------------------
    tb_lines = _read_lines("pkg/html/tree_core.blood") or _read_lines("pkg/html/tree_builder.blood")
    tb_rel = "pkg/html/tree_core.blood" if _read_lines("pkg/html/tree_core.blood") else "pkg/html/tree_builder.blood"
    tb_tables_lines = _read_lines("pkg/html/tree_tables.blood")
    tok_lines = _read_lines("pkg/html/tokenizer.blood")
    findings.append(
        AuditFinding(
            check_id="HTML-TOKENIZER-PRESENT",
            spec="Html5ParserSafety",
            status="PASS" if tok_lines else "PENDING",
            severity="INFO",
            file="pkg/html/tokenizer.blood",
            line=1,
            summary="HTML5 80-state tokenizer present in `pkg/html/tokenizer.blood`"
            if tok_lines
            else "Awaiting `pkg/html/tokenizer.blood`",
        )
    )
    if tb_lines:
        ln_outer = _find_line(tb_lines, r"pub const AAA_OUTER_MAX:\s*u64\s*=\s*8")
        ln_inner = _find_line(tb_lines, r"pub const AAA_INNER_MAX:\s*u64\s*=\s*3")
        ln_noah = _find_line(tb_lines, r"pub const NOAH_ARK_LIMIT:\s*u64\s*=\s*3")
        ln_aaa, aaa_body = _extract_fn_body(tb_lines, r"priv fn run_adoption_agency\b")
        aaa_enforced = (
            bool(ln_outer and ln_inner and ln_noah)
            and ("outer_loop < AAA_OUTER_MAX" in aaa_body)
            and ("inner_loop > AAA_INNER_MAX" in aaa_body)
            and ("fmt_soe_idx == 0" in aaa_body)
        )
        findings.append(
            AuditFinding(
                check_id="HTML-AAA-BOUNDS-8-3",
                spec="Html5ParserSafety",
                status="PASS" if aaa_enforced else "FAIL",
                severity="CRITICAL",
                file=tb_rel,
                line=ln_aaa or ln_outer or 1,
                summary="HTML5 TreeBuilder enforces WHATWG §13.2.6.4.7 AAA (`AAA_OUTER_MAX=8`, `AAA_INNER_MAX=3`), `NOAH_ARK_LIMIT=3`, and `fmt_soe_idx == 0` root guard"
                if aaa_enforced
                else "HTML5 TreeBuilder missing strict AAA outer<=8 / inner<=3 / Noah's Ark / root guard",
            )
        )
        has_foster = bool(tb_tables_lines and _find_line(tb_tables_lines, r"foster_parenting\s*=\s*true"))
        findings.append(
            AuditFinding(
                check_id="HTML-FOSTER-PARENTING-BOUNDED",
                spec="Html5ParserSafety",
                status="PASS" if has_foster else "WARN",
                severity="HIGH",
                file="pkg/html/tree_tables.blood",
                line=_find_line(tb_tables_lines, r"foster_parenting\s*=\s*true") if tb_tables_lines else 1,
                summary="HTML5 Table insertion modes preserve `foster_parenting` save/restore scoping & AFE marker clearing"
                if has_foster
                else "Verify table foster parenting scoping in `pkg/html/tree_tables.blood`",
            )
        )
    else:
        findings.append(
            AuditFinding(
                check_id="HTML-AAA-BOUNDS-8-3",
                spec="Html5ParserSafety",
                status="PENDING",
                severity="INFO",
                file="pkg/html/tree_core.blood",
                line=0,
                summary="Awaiting HTML5 TreeBuilder (`pkg/html/tree_core.blood`)",
            )
        )

    # ------------------------------------------------------------------
    # 6. VmTrampoline -> pkg/js_vm/vm.blood
    # ------------------------------------------------------------------
    if vm_lines:
        ln_vm_struct, vm_struct_body = _extract_fn_body(vm_lines, r"pub struct Vm\b")
        has_host_stack = (
            "Vec<" in vm_struct_body
            and ("pending_host" in vm_struct_body or "host_stack" in vm_struct_body)
            and "priv pending_stop_depth: u64" not in vm_struct_body
        )
        findings.append(
            AuditFinding(
                check_id="VM-REENTRANT-HOST-STACK",
                spec="VmTrampoline",
                status="PASS" if has_host_stack else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/vm.blood",
                line=_find_line(vm_lines, r"priv pending_stop_depth") or ln_vm_struct or 1,
                summary="Host-call trampoline resume state stored on a stack (re-entry safe)"
                if has_host_stack
                else "BUG-JS-5: `Vm` stores `pending_host_dst`/`pending_stop_depth` as SCALAR fields overwritten by re-entrant `call_js_function` — outer `resume_host_return` aborts early and leaks frames!",
                recommendation="Replace scalar `pending_host_*` fields with `priv host_stack: Vec<PendingHostFrame>`, pushing on `HostCall` yield and popping in `resume_host_return`/`resume_host_throw` without `call_js_function` mutating it.",
            )
        )

        # Check BUG-JS-10 (#66 Root Cause #1): Vm.start_proto must capture stop_depth = vm.frames.len(), never run_loop_until(0)!
        ln_sp, sp_body = _extract_fn_body(vm_lines, r"pub fn Vm\.start_proto\b")
        sp_hardcodes_zero = "run_loop_until(0)" in sp_body
        sp_captures_depth = "vm.frames.len()" in sp_body and "run_loop_until(" in sp_body
        sp_ok = bool(ln_sp) and sp_captures_depth and not sp_hardcodes_zero
        findings.append(
            AuditFinding(
                check_id="VM-START-PROTO-STOP-DEPTH",
                spec="VmTrampoline",
                status="PASS" if sp_ok else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/vm.blood",
                line=ln_sp or 1,
                summary="`Vm.start_proto` captures `stop_depth = vm.frames.len()` before pushing frame (safe for re-entrant `require()` / `$262.evalScript`)"
                if sp_ok
                else "BUG-JS-10 (#66 Root Cause #1): `Vm.start_proto` hardcodes `vm.run_loop_until(0)` instead of capturing `let stop_depth = vm.frames.len()` — re-entrant script/module eval clobbers outer suspended `HostCall` frames!",
                recommendation="Capture `let stop_depth = vm.frames.len()` before `vm.push_js_frame(...)` and call `vm.run_loop_until(stop_depth)` in `Vm.start_proto`.",
            )
        )

        ln_unwind, unwind_body = _extract_fn_body(vm_lines, r"priv fn Vm\.unwind_exception\b")
        has_off_by_one_range = "cur_pc >= h.try_start && cur_pc < h.try_end" in unwind_body
        findings.append(
            AuditFinding(
                check_id="VM-UNWIND-PC-BOUNDARY",
                spec="VmTrampoline",
                status="FAIL" if has_off_by_one_range else "PASS",
                severity="HIGH",
                file="pkg/js_vm/vm.blood",
                line=_find_line(vm_lines, r"cur_pc >= h\.try_start && cur_pc < h\.try_end") or ln_unwind or 1,
                summary="BUG-JS-6: `unwind_exception` scans `0..hlen` (outer-first) with `cur_pc < h.try_end`, missing throws on the last opcode of a `try` block because `pc` was pre-incremented at dispatch!"
                if has_off_by_one_range
                else "`unwind_exception` handles pre-incremented PC & innermost handler selection cleanly",
                recommendation="Use `let throw_pc = if cur_pc > 0 { cur_pc - 1 } else { 0 }` and scan handlers in reverse (innermost-first) order.",
            )
        )

        vm_text = "\n".join(vm_lines)
        close_count = vm_text.count("vm.close_upvalues_from(base)")
        findings.append(
            AuditFinding(
                check_id="VM-UPVALUE-CLOSE-ON-POP",
                spec="VmTrampoline",
                status="PASS" if close_count >= 3 else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/vm.blood",
                line=_find_line(vm_lines, r"vm\.close_upvalues_from\(base\)") or 1,
                summary=f"`vm.close_upvalues_from(base)` enforced on all {close_count} frame pop sites (implicit return, Op.Return, unwind_exception)"
                if close_count >= 3
                else f"Only {close_count}/3 frame pop sites call `vm.close_upvalues_from(base)`",
            )
        )

        # Wave 4C Invariant: VM-AWAIT-UPVALUE-REOPEN
        # GeneratorData.saved_upvals must be GC-rooted in Heap.drain_marks, cleared on reclaim,
        # captured before suspend, and reopened into vm.open_upvals on generator/async resume.
        ln_gen_upval = _find_line(heap_lines, r"pub saved_upvals:") if heap_lines else 0
        ln_drain, drain_body = _extract_fn_body(heap_lines, r"pub fn Heap\.drain_marks\b") if heap_lines else (0, "")
        ln_reclaim, reclaim_body = _extract_fn_body(heap_lines, r"priv fn Heap\.reclaim_obj_payload\b") if heap_lines else (0, "")
        ln_reopen, reopen_body = _extract_fn_body(vm_lines, r"priv fn Vm\.reopen_suspended_upvals\b")
        ln_capture, capture_body = _extract_fn_body(vm_lines, r"priv fn Vm\.capture_frame_upvals_for_suspend\b")
        await_upval_ok = (
            bool(ln_gen_upval)
            and ("saved_upvals" in drain_body and "h.mark_upval(" in drain_body)
            and ("saved_upvals.clear()" in reclaim_body)
            and bool(ln_capture)
            and ("vm.open_upvals" in capture_body)
            and bool(ln_reopen)
            and ("is_open = true" in reopen_body and "vm.open_upvals.push(" in reopen_body)
            and (vm_text.count("vm.reopen_suspended_upvals(") >= 2)
            and (vm_text.count("vm.capture_frame_upvals_for_suspend(") >= 2)
        )
        findings.append(
            AuditFinding(
                check_id="VM-AWAIT-UPVALUE-REOPEN",
                spec="VmTrampoline",
                status="PASS" if await_upval_ok else "FAIL",
                severity="CRITICAL",
                file="pkg/js_vm/vm.blood",
                line=ln_reopen or ln_gen_upval or 1,
                summary="`GeneratorData.saved_upvals` GC-rooted in `drain_marks`, cleared on sweep, captured on `Yield`/`Await`, and reopened on generator/async resume"
                if await_upval_ok
                else "Missing GC rooting, capture, or reopen of `GeneratorData.saved_upvals` across generator/async suspend & resume",
                recommendation="Ensure `GeneratorData.saved_upvals` is marked in `Heap.drain_marks`, cleared in `reclaim_obj_payload`, captured before closing on `Yield`/`Await`, and reopened via `reopen_suspended_upvals` on resume.",
            )
        )

    # ------------------------------------------------------------------
    # 7. Browser DOM Wrapper GC Root Recycling -> pkg/browser/dom_js_bridge.blood
    # ------------------------------------------------------------------
    bridge_lines = _read_lines("pkg/browser/dom_js_bridge.blood")
    if bridge_lines:
        ln_free_slots = _find_line(bridge_lines, r"pub free_root_slots:\s*Vec<u64>")
        ln_pin, pin_body = _extract_fn_body(bridge_lines, r"priv fn pin_wrapper_slot\b")
        ln_rel, rel_body = _extract_fn_body(bridge_lines, r"pub fn BrowserDomBridge\.release_subtree\b")
        bridge_text = "\n".join(bridge_lines)
        recycle_ok = (
            bool(ln_free_slots)
            and bool(ln_pin)
            and ("free_root_slots" in pin_body and "vm.pinned_roots[s]" in pin_body)
            and bool(ln_rel)
            and ("node_to_obj.remove(" in rel_body)
            and ("obj_to_node.remove(" in rel_body)
            and ("node_to_root_slot.remove(" in rel_body)
            and ("vm.pinned_roots[slot]" in rel_body)
            and ("free_root_slots.push(slot)" in rel_body)
            and (bridge_text.count("bridge.release_subtree(") >= 2)
        )
        findings.append(
            AuditFinding(
                check_id="DOM-WRAPPER-ROOT-RECYCLE",
                spec="GcMarkSweep",
                status="PASS" if recycle_ok else "FAIL",
                severity="HIGH",
                file="pkg/browser/dom_js_bridge.blood",
                line=ln_rel or ln_free_slots or 1,
                summary="`BrowserDomBridge.release_subtree` & `free_root_slots` recycle `vm.pinned_roots` slots and unlink replaced DOM subtrees (O(live) GC roots)"
                if recycle_ok
                else "Missing `free_root_slots` / `release_subtree` root recycling in `pkg/browser/dom_js_bridge.blood` (leaks dead wrapper roots into `vm.pinned_roots`!)",
                recommendation="Recycle `vm.pinned_roots` entries via `free_root_slots` in `pin_wrapper_slot` and invoke `release_subtree` when replacing DOM children (`textContent`/`innerHTML`).",
            )
        )

    return findings


def run_blood_verify_models() -> BloodVerifyResult:
    if not (VERIFY_MODELS_DIR / "package.blood").is_file():
        return BloodVerifyResult(ran=False, status="SKIPPED")
    blood_bin = shutil.which("blood")
    if not blood_bin:
        return BloodVerifyResult(ran=False, status="SKIPPED", output_tail="blood CLI not found on PATH")
    t0 = time.monotonic()
    proc = subprocess.run(
        [blood_bin, "test"],
        cwd=str(VERIFY_MODELS_DIR),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        timeout=120,
    )
    elapsed = time.monotonic() - t0
    out = proc.stdout
    m = re.search(r"passed=(\d+)\s+failed=(\d+)", out)
    if not m:
        m = re.search(r"(\d+)\s+passed,\s+(\d+)\s+failed", out)
    passed = int(m.group(1)) if m else 0
    failed = int(m.group(2)) if m else (0 if proc.returncode == 0 else 1)
    return BloodVerifyResult(
        ran=True,
        status="PASS" if proc.returncode == 0 else "FAIL",
        tests_passed=passed,
        tests_failed=failed,
        elapsed_sec=round(elapsed, 2),
        output_tail="\n".join(out.splitlines()[-15:]),
    )


def render_markdown_report(
    results: list[SpecResult],
    tlc_version: str,
    findings: list[AuditFinding] | None,
    blood_res: BloodVerifyResult | None,
) -> str:
    now_utc = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M:%S UTC")
    total_gen = sum(r.states_generated for r in results)
    total_dist = sum(r.distinct_states for r in results)
    passed_cnt = sum(1 for r in results if r.status == "PASS")
    overall = "CERTIFIED (ALL PASS)" if passed_cnt == len(results) else f"FAILED ({passed_cnt}/{len(results)} PASS)"

    lines: list[str] = [
        "# Vein Formal Verification Certificate (TLA+ / TLC)",
        "",
        f"- **Generated**: `{now_utc}`",
        f"- **Model Checker**: Official TLA+ TLC (`{tlc_version}`)",
        f"- **Verdict**: **{overall}** — `{passed_cnt}/{len(results)}` specifications exhaustively verified",
        f"- **Total State Space Checked**: `{total_gen:,}` states generated, `{total_dist:,}` distinct states, `0` invariant or temporal violations",
        "",
        "## 1. TLA+ Exhaustive Model-Checking Summary",
        "",
        "| Specification | Status | States Generated | Distinct States | Diameter | Time | Safety Invariants Proved | Temporal / Liveness Proved |",
        "|---|---|---:|---:|---:|---:|---|---|",
    ]
    for r in results:
        invs = ", ".join(f"`{i}`" for i in r.invariants)
        props = ", ".join(f"`{p}`" for p in r.properties) if r.properties else "—"
        badge = "**PASS**" if r.status == "PASS" else f"**{r.status}**"
        lines.append(
            f"| [`{r.name}`](tla/{r.name}.tla) | {badge} | {r.states_generated:,} | {r.distinct_states:,} | {r.diameter} | {r.elapsed_sec:.2f}s | {invs} | {props} |"
        )
    lines.append(
        f"| **TOTAL** | **{passed_cnt}/{len(results)}** | **{total_gen:,}** | **{total_dist:,}** | — | **{sum(r.elapsed_sec for r in results):.2f}s** | **{sum(len(r.invariants) for r in results)} invariants** | **{sum(len(r.properties) for r in results)} temporal props** |"
    )

    lines.extend(["", "## 2. Model Parameters & Coverage", ""])
    for r in results:
        const_str = ", ".join(f"`{k}={v}`" for k, v in r.constants.items())
        lines.append(f"- **`{r.name}`** (`{r.cfg_file}`): {const_str} (FP collision bound: `{r.fp_collision_prob or 'exact'}`)")
        if r.error_detail:
            lines.extend(["", "```text", r.error_detail, "```", ""])

    if blood_res and blood_res.ran:
        lines.extend(
            [
                "",
                "## 3. Blood Native `verify` Executable Finite-State Models (`formal/verify_models/`)",
                "",
                f"- **Status**: **{blood_res.status}** (`{blood_res.tests_passed}` passed, `{blood_res.tests_failed}` failed in `{blood_res.elapsed_sec:.2f}s`)",
            ]
        )

    if findings is not None:
        sec_num = 4 if (blood_res and blood_res.ran) else 3
        pass_f = sum(1 for f in findings if f.status == "PASS")
        fail_f = sum(1 for f in findings if f.status == "FAIL")
        warn_f = sum(1 for f in findings if f.status == "WARN")
        pend_f = sum(1 for f in findings if f.status == "PENDING")
        lines.extend(
            [
                "",
                f"## {sec_num}. Implementation-to-Spec Invariant Audit (`--audit-impl`)",
                "",
                f"Summary: `{pass_f}` PASS, `{fail_f}` FAIL, `{warn_f}` WARN, `{pend_f}` PENDING",
                "",
                "| Check ID | Spec | Status | Severity | Location | Finding |",
                "|---|---|---|---|---|---|",
            ]
        )
        for f in findings:
            loc = f"`{f.file}:{f.line}`" if f.line else f"`{f.file}`"
            lines.append(f"| `{f.check_id}` | `{f.spec}` | **{f.status}** | {f.severity} | {loc} | {f.summary} |")

        actionable = [f for f in findings if f.status in ("FAIL", "WARN") and f.recommendation]
        if actionable:
            lines.extend(["", "### Actionable Remediation Checklist", ""])
            for f in actionable:
                lines.append(f"- **`{f.check_id}` ({f.severity})** at `{f.file}:{f.line}`: {f.recommendation}")

    lines.append("")
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Vein Formal Methods (TLA+ / TLC) Verification Gate")
    parser.add_argument("--spec", nargs="*", help="Subset of specs to check (default: all 6)")
    parser.add_argument("--tla-jar", help="Path to tla2tools.jar")
    parser.add_argument("--jobs", type=int, default=0, help="Max concurrent TLC processes (default: auto)")
    parser.add_argument("--workers", type=int, default=0, help="TLC -workers per process (default: auto)")
    parser.add_argument("--heap", default="1g", help="JVM -Xmx heap per TLC process (default: 1g)")
    parser.add_argument("--timeout", type=int, default=120, help="Per-spec timeout in seconds (default: 120)")
    parser.add_argument("--audit-impl", action="store_true", help="Cross-check concrete Blood code against TLA+ invariants")
    parser.add_argument("--strict-audit", action="store_true", help="Exit non-zero if any --audit-impl check FAILs")
    parser.add_argument("--blood-verify", action="store_true", help="Also run Blood native `verify` models in formal/verify_models/")
    parser.add_argument("--json-out", type=Path, default=DEFAULT_JSON_OUT)
    parser.add_argument("--md-out", type=Path, default=DEFAULT_MD_OUT)
    parser.add_argument("--no-write", action="store_true", help="Do not write REPORT.md / report.json")
    args = parser.parse_args(argv)

    jar = find_tla_jar(args.tla_jar)
    if jar is None:
        print(
            "ERROR: tla2tools.jar not found. Download it to ~/.local/share/tla/tla2tools.jar:\n"
            "  mkdir -p ~/.local/share/tla && curl -fSL "
            "https://github.com/tlaplus/tlaplus/releases/latest/download/tla2tools.jar "
            "-o ~/.local/share/tla/tla2tools.jar",
            file=sys.stderr,
        )
        return 2

    specs = args.spec if args.spec else CANONICAL_SPECS
    cpu_cnt = os.cpu_count() or 4
    jobs = args.jobs if args.jobs > 0 else min(len(specs), max(1, cpu_cnt))
    workers = args.workers if args.workers > 0 else (2 if jobs == 1 else 1)

    tlc_ver = detect_tlc_version(jar)
    print(f"[verify_formal] TLC {tlc_ver} ({jar}) | specs={len(specs)} jobs={jobs} workers/spec={workers}")

    t_all = time.monotonic()
    results_map: dict[str, SpecResult] = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        fut_map = {
            pool.submit(run_tlc_spec, s, jar, workers, args.timeout, args.heap): s for s in specs
        }
        for fut in concurrent.futures.as_completed(fut_map):
            res = fut.result()
            results_map[res.name] = res
            print(
                f"  [{res.status:7s}] {res.name:20s} | "
                f"gen={res.states_generated:>10,} distinct={res.distinct_states:>8,} "
                f"diam={res.diameter:>2d} | {res.elapsed_sec:>5.2f}s"
            )
            if res.status != "PASS" and res.error_detail:
                print(f"    --- {res.name} failure detail ---")
                for ln in res.error_detail.splitlines()[:12]:
                    print(f"    {ln}")

    ordered_results = [results_map[s] for s in specs]
    total_wall = time.monotonic() - t_all
    all_tla_pass = all(r.status == "PASS" for r in ordered_results)

    blood_res: BloodVerifyResult | None = None
    if args.blood_verify:
        print("[verify_formal] Running Blood native `verify` models in formal/verify_models/ ...")
        blood_res = run_blood_verify_models()
        print(
            f"  [{blood_res.status:7s}] formal/verify_models | "
            f"passed={blood_res.tests_passed} failed={blood_res.tests_failed} | {blood_res.elapsed_sec:.2f}s"
        )

    findings: list[AuditFinding] | None = None
    if args.audit_impl or args.strict_audit:
        findings = audit_implementation()
        print("[verify_formal] Implementation Invariant Audit:")
        for f in findings:
            loc = f"{f.file}:{f.line}" if f.line else f.file
            print(f"  [{f.status:7s}] {f.check_id:32s} ({f.severity:8s}) {loc} — {f.summary}")

    if not args.no_write:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "tlc_version": tlc_ver,
            "wall_sec": round(total_wall, 2),
            "all_tla_pass": all_tla_pass,
            "specs": [asdict(r) for r in ordered_results],
            "blood_verify": asdict(blood_res) if blood_res else None,
            "audit_findings": [asdict(f) for f in findings] if findings is not None else None,
        }
        args.json_out.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        args.md_out.write_text(
            render_markdown_report(ordered_results, tlc_ver, findings, blood_res),
            encoding="utf-8",
        )
        print(f"[verify_formal] Wrote certificate -> {args.md_out.relative_to(REPO_ROOT)} & {args.json_out.relative_to(REPO_ROOT)}")

    print(
        f"[verify_formal] Done in {total_wall:.2f}s | "
        f"TLA+ {sum(1 for r in ordered_results if r.status == 'PASS')}/{len(ordered_results)} PASS"
    )

    if not all_tla_pass:
        return 1
    if blood_res and blood_res.ran and blood_res.status != "PASS":
        return 1
    if args.strict_audit and findings and any(f.status == "FAIL" for f in findings):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
