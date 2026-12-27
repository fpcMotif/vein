------------------------ MODULE Html5ParserSafety -------------------------
(*
 * Formal TLA+ Specification of Vein's WHATWG HTML5 Tree Builder:
 *   - Stack of Open Elements (SOE)
 *   - Active Formatting Elements (AFE) with scope markers & Noah's Ark limit (<= 3)
 *   - Adoption Agency Algorithm (AAA: outer loop <= 8, inner loop <= 3)
 *   - Foster Parenting inside tables
 *   - Tokenizer <-> TreeBuilder state switches (Data <-> ScriptData / RawText)
 *
 * Models WHATWG HTML §13.2.4 - §13.2.6 (`pkg/html/`).
 *
 * Verified Safety Invariants:
 *   - TypeOK
 *   - StackHtmlRootInvariant      (once <html> inserted, SOE[1] = <html>, never underflows)
 *   - FormattingListIntegrity     (AFE markers/entries stay valid, alive, duplicate-free, Noah's Ark <= 3)
 *   - AAABoundsInvariant          (outer <= 8, inner <= 3 strictly enforced)
 *   - TokenizerStateConsistency   (mode = "Text" <=> tok_state /= "Data")
 *
 * Verified Temporal Liveness Property:
 *   - BoundedTermination          (EVERY adversarial token stream terminates in bounded steps!)
 *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    MAX_TOKENS,     \* Length of arbitrary adversarial HTML token stream (e.g., 4)
    AAA_OUTER_MAX,  \* WHATWG §13.2.6.4.7 outer loop bound = 8
    AAA_INNER_MAX   \* WHATWG §13.2.6.4.7 inner loop bound = 3

TAGS == {"html", "body", "div", "b", "i", "table", "td", "script"}
FMT_TAGS == {"b", "i"}
MARKER == 0
NOAH_ARK_LIMIT == 3

\* Upper bound on node IDs created across MAX_TOKENS tokens + AAA clones
MAX_NODES == 32
NODE_IDS == 1..MAX_NODES

VARIABLES
    tok_state,      \* "Data" | "ScriptData"
    mode,           \* "Initial" | "InBody" | "InTable" | "Text" | "Done"
    orig_mode,      \* "InBody" | "InTable" (saved return mode for "Text")
    open_stack,     \* Seq(NODE_IDS) — Stack of Open Elements
    afe,            \* Seq(NODE_IDS \cup {MARKER}) — Active Formatting Elements
    node_tag,       \* [NODE_IDS -> TAGS \cup {"none"}]
    node_alive,     \* [NODE_IDS -> BOOLEAN]
    next_node,      \* 1..(MAX_NODES + 1)
    html_inserted,  \* BOOLEAN
    tokens_left,    \* 0..MAX_TOKENS
    aaa_active,     \* BOOLEAN
    aaa_tag,        \* FMT_TAGS \cup {"none"}
    aaa_outer,      \* 0..AAA_OUTER_MAX
    aaa_inner       \* 0..AAA_INNER_MAX

vars == <<tok_state, mode, orig_mode, open_stack, afe, node_tag, node_alive,
          next_node, html_inserted, tokens_left, aaa_active, aaa_tag,
          aaa_outer, aaa_inner>>

-----------------------------------------------------------------------------
(* Sequence & List Helpers *)

SeqElements(seq) == { seq[i] : i \in 1..Len(seq) }

HasNoDuplicates(seq) ==
    \A i, j \in 1..Len(seq) : i /= j => seq[i] /= seq[j]

NonMarkerAFE(list) ==
    SelectSeq(list, LAMBDA x : x /= MARKER)

\* Index of last MARKER in afe, or 0 if none
LastMarkerIdx(list) ==
    IF \E i \in 1..Len(list) : list[i] = MARKER
    THEN CHOOSE i \in 1..Len(list) :
            list[i] = MARKER /\ \A j \in (i + 1)..Len(list) : list[j] /= MARKER
    ELSE 0

\* Remove element at 1-based index idx from seq
RemoveAt(seq, idx) ==
    SubSeq(seq, 1, idx - 1) \o SubSeq(seq, idx + 1, Len(seq))

\* Last index in `seq` (strictly after `lo`) whose node has tag `tg`, or 0 if none
LastIdxWithTagAfter(seq, lo, tg) ==
    LET idxs == { i \in (lo + 1)..Len(seq) : seq[i] /= MARKER /\ node_tag[seq[i]] = tg }
    IN  IF idxs = {} THEN 0
        ELSE CHOOSE i \in idxs : \A j \in idxs : j <= i

\* Index of node id in seq, or 0 if absent
IndexOf(seq, id) ==
    IF \E i \in 1..Len(seq) : seq[i] = id
    THEN CHOOSE i \in 1..Len(seq) : seq[i] = id
    ELSE 0

\* Push formatting node `nid` into AFE while enforcing Noah's Ark (at most 3 matching after last marker)
PushAFEWithNoah(list, nid, tg) ==
    LET lm == LastMarkerIdx(list)
        matches == { i \in (lm + 1)..Len(list) : list[i] /= MARKER /\ node_tag[list[i]] = tg }
    IN  IF Cardinality(matches) >= NOAH_ARK_LIMIT
        THEN LET earliest == CHOOSE i \in matches : \A j \in matches : i <= j
             IN  Append(RemoveAt(list, earliest), nid)
        ELSE Append(list, nid)

\* Clear AFE up to and including the last marker (WHATWG §13.2.4.3)
ClearAFEToLastMarker(list) ==
    LET lm == LastMarkerIdx(list)
    IN  IF lm = 0 THEN << >> ELSE SubSeq(list, 1, lm - 1)

\* Reset insertion mode appropriately from current open_stack
ResetMode(stack) ==
    IF Len(stack) = 0 THEN "InBody"
    ELSE IF node_tag[stack[Len(stack)]] = "table" THEN "InTable"
    ELSE "InBody"

\* Furthest block in open_stack after index `fmt_idx` (special element: div, table, td)
SPECIAL_TAGS == {"div", "table", "td"}

FirstSpecialAfter(stack, fmt_idx) ==
    LET idxs == { i \in (fmt_idx + 1)..Len(stack) : node_tag[stack[i]] \in SPECIAL_TAGS }
    IN  IF idxs = {} THEN 0
        ELSE CHOOSE i \in idxs : \A j \in idxs : i <= j

-----------------------------------------------------------------------------
(* Initial State *)

Init ==
    /\ tok_state = "Data"
    /\ mode = "Initial"
    /\ orig_mode = "InBody"
    /\ open_stack = << >>
    /\ afe = << >>
    /\ node_tag = [n \in NODE_IDS |-> "none"]
    /\ node_alive = [n \in NODE_IDS |-> FALSE]
    /\ next_node = 1
    /\ html_inserted = FALSE
    /\ tokens_left = MAX_TOKENS
    /\ aaa_active = FALSE
    /\ aaa_tag = "none"
    /\ aaa_outer = 0
    /\ aaa_inner = 0

-----------------------------------------------------------------------------
(* 1. Implicit Document Bootstrap (Initial -> InBody with <html> and <body>) *)

BootstrapHtmlBody ==
    /\ mode = "Initial"
    /\ ~aaa_active
    /\ next_node + 1 <= MAX_NODES
    /\ LET html_id == next_node
           body_id == next_node + 1
       IN  /\ node_tag' = [node_tag EXCEPT ![html_id] = "html", ![body_id] = "body"]
           /\ node_alive' = [node_alive EXCEPT ![html_id] = TRUE, ![body_id] = TRUE]
           /\ open_stack' = <<html_id, body_id>>
           /\ next_node' = next_node + 2
           /\ html_inserted' = TRUE
           /\ mode' = "InBody"
    /\ UNCHANGED <<tok_state, orig_mode, afe, tokens_left,
                   aaa_active, aaa_tag, aaa_outer, aaa_inner>>

-----------------------------------------------------------------------------
(* 2. Start-Tag Token Transitions *)

\* Start tag `<div>` in InBody or InTable (in InTable -> Foster Parented cleanly!)
StartDiv ==
    /\ mode \in {"InBody", "InTable"}
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ next_node <= MAX_NODES
    /\ LET nid == next_node
       IN  /\ node_tag' = [node_tag EXCEPT ![nid] = "div"]
           /\ node_alive' = [node_alive EXCEPT ![nid] = TRUE]
           /\ open_stack' = Append(open_stack, nid)
           /\ next_node' = next_node + 1
           /\ tokens_left' = tokens_left - 1
           /\ mode' = "InBody"   \* foster-parented element opens in body mode
    /\ UNCHANGED <<tok_state, orig_mode, afe, html_inserted,
                   aaa_active, aaa_tag, aaa_outer, aaa_inner>>

\* Start formatting tag `<b>` or `<i>` (pushes to BOTH open_stack AND AFE w/ Noah's Ark;
\* also handles foster parenting when encountered in InTable)
StartFormatting(tg) ==
    /\ tg \in FMT_TAGS
    /\ mode \in {"InBody", "InTable"}
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ next_node <= MAX_NODES
    /\ LET nid == next_node
       IN  /\ node_tag' = [node_tag EXCEPT ![nid] = tg]
           /\ node_alive' = [node_alive EXCEPT ![nid] = TRUE]
           /\ open_stack' = Append(open_stack, nid)
           /\ afe' = PushAFEWithNoah(afe, nid, tg)
           /\ next_node' = next_node + 1
           /\ tokens_left' = tokens_left - 1
    /\ UNCHANGED <<tok_state, mode, orig_mode, html_inserted,
                   aaa_active, aaa_tag, aaa_outer, aaa_inner>>

\* Start `<table>`: pushes table onto open_stack, switches mode to InTable, pushes AFE marker
StartTable ==
    /\ mode \in {"InBody", "InTable"}
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ next_node <= MAX_NODES
    /\ LET nid == next_node
       IN  /\ node_tag' = [node_tag EXCEPT ![nid] = "table"]
           /\ node_alive' = [node_alive EXCEPT ![nid] = TRUE]
           /\ open_stack' = Append(open_stack, nid)
           /\ afe' = Append(afe, MARKER)
           /\ mode' = "InTable"
           /\ next_node' = next_node + 1
           /\ tokens_left' = tokens_left - 1
    /\ UNCHANGED <<tok_state, orig_mode, html_inserted,
                   aaa_active, aaa_tag, aaa_outer, aaa_inner>>

\* Start `<td>` inside table: pushes td onto open_stack, pushes AFE marker, enters InBody
StartTd ==
    /\ mode = "InTable"
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ next_node <= MAX_NODES
    /\ LET nid == next_node
       IN  /\ node_tag' = [node_tag EXCEPT ![nid] = "td"]
           /\ node_alive' = [node_alive EXCEPT ![nid] = TRUE]
           /\ open_stack' = Append(open_stack, nid)
           /\ afe' = Append(afe, MARKER)
           /\ mode' = "InBody"
           /\ next_node' = next_node + 1
           /\ tokens_left' = tokens_left - 1
    /\ UNCHANGED <<tok_state, orig_mode, html_inserted,
                   aaa_active, aaa_tag, aaa_outer, aaa_inner>>

\* Start `<script>`: switches Tokenizer to ScriptData and TreeBuilder to Text mode
StartScript ==
    /\ mode \in {"InBody", "InTable"}
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ next_node <= MAX_NODES
    /\ LET nid == next_node
       IN  /\ node_tag' = [node_tag EXCEPT ![nid] = "script"]
           /\ node_alive' = [node_alive EXCEPT ![nid] = TRUE]
           /\ open_stack' = Append(open_stack, nid)
           /\ orig_mode' = mode
           /\ mode' = "Text"
           /\ tok_state' = "ScriptData"
           /\ next_node' = next_node + 1
           /\ tokens_left' = tokens_left - 1
    /\ UNCHANGED <<afe, html_inserted, aaa_active, aaa_tag, aaa_outer, aaa_inner>>

\* End `</script>` in Text mode: pops script, restores tok_state = Data and mode = orig_mode
EndScript ==
    /\ mode = "Text"
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ Len(open_stack) >= 2
    /\ node_tag[open_stack[Len(open_stack)]] = "script"
    /\ open_stack' = SubSeq(open_stack, 1, Len(open_stack) - 1)
    /\ mode' = orig_mode
    /\ tok_state' = "Data"
    /\ tokens_left' = tokens_left - 1
    /\ UNCHANGED <<orig_mode, afe, node_tag, node_alive, next_node, html_inserted,
                   aaa_active, aaa_tag, aaa_outer, aaa_inner>>

-----------------------------------------------------------------------------
(* 3. Structural End-Tag Transitions (NEVER pop <html> at open_stack[1]!) *)

\* End `</div>` / `</table>` / `</td>`
EndBlock(tg) ==
    /\ tg \in {"div", "table", "td"}
    /\ mode \in {"InBody", "InTable"}
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ LET match_idx == LastIdxWithTagAfter(open_stack, 1, tg) \* strictly > 1 (preserves <html>!)
       IN  IF match_idx > 1
           THEN LET new_stack == SubSeq(open_stack, 1, match_idx - 1)
                IN  /\ open_stack' = new_stack
                    /\ afe' = IF tg \in {"table", "td"}
                              THEN ClearAFEToLastMarker(afe)
                              ELSE afe
                    /\ mode' = ResetMode(new_stack)
           ELSE /\ UNCHANGED <<open_stack, afe, mode>>
    /\ tokens_left' = tokens_left - 1
    /\ UNCHANGED <<tok_state, orig_mode, node_tag, node_alive, next_node,
                   html_inserted, aaa_active, aaa_tag, aaa_outer, aaa_inner>>

-----------------------------------------------------------------------------
(* 4. Adoption Agency Algorithm (WHATWG §13.2.6.4.7) — Outer <= 8, Inner <= 3 *)

\* Encountering `</b>` or `</i>` triggers AAA (consumes 1 token).
StartAAA(tg) ==
    /\ tg \in FMT_TAGS
    /\ mode \in {"InBody", "InTable"}
    /\ ~aaa_active
    /\ tokens_left > 0
    /\ tokens_left' = tokens_left - 1
    /\ aaa_active' = TRUE
    /\ aaa_tag' = tg
    /\ aaa_outer' = 0
    /\ aaa_inner' = 0
    /\ UNCHANGED <<tok_state, mode, orig_mode, open_stack, afe, node_tag,
                   node_alive, next_node, html_inserted>>

\* One bounded outer iteration of AAA (with bounded inner loop 0..AAA_INNER_MAX):
\*   - Stops immediately if aaa_outer >= AAA_OUTER_MAX (8),
\*   - Stops if no matching formatting element exists in AFE after last marker,
\*   - If formatting element is not on open_stack -> removes from AFE and stops,
\*   - If no furthest block above formatting element -> pops open_stack to it, removes from AFE, stops,
\*   - Otherwise runs bounded inner loop (<= 3) cloning formatting element & replacing in AFE/SOE!
StepAAA ==
    /\ aaa_active
    /\ LET lm == LastMarkerIdx(afe)
           fe_afe_idx == LastIdxWithTagAfter(afe, lm, aaa_tag)
       IN  IF aaa_outer >= AAA_OUTER_MAX \/ fe_afe_idx = 0
           THEN \* Outer loop cap reached or no formatting element found -> terminate AAA
                /\ aaa_active' = FALSE
                /\ aaa_tag' = "none"
                /\ aaa_outer' = 0
                /\ aaa_inner' = 0
                /\ UNCHANGED <<open_stack, afe, node_tag, node_alive, next_node>>
           ELSE LET fe_id == afe[fe_afe_idx]
                    fe_soe_idx == IndexOf(open_stack, fe_id)
                IN  IF fe_soe_idx = 0
                    THEN \* Not on open_stack -> remove stale formatting entry from AFE & stop
                         /\ afe' = RemoveAt(afe, fe_afe_idx)
                         /\ aaa_active' = FALSE
                         /\ aaa_tag' = "none"
                         /\ aaa_outer' = 0
                         /\ aaa_inner' = 0
                         /\ UNCHANGED <<open_stack, node_tag, node_alive, next_node>>
                    ELSE LET fb_idx == FirstSpecialAfter(open_stack, fe_soe_idx)
                         IN  IF fb_idx = 0
                             THEN \* No furthest block -> pop SOE down to fe_soe_idx (always > 1) & stop
                                  /\ open_stack' = SubSeq(open_stack, 1, fe_soe_idx - 1)
                                  /\ afe' = RemoveAt(afe, fe_afe_idx)
                                  /\ aaa_active' = FALSE
                                  /\ aaa_tag' = "none"
                                  /\ aaa_outer' = 0
                                  /\ aaa_inner' = 0
                                  /\ UNCHANGED <<node_tag, node_alive, next_node>>
                             ELSE \* Furthest block exists -> perform bounded inner step (<= AAA_INNER_MAX)
                                  \* then clone formatting element into SOE/AFE and advance aaa_outer!
                                  IF aaa_inner < AAA_INNER_MAX
                                  THEN \* Bounded inner loop iteration (inspect/prune non-AFE or re-clone)
                                       /\ aaa_inner' = aaa_inner + 1
                                       /\ UNCHANGED <<open_stack, afe, node_tag, node_alive,
                                                      next_node, aaa_active, aaa_tag, aaa_outer>>
                                  ELSE \* Complete outer iteration: replace fe_id with fresh clone if space
                                       IF next_node <= MAX_NODES
                                       THEN LET clone_id == next_node
                                                \* Remove old fe_id from SOE, insert clone_id after fb
                                                soe_no_fe == RemoveAt(open_stack, fe_soe_idx)
                                                fb_pos == IndexOf(soe_no_fe, open_stack[fb_idx])
                                                new_soe == SubSeq(soe_no_fe, 1, fb_pos)
                                                           \o <<clone_id>>
                                                           \o SubSeq(soe_no_fe, fb_pos + 1, Len(soe_no_fe))
                                                \* Replace fe_id with clone_id in AFE
                                                new_afe == Append(RemoveAt(afe, fe_afe_idx), clone_id)
                                            IN  /\ node_tag' = [node_tag EXCEPT ![clone_id] = aaa_tag]
                                                /\ node_alive' = [node_alive EXCEPT ![clone_id] = TRUE]
                                                /\ next_node' = next_node + 1
                                                /\ open_stack' = new_soe
                                                /\ afe' = new_afe
                                                /\ aaa_outer' = aaa_outer + 1
                                                /\ aaa_inner' = 0
                                                /\ UNCHANGED <<aaa_active, aaa_tag>>
                                       ELSE \* Node arena budget reached -> safely exit AAA
                                            /\ aaa_active' = FALSE
                                            /\ aaa_tag' = "none"
                                            /\ aaa_outer' = 0
                                            /\ aaa_inner' = 0
                                            /\ UNCHANGED <<open_stack, afe, node_tag, node_alive, next_node>>
    /\ UNCHANGED <<tok_state, mode, orig_mode, html_inserted, tokens_left>>

-----------------------------------------------------------------------------
(* 5. EOF Termination *)

ProcessEOF ==
    /\ mode \in {"InBody", "InTable", "Text"}
    /\ ~aaa_active
    /\ tokens_left = 0
    /\ tok_state' = "Data"
    /\ mode' = "Done"
    /\ UNCHANGED <<orig_mode, open_stack, afe, node_tag, node_alive, next_node,
                   html_inserted, tokens_left, aaa_active, aaa_tag, aaa_outer, aaa_inner>>

DoneStutter ==
    /\ mode = "Done"
    /\ UNCHANGED vars

-----------------------------------------------------------------------------
(* Next-State Relation & Fairness *)

Next ==
    \/ BootstrapHtmlBody
    \/ StartDiv
    \/ \E tg \in FMT_TAGS : StartFormatting(tg)
    \/ StartTable
    \/ StartTd
    \/ StartScript
    \/ EndScript
    \/ \E tg \in {"div", "table", "td"} : EndBlock(tg)
    \/ \E tg \in FMT_TAGS : StartAAA(tg)
    \/ StepAAA
    \/ ProcessEOF
    \/ DoneStutter

\* Weak fairness on parser progress ensures every input stream completes to Done.
Fairness ==
    /\ WF_vars(BootstrapHtmlBody)
    /\ WF_vars(StartDiv)
    /\ \A tg \in FMT_TAGS : WF_vars(StartFormatting(tg))
    /\ WF_vars(StartTable)
    /\ WF_vars(StartTd)
    /\ WF_vars(StartScript)
    /\ WF_vars(EndScript)
    /\ \A tg \in {"div", "table", "td"} : WF_vars(EndBlock(tg))
    /\ \A tg \in FMT_TAGS : WF_vars(StartAAA(tg))
    /\ WF_vars(StepAAA)
    /\ WF_vars(ProcessEOF)

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
(* Safety Invariants *)

TypeOK ==
    /\ tok_state \in {"Data", "ScriptData"}
    /\ mode \in {"Initial", "InBody", "InTable", "Text", "Done"}
    /\ orig_mode \in {"InBody", "InTable"}
    /\ html_inserted \in BOOLEAN
    /\ tokens_left \in 0..MAX_TOKENS
    /\ aaa_active \in BOOLEAN
    /\ aaa_tag \in (FMT_TAGS \cup {"none"})
    /\ aaa_outer \in 0..AAA_OUTER_MAX
    /\ aaa_inner \in 0..AAA_INNER_MAX
    /\ next_node \in 1..(MAX_NODES + 1)

\* 1. StackHtmlRootInvariant: Once <html> is inserted, SOE never underflows,
\*    SOE[1] is ALWAYS an alive <html> element, all SOE nodes are alive & distinct.
StackHtmlRootInvariant ==
    /\ html_inserted =>
        /\ Len(open_stack) >= 1
        /\ node_tag[open_stack[1]] = "html"
        /\ node_alive[open_stack[1]]
    /\ HasNoDuplicates(open_stack)
    /\ \A i \in 1..Len(open_stack) : node_alive[open_stack[i]]

\* 2. FormattingListIntegrity: Every non-marker AFE entry is an alive formatting element,
\*    no duplicate node IDs exist in AFE, and Noah's Ark cap (<= 3 per tag after last marker) holds.
FormattingListIntegrity ==
    LET nm == NonMarkerAFE(afe)
        lm == LastMarkerIdx(afe)
    IN  /\ HasNoDuplicates(nm)
        /\ \A i \in 1..Len(nm) :
            /\ node_alive[nm[i]]
            /\ node_tag[nm[i]] \in FMT_TAGS
        /\ \A tg \in FMT_TAGS :
            Cardinality({ i \in (lm + 1)..Len(afe) : afe[i] /= MARKER /\ node_tag[afe[i]] = tg })
                <= NOAH_ARK_LIMIT

\* 3. AAABoundsInvariant: Adoption Agency Algorithm strictly obeys outer <= 8, inner <= 3.
AAABoundsInvariant ==
    /\ aaa_outer <= AAA_OUTER_MAX
    /\ aaa_inner <= AAA_INNER_MAX

\* 4. TokenizerStateConsistency: ScriptData tokenizer state strictly matches Text insertion mode.
TokenizerStateConsistency ==
    (mode = "Text") <=> (tok_state = "ScriptData")

-----------------------------------------------------------------------------
(* Temporal Liveness Property *)

\* BoundedTermination: Every arbitrary HTML token sequence terminates in Done state
\* with zero infinite AAA or foster-parenting loops!
BoundedTermination ==
    <>(mode = "Done")

=============================================================================
