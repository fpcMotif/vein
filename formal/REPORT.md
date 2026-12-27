# Vein Formal Verification Certificate (TLA+ / TLC)

- **Generated**: `2026-12-27 14:02:10 UTC`
- **Model Checker**: Official TLA+ TLC (`2026.12.27.014309`)
- **Verdict**: **CERTIFIED (ALL PASS)** — `6/6` specifications exhaustively verified
- **Total State Space Checked**: `1,129,238` states generated, `278,589` distinct states, `0` invariant or temporal violations

## 1. TLA+ Exhaustive Model-Checking Summary

| Specification | Status | States Generated | Distinct States | Diameter | Time | Safety Invariants Proved | Temporal / Liveness Proved |
|---|---|---:|---:|---:|---:|---|---|
| [`GcMarkSweep`](tla/GcMarkSweep.tla) | **PASS** | 23,874 | 16,207 | 27 | 11.01s | `TypeOK`, `NoDanglingRef`, `NoFreeListCorruption`, `NoLeakedMarks`, `SweepSafety` | `GcTerminates`, `CompleteReclamation` |
| [`HiddenClassIC`](tla/HiddenClassIC.tla) | **PASS** | 944,162 | 212,260 | 11 | 54.25s | `TypeOK`, `DictFallbackPreservation`, `ICSoundness`, `EpochSafety`, `ICCapacityInvariant` | `QuiescentTermination` |
| [`EventLoopOrder`](tla/EventLoopOrder.tla) | **PASS** | 41,251 | 12,683 | 14 | 6.99s | `TypeOK`, `NextTickBeforeMicrotasks`, `MicrotaskCheckpointDrain`, `PromiseSingleSettlement`, `RefCountConsistency`, `CheckBeforeTimerAfterIO` | `PromiseMonotonicity`, `CleanTermination` |
| [`DomTreeInvariants`](tla/DomTreeInvariants.tla) | **PASS** | 55,631 | 5,799 | 7 | 9.61s | `TypeOK`, `TreeAcyclicity`, `DoublyLinkedConsistency`, `DirtyPropagationInvariant`, `NoDeadReachability`, `EventPathSoundness` | `EventualDirtyFlush` |
| [`Html5ParserSafety`](tla/Html5ParserSafety.tla) | **PASS** | 26,617 | 16,545 | 21 | 6.51s | `TypeOK`, `StackHtmlRootInvariant`, `FormattingListIntegrity`, `AAABoundsInvariant`, `TokenizerStateConsistency` | `BoundedTermination` |
| [`VmTrampoline`](tla/VmTrampoline.tla) | **PASS** | 37,703 | 15,095 | 7 | 4.99s | `TypeOK`, `StackFrameDiscipline`, `ReentrantBarrierIntegrity`, `UpvalueSoundness`, `ExceptionHandlerIntegrity`, `CleanExitState` | `TrampolineTerminates` |
| **TOTAL** | **6/6** | **1,129,238** | **278,589** | — | **93.36s** | **33 invariants** | **8 temporal props** |

## 2. Model Parameters & Coverage

- **`GcMarkSweep`** (`formal/tla/GcMarkSweep.cfg`): `MAX_SLOTS=3`, `ROOT_KINDS={"reg", "frame", "global", "upval", "microtask", "temp"}`, `MAX_MUT_OPS=4` (FP collision bound: `6.7E-12`)
- **`HiddenClassIC`** (`formal/tla/HiddenClassIC.cfg`): `OBJS={1, 2, 3}`, `PROPS={"a", "b"}`, `VALS={1, 2}`, `IC_PROP="a"`, `MAX_SHAPE_PROPS=2`, `IC_MAX_ENTRIES=4`, `MAX_MUTATIONS=3` (FP collision bound: `8.4E-9`)
- **`EventLoopOrder`** (`formal/tla/EventLoopOrder.cfg`): `TIMERS={1, 2}`, `PROMISES={1, 2}`, `PVALS={1, 2}`, `MAX_TIME=2`, `MAX_SPAWNS=3` (FP collision bound: `2.0E-11`)
- **`DomTreeInvariants`** (`formal/tla/DomTreeInvariants.cfg`): `MAX_NODE=3`, `MAX_OPS=5` (FP collision bound: `1.6E-11`)
- **`Html5ParserSafety`** (`formal/tla/Html5ParserSafety.cfg`): `MAX_TOKENS=5`, `AAA_OUTER_MAX=8`, `AAA_INNER_MAX=3` (FP collision bound: `9.0E-12`)
- **`VmTrampoline`** (`formal/tla/VmTrampoline.cfg`): `MAX_DEPTH=3`, `FRAME_REGS=2`, `UPVAL_IDS={1, 2}`, `HANDLER_IDS={1, 2}`, `MAX_OPS=5` (FP collision bound: `1.9E-11`)

