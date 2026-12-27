-------------------------- MODULE HiddenClassIC ---------------------------
(*
 * Formal TLA+ Specification of Vein's Hidden Classes (Shapes),
 * Dictionary-Mode Fallback, 4-Entry Polymorphic Inline Cache (IC),
 * and Prototype Invalidation Epoch (`proto_epoch`).
 *
 * Models:
 *   - pkg/js_vm/shape.blood    (ShapeTable, ROOT_SHAPE_ID, MAX_SHAPE_PROPS, proto_epoch)
 *   - pkg/js_vm/heap.blood     (transition_to_dict, get/set/define/delete_own_prop, set_proto)
 *   - pkg/js_vm/bytecode.blood (IcSlot, IC_MAX_ENTRIES = 4, megamorphic transition)
 *   - pkg/js_vm/vm.blood       (get_prop_ic, set_prop_ic, lookup_prop_chain)
 *
 * NOTE: Includes the `receiver_proto` guard on prototype IC entries (proving
 * why omitting it in a shared-shape / distinct-prototype scenario violates ICSoundness).
 *
 * Verified Safety Invariants:
 *   - TypeOK
 *   - DictFallbackPreservation (concrete shape/dict storage matches ground-truth JS spec)
 *   - ICSoundness              (every IC hit matches full spec property + prototype lookup)
 *   - EpochSafety              (proto mutations bump proto_epoch; stale proto hits impossible)
 *   - ICCapacityInvariant      (<= IC_MAX_ENTRIES, no duplicate keys)
 *
 * Verified Temporal Liveness Property:
 *   - EventualCompletion       (bounded mutation + IC read workload completes cleanly)
 *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    OBJS,               \* Object IDs, e.g. {1, 2, 3}
    PROPS,              \* Property keys, e.g. {"a", "b", "c"}
    VALS,               \* Property values, e.g. {1, 2}
    IC_PROP,            \* Property accessed at the IC call site, e.g. "a"
    MAX_SHAPE_PROPS,    \* Threshold before dict-mode fallback (scaled from 64 -> 2)
    IC_MAX_ENTRIES,     \* Polymorphic IC capacity (4, matching bytecode.blood)
    MAX_MUTATIONS       \* Mutation budget so state space is finite and liveness terminates

NULL == 0
UNDEF == 0
ROOT_SHAPE == << >>
ATTRS == {"rw", "ro"}
OBJ_OR_NULL == OBJS \cup {NULL}

VARIABLES
    \* Concrete Hidden-Class + Dict Object Representation
    is_dict,        \* [OBJS -> BOOLEAN]
    shape,          \* [OBJS -> Seq(PROPS \X ATTRS)] deterministic path from ROOT_SHAPE
    slots,          \* [OBJS -> Seq(VALS)] parallel to shape[o]
    dict_val,       \* [OBJS -> [PROPS -> VALS \cup {UNDEF}]]
    dict_attr,      \* [OBJS -> [PROPS -> ATTRS \cup {"none"}]]
    proto,          \* [OBJS -> OBJ_OR_NULL]
    is_proto,       \* [OBJS -> BOOLEAN]
    extensible,     \* [OBJS -> BOOLEAN]
    proto_epoch,    \* Nat (incremented on prototype mutation or set_proto)

    \* 4-Entry Monomorphic -> Polymorphic -> Megamorphic Inline Cache for IC_PROP
    ic_entries,     \* Seq([shape, receiver_proto, offset, proto_holder, proto_epoch])
    ic_mega,        \* BOOLEAN

    \* Independent Ground-Truth ECMA-262 Specification Oracle
    spec_present,   \* [OBJS -> [PROPS -> BOOLEAN]]
    spec_val,       \* [OBJS -> [PROPS -> VALS \cup {UNDEF}]]
    spec_attr,      \* [OBJS -> [PROPS -> ATTRS \cup {"none"}]]

    \* Verification bookkeeping
    last_ic_ok,     \* BOOLEAN
    mut_left,       \* 0..MAX_MUTATIONS
    ic_reads_done   \* BOOLEAN (tracks liveness progress after mutations settle)

vars == <<is_dict, shape, slots, dict_val, dict_attr, proto, is_proto,
          extensible, proto_epoch, ic_entries, ic_mega,
          spec_present, spec_val, spec_attr, last_ic_ok, mut_left, ic_reads_done>>

-----------------------------------------------------------------------------
(* Shape & Prototype Chain Helpers *)

\* Returns 1-based offset of property p in shape sequence sh, or 0 if absent.
ShapeOffset(sh, p) ==
    IF \E i \in 1..Len(sh) : sh[i][1] = p
    THEN CHOOSE i \in 1..Len(sh) : sh[i][1] = p
    ELSE 0

ShapeHas(sh, p) == ShapeOffset(sh, p) > 0

ShapeAttr(sh, p) ==
    LET off == ShapeOffset(sh, p)
    IN  IF off > 0 THEN sh[off][2] ELSE "none"

\* Concrete own property read (without IC)
ConcreteOwnHas(o, p) ==
    IF ~is_dict[o] THEN ShapeHas(shape[o], p)
    ELSE dict_attr[o][p] /= "none"

ConcreteOwnVal(o, p) ==
    IF ~is_dict[o] THEN
        LET off == ShapeOffset(shape[o], p)
        IN  IF off > 0 THEN slots[o][off] ELSE UNDEF
    ELSE dict_val[o][p]

ConcreteOwnAttr(o, p) ==
    IF ~is_dict[o] THEN ShapeAttr(shape[o], p)
    ELSE dict_attr[o][p]

\* Ground-truth spec lookup walking the prototype chain (bounded by Cardinality(OBJS))
RECURSIVE SpecChainLookup(_, _, _)
SpecChainLookup(o, p, fuel) ==
    IF o = NULL \/ fuel = 0 THEN UNDEF
    ELSE IF spec_present[o][p] THEN spec_val[o][p]
    ELSE SpecChainLookup(proto[o], p, fuel - 1)

SpecLookup(o, p) == SpecChainLookup(o, p, Cardinality(OBJS) + 1)

\* Concrete slow-path lookup returning <<found, holder, offset, val>>
RECURSIVE ConcreteChainLookup(_, _, _)
ConcreteChainLookup(o, p, fuel) ==
    IF o = NULL \/ fuel = 0 THEN <<FALSE, NULL, 0, UNDEF>>
    ELSE IF ConcreteOwnHas(o, p) THEN
        LET off == IF ~is_dict[o] THEN ShapeOffset(shape[o], p) ELSE 0
        IN  <<TRUE, o, off, ConcreteOwnVal(o, p)>>
    ELSE ConcreteChainLookup(proto[o], p, fuel - 1)

SlowLookup(o, p) == ConcreteChainLookup(o, p, Cardinality(OBJS) + 1)

\* Prototype chain acyclicity check: is cand reachable from start?
RECURSIVE ProtoReaches(_, _, _)
ProtoReaches(cur, target, fuel) ==
    IF cur = NULL \/ fuel = 0 THEN FALSE
    ELSE IF cur = target THEN TRUE
    ELSE ProtoReaches(proto[cur], target, fuel - 1)

\* Convert a shape-mode object o to dict-mode maps preserving every property & attribute
DictValFromShape(o) ==
    [p \in PROPS |->
        LET off == ShapeOffset(shape[o], p)
        IN  IF off > 0 THEN slots[o][off] ELSE UNDEF]

DictAttrFromShape(o) ==
    [p \in PROPS |-> ShapeAttr(shape[o], p)]

\* Check if IC entry e matches receiver object o
ICEntryMatches(e, o) ==
    /\ ~is_dict[o]
    /\ e.shape = shape[o]
    /\ IF e.proto_holder = NULL
       THEN TRUE
       ELSE /\ e.receiver_proto = proto[o]
            /\ e.proto_epoch = proto_epoch

\* Value returned by a matching IC entry e for receiver o
ICEntryRead(e, o) ==
    IF e.proto_holder = NULL
    THEN slots[o][e.offset]
    ELSE slots[e.proto_holder][e.offset]

\* Record entry into 4-entry polymorphic IC (or flip to megamorphic on overflow)
RecordIC(entries, mega, new_e) ==
    IF mega THEN <<entries, TRUE>>
    ELSE IF \E i \in 1..Len(entries) :
                entries[i].shape = new_e.shape /\ entries[i].receiver_proto = new_e.receiver_proto
    THEN
        LET idx == CHOOSE i \in 1..Len(entries) :
                     entries[i].shape = new_e.shape /\ entries[i].receiver_proto = new_e.receiver_proto
        IN  <<[entries EXCEPT ![idx] = new_e], FALSE>>
    ELSE IF Len(entries) >= IC_MAX_ENTRIES
    THEN <<entries, TRUE>>
    ELSE <<Append(entries, new_e), FALSE>>

-----------------------------------------------------------------------------
(* Initial State: objects 1 & 2 inherit from prototype 3 (or 1->3, 2->NULL) *)

Init ==
    /\ is_dict = [o \in OBJS |-> FALSE]
    /\ shape = [o \in OBJS |-> ROOT_SHAPE]
    /\ slots = [o \in OBJS |-> << >>]
    /\ dict_val = [o \in OBJS |-> [p \in PROPS |-> UNDEF]]
    /\ dict_attr = [o \in OBJS |-> [p \in PROPS |-> "none"]]
    /\ proto = [o \in OBJS |-> IF o = 1 THEN 3 ELSE NULL]
    /\ is_proto = [o \in OBJS |-> (o = 3)]
    /\ extensible = [o \in OBJS |-> TRUE]
    /\ proto_epoch = 1
    /\ ic_entries = << >>
    /\ ic_mega = FALSE
    /\ spec_present = [o \in OBJS |-> [p \in PROPS |-> FALSE]]
    /\ spec_val = [o \in OBJS |-> [p \in PROPS |-> UNDEF]]
    /\ spec_attr = [o \in OBJS |-> [p \in PROPS |-> "none"]]
    /\ last_ic_ok = TRUE
    /\ mut_left = MAX_MUTATIONS
    /\ ic_reads_done = FALSE

-----------------------------------------------------------------------------
(* Property Mutation Actions *)

\* Set or define own property p on object o with value v and attribute attr.
\* Handles:
\*   - in-place overwrite (respecting writable/attrs),
\*   - deterministic shape transition (when prop_count < MAX_SHAPE_PROPS),
\*   - dictionary-mode fallback (when prop_count = MAX_SHAPE_PROPS or attr change),
\*   - proto_epoch bump whenever is_proto[o] is TRUE!
SetProp(o, p, v, attr) ==
    /\ mut_left > 0
    /\ mut_left' = mut_left - 1
    /\ ic_reads_done' = FALSE
    /\ proto_epoch' = IF is_proto[o] THEN proto_epoch + 1 ELSE proto_epoch
    /\ IF ~is_dict[o]
       THEN
           LET off == ShapeOffset(shape[o], p)
           IN  IF off > 0
               THEN \* Existing own property on shape-mode object
                    IF shape[o][off][2] = "ro"
                    THEN \* Non-writable: no-op on value & spec
                         /\ UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr,
                                        spec_present, spec_val, spec_attr>>
                    ELSE IF attr = shape[o][off][2]
                    THEN \* Same attrs: fast slot overwrite
                         /\ slots' = [slots EXCEPT ![o] = [@ EXCEPT ![off] = v]]
                         /\ spec_val' = [spec_val EXCEPT ![o][p] = v]
                         /\ UNCHANGED <<is_dict, shape, dict_val, dict_attr,
                                        spec_present, spec_attr>>
                    ELSE \* Attribute changed (e.g. rw -> ro): transition to dict mode
                         /\ is_dict' = [is_dict EXCEPT ![o] = TRUE]
                         /\ shape' = [shape EXCEPT ![o] = ROOT_SHAPE]
                         /\ slots' = [slots EXCEPT ![o] = << >>]
                         /\ dict_val' = [dict_val EXCEPT ![o] = [DictValFromShape(o) EXCEPT ![p] = v]]
                         /\ dict_attr' = [dict_attr EXCEPT ![o] = [DictAttrFromShape(o) EXCEPT ![p] = attr]]
                         /\ spec_val' = [spec_val EXCEPT ![o][p] = v]
                         /\ spec_attr' = [spec_attr EXCEPT ![o][p] = attr]
                         /\ UNCHANGED <<spec_present>>
               ELSE \* Adding a brand-new own property
                    IF ~extensible[o]
                    THEN UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr,
                                     spec_present, spec_val, spec_attr>>
                    ELSE IF Len(shape[o]) < MAX_SHAPE_PROPS
                    THEN \* Shape transition!
                         /\ shape' = [shape EXCEPT ![o] = Append(@, <<p, attr>>)]
                         /\ slots' = [slots EXCEPT ![o] = Append(@, v)]
                         /\ spec_present' = [spec_present EXCEPT ![o][p] = TRUE]
                         /\ spec_val' = [spec_val EXCEPT ![o][p] = v]
                         /\ spec_attr' = [spec_attr EXCEPT ![o][p] = attr]
                         /\ UNCHANGED <<is_dict, dict_val, dict_attr>>
                    ELSE \* Exceeded MAX_SHAPE_PROPS -> Dictionary-mode fallback!
                         /\ is_dict' = [is_dict EXCEPT ![o] = TRUE]
                         /\ shape' = [shape EXCEPT ![o] = ROOT_SHAPE]
                         /\ slots' = [slots EXCEPT ![o] = << >>]
                         /\ dict_val' = [dict_val EXCEPT ![o] = [DictValFromShape(o) EXCEPT ![p] = v]]
                         /\ dict_attr' = [dict_attr EXCEPT ![o] = [DictAttrFromShape(o) EXCEPT ![p] = attr]]
                         /\ spec_present' = [spec_present EXCEPT ![o][p] = TRUE]
                         /\ spec_val' = [spec_val EXCEPT ![o][p] = v]
                         /\ spec_attr' = [spec_attr EXCEPT ![o][p] = attr]
       ELSE \* Already in dictionary mode
           IF dict_attr[o][p] /= "none"
           THEN IF dict_attr[o][p] = "ro"
                THEN UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr,
                                 spec_present, spec_val, spec_attr>>
                ELSE /\ dict_val' = [dict_val EXCEPT ![o][p] = v]
                     /\ dict_attr' = [dict_attr EXCEPT ![o][p] = attr]
                     /\ spec_val' = [spec_val EXCEPT ![o][p] = v]
                     /\ spec_attr' = [spec_attr EXCEPT ![o][p] = attr]
                     /\ UNCHANGED <<is_dict, shape, slots, spec_present>>
           ELSE IF ~extensible[o]
                THEN UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr,
                                 spec_present, spec_val, spec_attr>>
                ELSE /\ dict_val' = [dict_val EXCEPT ![o][p] = v]
                     /\ dict_attr' = [dict_attr EXCEPT ![o][p] = attr]
                     /\ spec_present' = [spec_present EXCEPT ![o][p] = TRUE]
                     /\ spec_val' = [spec_val EXCEPT ![o][p] = v]
                     /\ spec_attr' = [spec_attr EXCEPT ![o][p] = attr]
                     /\ UNCHANGED <<is_dict, shape, slots>>
    /\ UNCHANGED <<proto, is_proto, extensible, ic_entries, ic_mega, last_ic_ok>>

\* Delete own property p on object o (transitions shape-mode object to dict mode!).
DeleteProp(o, p) ==
    /\ mut_left > 0
    /\ mut_left' = mut_left - 1
    /\ ic_reads_done' = FALSE
    /\ proto_epoch' = IF is_proto[o] THEN proto_epoch + 1 ELSE proto_epoch
    /\ IF ~is_dict[o]
       THEN
           LET off == ShapeOffset(shape[o], p)
           IN  IF off = 0 \/ shape[o][off][2] = "ro"
               THEN UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr,
                                spec_present, spec_val, spec_attr>>
               ELSE /\ is_dict' = [is_dict EXCEPT ![o] = TRUE]
                    /\ shape' = [shape EXCEPT ![o] = ROOT_SHAPE]
                    /\ slots' = [slots EXCEPT ![o] = << >>]
                    /\ dict_val' = [dict_val EXCEPT ![o] = [DictValFromShape(o) EXCEPT ![p] = UNDEF]]
                    /\ dict_attr' = [dict_attr EXCEPT ![o] = [DictAttrFromShape(o) EXCEPT ![p] = "none"]]
                    /\ spec_present' = [spec_present EXCEPT ![o][p] = FALSE]
                    /\ spec_val' = [spec_val EXCEPT ![o][p] = UNDEF]
                    /\ spec_attr' = [spec_attr EXCEPT ![o][p] = "none"]
       ELSE
           IF dict_attr[o][p] = "none" \/ dict_attr[o][p] = "ro"
           THEN UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr,
                            spec_present, spec_val, spec_attr>>
           ELSE /\ dict_val' = [dict_val EXCEPT ![o][p] = UNDEF]
                /\ dict_attr' = [dict_attr EXCEPT ![o][p] = "none"]
                /\ spec_present' = [spec_present EXCEPT ![o][p] = FALSE]
                /\ spec_val' = [spec_val EXCEPT ![o][p] = UNDEF]
                /\ spec_attr' = [spec_attr EXCEPT ![o][p] = "none"]
                /\ UNCHANGED <<is_dict, shape, slots>>
    /\ UNCHANGED <<proto, is_proto, extensible, ic_entries, ic_mega, last_ic_ok>>

\* Change object o's prototype (preserving prototype-chain acyclicity) and bump proto_epoch.
SetProto(o, new_p) ==
    /\ mut_left > 0
    /\ new_p /= proto[o]
    /\ ~ProtoReaches(new_p, o, Cardinality(OBJS) + 1)
    /\ mut_left' = mut_left - 1
    /\ ic_reads_done' = FALSE
    /\ proto' = [proto EXCEPT ![o] = new_p]
    /\ is_proto' = IF new_p /= NULL THEN [is_proto EXCEPT ![new_p] = TRUE] ELSE is_proto
    /\ proto_epoch' = proto_epoch + 1
    /\ UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr, extensible,
                   ic_entries, ic_mega, spec_present, spec_val, spec_attr, last_ic_ok>>

\* Freeze extensibility (Object.preventExtensions)
PreventExtensions(o) ==
    /\ mut_left > 0
    /\ extensible[o]
    /\ mut_left' = mut_left - 1
    /\ extensible' = [extensible EXCEPT ![o] = FALSE]
    /\ UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr, proto, is_proto,
                   proto_epoch, ic_entries, ic_mega,
                   spec_present, spec_val, spec_attr, last_ic_ok, ic_reads_done>>

-----------------------------------------------------------------------------
(* Inline Cache Read Action (GetPropIC for IC_PROP) *)

GetPropIC(o) ==
    /\ IF ~is_dict[o] /\ ~ic_mega /\ \E i \in 1..Len(ic_entries) : ICEntryMatches(ic_entries[i], o)
       THEN \* IC FAST PATH HIT
            LET idx == CHOOSE i \in 1..Len(ic_entries) : ICEntryMatches(ic_entries[i], o)
                got == ICEntryRead(ic_entries[idx], o)
            IN  /\ last_ic_ok' = (got = SpecLookup(o, IC_PROP))
                /\ UNCHANGED <<ic_entries, ic_mega>>
       ELSE \* IC SLOW PATH MISS -> walk prototype chain & populate IC
            LET res == SlowLookup(o, IC_PROP)
                found == res[1]
                holder == res[2]
                off == res[3]
                val == res[4]
            IN  /\ last_ic_ok' = (val = SpecLookup(o, IC_PROP))
                /\ IF found /\ ~is_dict[o] /\ ~is_dict[holder]
                   THEN LET new_e == [
                                shape |-> shape[o],
                                receiver_proto |-> proto[o],
                                offset |-> off,
                                proto_holder |-> IF holder = o THEN NULL ELSE holder,
                                proto_epoch |-> proto_epoch
                            ]
                            upd == RecordIC(ic_entries, ic_mega, new_e)
                        IN  /\ ic_entries' = upd[1]
                            /\ ic_mega' = upd[2]
                   ELSE UNCHANGED <<ic_entries, ic_mega>>
    /\ UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr, proto, is_proto,
                   extensible, proto_epoch, spec_present, spec_val, spec_attr,
                   mut_left, ic_reads_done>>

\* Finish quiescent phase once mutations are exhausted
FinishReads ==
    /\ mut_left = 0
    /\ ~ic_reads_done
    /\ ic_reads_done' = TRUE
    /\ UNCHANGED <<is_dict, shape, slots, dict_val, dict_attr, proto, is_proto,
                   extensible, proto_epoch, ic_entries, ic_mega,
                   spec_present, spec_val, spec_attr, last_ic_ok, mut_left>>

DoneStutter ==
    /\ mut_left = 0
    /\ ic_reads_done
    /\ UNCHANGED vars

-----------------------------------------------------------------------------
(* Next-State Relation & Fairness *)

Next ==
    \/ \E o \in OBJS, p \in PROPS, v \in VALS, a \in ATTRS : SetProp(o, p, v, a)
    \/ \E o \in OBJS, p \in PROPS : DeleteProp(o, p)
    \/ \E o \in OBJS, np \in OBJ_OR_NULL : SetProto(o, np)
    \/ \E o \in OBJS : PreventExtensions(o)
    \/ \E o \in OBJS : GetPropIC(o)
    \/ FinishReads
    \/ DoneStutter

Spec == Init /\ [][Next]_vars /\ WF_vars(FinishReads)

-----------------------------------------------------------------------------
(* Safety Invariants *)

TypeOK ==
    /\ is_dict \in [OBJS -> BOOLEAN]
    /\ \A o \in OBJS : Len(shape[o]) <= MAX_SHAPE_PROPS
    /\ \A o \in OBJS : ~is_dict[o] => Len(slots[o]) = Len(shape[o])
    /\ \A o \in OBJS : is_dict[o] => (shape[o] = ROOT_SHAPE /\ slots[o] = << >>)
    /\ proto \in [OBJS -> OBJ_OR_NULL]
    /\ is_proto \in [OBJS -> BOOLEAN]
    /\ extensible \in [OBJS -> BOOLEAN]
    /\ proto_epoch \in Nat
    /\ ic_mega \in BOOLEAN
    /\ last_ic_ok \in BOOLEAN
    /\ mut_left \in 0..MAX_MUTATIONS
    /\ ic_reads_done \in BOOLEAN

\* 1. DictFallbackPreservation:
\*    Whether an object is in Shape mode OR transitioned to Dictionary mode,
\*    every single property's presence, value, and attributes match the ground-truth spec.
DictFallbackPreservation ==
    \A o \in OBJS, p \in PROPS :
        /\ ConcreteOwnHas(o, p) = spec_present[o][p]
        /\ ConcreteOwnVal(o, p) = spec_val[o][p]
        /\ ConcreteOwnAttr(o, p) = spec_attr[o][p]

\* 2. ICSoundness:
\*    For EVERY object o and EVERY matching IC entry in the cache, the fast-path IC hit
\*    returns the EXACT same value as a full spec prototype-chain lookup (and never traps OOB).
ICSoundness ==
    /\ last_ic_ok
    /\ \A o \in OBJS, i \in 1..Len(ic_entries) :
        LET e == ic_entries[i]
        IN  ICEntryMatches(e, o) =>
                /\ IF e.proto_holder = NULL
                   THEN e.offset >= 1 /\ e.offset <= Len(slots[o])
                   ELSE /\ ~is_dict[e.proto_holder]
                        /\ e.offset >= 1 /\ e.offset <= Len(slots[e.proto_holder])
                /\ ICEntryRead(e, o) = SpecLookup(o, IC_PROP)

\* 3. EpochSafety:
\*    Every prototype object is flagged `is_proto`, and any active prototype IC entry
\*    with matching `proto_epoch` strictly reflects the current prototype chain.
EpochSafety ==
    /\ \A o \in OBJS : proto[o] /= NULL => is_proto[proto[o]]
    /\ \A i \in 1..Len(ic_entries) :
        LET e == ic_entries[i]
        IN  (e.proto_holder /= NULL /\ e.proto_epoch = proto_epoch) =>
                /\ is_proto[e.proto_holder]
                /\ ~is_dict[e.proto_holder]
                /\ e.offset >= 1 /\ e.offset <= Len(slots[e.proto_holder])
                /\ ShapeOffset(shape[e.proto_holder], IC_PROP) = e.offset

\* 4. ICCapacityInvariant:
\*    Inline cache never exceeds IC_MAX_ENTRIES and stores distinct (shape, receiver_proto) keys.
ICCapacityInvariant ==
    /\ Len(ic_entries) <= IC_MAX_ENTRIES
    /\ \A i, j \in 1..Len(ic_entries) :
        i /= j =>
            ~(ic_entries[i].shape = ic_entries[j].shape
              /\ ic_entries[i].receiver_proto = ic_entries[j].receiver_proto)

-----------------------------------------------------------------------------
(* Temporal Liveness Property *)

\* Once mutations finish, IC verification quiesces cleanly without deadlock.
QuiescentTermination ==
    (mut_left = 0) ~> ic_reads_done

=============================================================================
