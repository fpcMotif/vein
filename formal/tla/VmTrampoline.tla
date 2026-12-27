-------------------------- MODULE VmTrampoline ----------------------------
(*
 * Formal TLA+ Specification of Vein's Pure VM `VmYield { Done, Throw, HostCall }`
 * Trampoline with Re-Entrant `call_js_function`, Nested Exception Unwinding
 * (`EnterTry` / `LeaveTry`), and Open/Closed Upvalue Lifecycle.
 *
 * Models:
 *   - pkg/js_vm/vm.blood (VmYield, CallFrame, push_js_frame, close_upvalues_from,
 *       unwind_exception, start_proto, resume_host_return, resume_host_throw,
 *       call_js_function)
 *
 * NOTE: Uses a `host_stack` (and `reentry_stack`) for suspended host-call resume
 * state — proving why scalar `pending_host_*` fields break under re-entrant
 * `call_js_function` (BUG-JS-5)!
 *
 * Verified Safety Invariants:
 *   - TypeOK
 *   - StackFrameDiscipline      (frame depth, contiguous register windows, host stack bounds)
 *   - UpvalueSoundness          (every open upvalue strictly points inside a live register window)
 *   - ExceptionHandlerIntegrity (caught throws unwind to exact innermost handler frame & height)
 *   - CleanExitState            (Done/UncaughtThrow leaves empty frames, reg_len=0, no open upvals)
 *
 * Verified Temporal Liveness Property:
 *   - TrampolineTerminates      (arbitrary nested host yields/re-entry/throws eventually settle)
 *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    MAX_DEPTH,      \* Max call frame depth (e.g., 3)
    FRAME_REGS,     \* Registers per frame window (e.g., 2)
    UPVAL_IDS,      \* Upvalue pool IDs, e.g. {1, 2}
    HANDLER_IDS,    \* Distinct try-handler IDs, e.g. {1, 2}
    MAX_OPS         \* Operation budget for finite execution & termination liveness

MAX_REGS == MAX_DEPTH * FRAME_REGS

VARIABLES
    vm_state,           \* "Running" | "YieldedHost" | "Done" | "UncaughtThrow"
    frames,             \* Seq([base: Nat, reg_count: Nat, dst_reg: Nat, try_stack: Seq(HANDLER_IDS)])
    reg_len,            \* 0..MAX_REGS
    active_stop_depth,  \* 0..MAX_DEPTH (barrier for current run_loop_until)

    \* Stack of suspended HostCall trampoline frames & re-entrant call barriers
    host_stack,         \* Seq([stop_depth: Nat, caller_depth: Nat, dst_reg: Nat])
    reentry_stack,      \* Seq(0..MAX_DEPTH) saved active_stop_depth on host -> JS re-entry

    \* Open / Closed Upvalues
    upval_alloc,        \* [UPVAL_IDS -> BOOLEAN]
    upval_open,         \* [UPVAL_IDS -> BOOLEAN]
    upval_slot,         \* [UPVAL_IDS -> 0..(MAX_REGS - 1)]
    open_upvals,        \* SUBSET UPVAL_IDS

    \* Exception unwind verification ghost state
    last_catch_ok,      \* BOOLEAN
    ops_left            \* 0..MAX_OPS

vars == <<vm_state, frames, reg_len, active_stop_depth, host_stack, reentry_stack,
          upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok, ops_left>>

-----------------------------------------------------------------------------
(* Helper Operators *)

PopSeq(s) == SubSeq(s, 1, Len(s) - 1)
TopSeq(s) == s[Len(s)]

\* Highest frame index `> stop_depth` that has a non-empty `try_stack`, or 0 if uncaught.
InnermostCatchFrame(fseq, stop_d) ==
    LET candidates == { i \in (stop_d + 1)..Len(fseq) : Len(fseq[i].try_stack) > 0 }
    IN  IF candidates = {} THEN 0
        ELSE CHOOSE i \in candidates : \A j \in candidates : j <= i

\* Close every open upvalue pointing at stack slot >= `from_slot`
CloseUpvalsFrom(from_slot) ==
    LET to_close == { u \in open_upvals : upval_slot[u] >= from_slot }
    IN  /\ open_upvals' = open_upvals \ to_close
        /\ upval_open' = [u \in UPVAL_IDS |-> IF u \in to_close THEN FALSE ELSE upval_open[u]]
        /\ upval_slot' = [u \in UPVAL_IDS |-> IF u \in to_close THEN 0 ELSE upval_slot[u]]

\* Unwind an exception through `frames` down to `stop_d`, updating frames/reg_len/upvals/vm_state.
UnwindTo(stop_d, next_reentry, next_host) ==
    LET catch_idx == InnermostCatchFrame(frames, stop_d)
    IN  IF catch_idx > 0
        THEN \* Caught in frame `catch_idx` by innermost handler TopSeq(frames[catch_idx].try_stack)!
             LET target_frame == frames[catch_idx]
                 new_reg_len == target_frame.base + target_frame.reg_count
                 popped_try == PopSeq(target_frame.try_stack)
                 updated_frame == [target_frame EXCEPT !.try_stack = popped_try]
                 new_frames == [i \in 1..catch_idx |->
                                 IF i = catch_idx THEN updated_frame ELSE frames[i]]
             IN  /\ frames' = new_frames
                 /\ reg_len' = new_reg_len
                 /\ CloseUpvalsFrom(new_reg_len)
                 /\ vm_state' = "Running"
                 /\ active_stop_depth' = stop_d
                 /\ reentry_stack' = next_reentry
                 /\ host_stack' = next_host
                 /\ last_catch_ok' =
                     /\ catch_idx > stop_d
                     /\ catch_idx <= Len(frames)
                     /\ \A k \in (catch_idx + 1)..Len(frames) : Len(frames[k].try_stack) = 0
                     /\ Len(updated_frame.try_stack) = Len(target_frame.try_stack) - 1
                     /\ new_reg_len = target_frame.base + target_frame.reg_count
        ELSE \* Uncaught down to `stop_d`: unwind all frames above `stop_d`
             LET new_frames == SubSeq(frames, 1, stop_d)
                 new_reg_len == IF stop_d = 0 THEN 0
                                ELSE frames[stop_d].base + frames[stop_d].reg_count
             IN  /\ frames' = new_frames
                 /\ reg_len' = new_reg_len
                 /\ CloseUpvalsFrom(new_reg_len)
                 /\ host_stack' = next_host
                 /\ last_catch_ok' = TRUE
            \* Uncaught inside re-entrant call_js_function / start_proto -> returns Throw to host!
                 /\ IF Len(next_reentry) > 0
                    THEN
                         /\ vm_state' = "YieldedHost"
                         /\ active_stop_depth' = TopSeq(next_reentry).saved_stop
                         /\ reentry_stack' = PopSeq(next_reentry)
                    ELSE \* Top-level uncaught exception
                         /\ vm_state' = "UncaughtThrow"
                         /\ active_stop_depth' = 0
                         /\ reentry_stack' = << >>

-----------------------------------------------------------------------------
(* Initial State: top-level script frame active at depth 1 *)

Init ==
    /\ vm_state = "Running"
    /\ frames = << [base |-> 0, reg_count |-> FRAME_REGS, dst_reg |-> 0, try_stack |-> << >>] >>
    /\ reg_len = FRAME_REGS
    /\ active_stop_depth = 0
    /\ host_stack = << >>
    /\ reentry_stack = << >>
    /\ upval_alloc = [u \in UPVAL_IDS |-> FALSE]
    /\ upval_open = [u \in UPVAL_IDS |-> FALSE]
    /\ upval_slot = [u \in UPVAL_IDS |-> 0]
    /\ open_upvals = {}
    /\ last_catch_ok = TRUE
    /\ ops_left = MAX_OPS

-----------------------------------------------------------------------------
(* VM Bytecode Execution Actions *)

\* Call a JS function: push a new contiguous register-window frame
JsCall(dst) ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) < MAX_DEPTH
    /\ dst \in 0..(FRAME_REGS - 1)
    /\ LET new_f == [base |-> reg_len, reg_count |-> FRAME_REGS, dst_reg |-> dst, try_stack |-> << >>]
       IN  /\ frames' = Append(frames, new_f)
           /\ reg_len' = reg_len + FRAME_REGS
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<vm_state, active_stop_depth, host_stack, reentry_stack,
                   upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok>>

