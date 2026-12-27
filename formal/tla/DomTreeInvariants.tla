------------------------ MODULE DomTreeInvariants -------------------------
(*
 * Formal TLA+ Specification of Vein's Arena-Indexed Doubly-Linked DOM (`DomArena`)
 * and WHATWG Event Propagation Path Construction.
 *
 * Models:
 *   - pkg/dom/node.blood   (DomNode, DIRTY_STYLE/LAYOUT/SUBTREE_STYLE/SUBTREE_LAYOUT)
 *   - pkg/dom/arena.blood  (alloc_node, detach, append_child, insert_before,
 *                           remove_child, reparent_children, free_subtree, mark_dirty)
 *   - pkg/dom/events.blood (build_propagation_path: capture -> target -> bubble)
 *
 * Verified Safety Invariants:
 *   - TypeOK
 *   - TreeAcyclicity            (no node is its own ancestor; all parent chains finite)
 *   - DoublyLinkedConsistency   (parent/first_child/last_child/prev/next mutually consistent)
 *   - DirtyPropagationInvariant (dirty node => every strict ancestor has DIRTY_SUBTREE_* bit)
 *   - NoDeadReachability        (no alive node links to any dead node; free-list integrity)
 *   - EventPathSoundness        (capture/target/bubble ancestor path is acyclic, alive, exact)
 *
 * Verified Temporal Liveness Property:
 *   - EventualDirtyFlush        (dirty DOM trees eventually flush cleanly)
 *)
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS
    MAX_NODE,   \* Highest NodeId index (0 = Document root, 1..MAX_NODE = dynamic slots)
    MAX_OPS     \* Mutation budget for finite exhaustive exploration (ClearAllDirty runs freely)

ROOT == 0
NULL == -1
NODES == 0..MAX_NODE
DYN_NODES == 1..MAX_NODE
NODE_OR_NULL == NODES \cup {NULL}

VARIABLES
    alive,              \* [NODES -> BOOLEAN]
    is_frag,            \* [NODES -> BOOLEAN]
    parent,             \* [NODES -> NODE_OR_NULL]
    first_child,        \* [NODES -> NODE_OR_NULL]
    last_child,         \* [NODES -> NODE_OR_NULL]
    prev_sibling,       \* [NODES -> NODE_OR_NULL]
    next_sibling,       \* [NODES -> NODE_OR_NULL]
    dirty_style,        \* [NODES -> BOOLEAN]
    dirty_layout,       \* [NODES -> BOOLEAN]
    dirty_sub_style,    \* [NODES -> BOOLEAN]
    dirty_sub_layout,   \* [NODES -> BOOLEAN]
    free_list,          \* Seq(DYN_NODES)
    next_fresh,         \* 1..(MAX_NODE + 1)
    ops_left            \* 0..MAX_OPS

vars == <<alive, is_frag, parent, first_child, last_child, prev_sibling, next_sibling,
          dirty_style, dirty_layout, dirty_sub_style, dirty_sub_layout,
          free_list, next_fresh, ops_left>>

-----------------------------------------------------------------------------
(* Graph / Ancestor / Subtree Helpers *)

SeqElements(seq) == { seq[i] : i \in 1..Len(seq) }

HasNoDuplicates(seq) ==
    \A i, j \in 1..Len(seq) : i /= j => seq[i] /= seq[j]

\* Walk parent pointers up to `fuel` hops to check if `anc` is `desc` or an ancestor of `desc`.
RECURSIVE ContainsStep(_, _, _)
ContainsStep(anc, cur, fuel) ==
    IF cur = NULL \/ fuel = 0 THEN FALSE
    ELSE IF cur = anc THEN TRUE
    ELSE ContainsStep(anc, parent[cur], fuel - 1)

Contains(anc, desc) ==
    alive[anc] /\ alive[desc] /\ ContainsStep(anc, desc, MAX_NODE + 2)

\* Set of strict ancestors of node n (using a given parent function pfn)
RECURSIVE StrictAncestorsFrom(_, _, _)
StrictAncestorsFrom(pfn, cur, fuel) ==
    IF cur = NULL \/ fuel = 0 THEN {}
    ELSE {cur} \cup StrictAncestorsFrom(pfn, pfn[cur], fuel - 1)

