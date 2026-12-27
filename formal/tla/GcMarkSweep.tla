--------------------------- MODULE GcMarkSweep ---------------------------
(*
 * Formal TLA+ Specification of Vein's Segregated Arena Heap &
 * Iterative Stop-the-World Mark-and-Sweep Garbage Collector.
 *
 * Models:
 *   - pkg/js_vm/heap.blood (Heap.alloc_obj, mark_worklist, drain_marks, sweep)
 *   - pkg/js_vm/vm.blood   (Vm.gc_collect, all 6 root sets, gc_stress)
 *
 * Verified Safety Invariants:
 *   - TypeOK
 *   - NoDanglingRef          (no live root, reachable object, or surviving live object points to a dead slot)
 *   - NoFreeListCorruption   (no live slot in free-list, no duplicates, exact slot conservation)
 *   - NoLeakedMarks          (all marks & worklist cleared after sweep)
 *   - SweepSafety            (every reachable object survives linear sweep)
 *
 * Verified Temporal Liveness Properties:
 *   - GcTerminates           (every GC cycle finishes mark & sweep even on cyclic graphs)
 *   - CompleteReclamation    (every unreachable live object is eventually reclaimed on sweep)
 *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    MAX_SLOTS,      \* Number of object slots in segregated arena (e.g., 3)
    ROOT_KINDS,     \* All 6 VM root categories: reg, frame, global, upval, microtask, temp
    MAX_MUT_OPS     \* Mutator action budget (unbounded GC cycles may interleave at any step!)

NULL == 0
SLOTS == 1..MAX_SLOTS
REF_DOMAIN == SLOTS \cup {NULL}

VARIABLES
    alive,          \* [SLOTS -> BOOLEAN]
    marked,         \* [SLOTS -> BOOLEAN]
    edges,          \* [SLOTS -> SUBSET SLOTS] outgoing object/proto/slot/upval references (supports DAGs & cycles!)
    free_list,      \* Seq(SLOTS) LIFO recycled slot stack
    next_fresh,     \* 1..(MAX_SLOTS + 1) bump pointer
    roots,          \* [ROOT_KINDS -> REF_DOMAIN] all 6 VM root categories
    gc_phase,       \* "Mutator" | "Mark" | "Sweep"
    worklist,       \* SUBSET SLOTS (iterative mark worklist)
    sweep_idx,      \* 1..(MAX_SLOTS + 1)
    gc_stress,      \* BOOLEAN
    mut_ops         \* 0..MAX_MUT_OPS

vars == <<alive, marked, edges, free_list, next_fresh, roots,
          gc_phase, worklist, sweep_idx, gc_stress, mut_ops>>

-----------------------------------------------------------------------------
(* Helper operators *)

SeqElements(seq) == { seq[i] : i \in 1..Len(seq) }

HasNoDuplicates(seq) ==
    \A i, j \in 1..Len(seq) : i /= j => seq[i] /= seq[j]

RootTargets == { roots[k] : k \in ROOT_KINDS } \ {NULL}
ActiveRootKinds == { k \in ROOT_KINDS : roots[k] /= NULL }

\* Transitive reachability from RootTargets in at most MAX_SLOTS hops
RECURSIVE ReachStep(_, _)
ReachStep(S, n) ==
    IF n = 0 THEN S
    ELSE
        LET next == S \cup UNION { IF o \in SLOTS /\ alive[o] THEN edges[o] ELSE {} : o \in S }
        IN ReachStep(next, n - 1)

Reachable == ReachStep(RootTargets, MAX_SLOTS)

-----------------------------------------------------------------------------
(* Initial state *)

Init ==
    /\ alive = [s \in SLOTS |-> FALSE]
    /\ marked = [s \in SLOTS |-> FALSE]
    /\ edges = [s \in SLOTS |-> {}]
    /\ free_list = << >>
    /\ next_fresh = 1
    /\ roots = [k \in ROOT_KINDS |-> NULL]
    /\ gc_phase = "Mutator"
    /\ worklist = {}
    /\ sweep_idx = 1
    /\ gc_stress = FALSE
    /\ mut_ops = MAX_MUT_OPS

-----------------------------------------------------------------------------
(* Mutator actions — execute while gc_phase = "Mutator" *)

\* Safe allocation: pops from free_list (LIFO) or advances bump pointer,
\* installs new ObjId directly into root category `k` (zero unrooted window).
AllocIntoRoot(k) ==
    /\ gc_phase = "Mutator"
    /\ ~gc_stress
    /\ mut_ops > 0
    /\ (roots[k] /= NULL \/ Cardinality(ActiveRootKinds) < 2)
    /\ (Len(free_list) > 0 \/ next_fresh <= MAX_SLOTS)
    /\ IF Len(free_list) > 0
       THEN
           LET idx == free_list[Len(free_list)]
           IN  /\ free_list' = SubSeq(free_list, 1, Len(free_list) - 1)
               /\ next_fresh' = next_fresh
               /\ alive' = [alive EXCEPT ![idx] = TRUE]
               /\ marked' = [marked EXCEPT ![idx] = FALSE]
               /\ edges' = [edges EXCEPT ![idx] = {}]
               /\ roots' = [roots EXCEPT ![k] = idx]
       ELSE
           LET idx == next_fresh
           IN  /\ free_list' = free_list
               /\ next_fresh' = next_fresh + 1
               /\ alive' = [alive EXCEPT ![idx] = TRUE]
               /\ marked' = [marked EXCEPT ![idx] = FALSE]
               /\ edges' = [edges EXCEPT ![idx] = {}]
               /\ roots' = [roots EXCEPT ![k] = idx]
    /\ mut_ops' = mut_ops - 1
    /\ UNCHANGED <<gc_phase, worklist, sweep_idx, gc_stress>>

\* Under gc_stress, an allocation attempt first triggers stop-the-world GC (matches Vm.maybe_gc)
AllocTriggerStressGC ==
    /\ gc_phase = "Mutator"
    /\ gc_stress
    /\ gc_phase' = "Mark"
    /\ worklist' = RootTargets
    /\ marked' = [s \in SLOTS |-> FALSE]
    /\ sweep_idx' = 1
    /\ gc_stress' = FALSE
    /\ UNCHANGED <<alive, edges, free_list, next_fresh, roots, mut_ops>>

\* Mutator adds a directed edge between two rooted objects (allows chains, trees, DAGs, self-loops & cycles!)
AddEdge(k1, k2) ==
    /\ gc_phase = "Mutator"
    /\ mut_ops > 0
    /\ roots[k1] /= NULL
    /\ roots[k2] /= NULL
    /\ roots[k2] \notin edges[roots[k1]]
    /\ edges' = [edges EXCEPT ![roots[k1]] = @ \cup {roots[k2]}]
    /\ mut_ops' = mut_ops - 1
    /\ UNCHANGED <<alive, marked, free_list, next_fresh, roots,
                   gc_phase, worklist, sweep_idx, gc_stress>>

\* Mutator removes an outgoing edge from a rooted object (can isolate subgraphs/cycles!)
RemoveEdge(k1, dst) ==
    /\ gc_phase = "Mutator"
    /\ mut_ops > 0
    /\ roots[k1] /= NULL
    /\ dst \in edges[roots[k1]]
    /\ edges' = [edges EXCEPT ![roots[k1]] = @ \ {dst}]
    /\ mut_ops' = mut_ops - 1
    /\ UNCHANGED <<alive, marked, free_list, next_fresh, roots,
                   gc_phase, worklist, sweep_idx, gc_stress>>

\* Mutator transfers a root reference from one root category to another (e.g., reg -> microtask / upval)
MoveRoot(k_src, k_dst) ==
    /\ gc_phase = "Mutator"
    /\ mut_ops > 0
    /\ k_src /= k_dst
    /\ roots[k_src] /= NULL
    /\ roots[k_dst] = NULL
    /\ roots' = [roots EXCEPT ![k_src] = NULL, ![k_dst] = roots[k_src]]
    /\ mut_ops' = mut_ops - 1
    /\ UNCHANGED <<alive, marked, edges, free_list, next_fresh,
                   gc_phase, worklist, sweep_idx, gc_stress>>

\* Mutator drops a root (may render an object or cycle unreachable!)
DropRoot(k) ==
    /\ gc_phase = "Mutator"
    /\ mut_ops > 0
    /\ roots[k] /= NULL
    /\ roots' = [roots EXCEPT ![k] = NULL]
    /\ mut_ops' = mut_ops - 1
    /\ UNCHANGED <<alive, marked, edges, free_list, next_fresh,
                   gc_phase, worklist, sweep_idx, gc_stress>>

\* Enable gc_stress mode
EnableGcStress ==
    /\ gc_phase = "Mutator"
    /\ mut_ops > 0
    /\ ~gc_stress
    /\ next_fresh > 1
    /\ gc_stress' = TRUE
    /\ mut_ops' = mut_ops - 1
    /\ UNCHANGED <<alive, marked, edges, free_list, next_fresh, roots,
                   gc_phase, worklist, sweep_idx>>

-----------------------------------------------------------------------------
(* Stop-the-world iterative Mark-and-Sweep GC actions *)

StartGC ==
    /\ gc_phase = "Mutator"
    /\ gc_phase' = "Mark"
    /\ worklist' = RootTargets
    /\ marked' = [s \in SLOTS |-> FALSE]
    /\ sweep_idx' = 1
    /\ UNCHANGED <<alive, edges, free_list, next_fresh, roots, gc_stress, mut_ops>>

\* Iterative deterministic worklist drain (matches Heap.drain_marks)
MarkStep ==
    /\ gc_phase = "Mark"
    /\ worklist /= {}
    /\ LET o == CHOOSE x \in worklist : \A y \in worklist : x <= y
       IN  IF alive[o] /\ ~marked[o]
           THEN /\ marked' = [marked EXCEPT ![o] = TRUE]
                /\ worklist' = (worklist \ {o}) \cup edges[o]
           ELSE /\ marked' = marked
                /\ worklist' = worklist \ {o}
    /\ UNCHANGED <<alive, edges, free_list, next_fresh, roots,
                   gc_phase, sweep_idx, gc_stress, mut_ops>>

FinishMark ==
    /\ gc_phase = "Mark"
    /\ worklist = {}
    /\ gc_phase' = "Sweep"
    /\ sweep_idx' = 1
    /\ UNCHANGED <<alive, marked, edges, free_list, next_fresh, roots,
                   worklist, gc_stress, mut_ops>>

\* Linear arena sweep (matches Heap.sweep)
SweepStep ==
    /\ gc_phase = "Sweep"
    /\ sweep_idx <= MAX_SLOTS
    /\ LET i == sweep_idx
       IN  IF alive[i]
           THEN IF marked[i]
                THEN /\ marked' = [marked EXCEPT ![i] = FALSE]
                     /\ alive' = alive
                     /\ edges' = edges
                     /\ free_list' = free_list
                ELSE /\ alive' = [alive EXCEPT ![i] = FALSE]
                     /\ marked' = [marked EXCEPT ![i] = FALSE]
                     /\ edges' = [edges EXCEPT ![i] = {}]
                     /\ free_list' = Append(free_list, i)
           ELSE /\ UNCHANGED <<alive, marked, edges, free_list>>
    /\ sweep_idx' = sweep_idx + 1
    /\ UNCHANGED <<next_fresh, roots, gc_phase, worklist, gc_stress, mut_ops>>

FinishSweep ==
    /\ gc_phase = "Sweep"
    /\ sweep_idx > MAX_SLOTS
    /\ gc_phase' = "Mutator"
    /\ sweep_idx' = 1
    /\ UNCHANGED <<alive, marked, edges, free_list, next_fresh, roots,
                   worklist, gc_stress, mut_ops>>

-----------------------------------------------------------------------------
(* Next-state relation & Fairness *)

Next ==
    \/ \E k \in ROOT_KINDS : AllocIntoRoot(k)
    \/ AllocTriggerStressGC
    \/ \E k1, k2 \in ROOT_KINDS : AddEdge(k1, k2)
    \/ \E k1 \in ROOT_KINDS, d \in SLOTS : RemoveEdge(k1, d)
    \/ \E k1, k2 \in ROOT_KINDS : MoveRoot(k1, k2)
    \/ \E k \in ROOT_KINDS : DropRoot(k)
    \/ EnableGcStress
    \/ StartGC
    \/ MarkStep
    \/ FinishMark
    \/ SweepStep
    \/ FinishSweep

\* Weak fairness on GC ensures cycles always complete and garbage is reclaimed.
Fairness ==
    /\ WF_vars(StartGC)
    /\ WF_vars(MarkStep)
    /\ WF_vars(FinishMark)
    /\ WF_vars(SweepStep)
    /\ WF_vars(FinishSweep)

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
(* Safety Invariants *)

TypeOK ==
    /\ alive \in [SLOTS -> BOOLEAN]
    /\ marked \in [SLOTS -> BOOLEAN]
    /\ edges \in [SLOTS -> SUBSET SLOTS]
    /\ free_list \in Seq(SLOTS)
    /\ Len(free_list) <= MAX_SLOTS
    /\ next_fresh \in 1..(MAX_SLOTS + 1)
    /\ roots \in [ROOT_KINDS -> REF_DOMAIN]
    /\ gc_phase \in {"Mutator", "Mark", "Sweep"}
    /\ worklist \subseteq SLOTS
    /\ sweep_idx \in 1..(MAX_SLOTS + 1)
    /\ gc_stress \in BOOLEAN
    /\ mut_ops \in 0..MAX_MUT_OPS

\* 1. NoDanglingRef:
\*    - Every non-NULL root ALWAYS points to an alive object.
\*    - Every reachable object is ALWAYS alive and all its outgoing edges point to alive objects.
\*    - Outside Sweep (and for every surviving/marked object during linear Sweep),
\*      NO live object ever points to a freed slot.
NoDanglingRef ==
    /\ \A k \in ROOT_KINDS : roots[k] /= NULL => alive[roots[k]]
    /\ \A o \in Reachable :
        /\ alive[o]
        /\ \A d \in edges[o] : alive[d]
    /\ \A o \in SLOTS :
        (alive[o] /\ (gc_phase /= "Sweep" \/ marked[o] \/ o < sweep_idx)) =>
            \A d \in edges[o] : alive[d]
    /\ \A w \in worklist : alive[w]
    /\ \A o \in SLOTS : ~alive[o] => edges[o] = {}

\* 2. NoFreeListCorruption: Free-list has no live slots, no duplicates, and conserves all allocated slots.
NoFreeListCorruption ==
    LET free_set == SeqElements(free_list)
        live_set == { o \in SLOTS : alive[o] }
        allocated_set == { o \in SLOTS : o < next_fresh }
    IN  /\ HasNoDuplicates(free_list)
        /\ free_set \cap live_set = {}
        /\ free_set \subseteq allocated_set
        /\ live_set \subseteq allocated_set
        /\ free_set \cup live_set = allocated_set

\* 3. NoLeakedMarks: All mark bits and worklist are clean outside GC.
NoLeakedMarks ==
    (gc_phase = "Mutator") =>
        /\ worklist = {}
        /\ \A o \in SLOTS : ~marked[o]

\* 4. SweepSafety: Every reachable object is protected throughout Sweep.
SweepSafety ==
    (gc_phase = "Sweep") =>
        \A o \in Reachable :
            /\ alive[o]
            /\ (o >= sweep_idx => marked[o])

-----------------------------------------------------------------------------
(* Temporal Liveness Properties *)

\* Every GC cycle terminates back to Mutator phase (even with cyclic reference graphs).
GcTerminates ==
    (gc_phase /= "Mutator") ~> (gc_phase = "Mutator")

\* Every unreachable live object is eventually reclaimed by sweep.
CompleteReclamation ==
    \A o \in SLOTS :
        (gc_phase = "Mutator" /\ alive[o] /\ o \notin Reachable) ~> ~alive[o]

=============================================================================
