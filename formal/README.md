# Vein Formal Verification Suite (TLA+ / TLC + Blood `verify`)

Vein uses **two complementary formal methods layers** to verify every safety- and liveness-critical state machine at each milestone and final release:

1. **Exhaustive TLA+ Specifications (`formal/tla/*.tla` + `*.cfg`)** checked with the official **TLA+ TLC model checker** (`tla2tools.jar`).
2. **Executable Blood Native `verify` Finite-State Models (`formal/verify_models/`)** with fail-first mutation gates (`verify.breaks`) proving our invariants catch concrete engine bugs.
3. **Code-to-Spec Invariant Auditor (`tools/verify_formal.py --audit-impl`)** cross-checking constants, guards, and invariants in `pkg/{js_vm,dom,html,node_rt,browser}` against the verified TLA+ model assumptions so code and formal specs never drift.

## Quick Start (Milestone & Release Gate)

```bash
# Run all 6 TLA+ specs in parallel + Blood verify models + implementation audit
python3 tools/verify_formal.py --audit-impl --blood-verify

# Strict CI release gate (fails non-zero if any TLA+ spec OR impl audit check fails)
python3 tools/verify_formal.py --audit-impl --strict-audit --blood-verify

# Run a single TLA+ specification
python3 tools/verify_formal.py --spec VmTrampoline

# Run Blood native finite-state models directly
(cd formal/verify_models && blood check && blood lint && blood test)
```

TLC (`tla2tools.jar`) is auto-discovered from `$TLA2TOOLS_JAR`, `~/.local/share/tla/tla2tools.jar`, `/opt/tla/tla2tools.jar`, or `/tmp/tla2tools.jar`.

## Verified Specifications (`formal/tla/`)

| Spec | Subsystem | Safety Invariants | Temporal / Liveness |
|---|---|---|---|
| `GcMarkSweep.tla` | `pkg/js_vm/{heap,vm}.blood`, `pkg/browser/dom_js_bridge.blood` | `TypeOK`, `NoDanglingRef`, `NoFreeListCorruption`, `NoLeakedMarks`, `SweepSafety` | `GcTerminates`, `CompleteReclamation` |
| `HiddenClassIC.tla` | `pkg/js_vm/{shape,heap,bytecode,vm}.blood` | `TypeOK`, `DictFallbackPreservation`, `ICSoundness`, `EpochSafety`, `ICCapacityInvariant` | `QuiescentTermination` |
| `EventLoopOrder.tla` | `pkg/node_rt/event_loop.blood`, `PromiseState` | `TypeOK`, `NextTickBeforeMicrotasks`, `MicrotaskCheckpointDrain`, `PromiseSingleSettlement`, `RefCountConsistency`, `CheckBeforeTimerAfterIO` | `PromiseMonotonicity`, `CleanTermination` |
| `DomTreeInvariants.tla` | `pkg/dom/{node,arena,events}.blood` | `TypeOK`, `TreeAcyclicity`, `DoublyLinkedConsistency`, `DirtyPropagationInvariant`, `NoDeadReachability`, `EventPathSoundness` | `EventualDirtyFlush` |
| `Html5ParserSafety.tla` | `pkg/html/{tokenizer,tree_core,tree_tables}.blood` | `TypeOK`, `StackHtmlRootInvariant`, `FormattingListIntegrity`, `AAABoundsInvariant`, `TokenizerStateConsistency` | `BoundedTermination` |
| `VmTrampoline.tla` | `pkg/js_vm/vm.blood` | `TypeOK`, `StackFrameDiscipline`, `ReentrantBarrierIntegrity`, `UpvalueSoundness`, `ExceptionHandlerIntegrity`, `CleanExitState` | `TrampolineTerminates` |

See [`formal/REPORT.md`](REPORT.md) (and machine-readable [`formal/report.json`](report.json)) for the latest Formal Verification Certificate.