StrictAncestors(pfn, n) ==
    StrictAncestorsFrom(pfn, pfn[n], MAX_NODE + 2)

\* Build event propagation path (target -> ... -> root) as a sequence
RECURSIVE BuildPathRev(_, _)
BuildPathRev(cur, fuel) ==
    IF cur = NULL \/ fuel = 0 THEN << >>
    ELSE <<cur>> \o BuildPathRev(parent[cur], fuel - 1)

\* Walk next_sibling chain from cur collecting visited nodes
RECURSIVE ForwardSiblings(_, _)
ForwardSiblings(cur, fuel) ==
    IF cur = NULL \/ fuel = 0 THEN {}
    ELSE {cur} \cup ForwardSiblings(next_sibling[cur], fuel - 1)

\* Walk prev_sibling chain from cur collecting visited nodes
RECURSIVE BackwardSiblings(_, _)
BackwardSiblings(cur, fuel) ==
    IF cur = NULL \/ fuel = 0 THEN {}
    ELSE {cur} \cup BackwardSiblings(prev_sibling[cur], fuel - 1)

\* All direct children of node p
DirectChildren(p) == { c \in NODES : alive[c] /\ parent[c] = p }

\* Full subtree rooted at `r` (including `r` itself)
Subtree(r) == { x \in NODES : alive[x] /\ Contains(r, x) }

\* Propagate dirty flags upward in a post-state parent map `pfn`
\* Marks `targets` with STYLE|LAYOUT, `sub_targets` with SUBTREE_STYLE|SUBTREE_LAYOUT,
\* and every strict ancestor of `(targets \cup sub_targets)` with SUBTREE_STYLE|SUBTREE_LAYOUT.
PropagateDirty(pfn, targets, sub_targets) ==
    LET ancs == UNION { StrictAncestors(pfn, t) : t \in (targets \cup sub_targets) }
        all_sub == sub_targets \cup ancs
    IN  /\ dirty_style' = [n \in NODES |-> dirty_style[n] \/ (n \in targets)]
        /\ dirty_layout' = [n \in NODES |-> dirty_layout[n] \/ (n \in targets)]
        /\ dirty_sub_style' = [n \in NODES |-> dirty_sub_style[n] \/ (n \in all_sub)]
        /\ dirty_sub_layout' = [n \in NODES |-> dirty_sub_layout[n] \/ (n \in all_sub)]

-----------------------------------------------------------------------------
(* Initial State: Document root at NodeId(0), all dynamic slots unallocated *)

Init ==
    /\ alive = [n \in NODES |-> (n = ROOT)]
    /\ is_frag = [n \in NODES |-> FALSE]
    /\ parent = [n \in NODES |-> NULL]
    /\ first_child = [n \in NODES |-> NULL]
    /\ last_child = [n \in NODES |-> NULL]
    /\ prev_sibling = [n \in NODES |-> NULL]
    /\ next_sibling = [n \in NODES |-> NULL]
    /\ dirty_style = [n \in NODES |-> (n = ROOT)]
    /\ dirty_layout = [n \in NODES |-> (n = ROOT)]
    /\ dirty_sub_style = [n \in NODES |-> (n = ROOT)]
    /\ dirty_sub_layout = [n \in NODES |-> (n = ROOT)]
    /\ free_list = << >>
    /\ next_fresh = 1
    /\ ops_left = MAX_OPS

-----------------------------------------------------------------------------
(* DOM Operations *)