## 3. Blood Native `verify` Executable Finite-State Models (`formal/verify_models/`)

- **Status**: **PASS** (`5` passed, `0` failed in `2.30s`)

## 4. Implementation-to-Spec Invariant Audit (`--audit-impl`)

Summary: `28` PASS, `0` FAIL, `0` WARN, `0` PENDING

| Check ID | Spec | Status | Severity | Location | Finding |
|---|---|---|---|---|---|
| `GC-WORKLIST-ITER` | `GcMarkSweep` | **PASS** | HIGH | `pkg/js_vm/heap.blood:1040` | Iterative mark worklist drain (constant stack depth, cycle-safe) |
| `GC-ROOTS-ALL-6` | `GcMarkSweep` | **PASS** | CRITICAL | `pkg/js_vm/vm.blood:340` | All 6 VM root categories + intrinsic protos & const pools marked in Vm.gc_collect |
| `GC-IC-PROTO-HOLDER-SAFE` | `GcMarkSweep` | **PASS** | CRITICAL | `pkg/js_vm/heap.blood:1273` | IcSlot.proto_holder safely invalidated/rooted across GC sweep |
| `GC-FORIN-STRESS-ROOTING` | `GcMarkSweep` | **PASS** | HIGH | `pkg/js_vm/vm.blood:6096` | Op.ForInInit properly roots/defers GC across string allocations |
| `GC-COLLECT-KEYS-STRESS-ROOTING` | `GcMarkSweep` | **PASS** | HIGH | `pkg/js_vm/builtins_object.blood:105` | `collect_own_keys_str` properly roots/defers GC across string allocations |
| `IC-CONSTANTS-SYNC` | `HiddenClassIC` | **PASS** | MEDIUM | `pkg/js_vm/shape.blood:18` | Shape/IC constants match formal spec (`MAX_SHAPE_PROPS=64`, `IC_MAX_ENTRIES=4`, `ROOT_SHAPE_ID=0`) |
| `IC-RECEIVER-PROTO-GUARD` | `HiddenClassIC` | **PASS** | CRITICAL | `pkg/js_vm/vm.blood:3107` | Prototype IC fast-path guards receiver `proto` identity (prevents cross-class collision) |
| `IC-DICT-TRANSITION-EPOCH` | `HiddenClassIC` | **PASS** | CRITICAL | `pkg/js_vm/heap.blood:835` | `Heap.transition_to_dict` bumps `proto_epoch` on prototype objects |
| `IC-FAST-PATH-EXOTIC-GUARDS` | `HiddenClassIC` | **PASS** | HIGH | `pkg/js_vm/vm.blood:3229` | `get_prop_ic`/`set_prop_ic` fast-paths guard `extensible` and exotic `Array`/`Arguments` `.length` |
| `IC-DEFINE-PROP-ATTRS` | `HiddenClassIC` | **PASS** | MEDIUM | `pkg/js_vm/heap.blood:885` | `Heap.define_own_prop` handles attribute transitions on existing shape properties |
| `PROTO-SET-CYCLE-GUARD` | `HiddenClassIC` | **PASS** | MEDIUM | `pkg/js_vm/builtins_object.blood:688` | `Object.setPrototypeOf` rejects prototype cycles & non-extensible mutations (ECMA-262 §10.1.2.1) |
| `EL-NEXTTICK-BEFORE-MICROTASK` | `EventLoopOrder` | **PASS** | CRITICAL | `pkg/node_rt/event_loop.blood:331` | `EventLoop.pop_microstep` strictly drains `next_ticks` before `microtasks` |
| `EL-MICROTASK-CHECKPOINT` | `EventLoopOrder` | **PASS** | CRITICAL | `pkg/node_rt/event_loop.blood:437` | `EventLoop.next_ready` enforces microtask checkpoint before Timers/Check/Close phases |
| `EL-CLEAR-IMMEDIATE-REFCOUNT` | `EventLoopOrder` | **PASS** | CRITICAL | `pkg/node_rt/event_loop.blood:289` | `EventLoop.clear_immediate` validates pending immediate membership before decrementing ref count |
| `DOM-DIRTY-CONSTANTS` | `DomTreeInvariants` | **PASS** | MEDIUM | `pkg/dom/node.blood:12` | DOM dirty bitmask constants match formal spec (`STYLE=1, LAYOUT=2, PAINT=4, SUBTREE_STYLE=8, SUBTREE_LAYOUT=16`) |
| `DOM-ACYCLICITY-GUARDS` | `DomTreeInvariants` | **PASS** | CRITICAL | `pkg/dom/arena.blood:669` | `insert_before` and `reparent_children` enforce `TreeAcyclicity` via `dom.contains(...)` |
| `DOM-ROOT-NOT-INSERTABLE` | `DomTreeInvariants` | **PASS** | HIGH | `pkg/dom/arena.blood:669` | `DomArena.insert_before` rejects inserting Document / `dom.root` as a child (WHATWG DOM §4.2.4) |
| `DOM-SPLICE-REPARENT-DIRTY-SUBTREE` | `DomTreeInvariants` | **PASS** | HIGH | `pkg/dom/arena.blood:669` | `insert_before(fragment)` and `reparent_children` set `DIRTY_SUBTREE_*` on receiving parent |
| `DOM-CLONE-NODE-DIRTY-SUBTREE` | `DomTreeInvariants` | **PASS** | HIGH | `pkg/dom/arena.blood:874` | `DomArena.clone_node` preserves `DirtyPropagationInvariant` on cloned subtrees |
| `HTML-TOKENIZER-PRESENT` | `Html5ParserSafety` | **PASS** | INFO | `pkg/html/tokenizer.blood:1` | HTML5 80-state tokenizer present in `pkg/html/tokenizer.blood` |
| `HTML-AAA-BOUNDS-8-3` | `Html5ParserSafety` | **PASS** | CRITICAL | `pkg/html/tree_core.blood:1328` | HTML5 TreeBuilder enforces WHATWG §13.2.6.4.7 AAA (`AAA_OUTER_MAX=8`, `AAA_INNER_MAX=3`), `NOAH_ARK_LIMIT=3`, and `fmt_soe_idx == 0` root guard |
| `HTML-FOSTER-PARENTING-BOUNDED` | `Html5ParserSafety` | **PASS** | HIGH | `pkg/html/tree_tables.blood:60` | HTML5 Table insertion modes preserve `foster_parenting` save/restore scoping & AFE marker clearing |
| `VM-REENTRANT-HOST-STACK` | `VmTrampoline` | **PASS** | CRITICAL | `pkg/js_vm/vm.blood:100` | Host-call trampoline resume state stored on a stack (re-entry safe) |
| `VM-START-PROTO-STOP-DEPTH` | `VmTrampoline` | **PASS** | CRITICAL | `pkg/js_vm/vm.blood:2960` | `Vm.start_proto` captures `stop_depth = vm.frames.len()` before pushing frame (safe for re-entrant `require()` / `$262.evalScript`) |
| `VM-UNWIND-PC-BOUNDARY` | `VmTrampoline` | **PASS** | HIGH | `pkg/js_vm/vm.blood:2059` | `unwind_exception` handles pre-incremented PC & innermost handler selection cleanly |
| `VM-UPVALUE-CLOSE-ON-POP` | `VmTrampoline` | **PASS** | CRITICAL | `pkg/js_vm/vm.blood:1370` | `vm.close_upvalues_from(base)` enforced on all 8 frame pop sites (implicit return, Op.Return, unwind_exception) |
| `VM-AWAIT-UPVALUE-REOPEN` | `VmTrampoline` | **PASS** | CRITICAL | `pkg/js_vm/vm.blood:1248` | `GeneratorData.saved_upvals` GC-rooted in `drain_marks`, cleared on sweep, captured on `Yield`/`Await`, and reopened on generator/async resume |
| `DOM-WRAPPER-ROOT-RECYCLE` | `GcMarkSweep` | **PASS** | HIGH | `pkg/browser/dom_js_bridge.blood:225` | `BrowserDomBridge.release_subtree` & `free_root_slots` recycle `vm.pinned_roots` slots and unlink replaced DOM subtrees (O(live) GC roots) |