\* Capture an open upvalue pointing inside the top frame's register window
CaptureUpval(u, reg_off) ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) > 0
    /\ ~upval_alloc[u]
    /\ reg_off \in 0..(FRAME_REGS - 1)
    /\ LET slot == TopSeq(frames).base + reg_off
       IN  /\ upval_alloc' = [upval_alloc EXCEPT ![u] = TRUE]
           /\ upval_open' = [upval_open EXCEPT ![u] = TRUE]
           /\ upval_slot' = [upval_slot EXCEPT ![u] = slot]
           /\ open_upvals' = open_upvals \cup {u}
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<vm_state, frames, reg_len, active_stop_depth, host_stack,
                   reentry_stack, last_catch_ok>>

\* Explicit CloseUpval opcode for block scope exit inside current frame
CloseUpvalLocal(reg_off) ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) > 0
    /\ reg_off \in 0..(FRAME_REGS - 1)
    /\ \E u \in open_upvals : upval_slot[u] >= TopSeq(frames).base + reg_off
    /\ CloseUpvalsFrom(TopSeq(frames).base + reg_off)
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<vm_state, frames, reg_len, active_stop_depth, host_stack,
                   reentry_stack, upval_alloc, last_catch_ok>>

\* EnterTry: push handler ID onto top frame's try_stack (supports nested try!)
EnterTry(h) ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) > 0
    /\ Len(TopSeq(frames).try_stack) < Cardinality(HANDLER_IDS)
    /\ LET idx == Len(frames)
           cur == frames[idx]
       IN  frames' = [frames EXCEPT ![idx] = [cur EXCEPT !.try_stack = Append(cur.try_stack, h)]]
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<vm_state, reg_len, active_stop_depth, host_stack, reentry_stack,
                   upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok>>