\* Allocate a new Element (frag = FALSE) or DocumentFragment (frag = TRUE)
AllocNode(frag) ==
    /\ ops_left > 0
    /\ (Len(free_list) > 0 \/ next_fresh <= MAX_NODE)
    /\ LET id == IF Len(free_list) > 0 THEN free_list[Len(free_list)] ELSE next_fresh
       IN  /\ free_list' = IF Len(free_list) > 0
                           THEN SubSeq(free_list, 1, Len(free_list) - 1)
                           ELSE free_list
           /\ next_fresh' = IF Len(free_list) > 0 THEN next_fresh ELSE next_fresh + 1
           /\ alive' = [alive EXCEPT ![id] = TRUE]
           /\ is_frag' = [is_frag EXCEPT ![id] = frag]
           /\ parent' = [parent EXCEPT ![id] = NULL]
           /\ first_child' = [first_child EXCEPT ![id] = NULL]
           /\ last_child' = [last_child EXCEPT ![id] = NULL]
           /\ prev_sibling' = [prev_sibling EXCEPT ![id] = NULL]
           /\ next_sibling' = [next_sibling EXCEPT ![id] = NULL]
           /\ dirty_style' = [dirty_style EXCEPT ![id] = TRUE]
           /\ dirty_layout' = [dirty_layout EXCEPT ![id] = TRUE]
           /\ dirty_sub_style' = [dirty_sub_style EXCEPT ![id] = FALSE]
           /\ dirty_sub_layout' = [dirty_sub_layout EXCEPT ![id] = FALSE]
    /\ ops_left' = ops_left - 1

\* RemoveChild(p, c): O(1) doubly-linked unlink
RemoveChild(p, c) ==
    /\ ops_left > 0
    /\ alive[p] /\ alive[c]
    /\ parent[c] = p
    /\ LET pr == prev_sibling[c]
           nx == next_sibling[c]
           pfn == [parent EXCEPT ![c] = NULL]
       IN  /\ parent' = pfn
           /\ first_child' = IF pr = NULL THEN [first_child EXCEPT ![p] = nx] ELSE first_child
           /\ last_child' = IF nx = NULL THEN [last_child EXCEPT ![p] = pr] ELSE last_child
           /\ prev_sibling' = [n \in NODES |->
                                IF n = c THEN NULL
                                ELSE IF n = nx THEN pr
                                ELSE prev_sibling[n]]
           /\ next_sibling' = [n \in NODES |->
                                IF n = c THEN NULL
                                ELSE IF n = pr THEN nx
                                ELSE next_sibling[n]]
           /\ PropagateDirty(pfn, {p}, {})
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<alive, is_frag, free_list, next_fresh>>

\* InsertBeforeSingle(p, c, ref): O(1) detach + re-link single non-fragment node c
\* before ref (or append at end if ref = NULL), with cycle-safety check.
InsertBeforeSingle(p, c, ref) ==
    /\ ops_left > 0
    /\ alive[p] /\ alive[c]
    /\ c /= ROOT            \* WHATWG DOM §4.2.4: Document root can never be inserted as a child!
    /\ ~is_frag[c]
    /\ ~Contains(c, p)
    /\ IF ref = NULL THEN TRUE ELSE (alive[ref] /\ parent[ref] = p)
    /\ c /= ref
    /\ LET \* Step 1: Detach c from old parent (if attached)
           old_p == parent[c]
           old_pr == prev_sibling[c]
           old_nx == next_sibling[c]
           fc1 == IF old_p /= NULL /\ old_pr = NULL THEN [first_child EXCEPT ![old_p] = old_nx] ELSE first_child
           lc1 == IF old_p /= NULL /\ old_nx = NULL THEN [last_child EXCEPT ![old_p] = old_pr] ELSE last_child
           pr1 == IF old_p /= NULL /\ old_nx /= NULL THEN [prev_sibling EXCEPT ![old_nx] = old_pr] ELSE prev_sibling
           nx1 == IF old_p /= NULL /\ old_pr /= NULL THEN [next_sibling EXCEPT ![old_pr] = old_nx] ELSE next_sibling
           \* Step 2: Link c into p before ref (or at end if ref = NULL)
           pfn == [parent EXCEPT ![c] = p]
           r_prev == IF ref /= NULL THEN pr1[ref] ELSE lc1[p]
       IN  /\ parent' = pfn
           /\ IF ref /= NULL
              THEN /\ first_child' = IF r_prev = NULL THEN [fc1 EXCEPT ![p] = c] ELSE fc1
                   /\ last_child' = lc1
                   /\ prev_sibling' = [n \in NODES |->
                                        IF n = c THEN r_prev
                                        ELSE IF n = ref THEN c
                                        ELSE pr1[n]]
                   /\ next_sibling' = [n \in NODES |->
                                        IF n = c THEN ref
                                        ELSE IF n = r_prev THEN c
                                        ELSE nx1[n]]
              ELSE /\ first_child' = IF r_prev = NULL THEN [fc1 EXCEPT ![p] = c] ELSE fc1
                   /\ last_child' = [lc1 EXCEPT ![p] = c]
                   /\ prev_sibling' = [pr1 EXCEPT ![c] = r_prev]
                   /\ next_sibling' = [n \in NODES |->
                                        IF n = c THEN NULL
                                        ELSE IF n = r_prev THEN c
                                        ELSE nx1[n]]
           /\ LET dirty_roots == IF old_p /= NULL THEN {c, old_p} ELSE {c}
                  sub_roots == {p}
              IN  PropagateDirty(pfn, dirty_roots, sub_roots)
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<alive, is_frag, free_list, next_fresh>>

