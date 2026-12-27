-------------------------- MODULE EventLoopOrder --------------------------
(*
 * Formal TLA+ Specification of Vein's Node.js / libuv Event Loop Scheduler
 * and ECMA-262 Promise/A+ Single-Settlement State Machine.
 *
 * Models:
 *   - pkg/node_rt/event_loop.blood (nextTick, microtask, timers min-heap,
 *       I/O poll, setImmediate check phase, close callbacks, ref/unref)
 *   - pkg/js_vm/heap.blood         (PromiseState: Pending -> Fulfilled | Rejected)
 *
 * Verified Safety Invariants:
 *   - TypeOK
 *   - NextTickBeforeMicrotasks   (microtask never runs while nextTick queue is non-empty)
 *   - MicrotaskCheckpointDrain   (no timer/IO/check/close runs while nextTick or microtask non-empty)
 *   - PromiseSingleSettlement    (once fulfilled/rejected, state & value never change)
 *   - RefCountConsistency        (ref counts match exact active ref'd handles)
 *   - CheckBeforeTimerAfterIO    (after I/O poll, setImmediate fires before due timers)
 *
 * Verified Temporal Properties (Safety Action + Liveness):
 *   - PromiseMonotonicity        ([][settled => unchanged]_vars)
 *   - CleanTermination           (eventually terminates when ref'd work drains, even w/ unref'd timers)
 *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    TIMERS,         \* Timer slots, e.g. {1, 2}
    PROMISES,       \* Promise slots, e.g. {1, 2}
    PVALS,          \* Settlement values, e.g. {1, 2}
    MAX_TIME,       \* Discrete monotonic clock horizon, e.g. 2
    MAX_SPAWNS      \* Bound on dynamic nested scheduling so workload is finite

VARIABLES
    \* Microtask checkpoint queues (counts of queued callbacks)
    next_tick_q,        \* 0..4
    microtask_q,        \* 0..4

    \* Timers min-heap model
    timer_active,       \* [TIMERS -> BOOLEAN]
    timer_due,          \* [TIMERS -> 0..MAX_TIME]
    timer_refd,         \* [TIMERS -> BOOLEAN]
    active_ref_timers,  \* 0..Cardinality(TIMERS)

    \* I/O poll, Check (setImmediate), and Close phases
    io_refs,            \* 0..1
    imm_active,         \* [TIMERS -> BOOLEAN] (using TIMERS as immediate handle slots)
    active_ref_imms,    \* 0..Cardinality(TIMERS)
    close_q,            \* 0..1
    after_io_poll,      \* BOOLEAN

    \* Monotonic clock & loop lifecycle
    now,                \* 0..MAX_TIME
    phase,              \* "Running" | "Terminated"
    spawn_budget,       \* 0..MAX_SPAWNS

    \* Promise/A+ state machine
    p_state,            \* [PROMISES -> {"Pending", "Fulfilled", "Rejected"}]
    p_val,              \* [PROMISES -> PVALS \cup {0}]
    p_history,          \* [PROMISES -> SUBSET ({"Fulfilled", "Rejected"} \X PVALS)]

    \* Ghost observation of the last dispatched callback's preconditions
    last_ran,           \* "None" | "NextTick" | "Microtask" | "Timer" | "IO" | "Immediate" | "Close"
    last_had_nt,        \* BOOLEAN
    last_had_mt,        \* BOOLEAN
    last_after_io,      \* BOOLEAN
    last_had_imm        \* BOOLEAN

vars == <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
          active_ref_timers, io_refs, imm_active, active_ref_imms, close_q,
          after_io_poll, now, phase, spawn_budget,
          p_state, p_val, p_history,
          last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

-----------------------------------------------------------------------------
(* Derived Predicates *)

ActiveTimers == { t \in TIMERS : timer_active[t] }
DueTimers == { t \in ActiveTimers : timer_due[t] <= now }
ActiveRefTimers == { t \in ActiveTimers : timer_refd[t] }
ActiveImms == { i \in TIMERS : imm_active[i] }

\* Earliest due timer ordered by (due, id) — matches binary min-heap `(due_ns, seq)`
IsEarliestDue(t) ==
    /\ t \in DueTimers
    /\ \A u \in DueTimers :
        timer_due[t] < timer_due[u] \/ (timer_due[t] = timer_due[u] /\ t <= u)

HasActiveWork ==
    \/ next_tick_q > 0
    \/ microtask_q > 0
    \/ close_q > 0
    \/ active_ref_timers > 0
    \/ active_ref_imms > 0
    \/ io_refs > 0

-----------------------------------------------------------------------------
(* Initial State: seeded with realistic mix of nextTick, microtask, timer, IO, pending Promises *)

Init ==
    /\ next_tick_q = 1
    /\ microtask_q = 1
    /\ timer_active = [t \in TIMERS |-> (t = 1)]
    /\ timer_due = [t \in TIMERS |-> IF t = 1 THEN 1 ELSE 0]
    /\ timer_refd = [t \in TIMERS |-> (t = 1)]
    /\ active_ref_timers = 1
    /\ io_refs = 1
    /\ imm_active = [i \in TIMERS |-> FALSE]
    /\ active_ref_imms = 0
    /\ close_q = 0
    /\ after_io_poll = FALSE
    /\ now = 0
    /\ phase = "Running"
    /\ spawn_budget = MAX_SPAWNS
    /\ p_state = [p \in PROMISES |-> "Pending"]
    /\ p_val = [p \in PROMISES |-> 0]
    /\ p_history = [p \in PROMISES |-> {}]
    /\ last_ran = "None"
    /\ last_had_nt = FALSE
    /\ last_had_mt = FALSE
    /\ last_after_io = FALSE
    /\ last_had_imm = FALSE

-----------------------------------------------------------------------------
(* 1. Microtask Checkpoint: nextTick STRICTLY before microtasks *)

RunNextTick ==
    /\ phase = "Running"
    /\ next_tick_q > 0
    /\ last_ran' = "NextTick"
    /\ last_had_nt' = TRUE
    /\ last_had_mt' = (microtask_q > 0)
    /\ last_after_io' = after_io_poll
    /\ last_had_imm' = (ActiveImms /= {})
    /\ \/ \* Plain completion
          /\ next_tick_q' = next_tick_q - 1
          /\ UNCHANGED <<microtask_q, spawn_budget>>
       \/ \* Nested process.nextTick (must ALSO drain before any microtask!)
          /\ spawn_budget > 0
          /\ next_tick_q < 3
          /\ next_tick_q' = next_tick_q   \* pop 1, push 1
          /\ spawn_budget' = spawn_budget - 1
          /\ UNCHANGED <<microtask_q>>
       \/ \* Enqueue a Promise microtask
          /\ spawn_budget > 0
          /\ microtask_q < 3
          /\ next_tick_q' = next_tick_q - 1
          /\ microtask_q' = microtask_q + 1
          /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<timer_active, timer_due, timer_refd, active_ref_timers,
                   io_refs, imm_active, active_ref_imms, close_q, after_io_poll,
                   now, phase, p_state, p_val, p_history>>

RunMicrotask ==
    /\ phase = "Running"
    /\ next_tick_q = 0      \* STRICT GUARD: nextTick MUST be empty!
    /\ microtask_q > 0
    /\ last_ran' = "Microtask"
    /\ last_had_nt' = FALSE
    /\ last_had_mt' = TRUE
    /\ last_after_io' = after_io_poll
    /\ last_had_imm' = (ActiveImms /= {})
    /\ \/ \* Plain completion
          /\ microtask_q' = microtask_q - 1
          /\ UNCHANGED <<next_tick_q, spawn_budget>>
       \/ \* Microtask schedules a process.nextTick (re-drains nextTick before next microtask!)
          /\ spawn_budget > 0
          /\ next_tick_q < 3
          /\ microtask_q' = microtask_q - 1
          /\ next_tick_q' = next_tick_q + 1
          /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<timer_active, timer_due, timer_refd, active_ref_timers,
                   io_refs, imm_active, active_ref_imms, close_q, after_io_poll,
                   now, phase, p_state, p_val, p_history>>

-----------------------------------------------------------------------------
(* 2. Promise/A+ Settlement (Single-Settlement Monotonicity) *)

SettlePromise(p, kind, v) ==
    /\ phase = "Running"
    /\ kind \in {"Fulfilled", "Rejected"}
    /\ spawn_budget > 0
    /\ IF p_state[p] = "Pending"
       THEN /\ p_state' = [p_state EXCEPT ![p] = kind]
            /\ p_val' = [p_val EXCEPT ![p] = v]
            /\ p_history' = [p_history EXCEPT ![p] = @ \cup {<<kind, v>>}]
            /\ microtask_q' = IF microtask_q < 3 THEN microtask_q + 1 ELSE microtask_q
            /\ spawn_budget' = spawn_budget - 1
       ELSE \* Attempted double-settlement MUST be a strict no-op!
            /\ UNCHANGED <<p_state, p_val, p_history, microtask_q>>
            /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<next_tick_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, io_refs, imm_active, active_ref_imms,
                   close_q, after_io_poll, now, phase,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

-----------------------------------------------------------------------------
(* 3. Timers, I/O Poll, Check (setImmediate), and Close Phases *)

\* Fires earliest due timer only when microtask checkpoint is completely empty
\* AND not preempted by Check phase right after I/O poll.
RunDueTimer(t) ==
    /\ phase = "Running"
    /\ next_tick_q = 0
    /\ microtask_q = 0
    /\ ~(after_io_poll /\ ActiveImms /= {})
    /\ IsEarliestDue(t)
    /\ last_ran' = "Timer"
    /\ last_had_nt' = FALSE
    /\ last_had_mt' = FALSE
    /\ last_after_io' = after_io_poll
    /\ last_had_imm' = (ActiveImms /= {})
    /\ timer_active' = [timer_active EXCEPT ![t] = FALSE]
    /\ active_ref_timers' = IF timer_refd[t] THEN active_ref_timers - 1 ELSE active_ref_timers
    /\ timer_refd' = [timer_refd EXCEPT ![t] = FALSE]
    /\ after_io_poll' = FALSE
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_due, io_refs,
                   imm_active, active_ref_imms, close_q, now, phase, spawn_budget,
                   p_state, p_val, p_history>>

\* Completes an I/O poll event: releases IO ref, sets after_io_poll = TRUE,
\* and may schedule BOTH a setImmediate and a due timer (verifying Check-before-Timer!).
RunIOComplete ==
    /\ phase = "Running"
    /\ next_tick_q = 0
    /\ microtask_q = 0
    /\ io_refs > 0
    /\ last_ran' = "IO"
    /\ last_had_nt' = FALSE
    /\ last_had_mt' = FALSE
    /\ last_after_io' = after_io_poll
    /\ last_had_imm' = (ActiveImms /= {})
    /\ io_refs' = io_refs - 1
    /\ after_io_poll' = TRUE
    /\ \/ \* Plain IO completion
          UNCHANGED <<imm_active, active_ref_imms, close_q, spawn_budget>>
       \/ \* IO callback schedules setImmediate + close callback
          /\ spawn_budget > 0
          /\ ~imm_active[1]
          /\ imm_active' = [imm_active EXCEPT ![1] = TRUE]
          /\ active_ref_imms' = active_ref_imms + 1
          /\ close_q' = IF close_q = 0 THEN 1 ELSE close_q
          /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, now, phase, p_state, p_val, p_history>>

\* Check phase (setImmediate): fires BEFORE due timers when after_io_poll is TRUE,
\* or when no due timers are ready.
RunImmediate(i) ==
    /\ phase = "Running"
    /\ next_tick_q = 0
    /\ microtask_q = 0
    /\ i \in ActiveImms
    /\ (after_io_poll \/ DueTimers = {})
    /\ last_ran' = "Immediate"
    /\ last_had_nt' = FALSE
    /\ last_had_mt' = FALSE
    /\ last_after_io' = after_io_poll
    /\ last_had_imm' = TRUE
    /\ imm_active' = [imm_active EXCEPT ![i] = FALSE]
    /\ active_ref_imms' = active_ref_imms - 1
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, io_refs, close_q, after_io_poll, now, phase,
                   spawn_budget, p_state, p_val, p_history>>

\* Close callbacks phase
RunClose ==
    /\ phase = "Running"
    /\ next_tick_q = 0
    /\ microtask_q = 0
    /\ DueTimers = {}
    /\ ActiveImms = {}
    /\ close_q > 0
    /\ last_ran' = "Close"
    /\ last_had_nt' = FALSE
    /\ last_had_mt' = FALSE
    /\ last_after_io' = after_io_poll
    /\ last_had_imm' = FALSE
    /\ close_q' = close_q - 1
    /\ after_io_poll' = FALSE
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, io_refs, imm_active, active_ref_imms,
                   now, phase, spawn_budget, p_state, p_val, p_history>>

-----------------------------------------------------------------------------
(* 4. Timer / Immediate Lifecycle (schedule, unref, ref, clear) *)

ScheduleTimer(t, delay, is_refd) ==
    /\ phase = "Running"
    /\ spawn_budget > 0
    /\ ~timer_active[t]
    /\ delay \in 0..1
    /\ LET due == IF now + delay <= MAX_TIME THEN now + delay ELSE MAX_TIME
       IN  /\ timer_active' = [timer_active EXCEPT ![t] = TRUE]
           /\ timer_due' = [timer_due EXCEPT ![t] = due]
           /\ timer_refd' = [timer_refd EXCEPT ![t] = is_refd]
           /\ active_ref_timers' = IF is_refd THEN active_ref_timers + 1 ELSE active_ref_timers
    /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<next_tick_q, microtask_q, io_refs, imm_active, active_ref_imms,
                   close_q, after_io_poll, now, phase, p_state, p_val, p_history,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

UnrefTimer(t) ==
    /\ phase = "Running"
    /\ spawn_budget > 0
    /\ timer_active[t]
    /\ timer_refd[t]
    /\ timer_refd' = [timer_refd EXCEPT ![t] = FALSE]
    /\ active_ref_timers' = active_ref_timers - 1
    /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, io_refs,
                   imm_active, active_ref_imms, close_q, after_io_poll, now, phase,
                   p_state, p_val, p_history,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

ClearTimer(t) ==
    /\ phase = "Running"
    /\ spawn_budget > 0
    /\ timer_active[t]     \* MUST verify membership before decrementing ref count!
    /\ timer_active' = [timer_active EXCEPT ![t] = FALSE]
    /\ active_ref_timers' = IF timer_refd[t] THEN active_ref_timers - 1 ELSE active_ref_timers
    /\ timer_refd' = [timer_refd EXCEPT ![t] = FALSE]
    /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_due, io_refs, imm_active,
                   active_ref_imms, close_q, after_io_poll, now, phase,
                   p_state, p_val, p_history,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

ClearImmediate(i) ==
    /\ phase = "Running"
    /\ spawn_budget > 0
    /\ imm_active[i]       \* MUST verify membership before decrementing active_ref_imms!
    /\ imm_active' = [imm_active EXCEPT ![i] = FALSE]
    /\ active_ref_imms' = active_ref_imms - 1
    /\ spawn_budget' = spawn_budget - 1
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, io_refs, close_q, after_io_poll, now, phase,
                   p_state, p_val, p_history,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

\* Poll sleep: advance monotonic clock when loop is alive only waiting on future ref'd timers
AdvanceClock ==
    /\ phase = "Running"
    /\ next_tick_q = 0
    /\ microtask_q = 0
    /\ DueTimers = {}
    /\ ActiveImms = {}
    /\ close_q = 0
    /\ io_refs = 0
    /\ active_ref_timers > 0
    /\ now < MAX_TIME
    /\ now' = now + 1
    /\ after_io_poll' = FALSE
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, io_refs, imm_active, active_ref_imms,
                   close_q, phase, spawn_budget, p_state, p_val, p_history,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

\* Clean exit: terminates when no ref'd timers/immediates/IO remain and all queues drained
\* (even if an unref'd future timer still sits in the heap!).
Terminate ==
    /\ phase = "Running"
    /\ ~HasActiveWork
    /\ phase' = "Terminated"
    /\ UNCHANGED <<next_tick_q, microtask_q, timer_active, timer_due, timer_refd,
                   active_ref_timers, io_refs, imm_active, active_ref_imms,
                   close_q, after_io_poll, now, spawn_budget,
                   p_state, p_val, p_history,
                   last_ran, last_had_nt, last_had_mt, last_after_io, last_had_imm>>

TerminatedStutter ==
    /\ phase = "Terminated"
    /\ UNCHANGED vars

-----------------------------------------------------------------------------
(* Next-State Relation & Fairness *)

Next ==
    \/ RunNextTick
    \/ RunMicrotask
    \/ \E p \in PROMISES, k \in {"Fulfilled", "Rejected"}, v \in PVALS : SettlePromise(p, k, v)
    \/ \E t \in TIMERS : RunDueTimer(t)
    \/ RunIOComplete
    \/ \E i \in TIMERS : RunImmediate(i)
    \/ RunClose
    \/ \E t \in TIMERS, d \in 0..1, r \in BOOLEAN : ScheduleTimer(t, d, r)
    \/ \E t \in TIMERS : UnrefTimer(t)
    \/ \E t \in TIMERS : ClearTimer(t)
    \/ \E i \in TIMERS : ClearImmediate(i)
    \/ AdvanceClock
    \/ Terminate
    \/ TerminatedStutter

\* Weak fairness on loop drain steps (NOT on optional spawning) guarantees clean termination.
Fairness ==
    /\ WF_vars(RunNextTick)
    /\ WF_vars(RunMicrotask)
    /\ \A t \in TIMERS : WF_vars(RunDueTimer(t))
    /\ WF_vars(RunIOComplete)
    /\ \A i \in TIMERS : WF_vars(RunImmediate(i))
    /\ WF_vars(RunClose)
    /\ WF_vars(AdvanceClock)
    /\ WF_vars(Terminate)

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
(* Safety Invariants *)

TypeOK ==
    /\ next_tick_q \in 0..4
    /\ microtask_q \in 0..4
    /\ timer_active \in [TIMERS -> BOOLEAN]
    /\ timer_due \in [TIMERS -> 0..MAX_TIME]
    /\ timer_refd \in [TIMERS -> BOOLEAN]
    /\ active_ref_timers \in 0..Cardinality(TIMERS)
    /\ io_refs \in 0..1
    /\ imm_active \in [TIMERS -> BOOLEAN]
    /\ active_ref_imms \in 0..Cardinality(TIMERS)
    /\ close_q \in 0..1
    /\ after_io_poll \in BOOLEAN
    /\ now \in 0..MAX_TIME
    /\ phase \in {"Running", "Terminated"}
    /\ spawn_budget \in 0..MAX_SPAWNS
    /\ p_state \in [PROMISES -> {"Pending", "Fulfilled", "Rejected"}]
    /\ p_val \in [PROMISES -> PVALS \cup {0}]

\* 1. NextTickBeforeMicrotasks: microtask NEVER runs while nextTick queue is non-empty.
NextTickBeforeMicrotasks ==
    (last_ran = "Microtask") => ~last_had_nt

\* 2. MicrotaskCheckpointDrain: no timer/IO/check/close callback starts while nextTick or microtask non-empty.
MicrotaskCheckpointDrain ==
    (last_ran \in {"Timer", "IO", "Immediate", "Close"}) => (~last_had_nt /\ ~last_had_mt)

\* 3. PromiseSingleSettlement: once fulfilled/rejected, a Promise has at most 1 settled state/value ever.
PromiseSingleSettlement ==
    \A p \in PROMISES :
        /\ Cardinality(p_history[p]) <= 1
        /\ (p_state[p] = "Pending" <=> p_history[p] = {})
        /\ (p_state[p] /= "Pending" => p_history[p] = {<<p_state[p], p_val[p]>>})

\* 4. RefCountConsistency: ref counters always match exact set of active ref'd handles.
RefCountConsistency ==
    /\ active_ref_timers = Cardinality(ActiveRefTimers)
    /\ active_ref_imms = Cardinality(ActiveImms)
    /\ \A t \in TIMERS : timer_refd[t] => timer_active[t]

\* 5. CheckBeforeTimerAfterIO: right after I/O poll, timers never preempt pending setImmediate.
CheckBeforeTimerAfterIO ==
    (last_ran = "Timer" /\ last_after_io) => ~last_had_imm

-----------------------------------------------------------------------------
(* Temporal Action & Liveness Properties *)

\* Promise settlement is strictly monotonic across every transition.
PromiseMonotonicity ==
    [][\A p \in PROMISES :
        p_state[p] /= "Pending" => (p_state'[p] = p_state[p] /\ p_val'[p] = p_val[p])]_vars

\* CleanTermination: event loop eventually terminates when ref'd work drains.
CleanTermination ==
    <>(phase = "Terminated")

=============================================================================