\* LeaveTry: pop innermost handler on normal try-block exit
LeaveTry ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) > 0
    /\ Len(TopSeq(frames).try_stack) > 0
    /\ LET idx == Len(frames)
           cur == frames[idx]
       IN  frames' = [frames EXCEPT ![idx] = [cur EXCEPT !.try_stack = PopSeq(cur.try_stack)]]
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<vm_state, reg_len, active_stop_depth, host_stack, reentry_stack,
                   upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok>>

\* Return from top JS frame: closes frame upvalues, truncates reg window, pops frame.
\* Respects active_stop_depth so re-entrant call_js_function / start_proto cleanly returns .Done to host!
JsReturn ==
    /\ vm_state = "Running"
    /\ Len(frames) > active_stop_depth
    /\ LET top == TopSeq(frames)
           new_frames == PopSeq(frames)
       IN  /\ CloseUpvalsFrom(top.base)
           /\ reg_len' = top.base
           /\ frames' = new_frames
           /\ IF Len(new_frames) <= active_stop_depth
              THEN IF Len(reentry_stack) > 0
                   THEN \* Return .Done to host that invoked call_js_function or start_proto
                        /\ vm_state' = "YieldedHost"
                        /\ active_stop_depth' = TopSeq(reentry_stack).saved_stop
                        /\ reentry_stack' = PopSeq(reentry_stack)
                   ELSE \* Top-level script completed!
                        /\ vm_state' = "Done"
                        /\ active_stop_depth' = 0
                        /\ reentry_stack' = << >>
              ELSE /\ UNCHANGED <<vm_state, active_stop_depth, reentry_stack>>
    /\ UNCHANGED <<host_stack, upval_alloc, last_catch_ok, ops_left>>

\* Throw exception inside JS frame: unwinds to innermost active handler or yields .Throw!
JsThrow ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) > active_stop_depth
    /\ UnwindTo(active_stop_depth, reentry_stack, host_stack)
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<upval_alloc>>

-----------------------------------------------------------------------------
(* Host-Call Trampoline & Re-Entrant `call_js_function` / `start_proto` Actions *)

\* YieldHostCall: JS invokes a host function (>= HOST_FN_ID_BASE).
\* Pushes caller resume context onto `host_stack` (preventing nested clobber!).
YieldHostCall(dst) ==
    /\ vm_state = "Running"
    /\ ops_left > 0
    /\ Len(frames) > active_stop_depth
    /\ Len(host_stack) < MAX_DEPTH
    /\ dst \in 0..(FRAME_REGS - 1)
    /\ LET rec == [stop_depth |-> active_stop_depth, caller_depth |-> Len(frames), dst_reg |-> dst]
       IN  host_stack' = Append(host_stack, rec)
    /\ vm_state' = "YieldedHost"
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<frames, reg_len, active_stop_depth, reentry_stack,
                   upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok>>