\* SpliceFragmentBefore(p, frag, ref): moves all children of DocumentFragment `frag`
\* into `p` before `ref` (or at end if `ref = NULL`), preserving DIRTY_SUBTREE_* on `p`!
SpliceFragmentBefore(p, frag, ref) ==
    /\ ops_left > 0
    /\ alive[p] /\ alive[frag]
    /\ is_frag[frag]
    /\ ~Contains(frag, p)
    /\ IF ref = NULL THEN TRUE ELSE (alive[ref] /\ parent[ref] = p)
    /\ LET f_first == first_child[frag]
           f_last == last_child[frag]
           moved == DirectChildren(frag)
       IN  IF f_first = NULL
           THEN \* Empty fragment: mark p dirty + propagate
                /\ PropagateDirty(parent, {p}, {})
                /\ UNCHANGED <<parent, first_child, last_child, prev_sibling, next_sibling>>
           ELSE LET pfn == [n \in NODES |-> IF n \in moved THEN p ELSE parent[n]]
                    r_prev == IF ref /= NULL THEN prev_sibling[ref] ELSE last_child[p]
                IN  /\ parent' = pfn
                    /\ IF ref /= NULL
                       THEN /\ first_child' = [n \in NODES |->
                                                IF n = frag THEN NULL
                                                ELSE IF n = p /\ r_prev = NULL THEN f_first
                                                ELSE first_child[n]]
                            /\ last_child' = [last_child EXCEPT ![frag] = NULL]
                            /\ prev_sibling' = [n \in NODES |->
                                                 IF n = f_first THEN r_prev
                                                 ELSE IF n = ref THEN f_last
                                                 ELSE prev_sibling[n]]
                            /\ next_sibling' = [n \in NODES |->
                                                 IF n = f_last THEN ref
                                                 ELSE IF n = r_prev THEN f_first
                                                 ELSE next_sibling[n]]
                       ELSE /\ first_child' = [n \in NODES |->
                                                IF n = frag THEN NULL
                                                ELSE IF n = p /\ r_prev = NULL THEN f_first
                                                ELSE first_child[n]]
                            /\ last_child' = [n \in NODES |->
                                                IF n = frag THEN NULL
                                                ELSE IF n = p THEN f_last
                                                ELSE last_child[n]]
                            /\ prev_sibling' = [prev_sibling EXCEPT ![f_first] = r_prev]
                            /\ next_sibling' = [n \in NODES |->
                                                 IF n = f_last THEN NULL
                                                 ELSE IF n = r_prev THEN f_first
                                                 ELSE next_sibling[n]]
                    \* CRITICAL: mark `p` with SUBTREE dirty bits (catches BUG-DOM-2!)
                    /\ PropagateDirty(pfn, moved \cup {p}, {p})
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<alive, is_frag, free_list, next_fresh>>

\* ReparentChildren(old_p, new_p): foster parenting / adoption agency bulk child move.
ReparentChildren(old_p, new_p) ==
    /\ ops_left > 0
    /\ alive[old_p] /\ alive[new_p]
    /\ old_p /= new_p
    /\ ~Contains(old_p, new_p)
    /\ first_child[old_p] /= NULL
    /\ LET f == first_child[old_p]
           l == last_child[old_p]
           moved == DirectChildren(old_p)
           np_last == last_child[new_p]
           pfn == [n \in NODES |-> IF n \in moved THEN new_p ELSE parent[n]]
       IN  /\ parent' = pfn
           /\ first_child' = [n \in NODES |->
                               IF n = old_p THEN NULL
                               ELSE IF n = new_p /\ np_last = NULL THEN f
                               ELSE first_child[n]]
           /\ last_child' = [n \in NODES |->
                               IF n = old_p THEN NULL
                               ELSE IF n = new_p THEN l
                               ELSE last_child[n]]
           /\ prev_sibling' = [prev_sibling EXCEPT ![f] = np_last]
           /\ next_sibling' = [n \in NODES |->
                                IF n = l THEN NULL
                                ELSE IF n = np_last THEN f
                                ELSE next_sibling[n]]
           \* CRITICAL: mark `new_p` with SUBTREE dirty bits (catches BUG-DOM-2!)
           /\ PropagateDirty(pfn, moved \cup {old_p, new_p}, {new_p})
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<alive, is_frag, free_list, next_fresh>>

\* FreeSubtree(id): detaches `id` (never ROOT) and recycles `id` + all descendants.
RECURSIVE SetToSeq(_)
SetToSeq(S) ==
    IF S = {} THEN << >>
    ELSE LET x == CHOOSE y \in S : \A z \in S : y <= z
         IN  <<x>> \o SetToSeq(S \ {x})

FreeSubtree(id) ==
    /\ ops_left > 0
    /\ id \in DYN_NODES
    /\ alive[id]
    /\ LET victim == Subtree(id)
           old_p == parent[id]
           old_pr == prev_sibling[id]
           old_nx == next_sibling[id]
           pfn == [n \in NODES |-> IF n \in victim THEN NULL ELSE parent[n]]
       IN  /\ alive' = [n \in NODES |-> IF n \in victim THEN FALSE ELSE alive[n]]
           /\ is_frag' = [n \in NODES |-> IF n \in victim THEN FALSE ELSE is_frag[n]]
           /\ parent' = pfn
           /\ first_child' = [n \in NODES |->
                               IF n \in victim THEN NULL
                               ELSE IF n = old_p /\ old_pr = NULL THEN old_nx
                               ELSE first_child[n]]
           /\ last_child' = [n \in NODES |->
                               IF n \in victim THEN NULL
                               ELSE IF n = old_p /\ old_nx = NULL THEN old_pr
                               ELSE last_child[n]]
           /\ prev_sibling' = [n \in NODES |->
                                IF n \in victim THEN NULL
                                ELSE IF n = old_nx THEN old_pr
                                ELSE prev_sibling[n]]
           /\ next_sibling' = [n \in NODES |->
                                IF n \in victim THEN NULL
                                ELSE IF n = old_pr THEN old_nx
                                ELSE next_sibling[n]]
           /\ free_list' = free_list \o SetToSeq(victim)
           /\ LET dirty_roots == IF old_p /= NULL THEN {old_p} ELSE {}
                  ancs == UNION { StrictAncestors(pfn, t) : t \in dirty_roots }
              IN  /\ dirty_style' = [n \in NODES |-> IF n \in victim THEN FALSE ELSE dirty_style[n] \/ (n \in dirty_roots)]
                  /\ dirty_layout' = [n \in NODES |-> IF n \in victim THEN FALSE ELSE dirty_layout[n] \/ (n \in dirty_roots)]
                  /\ dirty_sub_style' = [n \in NODES |-> IF n \in victim THEN FALSE ELSE dirty_sub_style[n] \/ (n \in ancs)]
                  /\ dirty_sub_layout' = [n \in NODES |-> IF n \in victim THEN FALSE ELSE dirty_sub_layout[n] \/ (n \in ancs)]
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<next_fresh>>