\* HostReentrantCallJs: While handling a HostCall, host calls back into JS
\* via `vm.call_js_function(...)` (e.g. Array.sort comparator, EventTarget listener).
HostReentrantCallJs ==
    /\ vm_state = "YieldedHost"
    /\ ops_left > 0
    /\ Len(host_stack) > 0
    /\ Len(frames) < MAX_DEPTH
    /\ LET new_stop == Len(frames)
           new_f == [base |-> reg_len, reg_count |-> FRAME_REGS, dst_reg |-> 0, try_stack |-> << >>]
           entry == [saved_stop |-> active_stop_depth, barrier |-> new_stop, kind |-> "call_js"]
       IN  /\ reentry_stack' = Append(reentry_stack, entry)
           /\ active_stop_depth' = new_stop
           /\ frames' = Append(frames, new_f)
           /\ reg_len' = reg_len + FRAME_REGS
           /\ vm_state' = "Running"
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<host_stack, upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok>>

\* HostReentrantStartProto: While handling a HostCall (e.g. CJS `require()` / `$262.evalScript`),
\* host evaluates a compiled script/module via `vm.start_proto(proto)`.
\* MUST capture `stop_depth = Len(frames)` before pushing (NEVER hardcode `0` — BUG-JS-10!).
HostReentrantStartProto ==
    /\ vm_state = "YieldedHost"
    /\ ops_left > 0
    /\ Len(host_stack) > 0
    /\ Len(frames) < MAX_DEPTH
    /\ LET new_stop == Len(frames)
           new_f == [base |-> reg_len, reg_count |-> FRAME_REGS, dst_reg |-> 0, try_stack |-> << >>]
           entry == [saved_stop |-> active_stop_depth, barrier |-> new_stop, kind |-> "start_proto"]
       IN  /\ reentry_stack' = Append(reentry_stack, entry)
           /\ active_stop_depth' = new_stop
           /\ frames' = Append(frames, new_f)
           /\ reg_len' = reg_len + FRAME_REGS
           /\ vm_state' = "Running"
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<host_stack, upval_alloc, upval_open, upval_slot, open_upvals, last_catch_ok>>

\* HostResumeReturn: Host finishes handling the innermost HostCall and resumes VM!
HostResumeReturn ==
    /\ vm_state = "YieldedHost"
    /\ Len(host_stack) > 0
    /\ LET h == TopSeq(host_stack)
       IN  /\ Len(frames) = h.caller_depth   \* Any re-entrant JS call or start_proto has returned/unwound
           /\ host_stack' = PopSeq(host_stack)
           /\ active_stop_depth' = h.stop_depth
           /\ vm_state' = "Running"
    /\ UNCHANGED <<frames, reg_len, reentry_stack, upval_alloc, upval_open,
                   upval_slot, open_upvals, last_catch_ok, ops_left>>

\* HostResumeThrow: Host rejects the innermost HostCall with an exception!
HostResumeThrow ==
    /\ vm_state = "YieldedHost"
    /\ ops_left > 0
    /\ Len(host_stack) > 0
    /\ LET h == TopSeq(host_stack)
       IN  /\ Len(frames) = h.caller_depth
           /\ UnwindTo(h.stop_depth, reentry_stack, PopSeq(host_stack))
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<upval_alloc>>

TerminalStutter ==
    /\ vm_state \in {"Done", "UncaughtThrow"}
    /\ UNCHANGED vars

-----------------------------------------------------------------------------
(* Next-State Relation & Fairness *)

Next ==
    \/ \E d \in 0..(FRAME_REGS - 1) : JsCall(d)
    \/ \E u \in UPVAL_IDS, r \in 0..(FRAME_REGS - 1) : CaptureUpval(u, r)
    \/ \E r \in 0..(FRAME_REGS - 1) : CloseUpvalLocal(r)
    \/ \E h \in HANDLER_IDS : EnterTry(h)
    \/ LeaveTry
    \/ JsReturn
    \/ JsThrow
    \/ \E d \in 0..(FRAME_REGS - 1) : YieldHostCall(d)
    \/ HostReentrantCallJs
    \/ HostReentrantStartProto
    \/ HostResumeReturn
    \/ HostResumeThrow
    \/ TerminalStutter

\* Weak fairness on returning / resuming guarantees every call chain terminates.
Fairness ==
    /\ WF_vars(JsReturn)
    /\ WF_vars(HostResumeReturn)

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
(* Safety Invariants *)