\* MarkDirty(id): explicit style/layout invalidation (e.g. setAttribute / setTextData)
MarkDirty(id, st, ly) ==
    /\ ops_left > 0
    /\ alive[id]
    /\ (st \/ ly)
    /\ LET ancs == StrictAncestors(parent, id)
       IN  /\ dirty_style' = IF st THEN [dirty_style EXCEPT ![id] = TRUE] ELSE dirty_style
           /\ dirty_layout' = IF ly THEN [dirty_layout EXCEPT ![id] = TRUE] ELSE dirty_layout
           /\ dirty_sub_style' = IF st THEN [n \in NODES |-> dirty_sub_style[n] \/ (n \in ancs)] ELSE dirty_sub_style
           /\ dirty_sub_layout' = IF ly THEN [n \in NODES |-> dirty_sub_layout[n] \/ (n \in ancs)] ELSE dirty_sub_layout
    /\ ops_left' = ops_left - 1
    /\ UNCHANGED <<alive, is_frag, parent, first_child, last_child,
                   prev_sibling, next_sibling, free_list, next_fresh>>

\* ClearAllDirty: full style/layout flush (matches DomArena.clear_dirty; zero op cost)
ClearAllDirty ==
    /\ \E n \in NODES : dirty_style[n] \/ dirty_layout[n] \/ dirty_sub_style[n] \/ dirty_sub_layout[n]
    /\ dirty_style' = [n \in NODES |-> FALSE]
    /\ dirty_layout' = [n \in NODES |-> FALSE]
    /\ dirty_sub_style' = [n \in NODES |-> FALSE]
    /\ dirty_sub_layout' = [n \in NODES |-> FALSE]
    /\ UNCHANGED <<alive, is_frag, parent, first_child, last_child,
                   prev_sibling, next_sibling, free_list, next_fresh, ops_left>>

CleanStutter ==
    /\ ops_left = 0
    /\ \A n \in NODES : ~dirty_style[n] /\ ~dirty_layout[n] /\ ~dirty_sub_style[n] /\ ~dirty_sub_layout[n]
    /\ UNCHANGED vars

-----------------------------------------------------------------------------
(* Next-State Relation & Fairness *)

Next ==
    \/ \E f \in BOOLEAN : AllocNode(f)
    \/ \E p, c \in NODES : RemoveChild(p, c)
    \/ \E p, c \in NODES, ref \in NODE_OR_NULL : InsertBeforeSingle(p, c, ref)
    \/ \E p, f \in NODES, ref \in NODE_OR_NULL : SpliceFragmentBefore(p, f, ref)
    \/ \E op, np \in NODES : ReparentChildren(op, np)
    \/ \E id \in DYN_NODES : FreeSubtree(id)
    \/ \E id \in NODES, st, ly \in BOOLEAN : MarkDirty(id, st, ly)
    \/ ClearAllDirty
    \/ CleanStutter

Spec == Init /\ [][Next]_vars /\ WF_vars(ClearAllDirty)

-----------------------------------------------------------------------------
(* Safety Invariants *)

TypeOK ==
    /\ alive \in [NODES -> BOOLEAN]
    /\ is_frag \in [NODES -> BOOLEAN]
    /\ parent \in [NODES -> NODE_OR_NULL]
    /\ first_child \in [NODES -> NODE_OR_NULL]
    /\ last_child \in [NODES -> NODE_OR_NULL]
    /\ prev_sibling \in [NODES -> NODE_OR_NULL]
    /\ next_sibling \in [NODES -> NODE_OR_NULL]
    /\ dirty_style \in [NODES -> BOOLEAN]
    /\ dirty_layout \in [NODES -> BOOLEAN]
    /\ dirty_sub_style \in [NODES -> BOOLEAN]
    /\ dirty_sub_layout \in [NODES -> BOOLEAN]
    /\ free_list \in Seq(DYN_NODES)
    /\ next_fresh \in 1..(MAX_NODE + 1)
    /\ ops_left \in 0..MAX_OPS

\* 1. TreeAcyclicity: No node is ever its own strict ancestor.
TreeAcyclicity ==
    \A n \in NODES :
        alive[n] => n \notin StrictAncestors(parent, n)