TypeOK ==
    /\ vm_state \in {"Running", "YieldedHost", "Done", "UncaughtThrow"}
    /\ Len(frames) <= MAX_DEPTH
    /\ reg_len \in 0..MAX_REGS
    /\ active_stop_depth \in 0..MAX_DEPTH
    /\ Len(host_stack) <= MAX_DEPTH
    /\ Len(reentry_stack) <= MAX_DEPTH
    /\ \A i \in 1..Len(reentry_stack) :
        /\ reentry_stack[i].saved_stop \in 0..MAX_DEPTH
        /\ reentry_stack[i].barrier \in 1..MAX_DEPTH
        /\ reentry_stack[i].kind \in {"call_js", "start_proto"}
    /\ upval_alloc \in [UPVAL_IDS -> BOOLEAN]
    /\ upval_open \in [UPVAL_IDS -> BOOLEAN]
    /\ upval_slot \in [UPVAL_IDS -> 0..(MAX_REGS - 1)]
    /\ open_upvals \subseteq UPVAL_IDS
    /\ last_catch_ok \in BOOLEAN
    /\ ops_left \in 0..MAX_OPS

\* 1. StackFrameDiscipline:
\*    Call frames form contiguous, non-overlapping register windows covering 0..reg_len-1,
\*    and host_stack / active_stop_depth stay strictly bounded by current frame depth.
StackFrameDiscipline ==
    /\ Len(frames) <= MAX_DEPTH
    /\ IF Len(frames) = 0
       THEN reg_len = 0
       ELSE /\ frames[1].base = 0
            /\ \A i \in 1..Len(frames) :
                /\ frames[i].reg_count = FRAME_REGS
                /\ frames[i].dst_reg < FRAME_REGS
            /\ \A i \in 1..(Len(frames) - 1) :
                frames[i + 1].base = frames[i].base + frames[i].reg_count
            /\ reg_len = frames[Len(frames)].base + frames[Len(frames)].reg_count
    /\ (vm_state = "Running") => active_stop_depth <= Len(frames)
    /\ \A i \in 1..Len(host_stack) :
        /\ host_stack[i].caller_depth <= Len(frames)
        /\ host_stack[i].stop_depth < host_stack[i].caller_depth
        /\ host_stack[i].dst_reg < FRAME_REGS
    /\ \A i \in 1..(Len(host_stack) - 1) :
        host_stack[i].caller_depth <= host_stack[i + 1].caller_depth

\* 2. ReentrantBarrierIntegrity (prevents BUG-JS-10: nested start_proto / call_js_function
\*    running past its stop_depth barrier into suspended outer HostCall frames!):
ReentrantBarrierIntegrity ==
    /\ (Len(reentry_stack) > 0) =>
        /\ Len(host_stack) >= Len(reentry_stack)
        /\ active_stop_depth = TopSeq(reentry_stack).barrier
        /\ active_stop_depth > 0
        /\ Len(frames) >= TopSeq(host_stack).caller_depth
    /\ \A i \in 1..Len(reentry_stack) :
        reentry_stack[i].barrier > reentry_stack[i].saved_stop

\* 3. UpvalueSoundness:
\*    Popping a frame ALWAYS closes every open upvalue in its register window —
\*    zero dangling stack slot references ever exist!
UpvalueSoundness ==
    /\ \A u \in UPVAL_IDS :
        /\ (u \in open_upvals) <=> upval_open[u]
        /\ upval_open[u] => upval_alloc[u]
        /\ upval_open[u] => upval_slot[u] < reg_len
    /\ (Len(frames) = 0) => (open_upvals = {})

\* 4. ExceptionHandlerIntegrity:
\*    Every caught exception unwound to the exact innermost active handler's frame & height,
\*    and every try_stack entry is a valid handler ID.
ExceptionHandlerIntegrity ==
    /\ last_catch_ok
    /\ \A i \in 1..Len(frames) :
        \A j \in 1..Len(frames[i].try_stack) :
            frames[i].try_stack[j] \in HANDLER_IDS

\* 5. CleanExitState:
\*    Terminal Done/UncaughtThrow states never leak frames, registers, upvalues, or host contexts.
CleanExitState ==
    (vm_state \in {"Done", "UncaughtThrow"}) =>
        /\ frames = << >>
        /\ reg_len = 0
        /\ open_upvals = {}
        /\ host_stack = << >>
        /\ reentry_stack = << >>

-----------------------------------------------------------------------------
(* Temporal Liveness Property *)

\* Every execution (across arbitrary nested host calls, re-entrant start_proto/call_js, and throws) settles cleanly.
TrampolineTerminates ==
    <>(vm_state \in {"Done", "UncaughtThrow"})

=============================================================================