\* 2. DoublyLinkedConsistency: Every parent/child/sibling pointer is mutually consistent,
\*    and forward/backward sibling traversal matches the exact DirectChildren set.
DoublyLinkedConsistency ==
    /\ \A p \in NODES :
        /\ (first_child[p] = NULL) <=> (last_child[p] = NULL)
        /\ first_child[p] /= NULL =>
            /\ parent[first_child[p]] = p
            /\ prev_sibling[first_child[p]] = NULL
        /\ last_child[p] /= NULL =>
            /\ parent[last_child[p]] = p
            /\ next_sibling[last_child[p]] = NULL
        /\ alive[p] =>
            /\ ForwardSiblings(first_child[p], MAX_NODE + 2) = DirectChildren(p)
            /\ BackwardSiblings(last_child[p], MAX_NODE + 2) = DirectChildren(p)
    /\ \A n \in NODES :
        /\ prev_sibling[n] /= NULL =>
            /\ parent[prev_sibling[n]] = parent[n]
            /\ next_sibling[prev_sibling[n]] = n
        /\ next_sibling[n] /= NULL =>
            /\ parent[next_sibling[n]] = parent[n]
            /\ prev_sibling[next_sibling[n]] = n
        /\ parent[n] = NULL =>
            /\ prev_sibling[n] = NULL
            /\ next_sibling[n] = NULL

\* 3. DirtyPropagationInvariant: If any alive node has DIRTY_STYLE/LAYOUT (or subtree bit),
\*    every strict ancestor MUST have the corresponding DIRTY_SUBTREE_* bit.
DirtyPropagationInvariant ==
    \A n \in NODES :
        alive[n] =>
            \A a \in StrictAncestors(parent, n) :
                /\ (dirty_style[n] \/ dirty_sub_style[n]) => dirty_sub_style[a]
                /\ (dirty_layout[n] \/ dirty_sub_layout[n]) => dirty_sub_layout[a]

\* 4. NoDeadReachability: Document root stays alive, no alive node links to a dead node,
\*    dead nodes hold NULL pointers & clean flags, and free_list has exact slot conservation.
NoDeadReachability ==
    /\ alive[ROOT]
    /\ \A n \in NODES :
        IF alive[n]
        THEN /\ (parent[n] /= NULL => alive[parent[n]])
             /\ (first_child[n] /= NULL => alive[first_child[n]])
             /\ (last_child[n] /= NULL => alive[last_child[n]])
             /\ (prev_sibling[n] /= NULL => alive[prev_sibling[n]])
             /\ (next_sibling[n] /= NULL => alive[next_sibling[n]])
        ELSE /\ parent[n] = NULL
             /\ first_child[n] = NULL
             /\ last_child[n] = NULL
             /\ prev_sibling[n] = NULL
             /\ next_sibling[n] = NULL
             /\ ~dirty_style[n] /\ ~dirty_layout[n]
             /\ ~dirty_sub_style[n] /\ ~dirty_sub_layout[n]
    /\ LET fset == SeqElements(free_list)
           lset == { n \in DYN_NODES : alive[n] }
           aset == { n \in DYN_NODES : n < next_fresh }
       IN  /\ HasNoDuplicates(free_list)
           /\ fset \cap lset = {}
           /\ fset \cup lset = aset

\* 5. EventPathSoundness: Capture -> Target -> Bubble propagation path is always finite,
\*    duplicate-free, alive, starts at a root (parent = NULL), and ends at `t`.
EventPathSoundness ==
    \A t \in NODES :
        alive[t] =>
            LET path == BuildPathRev(t, MAX_NODE + 2)
            IN  /\ Len(path) >= 1
                /\ Len(path) <= MAX_NODE + 1
                /\ path[1] = t
                /\ parent[path[Len(path)]] = NULL
                /\ HasNoDuplicates(path)
                /\ \A i \in 1..Len(path) : alive[path[i]]
                /\ \A i \in 1..(Len(path) - 1) : parent[path[i]] = path[i + 1]

-----------------------------------------------------------------------------
(* Temporal Liveness Property *)

\* Under weak fairness of style/layout flush, any dirty DOM eventually becomes clean.
EventualDirtyFlush ==
    (\E n \in NODES : dirty_style[n] \/ dirty_layout[n])
        ~> (\A n \in NODES : ~dirty_style[n] /\ ~dirty_layout[n])

=============================================================================
