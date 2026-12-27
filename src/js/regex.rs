use oxc_allocator::Allocator;
use oxc_regular_expression::{LiteralParser, Options, ast};
use oxc_syntax::identifier::{is_identifier_part_unicode, is_identifier_start_unicode};
use std::collections::HashMap;

const STEP_LIMIT: usize = 2_500_000;

#[derive(Clone, Debug)]
pub struct CompiledRegex {
    pub pattern: String,
    pub flags: String,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub sticky: bool,
    pub has_indices: bool,
    pub capture_count: usize,
    pub group_names: Vec<(String, usize)>,
    insts: Vec<Inst>,
    loop_count: usize,
    anchored_start: bool,
    first_unit: Option<u16>,
}

#[derive(Clone, Debug)]
pub struct RegexMatch {
    pub start: usize,
    pub end: usize,
    pub captures: Vec<Option<(usize, usize)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnchorKind {
    Start,
    End,
    StartBuffer,
    EndBuffer,
    EndBufferOptionalNewline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscapeKind {
    Digit,
    NotDigit,
    Space,
    NotSpace,
    Word,
    NotWord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClassSetOp {
    Union,
    Intersection,
    Subtraction,
}

#[derive(Clone, Debug)]
struct CompiledClass {
    negative: bool,
    ignore_case: bool,
    full_unicode: bool,
    kind: ClassSetOp,
    items: Vec<ClassItem>,
    ascii_bitmap: u128,
}

#[derive(Clone, Debug)]
enum ClassItem {
    Char(u32),
    Range(u32, u32),
    Escape(EscapeKind),
    UnicodeProp(UnicodeProp),
    Nested(Box<CompiledClass>),
}

#[derive(Clone, Debug)]
struct UnicodeProp {
    negative: bool,
    kind: UnicodePropKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnicodePropKind {
    GcL,
    GcLC,
    GcLu,
    GcLl,
    GcLt,
    GcLm,
    GcLo,
    GcM,
    GcMn,
    GcMc,
    GcMe,
    GcN,
    GcNd,
    GcNl,
    GcNo,
    GcP,
    GcPc,
    GcPd,
    GcPs,
    GcPe,
    GcPi,
    GcPf,
    GcPo,
    GcS,
    GcSm,
    GcSc,
    GcSk,
    GcSo,
    GcZ,
    GcZs,
    GcZl,
    GcZp,
    GcC,
    GcCc,
    GcCf,
    GcCs,
    GcCo,
    GcCn,
    Ascii,
    AsciiHexDigit,
    Alphabetic,
    Any,
    Assigned,
    BidiControl,
    BidiMirrored,
    CaseIgnorable,
    Cased,
    ChangesWhenCasefolded,
    ChangesWhenCasemapped,
    ChangesWhenLowercased,
    ChangesWhenNfkcCasefolded,
    ChangesWhenTitlecased,
    ChangesWhenUppercased,
    Dash,
    DefaultIgnorable,
    Deprecated,
    Diacritic,
    Emoji,
    EmojiComponent,
    EmojiModifier,
    EmojiModifierBase,
    EmojiPresentation,
    ExtendedPictographic,
    Extender,
    GraphemeBase,
    GraphemeExtend,
    HexDigit,
    IdsBinaryOperator,
    IdsTrinaryOperator,
    IdContinue,
    IdStart,
    Ideographic,
    JoinControl,
    LogicalOrderException,
    Lowercase,
    Math,
    NoncharacterCodePoint,
    PatternSyntax,
    PatternWhiteSpace,
    QuotationMark,
    Radical,
    RegionalIndicator,
    SentenceTerminal,
    SoftDotted,
    TerminalPunctuation,
    UnifiedIdeograph,
    Uppercase,
    VariationSelector,
    WhiteSpace,
    XidContinue,
    XidStart,
    Script(ScriptKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptKind {
    Latin,
    Greek,
    Cyrillic,
    Arabic,
    Hebrew,
    Devanagari,
    Bengali,
    Gurmukhi,
    Gujarati,
    Oriya,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Sinhala,
    Thai,
    Lao,
    Tibetan,
    Myanmar,
    Georgian,
    Hangul,
    Ethiopic,
    Cherokee,
    Khmer,
    Armenian,
    Syriac,
    Thaana,
    Hiragana,
    Katakana,
    KatakanaOrHiragana,
    Bopomofo,
    Han,
    Braille,
    Runic,
    Ogham,
    CanadianAboriginal,
    Mongolian,
    Yi,
    Tifinagh,
    Coptic,
    Gothic,
    Deseret,
    EgyptianHieroglyphs,
    Cuneiform,
    Inherited,
    Common,
    Unknown,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StringPropKind {
    BasicEmoji,
    EmojiKeycapSequence,
    RgiEmojiModifierSequence,
    RgiEmojiFlagSequence,
    RgiEmojiTagSequence,
    RgiEmojiZwjSequence,
    RgiEmoji,
}

#[derive(Clone, Debug)]
struct CharClassStringsData {
    strings: Vec<Vec<u32>>,
    string_props: Vec<StringPropKind>,
    has_empty: bool,
    single: Box<CompiledClass>,
    ignore_case: bool,
}

#[derive(Clone, Debug)]
struct RepeatStartData {
    loop_id: usize,
    min: u64,
    max: Option<u64>,
    greedy: bool,
    exit_pc: usize,
}

#[derive(Clone, Debug)]
struct RepeatNextData {
    loop_id: usize,
    min: u64,
    max: Option<u64>,
    greedy: bool,
    body_pc: usize,
    exit_pc: usize,
}

#[derive(Clone, Debug)]
struct BackrefData {
    indices: Box<[usize]>,
    ignore_case: bool,
}

#[derive(Clone, Debug)]
enum Inst {
    Char {
        cp: u32,
        ignore_case: bool,
    },
    Any {
        dot_all: bool,
    },
    Escape {
        kind: EscapeKind,
        ignore_case: bool,
    },
    UnicodeProp(UnicodeProp),
    StringProp(StringPropKind),
    CharClass(Box<CompiledClass>),
    CharClassStrings(Box<CharClassStringsData>),
    Anchor {
        kind: AnchorKind,
        multiline: bool,
    },
    WordBoundary {
        positive: bool,
        ignore_case: bool,
    },
    SaveStart(usize),
    SaveEnd(usize),
    SaveEndBack(usize),
    SaveStartBack(usize),
    Split(u32, u32),
    Jump(usize),
    RepeatStart(Box<RepeatStartData>),
    RepeatBody {
        loop_id: u32,
        cap_start: u32,
        cap_end: u32,
    },
    RepeatNext(Box<RepeatNextData>),
    Backref(Box<BackrefData>),
    LookAround {
        dir_forward: bool,
        positive: bool,
        sub_pc: u32,
    },
    SubMatch,
    Match,
}

#[derive(Clone, Copy, Debug)]
struct CompileFlags {
    ignore_case: bool,
    multiline: bool,
    dot_all: bool,
    full_unicode: bool,
    dir_forward: bool,
}

struct Compiler {
    insts: Vec<Inst>,
    loop_count: usize,
    group_map: HashMap<u32, usize>,
    group_names: Vec<(String, usize)>,
    capture_count: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct LoopState {
    count: u64,
    iter_start: usize,
}

#[derive(Clone, Copy, Debug)]
struct Choice {
    pc: usize,
    pos: usize,
    undo_len: usize,
}

#[derive(Clone, Copy, Debug)]
struct LookFrame {
    return_pc: usize,
    saved_pos: usize,
    saved_backward: bool,
    positive: bool,
    choice_base: usize,
    undo_base: usize,
}

#[derive(Clone, Copy, Debug)]
enum Undo {
    Capture(usize, Option<(usize, usize)>),
    CapStart(usize, Option<usize>),
    CapEndBack(usize, Option<usize>),
    Loop(usize, LoopState),
}

struct VmState {
    captures: Vec<Option<(usize, usize)>>,
    cap_starts: Vec<Option<usize>>,
    cap_ends_back: Vec<Option<usize>>,
    loops: Vec<LoopState>,
    choices: Vec<Choice>,
    undos: Vec<Undo>,
    look_stack: Vec<LookFrame>,
}

impl VmState {
    fn new(capture_count: usize, loop_count: usize) -> Self {
        Self {
            captures: vec![None; capture_count],
            cap_starts: vec![None; capture_count],
            cap_ends_back: vec![None; capture_count],
            loops: vec![LoopState::default(); loop_count],
            choices: Vec::with_capacity(32),
            undos: Vec::with_capacity(32),
            look_stack: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.choices.clear();
        self.undos.clear();
        self.look_stack.clear();
        if !self.captures.is_empty() {
            self.captures.fill(None);
            self.cap_starts.fill(None);
            self.cap_ends_back.fill(None);
        }
        if !self.loops.is_empty() {
            self.loops.fill(LoopState::default());
        }
    }

    #[inline]
    fn rewind_undos(&mut self, target_len: usize) {
        while self.undos.len() > target_len {
            match self.undos.pop().unwrap() {
                Undo::Capture(i, v) => self.captures[i] = v,
                Undo::CapStart(i, v) => self.cap_starts[i] = v,
                Undo::CapEndBack(i, v) => self.cap_ends_back[i] = v,
                Undo::Loop(i, v) => self.loops[i] = v,
            }
        }
    }
}

impl CompiledRegex {
    pub fn compile(pattern: &str, flags: &str) -> Result<Self, String> {
        let mut global = false;
        let mut ignore_case = false;
        let mut multiline = false;
        let mut dot_all = false;
        let mut unicode = false;
        let mut unicode_sets = false;
        let mut sticky = false;
        let mut has_indices = false;

        for ch in flags.chars() {
            let slot = match ch {
                'd' => &mut has_indices,
                'g' => &mut global,
                'i' => &mut ignore_case,
                'm' => &mut multiline,
                's' => &mut dot_all,
                'u' => &mut unicode,
                'v' => &mut unicode_sets,
                'y' => &mut sticky,
                _ => return Err(format!("Invalid regular expression flag: {ch}")),
            };
            if *slot {
                return Err(format!("Duplicate regular expression flag: {ch}"));
            }
            *slot = true;
        }

        if unicode && unicode_sets {
            return Err("Invalid regular expression flags: cannot combine u and v".to_string());
        }

        let allocator = Allocator::default();
        let parsed = LiteralParser::new(&allocator, pattern, Some(flags), Options::default())
            .parse()
            .map_err(|e| e.to_string())?;

        let full_unicode = unicode || unicode_sets;
        let mut compiler = Compiler {
            insts: Vec::with_capacity(32),
            loop_count: 0,
            group_map: HashMap::new(),
            group_names: Vec::new(),
            capture_count: 0,
        };

        compiler.index_disjunction(&parsed.body);

        let cflags = CompileFlags {
            ignore_case,
            multiline,
            dot_all,
            full_unicode,
            dir_forward: true,
        };
        compiler.compile_disjunction(&parsed.body, cflags);
        compiler.insts.push(Inst::Match);
        compiler.insts.shrink_to_fit();
        compiler.group_names.shrink_to_fit();

        let (anchored_start, first_unit) =
            analyze_prefix(&parsed.body, multiline, ignore_case, full_unicode);

        let mut canon_flags = String::with_capacity(8);
        if has_indices {
            canon_flags.push('d');
        }
        if global {
            canon_flags.push('g');
        }
        if ignore_case {
            canon_flags.push('i');
        }
        if multiline {
            canon_flags.push('m');
        }
        if dot_all {
            canon_flags.push('s');
        }
        if unicode {
            canon_flags.push('u');
        }
        if unicode_sets {
            canon_flags.push('v');
        }
        if sticky {
            canon_flags.push('y');
        }

        let source_pattern = if pattern.is_empty() {
            "(?:)".to_string()
        } else {
            pattern.to_string()
        };

        Ok(Self {
            pattern: source_pattern,
            flags: canon_flags,
            global,
            ignore_case,
            multiline,
            dot_all,
            unicode,
            unicode_sets,
            sticky,
            has_indices,
            capture_count: compiler.capture_count,
            group_names: compiler.group_names,
            insts: compiler.insts,
            loop_count: compiler.loop_count,
            anchored_start,
            first_unit,
        })
    }

    pub fn exec(&self, input: &[u16], start_idx: usize) -> Option<RegexMatch> {
        if start_idx > input.len() {
            return None;
        }

        let full_unicode = self.unicode || self.unicode_sets;
        let mut search_pos = start_idx;
        if full_unicode
            && search_pos > 0
            && search_pos < input.len()
            && is_lead_surrogate(input[search_pos - 1])
            && is_trail_surrogate(input[search_pos])
        {
            search_pos -= 1;
        }

        if self.anchored_start && search_pos > 0 {
            return None;
        }

        let mut state = VmState::new(self.capture_count, self.loop_count);
        let mut steps = 0usize;

        loop {
            if !self.sticky
                && let Some(fu) = self.first_unit
            {
                if search_pos >= input.len() {
                    return None;
                }
                if let Some(rel) = input[search_pos..].iter().position(|&u| u == fu) {
                    search_pos += rel;
                } else {
                    return None;
                }
            }

            state.reset();
            if let Some(end_pos) = self.run_at(input, search_pos, full_unicode, &mut state, &mut steps) {
                return Some(RegexMatch {
                    start: search_pos,
                    end: end_pos,
                    captures: state.captures,
                });
            }

            if steps >= STEP_LIMIT || self.sticky || search_pos >= input.len() {
                return None;
            }

            if self.anchored_start {
                return None;
            }

            if full_unicode
                && is_lead_surrogate(input[search_pos])
                && search_pos + 1 < input.len()
                && is_trail_surrogate(input[search_pos + 1])
            {
                search_pos += 2;
            } else {
                search_pos += 1;
            }
        }
    }

    fn run_at(
        &self,
        input: &[u16],
        start_pos: usize,
        full_unicode: bool,
        state: &mut VmState,
        steps: &mut usize,
    ) -> Option<usize> {
        let mut pc = 0usize;
        let mut pos = start_pos;
        let mut backward = false;

        'vm: loop {
            if *steps >= STEP_LIMIT {
                return None;
            }
            *steps += 1;

            let failed = match &self.insts[pc] {
                Inst::Char { cp, ignore_case } => {
                    if let Some((c, next_pos)) = step_char(input, pos, full_unicode, backward) {
                        let matched = if *ignore_case {
                            canonicalize(c, full_unicode) == canonicalize(*cp, full_unicode)
                        } else {
                            c == *cp
                        };
                        if matched {
                            pos = next_pos;
                            pc += 1;
                            false
                        } else {
                            true
                        }
                    } else {
                        true
                    }
                }
                Inst::Any { dot_all } => {
                    if let Some((c, next_pos)) = step_char(input, pos, full_unicode, backward) {
                        if *dot_all || !is_line_terminator(c) {
                            pos = next_pos;
                            pc += 1;
                            false
                        } else {
                            true
                        }
                    } else {
                        true
                    }
                }
                Inst::Escape { kind, ignore_case } => {
                    if let Some((c, next_pos)) = step_char(input, pos, full_unicode, backward) {
                        if matches_escape(*kind, c, *ignore_case, full_unicode) {
                            pos = next_pos;
                            pc += 1;
                            false
                        } else {
                            true
                        }
                    } else {
                        true
                    }
                }
                Inst::UnicodeProp(prop) => {
                    if let Some((c, next_pos)) = step_char(input, pos, full_unicode, backward) {
                        if prop.matches(c) {
                            pos = next_pos;
                            pc += 1;
                            false
                        } else {
                            true
                        }
                    } else {
                        true
                    }
                }
                Inst::StringProp(kind) => {
                    let candidates = match_string_prop(*kind, input, pos, full_unicode, backward);
                    if candidates.is_empty() {
                        true
                    } else {
                        let undo_len = state.undos.len();
                        for &alt_pos in candidates[1..].iter().rev() {
                            state.choices.push(Choice {
                                pc: pc + 1,
                                pos: alt_pos,
                                undo_len,
                            });
                        }
                        pos = candidates[0];
                        pc += 1;
                        false
                    }
                }
                Inst::CharClass(cc) => {
                    if let Some((c, next_pos)) = step_char(input, pos, full_unicode, backward) {
                        if cc.matches_cp(c) {
                            pos = next_pos;
                            pc += 1;
                            false
                        } else {
                            true
                        }
                    } else {
                        true
                    }
                }
                Inst::CharClassStrings(ccs) => {
                    let CharClassStringsData {
                        strings,
                        string_props,
                        has_empty,
                        single,
                        ignore_case,
                    } = ccs.as_ref();
                    let mut candidates = Vec::new();
                    for sp in string_props {
                        for np in match_string_prop(*sp, input, pos, full_unicode, backward) {
                            if !candidates.contains(&np) {
                                candidates.push(np);
                            }
                        }
                    }
                    for seq in strings {
                        if let Some(np) =
                            match_cp_seq(input, pos, seq, *ignore_case, full_unicode, backward)
                            && !candidates.contains(&np)
                        {
                            candidates.push(np);
                        }
                    }
                    if backward {
                        candidates.sort();
                    } else {
                        candidates.sort_by(|a, b| b.cmp(a));
                    }
                    if let Some((c, next_pos)) = step_char(input, pos, full_unicode, backward)
                        && single.matches_cp(c)
                        && !candidates.contains(&next_pos)
                    {
                        candidates.push(next_pos);
                    }
                    if *has_empty && !candidates.contains(&pos) {
                        candidates.push(pos);
                    }
                    if candidates.is_empty() {
                        true
                    } else {
                        let undo_len = state.undos.len();
                        for &alt_pos in candidates[1..].iter().rev() {
                            state.choices.push(Choice {
                                pc: pc + 1,
                                pos: alt_pos,
                                undo_len,
                            });
                        }
                        pos = candidates[0];
                        pc += 1;
                        false
                    }
                }
                Inst::Anchor { kind, multiline } => {
                    let ok = match kind {
                        AnchorKind::Start => {
                            pos == 0
                                || (*multiline
                                    && read_prev_char(input, pos, full_unicode)
                                        .is_some_and(|(c, _)| is_line_terminator(c)))
                        }
                        AnchorKind::End => {
                            pos == input.len()
                                || (*multiline
                                    && read_char(input, pos, full_unicode)
                                        .is_some_and(|(c, _)| is_line_terminator(c)))
                        }
                        AnchorKind::StartBuffer => pos == 0,
                        AnchorKind::EndBuffer => pos == input.len(),
                        AnchorKind::EndBufferOptionalNewline => {
                            pos == input.len()
                                || (pos + 1 == input.len()
                                    && is_line_terminator(input[pos] as u32))
                                || (pos + 2 == input.len()
                                    && input[pos] == 0x000D
                                    && input[pos + 1] == 0x000A)
                        }
                    };
                    if ok {
                        pc += 1;
                        false
                    } else {
                        true
                    }
                }
                Inst::WordBoundary {
                    positive,
                    ignore_case,
                } => {
                    let prev_w = read_prev_char(input, pos, full_unicode)
                        .is_some_and(|(c, _)| is_word_char(c, *ignore_case, full_unicode));
                    let curr_w = read_char(input, pos, full_unicode)
                        .is_some_and(|(c, _)| is_word_char(c, *ignore_case, full_unicode));
                    let is_boundary = prev_w != curr_w;
                    if is_boundary == *positive {
                        pc += 1;
                        false
                    } else {
                        true
                    }
                }
                Inst::SaveStart(idx) => {
                    state.undos.push(Undo::CapStart(*idx, state.cap_starts[*idx]));
                    state.cap_starts[*idx] = Some(pos);
                    pc += 1;
                    false
                }
                Inst::SaveEnd(idx) => {
                    if let Some(s) = state.cap_starts[*idx] {
                        state.undos.push(Undo::Capture(*idx, state.captures[*idx]));
                        state.captures[*idx] = Some((s, pos));
                    }
                    pc += 1;
                    false
                }
                Inst::SaveEndBack(idx) => {
                    state
                        .undos
                        .push(Undo::CapEndBack(*idx, state.cap_ends_back[*idx]));
                    state.cap_ends_back[*idx] = Some(pos);
                    pc += 1;
                    false
                }
                Inst::SaveStartBack(idx) => {
                    if let Some(e) = state.cap_ends_back[*idx] {
                        state.undos.push(Undo::Capture(*idx, state.captures[*idx]));
                        state.captures[*idx] = Some((pos, e));
                    }
                    pc += 1;
                    false
                }
                Inst::Split(p1, p2) => {
                    state.choices.push(Choice {
                        pc: *p2 as usize,
                        pos,
                        undo_len: state.undos.len(),
                    });
                    pc = *p1 as usize;
                    false
                }
                Inst::Jump(target) => {
                    pc = *target;
                    false
                }
                Inst::RepeatStart(rs) => {
                    let RepeatStartData {
                        loop_id,
                        min,
                        max,
                        greedy,
                        exit_pc,
                    } = rs.as_ref();
                    state
                        .undos
                        .push(Undo::Loop(*loop_id, state.loops[*loop_id]));
                    state.loops[*loop_id] = LoopState {
                        count: 0,
                        iter_start: pos,
                    };
                    if *max == Some(0) {
                        pc = *exit_pc;
                    } else if *min > 0 {
                        pc += 1;
                    } else if *greedy {
                        state.choices.push(Choice {
                            pc: *exit_pc,
                            pos,
                            undo_len: state.undos.len(),
                        });
                        pc += 1;
                    } else {
                        state.choices.push(Choice {
                            pc: pc + 1,
                            pos,
                            undo_len: state.undos.len(),
                        });
                        pc = *exit_pc;
                    }
                    false
                }
                Inst::RepeatBody {
                    loop_id,
                    cap_start,
                    cap_end,
                } => {
                    let loop_id = *loop_id as usize;
                    state
                        .undos
                        .push(Undo::Loop(loop_id, state.loops[loop_id]));
                    state.loops[loop_id].iter_start = pos;
                    for c in (*cap_start as usize)..(*cap_end as usize) {
                        if state.captures[c].is_some() {
                            state.undos.push(Undo::Capture(c, state.captures[c]));
                            state.captures[c] = None;
                        }
                        if state.cap_starts[c].is_some() {
                            state.undos.push(Undo::CapStart(c, state.cap_starts[c]));
                            state.cap_starts[c] = None;
                        }
                        if state.cap_ends_back[c].is_some() {
                            state
                                .undos
                                .push(Undo::CapEndBack(c, state.cap_ends_back[c]));
                            state.cap_ends_back[c] = None;
                        }
                    }
                    pc += 1;
                    false
                }
                Inst::RepeatNext(rn) => {
                    let RepeatNextData {
                        loop_id,
                        min,
                        max,
                        greedy,
                        body_pc,
                        exit_pc,
                    } = rn.as_ref();
                    let prev = state.loops[*loop_id];
                    if prev.count >= *min && pos == prev.iter_start {
                        true
                    } else {
                        let new_count = prev.count + 1;
                        state.undos.push(Undo::Loop(*loop_id, prev));
                        state.loops[*loop_id].count = new_count;
                        if new_count < *min {
                            pc = *body_pc;
                        } else if *max == Some(new_count) {
                            pc = *exit_pc;
                        } else if *greedy {
                            state.choices.push(Choice {
                                pc: *exit_pc,
                                pos,
                                undo_len: state.undos.len(),
                            });
                            pc = *body_pc;
                        } else {
                            state.choices.push(Choice {
                                pc: *body_pc,
                                pos,
                                undo_len: state.undos.len(),
                            });
                            pc = *exit_pc;
                        }
                        false
                    }
                }
                Inst::Backref(br) => {
                    let BackrefData {
                        indices,
                        ignore_case,
                    } = br.as_ref();
                    let matched_cap = indices.iter().find_map(|&i| state.captures[i]);
                    if let Some((cap_s, cap_e)) = matched_cap {
                        if let Some(next_pos) = match_backref(
                            input,
                            pos,
                            cap_s,
                            cap_e,
                            *ignore_case,
                            full_unicode,
                            backward,
                        ) {
                            pos = next_pos;
                            pc += 1;
                            false
                        } else {
                            true
                        }
                    } else {
                        pc += 1;
                        false
                    }
                }
                Inst::LookAround {
                    dir_forward,
                    positive,
                    sub_pc,
                } => {
                    state.look_stack.push(LookFrame {
                        return_pc: pc + 1,
                        saved_pos: pos,
                        saved_backward: backward,
                        positive: *positive,
                        choice_base: state.choices.len(),
                        undo_base: state.undos.len(),
                    });
                    backward = !*dir_forward;
                    pc = *sub_pc as usize;
                    false
                }
                Inst::SubMatch => {
                    let frame = state.look_stack.pop().unwrap();
                    state.choices.truncate(frame.choice_base);
                    pos = frame.saved_pos;
                    backward = frame.saved_backward;
                    if frame.positive {
                        pc = frame.return_pc;
                        false
                    } else {
                        state.rewind_undos(frame.undo_base);
                        true
                    }
                }
                Inst::Match => {
                    return Some(pos);
                }
            };

            if failed {
                loop {
                    let choice_floor = state.look_stack.last().map_or(0, |f| f.choice_base);
                    if state.choices.len() > choice_floor {
                        let choice = state.choices.pop().unwrap();
                        state.rewind_undos(choice.undo_len);
                        pc = choice.pc;
                        pos = choice.pos;
                        continue 'vm;
                    }
                    if let Some(frame) = state.look_stack.pop() {
                        state.rewind_undos(frame.undo_base);
                        pos = frame.saved_pos;
                        backward = frame.saved_backward;
                        if !frame.positive {
                            pc = frame.return_pc;
                            continue 'vm;
                        }
                    } else {
                        return None;
                    }
                }
            }
        }
    }
}

impl Compiler {
    fn index_disjunction(&mut self, disj: &ast::Disjunction<'_>) {
        for alt in &disj.body {
            for term in &alt.body {
                self.index_term(term);
            }
        }
    }

    fn index_term(&mut self, term: &ast::Term<'_>) {
        match term {
            ast::Term::CapturingGroup(cg) => {
                let idx = self.capture_count;
                self.capture_count += 1;
                self.group_map.insert(cg.span.start, idx);
                if let Some(name) = &cg.name {
                    self.group_names.push((name.to_string(), idx));
                }
                self.index_disjunction(&cg.body);
            }
            ast::Term::IgnoreGroup(ig) => {
                self.index_disjunction(&ig.body);
            }
            ast::Term::Quantifier(q) => {
                self.index_term(&q.body);
            }
            ast::Term::LookAroundAssertion(la) => {
                self.index_disjunction(&la.body);
            }
            ast::Term::BoundaryAssertion(_)
            | ast::Term::Character(_)
            | ast::Term::Dot(_)
            | ast::Term::CharacterClassEscape(_)
            | ast::Term::UnicodePropertyEscape(_)
            | ast::Term::CharacterClass(_)
            | ast::Term::IndexedReference(_)
            | ast::Term::NamedReference(_) => {}
        }
    }

    fn captures_in_term(&self, term: &ast::Term<'_>) -> (usize, usize) {
        let mut min_idx = usize::MAX;
        let mut max_idx = 0usize;
        self.collect_captures_term(term, &mut min_idx, &mut max_idx);
        if min_idx == usize::MAX {
            (0, 0)
        } else {
            (min_idx, max_idx + 1)
        }
    }

    fn collect_captures_disjunction(
        &self,
        disj: &ast::Disjunction<'_>,
        min_idx: &mut usize,
        max_idx: &mut usize,
    ) {
        for alt in &disj.body {
            for term in &alt.body {
                self.collect_captures_term(term, min_idx, max_idx);
            }
        }
    }

    fn collect_captures_term(
        &self,
        term: &ast::Term<'_>,
        min_idx: &mut usize,
        max_idx: &mut usize,
    ) {
        match term {
            ast::Term::CapturingGroup(cg) => {
                if let Some(&idx) = self.group_map.get(&cg.span.start) {
                    if idx < *min_idx {
                        *min_idx = idx;
                    }
                    if idx > *max_idx {
                        *max_idx = idx;
                    }
                }
                self.collect_captures_disjunction(&cg.body, min_idx, max_idx);
            }
            ast::Term::IgnoreGroup(ig) => {
                self.collect_captures_disjunction(&ig.body, min_idx, max_idx);
            }
            ast::Term::Quantifier(q) => {
                self.collect_captures_term(&q.body, min_idx, max_idx);
            }
            ast::Term::LookAroundAssertion(la) => {
                self.collect_captures_disjunction(&la.body, min_idx, max_idx);
            }
            _ => {}
        }
    }

    fn compile_disjunction(&mut self, disj: &ast::Disjunction<'_>, flags: CompileFlags) {
        if disj.body.is_empty() {
            return;
        }
        if disj.body.len() == 1 {
            self.compile_alternative(&disj.body[0], flags);
            return;
        }

        let mut end_jumps = Vec::with_capacity(disj.body.len() - 1);
        for i in 0..disj.body.len() - 1 {
            let split_pc = self.insts.len();
            self.insts.push(Inst::Split(0, 0));
            let alt_start = self.insts.len();
            self.compile_alternative(&disj.body[i], flags);
            let jmp_pc = self.insts.len();
            self.insts.push(Inst::Jump(0));
            end_jumps.push(jmp_pc);
            let next_pc = self.insts.len();
            self.insts[split_pc] = Inst::Split(alt_start as u32, next_pc as u32);
        }

        self.compile_alternative(disj.body.last().unwrap(), flags);
        let end_pc = self.insts.len();
        for jmp_pc in end_jumps {
            self.insts[jmp_pc] = Inst::Jump(end_pc);
        }
    }

    fn compile_alternative(&mut self, alt: &ast::Alternative<'_>, flags: CompileFlags) {
        if flags.dir_forward {
            for term in &alt.body {
                self.compile_term(term, flags);
            }
        } else {
            for term in alt.body.iter().rev() {
                self.compile_term(term, flags);
            }
        }
    }

    fn compile_term(&mut self, term: &ast::Term<'_>, flags: CompileFlags) {
        match term {
            ast::Term::BoundaryAssertion(ba) => {
                match ba.kind {
                    ast::BoundaryAssertionKind::Start => {
                        self.insts.push(Inst::Anchor {
                            kind: AnchorKind::Start,
                            multiline: flags.multiline,
                        });
                    }
                    ast::BoundaryAssertionKind::End => {
                        self.insts.push(Inst::Anchor {
                            kind: AnchorKind::End,
                            multiline: flags.multiline,
                        });
                    }
                    ast::BoundaryAssertionKind::StartBuffer => {
                        self.insts.push(Inst::Anchor {
                            kind: AnchorKind::StartBuffer,
                            multiline: false,
                        });
                    }
                    ast::BoundaryAssertionKind::EndBuffer => {
                        self.insts.push(Inst::Anchor {
                            kind: AnchorKind::EndBuffer,
                            multiline: false,
                        });
                    }
                    ast::BoundaryAssertionKind::EndBufferOptionalNewline => {
                        self.insts.push(Inst::Anchor {
                            kind: AnchorKind::EndBufferOptionalNewline,
                            multiline: false,
                        });
                    }
                    ast::BoundaryAssertionKind::Boundary => {
                        self.insts.push(Inst::WordBoundary {
                            positive: true,
                            ignore_case: flags.ignore_case,
                        });
                    }
                    ast::BoundaryAssertionKind::NegativeBoundary => {
                        self.insts.push(Inst::WordBoundary {
                            positive: false,
                            ignore_case: flags.ignore_case,
                        });
                    }
                }
            }
            ast::Term::LookAroundAssertion(la) => {
                let (dir_forward, positive) = match la.kind {
                    ast::LookAroundAssertionKind::Lookahead => (true, true),
                    ast::LookAroundAssertionKind::NegativeLookahead => (true, false),
                    ast::LookAroundAssertionKind::Lookbehind => (false, true),
                    ast::LookAroundAssertionKind::NegativeLookbehind => (false, false),
                };
                let look_pc = self.insts.len();
                self.insts.push(Inst::LookAround {
                    dir_forward,
                    positive,
                    sub_pc: 0,
                });
                let jmp_over_pc = self.insts.len();
                self.insts.push(Inst::Jump(0));
                let sub_pc = self.insts.len();
                let mut sub_flags = flags;
                sub_flags.dir_forward = dir_forward;
                self.compile_disjunction(&la.body, sub_flags);
                self.insts.push(Inst::SubMatch);
                let after_pc = self.insts.len();
                self.insts[look_pc] = Inst::LookAround {
                    dir_forward,
                    positive,
                    sub_pc: sub_pc as u32,
                };
                self.insts[jmp_over_pc] = Inst::Jump(after_pc);
            }
            ast::Term::Quantifier(q) => {
                let loop_id = self.loop_count;
                self.loop_count += 1;
                let (cap_start, cap_end) = self.captures_in_term(&q.body);
                let start_pc = self.insts.len();
                self.insts.push(Inst::RepeatStart(Box::new(RepeatStartData {
                    loop_id,
                    min: q.min,
                    max: q.max,
                    greedy: q.greedy,
                    exit_pc: 0,
                })));
                let body_pc = self.insts.len();
                self.insts.push(Inst::RepeatBody {
                    loop_id: loop_id as u32,
                    cap_start: cap_start as u32,
                    cap_end: cap_end as u32,
                });
                self.compile_term(&q.body, flags);
                let next_pc = self.insts.len();
                self.insts.push(Inst::RepeatNext(Box::new(RepeatNextData {
                    loop_id,
                    min: q.min,
                    max: q.max,
                    greedy: q.greedy,
                    body_pc,
                    exit_pc: 0,
                })));
                let exit_pc = self.insts.len();
                if let Inst::RepeatStart(rs) = &mut self.insts[start_pc] {
                    rs.exit_pc = exit_pc;
                }
                if let Inst::RepeatNext(rn) = &mut self.insts[next_pc] {
                    rn.exit_pc = exit_pc;
                }
            }
            ast::Term::Character(ch) => {
                self.insts.push(Inst::Char {
                    cp: ch.value,
                    ignore_case: flags.ignore_case,
                });
            }
            ast::Term::Dot(_) => {
                self.insts.push(Inst::Any {
                    dot_all: flags.dot_all,
                });
            }
            ast::Term::CharacterClassEscape(cce) => {
                self.insts.push(Inst::Escape {
                    kind: convert_escape_kind(cce.kind),
                    ignore_case: flags.ignore_case,
                });
            }
            ast::Term::UnicodePropertyEscape(upe) => {
                if upe.strings
                    && let Some(sp) = parse_string_prop(upe.name.as_str())
                {
                    self.insts.push(Inst::StringProp(sp));
                } else {
                    self.insts.push(Inst::UnicodeProp(compile_unicode_prop(upe)));
                }
            }
            ast::Term::CharacterClass(cc) => {
                if cc.strings && !cc.negative {
                    let (strings, string_props, has_empty) = extract_class_strings(cc, flags);
                    let single = compile_char_class(cc, flags);
                    if !strings.is_empty() || !string_props.is_empty() || has_empty {
                        self.insts.push(Inst::CharClassStrings(Box::new(CharClassStringsData {
                            strings,
                            string_props,
                            has_empty,
                            single: Box::new(single),
                            ignore_case: flags.ignore_case,
                        })));
                        return;
                    }
                }
                let compiled = compile_char_class(cc, flags);
                self.insts.push(Inst::CharClass(Box::new(compiled)));
            }
            ast::Term::CapturingGroup(cg) => {
                let idx = self.group_map[&cg.span.start];
                if flags.dir_forward {
                    self.insts.push(Inst::SaveStart(idx));
                    self.compile_disjunction(&cg.body, flags);
                    self.insts.push(Inst::SaveEnd(idx));
                } else {
                    self.insts.push(Inst::SaveEndBack(idx));
                    self.compile_disjunction(&cg.body, flags);
                    self.insts.push(Inst::SaveStartBack(idx));
                }
            }
            ast::Term::IgnoreGroup(ig) => {
                let mut sub_flags = flags;
                if let Some(mods) = &ig.modifiers {
                    if mods.enabling.contains(ast::Modifier::I) {
                        sub_flags.ignore_case = true;
                    }
                    if mods.enabling.contains(ast::Modifier::M) {
                        sub_flags.multiline = true;
                    }
                    if mods.enabling.contains(ast::Modifier::S) {
                        sub_flags.dot_all = true;
                    }
                    if mods.disabling.contains(ast::Modifier::I) {
                        sub_flags.ignore_case = false;
                    }
                    if mods.disabling.contains(ast::Modifier::M) {
                        sub_flags.multiline = false;
                    }
                    if mods.disabling.contains(ast::Modifier::S) {
                        sub_flags.dot_all = false;
                    }
                }
                self.compile_disjunction(&ig.body, sub_flags);
            }
            ast::Term::IndexedReference(ir) => {
                let idx = (ir.index as usize).saturating_sub(1);
                if ir.index >= 1 && idx < self.capture_count {
                    self.insts.push(Inst::Backref(Box::new(BackrefData {
                        indices: vec![idx].into_boxed_slice(),
                        ignore_case: flags.ignore_case,
                    })));
                }
            }
            ast::Term::NamedReference(nr) => {
                let target = nr.name.as_str();
                let indices: Vec<usize> = self
                    .group_names
                    .iter()
                    .filter_map(|(n, idx)| (n == target).then_some(*idx))
                    .collect();
                if !indices.is_empty() {
                    self.insts.push(Inst::Backref(Box::new(BackrefData {
                        indices: indices.into_boxed_slice(),
                        ignore_case: flags.ignore_case,
                    })));
                }
            }
        }
    }
}

fn analyze_prefix(
    disj: &ast::Disjunction<'_>,
    multiline: bool,
    ignore_case: bool,
    full_unicode: bool,
) -> (bool, Option<u16>) {
    if disj.body.len() != 1 {
        return (false, None);
    }
    let Some(first_term) = disj.body[0].body.first() else {
        return (false, None);
    };
    match first_term {
        ast::Term::BoundaryAssertion(ba) => match ba.kind {
            ast::BoundaryAssertionKind::StartBuffer => (true, None),
            ast::BoundaryAssertionKind::Start if !multiline => (true, None),
            _ => (false, None),
        },
        ast::Term::Character(ch) if !ignore_case => (false, literal_first_unit(ch.value, full_unicode)),
        ast::Term::Quantifier(q) if !ignore_case && q.min >= 1 => {
            if let ast::Term::Character(ch) = &q.body {
                (false, literal_first_unit(ch.value, full_unicode))
            } else {
                (false, None)
            }
        }
        _ => (false, None),
    }
}

fn literal_first_unit(cp: u32, full_unicode: bool) -> Option<u16> {
    if cp <= 0xFFFF {
        if full_unicode && (0xD800..=0xDFFF).contains(&cp) {
            None
        } else {
            Some(cp as u16)
        }
    } else if full_unicode && cp <= 0x10FFFF {
        let lead = 0xD800 + ((cp - 0x10000) >> 10);
        Some(lead as u16)
    } else {
        None
    }
}

fn convert_escape_kind(kind: ast::CharacterClassEscapeKind) -> EscapeKind {
    match kind {
        ast::CharacterClassEscapeKind::D => EscapeKind::Digit,
        ast::CharacterClassEscapeKind::NegativeD => EscapeKind::NotDigit,
        ast::CharacterClassEscapeKind::S => EscapeKind::Space,
        ast::CharacterClassEscapeKind::NegativeS => EscapeKind::NotSpace,
        ast::CharacterClassEscapeKind::W => EscapeKind::Word,
        ast::CharacterClassEscapeKind::NegativeW => EscapeKind::NotWord,
    }
}

fn compile_char_class(cc: &ast::CharacterClass<'_>, flags: CompileFlags) -> CompiledClass {
    let kind = match cc.kind {
        ast::CharacterClassContentsKind::Union => ClassSetOp::Union,
        ast::CharacterClassContentsKind::Intersection => ClassSetOp::Intersection,
        ast::CharacterClassContentsKind::Subtraction => ClassSetOp::Subtraction,
    };
    let mut items = Vec::with_capacity(cc.body.len());
    for elem in &cc.body {
        match elem {
            ast::CharacterClassContents::Character(ch) => {
                items.push(ClassItem::Char(ch.value));
            }
            ast::CharacterClassContents::CharacterClassRange(r) => {
                items.push(ClassItem::Range(r.min.value, r.max.value));
            }
            ast::CharacterClassContents::CharacterClassEscape(e) => {
                items.push(ClassItem::Escape(convert_escape_kind(e.kind)));
            }
            ast::CharacterClassContents::UnicodePropertyEscape(upe) => {
                items.push(ClassItem::UnicodeProp(compile_unicode_prop(upe)));
            }
            ast::CharacterClassContents::NestedCharacterClass(nested) => {
                items.push(ClassItem::Nested(Box::new(compile_char_class(nested, flags))));
            }
            ast::CharacterClassContents::ClassStringDisjunction(csd) => {
                let mut sub_items = Vec::new();
                for cs in &csd.body {
                    if cs.body.len() == 1 {
                        sub_items.push(ClassItem::Char(cs.body[0].value));
                    }
                }
                let mut nested = CompiledClass {
                    negative: false,
                    ignore_case: flags.ignore_case,
                    full_unicode: flags.full_unicode,
                    kind: ClassSetOp::Union,
                    items: sub_items,
                    ascii_bitmap: 0,
                };
                nested.populate_ascii_bitmap();
                items.push(ClassItem::Nested(Box::new(nested)));
            }
        }
    }
    let mut compiled = CompiledClass {
        negative: cc.negative,
        ignore_case: flags.ignore_case,
        full_unicode: flags.full_unicode,
        kind,
        items,
        ascii_bitmap: 0,
    };
    compiled.populate_ascii_bitmap();
    compiled
}

fn extract_class_strings(
    cc: &ast::CharacterClass<'_>,
    flags: CompileFlags,
) -> (Vec<Vec<u32>>, Vec<StringPropKind>, bool) {
    let mut multi: Vec<Vec<u32>> = Vec::new();
    let mut sprops: Vec<StringPropKind> = Vec::new();
    let mut has_empty = false;

    let collect_elem = |elem: &ast::CharacterClassContents<'_>| -> (Vec<Vec<u32>>, Vec<StringPropKind>, bool) {
        match elem {
            ast::CharacterClassContents::ClassStringDisjunction(csd) => {
                let mut seqs = Vec::new();
                let mut empty = false;
                for cs in &csd.body {
                    if cs.body.is_empty() {
                        empty = true;
                    } else if cs.body.len() >= 2 {
                        seqs.push(cs.body.iter().map(|c| c.value).collect());
                    }
                }
                (seqs, Vec::new(), empty)
            }
            ast::CharacterClassContents::UnicodePropertyEscape(upe) => {
                if upe.strings
                    && let Some(sp) = parse_string_prop(upe.name.as_str())
                {
                    (Vec::new(), vec![sp], false)
                } else {
                    (Vec::new(), Vec::new(), false)
                }
            }
            ast::CharacterClassContents::NestedCharacterClass(nested) => {
                if nested.strings && !nested.negative {
                    extract_class_strings(nested, flags)
                } else {
                    (Vec::new(), Vec::new(), false)
                }
            }
            _ => (Vec::new(), Vec::new(), false),
        }
    };

    match cc.kind {
        ast::CharacterClassContentsKind::Union => {
            for elem in &cc.body {
                let (s, sp, e) = collect_elem(elem);
                if e {
                    has_empty = true;
                }
                for seq in s {
                    if !multi.contains(&seq) {
                        multi.push(seq);
                    }
                }
                for p in sp {
                    if !sprops.contains(&p) {
                        sprops.push(p);
                    }
                }
            }
        }
        ast::CharacterClassContentsKind::Intersection => {
            if let Some(first) = cc.body.first() {
                let (mut cur_multi, mut cur_sp, mut cur_empty) = collect_elem(first);
                for elem in &cc.body[1..] {
                    let (s, sp, e) = collect_elem(elem);
                    cur_empty = cur_empty && e;
                    cur_multi.retain(|seq| s.contains(seq));
                    cur_sp.retain(|p| sp.contains(p));
                }
                multi = cur_multi;
                sprops = cur_sp;
                has_empty = cur_empty;
            }
        }
        ast::CharacterClassContentsKind::Subtraction => {
            if let Some(first) = cc.body.first() {
                let (mut cur_multi, cur_sp, mut cur_empty) = collect_elem(first);
                for elem in &cc.body[1..] {
                    let (s, _, e) = collect_elem(elem);
                    if e {
                        cur_empty = false;
                    }
                    cur_multi.retain(|seq| !s.contains(seq));
                }
                multi = cur_multi;
                sprops = cur_sp;
                has_empty = cur_empty;
            }
        }
    }

    multi.sort_by(|a, b| b.len().cmp(&a.len()));
    (multi, sprops, has_empty)
}

impl CompiledClass {
    fn populate_ascii_bitmap(&mut self) {
        let mut bm = 0u128;
        for cp in 0..128u32 {
            if self.matches_cp_slow(cp) {
                bm |= 1u128 << cp;
            }
        }
        self.ascii_bitmap = bm;
    }

    #[inline]
    fn matches_cp(&self, cp: u32) -> bool {
        if cp < 128 {
            ((self.ascii_bitmap >> cp) & 1) != 0
        } else {
            self.matches_cp_slow(cp)
        }
    }

    fn matches_cp_slow(&self, cp: u32) -> bool {
        let inner = match self.kind {
            ClassSetOp::Union => self
                .items
                .iter()
                .any(|it| it.matches(cp, self.ignore_case, self.full_unicode)),
            ClassSetOp::Intersection => {
                !self.items.is_empty()
                    && self
                        .items
                        .iter()
                        .all(|it| it.matches(cp, self.ignore_case, self.full_unicode))
            }
            ClassSetOp::Subtraction => {
                self.items
                    .first()
                    .is_some_and(|f| f.matches(cp, self.ignore_case, self.full_unicode))
                    && !self.items[1..]
                        .iter()
                        .any(|it| it.matches(cp, self.ignore_case, self.full_unicode))
            }
        };
        if self.negative { !inner } else { inner }
    }
}

impl ClassItem {
    fn matches(&self, cp: u32, ignore_case: bool, full_unicode: bool) -> bool {
        match self {
            ClassItem::Char(target) => {
                if ignore_case {
                    canonicalize(cp, full_unicode) == canonicalize(*target, full_unicode)
                } else {
                    cp == *target
                }
            }
            ClassItem::Range(min, max) => {
                if (*min..=*max).contains(&cp) {
                    return true;
                }
                if !ignore_case {
                    return false;
                }
                let mut buf = [0u32; 6];
                let n = case_equivalents(cp, full_unicode, &mut buf);
                for &eq in &buf[..n] {
                    if (*min..=*max).contains(&eq) {
                        return true;
                    }
                }
                false
            }
            ClassItem::Escape(ek) => matches_escape(*ek, cp, ignore_case, full_unicode),
            ClassItem::UnicodeProp(up) => {
                if up.matches(cp) {
                    return true;
                }
                if !ignore_case {
                    return false;
                }
                let mut buf = [0u32; 6];
                let n = case_equivalents(cp, full_unicode, &mut buf);
                buf[..n].iter().any(|&eq| up.matches(eq))
            }
            ClassItem::Nested(cc) => cc.matches_cp(cp),
        }
    }
}

#[inline]
fn is_lead_surrogate(u: u16) -> bool {
    (0xD800..=0xDBFF).contains(&u)
}

#[inline]
fn is_trail_surrogate(u: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&u)
}

#[inline]
fn read_char(input: &[u16], pos: usize, full_unicode: bool) -> Option<(u32, usize)> {
    if pos >= input.len() {
        return None;
    }
    let u = input[pos];
    if full_unicode && is_lead_surrogate(u) && pos + 1 < input.len() {
        let u2 = input[pos + 1];
        if is_trail_surrogate(u2) {
            let cp = 0x10000 + (((u as u32) - 0xD800) << 10) + ((u2 as u32) - 0xDC00);
            return Some((cp, pos + 2));
        }
    }
    Some((u as u32, pos + 1))
}

#[inline]
fn read_prev_char(input: &[u16], pos: usize, full_unicode: bool) -> Option<(u32, usize)> {
    read_prev_char_bounded(input, 0, pos, full_unicode)
}

#[inline]
fn read_prev_char_bounded(
    input: &[u16],
    min_pos: usize,
    pos: usize,
    full_unicode: bool,
) -> Option<(u32, usize)> {
    if pos <= min_pos {
        return None;
    }
    let u = input[pos - 1];
    if full_unicode && is_trail_surrogate(u) && pos >= min_pos + 2 {
        let u1 = input[pos - 2];
        if is_lead_surrogate(u1) {
            let cp = 0x10000 + (((u1 as u32) - 0xD800) << 10) + ((u as u32) - 0xDC00);
            return Some((cp, pos - 2));
        }
    }
    Some((u as u32, pos - 1))
}

#[inline]
fn step_char(
    input: &[u16],
    pos: usize,
    full_unicode: bool,
    backward: bool,
) -> Option<(u32, usize)> {
    if backward {
        read_prev_char(input, pos, full_unicode)
    } else {
        read_char(input, pos, full_unicode)
    }
}

fn match_cp_seq(
    input: &[u16],
    pos: usize,
    seq: &[u32],
    ignore_case: bool,
    full_unicode: bool,
    backward: bool,
) -> Option<usize> {
    let mut cur = pos;
    if !backward {
        for &target in seq {
            let (c, np) = read_char(input, cur, full_unicode)?;
            let ok = if ignore_case {
                canonicalize(c, full_unicode) == canonicalize(target, full_unicode)
            } else {
                c == target
            };
            if !ok {
                return None;
            }
            cur = np;
        }
    } else {
        for &target in seq.iter().rev() {
            let (c, pp) = read_prev_char(input, cur, full_unicode)?;
            let ok = if ignore_case {
                canonicalize(c, full_unicode) == canonicalize(target, full_unicode)
            } else {
                c == target
            };
            if !ok {
                return None;
            }
            cur = pp;
        }
    }
    Some(cur)
}

fn match_backref(
    input: &[u16],
    pos: usize,
    cap_start: usize,
    cap_end: usize,
    ignore_case: bool,
    full_unicode: bool,
    backward: bool,
) -> Option<usize> {
    if cap_start == cap_end {
        return Some(pos);
    }
    if !ignore_case {
        let len = cap_end - cap_start;
        if !backward {
            let end = pos.checked_add(len)?;
            if end > input.len() || input[pos..end] != input[cap_start..cap_end] {
                return None;
            }
            if full_unicode
                && end < input.len()
                && is_lead_surrogate(input[end - 1])
                && is_trail_surrogate(input[end])
            {
                return None;
            }
            return Some(end);
        } else {
            let start = pos.checked_sub(len)?;
            if input[start..pos] != input[cap_start..cap_end] {
                return None;
            }
            if full_unicode
                && start > 0
                && is_lead_surrogate(input[start - 1])
                && is_trail_surrogate(input[start])
            {
                return None;
            }
            return Some(start);
        }
    }

    if !backward {
        let mut p_in = pos;
        let mut p_cap = cap_start;
        while p_cap < cap_end {
            let (c_cap, next_cap) = read_char(&input[..cap_end], p_cap, full_unicode)?;
            let (c_in, next_in) = read_char(input, p_in, full_unicode)?;
            if canonicalize(c_cap, full_unicode) != canonicalize(c_in, full_unicode) {
                return None;
            }
            p_cap = next_cap;
            p_in = next_in;
        }
        Some(p_in)
    } else {
        let mut p_in = pos;
        let mut p_cap = cap_end;
        while p_cap > cap_start {
            let (c_cap, prev_cap) = read_prev_char_bounded(input, cap_start, p_cap, full_unicode)?;
            let (c_in, prev_in) = read_prev_char(input, p_in, full_unicode)?;
            if canonicalize(c_cap, full_unicode) != canonicalize(c_in, full_unicode) {
                return None;
            }
            p_cap = prev_cap;
            p_in = prev_in;
        }
        Some(p_in)
    }
}

#[inline]
fn canonicalize(cp: u32, full_unicode: bool) -> u32 {
    if full_unicode {
        canonicalize_unicode(cp)
    } else {
        canonicalize_non_unicode(cp)
    }
}

#[inline]
fn canonicalize_non_unicode(cp: u32) -> u32 {
    if cp < 0x80 {
        if (b'a'..=b'z').contains(&(cp as u8)) {
            cp - 32
        } else {
            cp
        }
    } else {
        let Some(c) = char::from_u32(cp) else {
            return cp;
        };
        let mut it = c.to_uppercase();
        let Some(u) = it.next() else {
            return cp;
        };
        if it.next().is_some() {
            return cp;
        }
        let u_cp = u as u32;
        if u_cp < 0x80 || u_cp > 0xFFFF {
            cp
        } else {
            u_cp
        }
    }
}

#[inline]
fn canonicalize_unicode(cp: u32) -> u32 {
    if cp < 0x80 {
        if (b'A'..=b'Z').contains(&(cp as u8)) {
            cp + 32
        } else {
            cp
        }
    } else if cp == 0x017F {
        b's' as u32
    } else if cp == 0x212A {
        b'k' as u32
    } else {
        let Some(c) = char::from_u32(cp) else {
            return cp;
        };
        let mut lc_it = c.to_lowercase();
        if let Some(lc) = lc_it.next()
            && lc_it.next().is_none()
            && lc != c
            && (lc as u32) >= 0x80
        {
            return lc as u32;
        }
        let mut uc_it = c.to_uppercase();
        if let Some(uc) = uc_it.next()
            && uc_it.next().is_none()
            && uc != c
            && (uc as u32) >= 0x80
        {
            let mut ulc_it = uc.to_lowercase();
            if let Some(ulc) = ulc_it.next()
                && ulc_it.next().is_none()
                && (ulc as u32) >= 0x80
            {
                return ulc as u32;
            }
        }
        cp
    }
}

fn case_equivalents(cp: u32, full_unicode: bool, out: &mut [u32; 6]) -> usize {
    let canon = canonicalize(cp, full_unicode);
    let mut len = 0usize;
    let mut push_unique = |cand: u32| {
        if cand != cp && canonicalize(cand, full_unicode) == canon && !out[..len].contains(&cand) {
            out[len] = cand;
            len += 1;
        }
    };

    if cp < 0x80 {
        if (b'A'..=b'Z').contains(&(cp as u8)) {
            push_unique(cp + 32);
        } else if (b'a'..=b'z').contains(&(cp as u8)) {
            push_unique(cp - 32);
        }
        if full_unicode {
            if canon == b's' as u32 {
                push_unique(0x017F);
            } else if canon == b'k' as u32 {
                push_unique(0x212A);
            }
        }
        return len;
    }

    if full_unicode {
        if cp == 0x017F {
            push_unique(b's' as u32);
            push_unique(b'S' as u32);
            return len;
        }
        if cp == 0x212A {
            push_unique(b'k' as u32);
            push_unique(b'K' as u32);
            return len;
        }
    }

    if let Some(c) = char::from_u32(cp) {
        let mut lc_it = c.to_lowercase();
        if let Some(lc) = lc_it.next()
            && lc_it.next().is_none()
        {
            push_unique(lc as u32);
            let mut lcu_it = lc.to_uppercase();
            if let Some(lcu) = lcu_it.next()
                && lcu_it.next().is_none()
            {
                push_unique(lcu as u32);
            }
        }
        let mut uc_it = c.to_uppercase();
        if let Some(uc) = uc_it.next()
            && uc_it.next().is_none()
        {
            push_unique(uc as u32);
            let mut ucl_it = uc.to_lowercase();
            if let Some(ucl) = ucl_it.next()
                && ucl_it.next().is_none()
            {
                push_unique(ucl as u32);
            }
        }
    }

    match canon {
        0x03BC | 0x039C => push_unique(0x00B5),
        0x03B8 | 0x0398 => push_unique(0x03D1),
        0x03C6 | 0x03A6 => push_unique(0x03D5),
        0x03C0 | 0x03A0 => push_unique(0x03D6),
        0x03BA | 0x039A => push_unique(0x03F0),
        0x03C1 | 0x03A1 => push_unique(0x03F1),
        0x03B5 | 0x0395 => push_unique(0x03F5),
        0x00DF => push_unique(0x1E9E),
        0x03C9 | 0x03A9 => push_unique(0x2126),
        0x00E5 | 0x00C5 => push_unique(0x212B),
        _ => {}
    }

    len
}

#[inline]
fn is_line_terminator(cp: u32) -> bool {
    matches!(cp, 0x000A | 0x000D | 0x2028 | 0x2029)
}

#[inline]
fn is_js_whitespace(cp: u32) -> bool {
    matches!(
        cp,
        0x0009..=0x000D
            | 0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

#[inline]
fn is_word_char(cp: u32, ignore_case: bool, full_unicode: bool) -> bool {
    matches!(cp, 0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A | 0x5F)
        || (ignore_case && full_unicode && (cp == 0x017F || cp == 0x212A))
}

#[inline]
fn matches_escape(kind: EscapeKind, cp: u32, ignore_case: bool, full_unicode: bool) -> bool {
    match kind {
        EscapeKind::Digit => (0x30..=0x39).contains(&cp),
        EscapeKind::NotDigit => !(0x30..=0x39).contains(&cp),
        EscapeKind::Space => is_js_whitespace(cp),
        EscapeKind::NotSpace => !is_js_whitespace(cp),
        EscapeKind::Word => is_word_char(cp, ignore_case, full_unicode),
        EscapeKind::NotWord => !is_word_char(cp, ignore_case, full_unicode),
    }
}

fn parse_string_prop(name: &str) -> Option<StringPropKind> {
    match name {
        "Basic_Emoji" => Some(StringPropKind::BasicEmoji),
        "Emoji_Keycap_Sequence" => Some(StringPropKind::EmojiKeycapSequence),
        "RGI_Emoji_Modifier_Sequence" => Some(StringPropKind::RgiEmojiModifierSequence),
        "RGI_Emoji_Flag_Sequence" => Some(StringPropKind::RgiEmojiFlagSequence),
        "RGI_Emoji_Tag_Sequence" => Some(StringPropKind::RgiEmojiTagSequence),
        "RGI_Emoji_ZWJ_Sequence" => Some(StringPropKind::RgiEmojiZwjSequence),
        "RGI_Emoji" => Some(StringPropKind::RgiEmoji),
        _ => None,
    }
}

fn match_string_prop(
    kind: StringPropKind,
    input: &[u16],
    pos: usize,
    full_unicode: bool,
    backward: bool,
) -> Vec<usize> {
    let mut out = Vec::new();
    if backward {
        if let Some((c1, p1)) = read_prev_char(input, pos, full_unicode)
            && is_emoji_cp(c1)
        {
            out.push(p1);
        }
        return out;
    }

    let try_keycap = |p: usize| -> Option<usize> {
        let (c0, p1) = read_char(input, p, full_unicode)?;
        if !matches!(c0, 0x0023 | 0x002A | 0x0030..=0x0039) {
            return None;
        }
        let (c1, p2) = read_char(input, p1, full_unicode)?;
        if c1 == 0xFE0F {
            let (c2, p3) = read_char(input, p2, full_unicode)?;
            (c2 == 0x20E3).then_some(p3)
        } else {
            (c1 == 0x20E3).then_some(p2)
        }
    };

    let try_flag = |p: usize| -> Option<usize> {
        let (c0, p1) = read_char(input, p, full_unicode)?;
        let (c1, p2) = read_char(input, p1, full_unicode)?;
        ((0x1F1E6..=0x1F1FF).contains(&c0) && (0x1F1E6..=0x1F1FF).contains(&c1)).then_some(p2)
    };

    let try_modifier = |p: usize| -> Option<usize> {
        let (c0, p1) = read_char(input, p, full_unicode)?;
        let (c1, p2) = read_char(input, p1, full_unicode)?;
        (is_emoji_modifier_base(c0) && (0x1F3FB..=0x1F3FF).contains(&c1)).then_some(p2)
    };

    let try_tag = |p: usize| -> Option<usize> {
        let (c0, mut cur) = read_char(input, p, full_unicode)?;
        if c0 != 0x1F3F4 {
            return None;
        }
        let mut count = 0usize;
        loop {
            let (ct, next) = read_char(input, cur, full_unicode)?;
            if (0xE0020..=0xE007E).contains(&ct) {
                count += 1;
                cur = next;
            } else if ct == 0xE007F && count > 0 {
                return Some(next);
            } else {
                return None;
            }
        }
    };

    let try_basic = |p: usize| -> Option<usize> {
        let (c0, p1) = read_char(input, p, full_unicode)?;
        if is_emoji_presentation(c0) {
            if let Some((0xFE0F, p2)) = read_char(input, p1, full_unicode) {
                Some(p2)
            } else {
                Some(p1)
            }
        } else if is_emoji_cp(c0) {
            if let Some((0xFE0F, p2)) = read_char(input, p1, full_unicode) {
                Some(p2)
            } else {
                None
            }
        } else {
            None
        }
    };

    let try_zwj = |p: usize| -> Option<usize> {
        let mut cur = try_modifier(p).or_else(|| try_basic(p))?;
        let mut joined = false;
        while let Some((0x200D, after_zwj)) = read_char(input, cur, full_unicode) {
            if let Some(next) = try_modifier(after_zwj).or_else(|| try_basic(after_zwj)) {
                cur = next;
                joined = true;
            } else {
                break;
            }
        }
        joined.then_some(cur)
    };

    let mut push = |opt: Option<usize>| {
        if let Some(np) = opt
            && !out.contains(&np)
        {
            out.push(np);
        }
    };

    match kind {
        StringPropKind::BasicEmoji => push(try_basic(pos)),
        StringPropKind::EmojiKeycapSequence => push(try_keycap(pos)),
        StringPropKind::RgiEmojiModifierSequence => push(try_modifier(pos)),
        StringPropKind::RgiEmojiFlagSequence => push(try_flag(pos)),
        StringPropKind::RgiEmojiTagSequence => push(try_tag(pos)),
        StringPropKind::RgiEmojiZwjSequence => push(try_zwj(pos)),
        StringPropKind::RgiEmoji => {
            push(try_zwj(pos));
            push(try_tag(pos));
            push(try_keycap(pos));
            push(try_modifier(pos));
            push(try_flag(pos));
            push(try_basic(pos));
        }
    }
    out.sort_by(|a, b| b.cmp(a));
    out
}

fn compile_unicode_prop(upe: &ast::UnicodePropertyEscape<'_>) -> UnicodeProp {
    let name = upe.name.as_str();
    let val = upe.value.as_ref().map(|v| v.as_str());
    let kind = match (name, val) {
        ("General_Category" | "gc", Some(v)) => parse_gc_kind(v),
        ("Script" | "sc" | "Script_Extensions" | "scx", Some(v)) => {
            UnicodePropKind::Script(parse_script_kind(v))
        }
        (lone, None) => parse_binary_or_gc_kind(lone),
        _ => UnicodePropKind::Any,
    };
    UnicodeProp {
        negative: upe.negative,
        kind,
    }
}

fn parse_gc_kind(v: &str) -> UnicodePropKind {
    match v {
        "L" | "Letter" => UnicodePropKind::GcL,
        "LC" | "Cased_Letter" => UnicodePropKind::GcLC,
        "Lu" | "Uppercase_Letter" => UnicodePropKind::GcLu,
        "Ll" | "Lowercase_Letter" => UnicodePropKind::GcLl,
        "Lt" | "Titlecase_Letter" => UnicodePropKind::GcLt,
        "Lm" | "Modifier_Letter" => UnicodePropKind::GcLm,
        "Lo" | "Other_Letter" => UnicodePropKind::GcLo,
        "M" | "Mark" | "Combining_Mark" => UnicodePropKind::GcM,
        "Mn" | "Nonspacing_Mark" => UnicodePropKind::GcMn,
        "Mc" | "Spacing_Mark" => UnicodePropKind::GcMc,
        "Me" | "Enclosing_Mark" => UnicodePropKind::GcMe,
        "N" | "Number" => UnicodePropKind::GcN,
        "Nd" | "Decimal_Number" | "digit" => UnicodePropKind::GcNd,
        "Nl" | "Letter_Number" => UnicodePropKind::GcNl,
        "No" | "Other_Number" => UnicodePropKind::GcNo,
        "P" | "Punctuation" | "punct" => UnicodePropKind::GcP,
        "Pc" | "Connector_Punctuation" => UnicodePropKind::GcPc,
        "Pd" | "Dash_Punctuation" => UnicodePropKind::GcPd,
        "Ps" | "Open_Punctuation" => UnicodePropKind::GcPs,
        "Pe" | "Close_Punctuation" => UnicodePropKind::GcPe,
        "Pi" | "Initial_Punctuation" => UnicodePropKind::GcPi,
        "Pf" | "Final_Punctuation" => UnicodePropKind::GcPf,
        "Po" | "Other_Punctuation" => UnicodePropKind::GcPo,
        "S" | "Symbol" => UnicodePropKind::GcS,
        "Sm" | "Math_Symbol" => UnicodePropKind::GcSm,
        "Sc" | "Currency_Symbol" => UnicodePropKind::GcSc,
        "Sk" | "Modifier_Symbol" => UnicodePropKind::GcSk,
        "So" | "Other_Symbol" => UnicodePropKind::GcSo,
        "Z" | "Separator" => UnicodePropKind::GcZ,
        "Zs" | "Space_Separator" => UnicodePropKind::GcZs,
        "Zl" | "Line_Separator" => UnicodePropKind::GcZl,
        "Zp" | "Paragraph_Separator" => UnicodePropKind::GcZp,
        "C" | "Other" => UnicodePropKind::GcC,
        "Cc" | "Control" | "cntrl" => UnicodePropKind::GcCc,
        "Cf" | "Format" => UnicodePropKind::GcCf,
        "Cs" | "Surrogate" => UnicodePropKind::GcCs,
        "Co" | "Private_Use" => UnicodePropKind::GcCo,
        "Cn" | "Unassigned" => UnicodePropKind::GcCn,
        _ => UnicodePropKind::Any,
    }
}

fn parse_binary_or_gc_kind(v: &str) -> UnicodePropKind {
    match v {
        "ASCII" => UnicodePropKind::Ascii,
        "ASCII_Hex_Digit" | "AHex" => UnicodePropKind::AsciiHexDigit,
        "Alphabetic" | "Alpha" => UnicodePropKind::Alphabetic,
        "Any" => UnicodePropKind::Any,
        "Assigned" => UnicodePropKind::Assigned,
        "Bidi_Control" | "Bidi_C" => UnicodePropKind::BidiControl,
        "Bidi_Mirrored" | "Bidi_M" => UnicodePropKind::BidiMirrored,
        "Case_Ignorable" | "CI" => UnicodePropKind::CaseIgnorable,
        "Cased" => UnicodePropKind::Cased,
        "Changes_When_Casefolded" | "CWCF" => UnicodePropKind::ChangesWhenCasefolded,
        "Changes_When_Casemapped" | "CWCM" => UnicodePropKind::ChangesWhenCasemapped,
        "Changes_When_Lowercased" | "CWL" => UnicodePropKind::ChangesWhenLowercased,
        "Changes_When_NFKC_Casefolded" | "CWKCF" => UnicodePropKind::ChangesWhenNfkcCasefolded,
        "Changes_When_Titlecased" | "CWT" => UnicodePropKind::ChangesWhenTitlecased,
        "Changes_When_Uppercased" | "CWU" => UnicodePropKind::ChangesWhenUppercased,
        "Dash" => UnicodePropKind::Dash,
        "Default_Ignorable_Code_Point" | "DI" => UnicodePropKind::DefaultIgnorable,
        "Deprecated" | "Dep" => UnicodePropKind::Deprecated,
        "Diacritic" | "Dia" => UnicodePropKind::Diacritic,
        "Emoji" => UnicodePropKind::Emoji,
        "Emoji_Component" | "EComp" => UnicodePropKind::EmojiComponent,
        "Emoji_Modifier" | "EMod" => UnicodePropKind::EmojiModifier,
        "Emoji_Modifier_Base" | "EBase" => UnicodePropKind::EmojiModifierBase,
        "Emoji_Presentation" | "EPres" => UnicodePropKind::EmojiPresentation,
        "Extended_Pictographic" | "ExtPict" => UnicodePropKind::ExtendedPictographic,
        "Extender" | "Ext" => UnicodePropKind::Extender,
        "Grapheme_Base" | "Gr_Base" => UnicodePropKind::GraphemeBase,
        "Grapheme_Extend" | "Gr_Ext" => UnicodePropKind::GraphemeExtend,
        "Hex_Digit" | "Hex" => UnicodePropKind::HexDigit,
        "IDS_Binary_Operator" | "IDSB" => UnicodePropKind::IdsBinaryOperator,
        "IDS_Trinary_Operator" | "IDST" => UnicodePropKind::IdsTrinaryOperator,
        "ID_Continue" | "IDC" => UnicodePropKind::IdContinue,
        "ID_Start" | "IDS" => UnicodePropKind::IdStart,
        "Ideographic" | "Ideo" => UnicodePropKind::Ideographic,
        "Join_Control" | "Join_C" => UnicodePropKind::JoinControl,
        "Logical_Order_Exception" | "LOE" => UnicodePropKind::LogicalOrderException,
        "Lowercase" | "Lower" => UnicodePropKind::Lowercase,
        "Math" => UnicodePropKind::Math,
        "Noncharacter_Code_Point" | "NChar" => UnicodePropKind::NoncharacterCodePoint,
        "Pattern_Syntax" | "Pat_Syn" => UnicodePropKind::PatternSyntax,
        "Pattern_White_Space" | "Pat_WS" => UnicodePropKind::PatternWhiteSpace,
        "Quotation_Mark" | "QMark" => UnicodePropKind::QuotationMark,
        "Radical" => UnicodePropKind::Radical,
        "Regional_Indicator" | "RI" => UnicodePropKind::RegionalIndicator,
        "Sentence_Terminal" | "STerm" => UnicodePropKind::SentenceTerminal,
        "Soft_Dotted" | "SD" => UnicodePropKind::SoftDotted,
        "Terminal_Punctuation" | "Term" => UnicodePropKind::TerminalPunctuation,
        "Unified_Ideograph" | "UIdeo" => UnicodePropKind::UnifiedIdeograph,
        "Uppercase" | "Upper" => UnicodePropKind::Uppercase,
        "Variation_Selector" | "VS" => UnicodePropKind::VariationSelector,
        "White_Space" | "space" => UnicodePropKind::WhiteSpace,
        "XID_Continue" | "XIDC" => UnicodePropKind::XidContinue,
        "XID_Start" | "XIDS" => UnicodePropKind::XidStart,
        "Basic_Emoji" | "RGI_Emoji" => UnicodePropKind::EmojiPresentation,
        "Emoji_Keycap_Sequence"
        | "RGI_Emoji_Modifier_Sequence"
        | "RGI_Emoji_Flag_Sequence"
        | "RGI_Emoji_Tag_Sequence"
        | "RGI_Emoji_ZWJ_Sequence" => UnicodePropKind::GcCn,
        other => parse_gc_kind(other),
    }
}

fn parse_script_kind(v: &str) -> ScriptKind {
    match v {
        "Latn" | "Latin" => ScriptKind::Latin,
        "Grek" | "Greek" => ScriptKind::Greek,
        "Cyrl" | "Cyrillic" => ScriptKind::Cyrillic,
        "Arab" | "Arabic" => ScriptKind::Arabic,
        "Hebr" | "Hebrew" => ScriptKind::Hebrew,
        "Deva" | "Devanagari" => ScriptKind::Devanagari,
        "Beng" | "Bengali" => ScriptKind::Bengali,
        "Guru" | "Gurmukhi" => ScriptKind::Gurmukhi,
        "Gujr" | "Gujarati" => ScriptKind::Gujarati,
        "Orya" | "Oriya" => ScriptKind::Oriya,
        "Taml" | "Tamil" => ScriptKind::Tamil,
        "Telu" | "Telugu" => ScriptKind::Telugu,
        "Knda" | "Kannada" => ScriptKind::Kannada,
        "Mlym" | "Malayalam" => ScriptKind::Malayalam,
        "Sinh" | "Sinhala" => ScriptKind::Sinhala,
        "Thai" => ScriptKind::Thai,
        "Laoo" | "Lao" => ScriptKind::Lao,
        "Tibt" | "Tibetan" => ScriptKind::Tibetan,
        "Mymr" | "Myanmar" => ScriptKind::Myanmar,
        "Geor" | "Georgian" => ScriptKind::Georgian,
        "Hang" | "Hangul" => ScriptKind::Hangul,
        "Ethi" | "Ethiopic" => ScriptKind::Ethiopic,
        "Cher" | "Cherokee" => ScriptKind::Cherokee,
        "Khmr" | "Khmer" => ScriptKind::Khmer,
        "Armn" | "Armenian" => ScriptKind::Armenian,
        "Syrc" | "Syriac" => ScriptKind::Syriac,
        "Thaa" | "Thaana" => ScriptKind::Thaana,
        "Hira" | "Hiragana" => ScriptKind::Hiragana,
        "Kana" | "Katakana" => ScriptKind::Katakana,
        "Hrkt" | "Katakana_Or_Hiragana" => ScriptKind::KatakanaOrHiragana,
        "Bopo" | "Bopomofo" => ScriptKind::Bopomofo,
        "Hani" | "Han" => ScriptKind::Han,
        "Brai" | "Braille" => ScriptKind::Braille,
        "Runr" | "Runic" => ScriptKind::Runic,
        "Ogam" | "Ogham" => ScriptKind::Ogham,
        "Cans" | "Canadian_Aboriginal" => ScriptKind::CanadianAboriginal,
        "Mong" | "Mongolian" => ScriptKind::Mongolian,
        "Yiii" | "Yi" => ScriptKind::Yi,
        "Tfng" | "Tifinagh" => ScriptKind::Tifinagh,
        "Copt" | "Coptic" | "Qaac" => ScriptKind::Coptic,
        "Goth" | "Gothic" => ScriptKind::Gothic,
        "Dsrt" | "Deseret" => ScriptKind::Deseret,
        "Egyp" | "Egyptian_Hieroglyphs" => ScriptKind::EgyptianHieroglyphs,
        "Xsux" | "Cuneiform" => ScriptKind::Cuneiform,
        "Zinh" | "Inherited" | "Qaai" => ScriptKind::Inherited,
        "Zyyy" | "Common" => ScriptKind::Common,
        "Zzzz" | "Unknown" => ScriptKind::Unknown,
        _ => ScriptKind::Other,
    }
}

#[inline]
fn is_unicode_id_start(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphabetic()
    } else {
        is_identifier_start_unicode(c)
    }
}

#[inline]
fn is_unicode_id_continue(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        c != '\u{200C}' && c != '\u{200D}' && is_identifier_part_unicode(c)
    }
}

#[inline]
fn is_gc_pc(cp: u32) -> bool {
    matches!(
        cp,
        0x005F | 0x203F | 0x2040 | 0x2054 | 0xFE33 | 0xFE34 | 0xFE4D..=0xFE4F | 0xFF3F
    )
}

#[inline]
fn is_gc_pd(cp: u32) -> bool {
    matches!(
        cp,
        0x002D
            | 0x058A
            | 0x05BE
            | 0x1400
            | 0x1806
            | 0x2010..=0x2015
            | 0x2E17
            | 0x2E1A
            | 0x2E3A..=0x2E3B
            | 0x2E40
            | 0x2E5D
            | 0x301C
            | 0x3030
            | 0x30A0
            | 0xFE31..=0xFE32
            | 0xFE58
            | 0xFE63
            | 0xFF0D
            | 0x10EAD
    )
}

#[inline]
fn is_gc_ps(cp: u32) -> bool {
    matches!(
        cp,
        0x0028
            | 0x005B
            | 0x007B
            | 0x0F3A
            | 0x0F3C
            | 0x169B
            | 0x201A
            | 0x201E
            | 0x2045
            | 0x207D
            | 0x208D
            | 0x2308
            | 0x230A
            | 0x2329
            | 0x2768
            | 0x276A
            | 0x276C
            | 0x276E
            | 0x2770
            | 0x2772
            | 0x2774
            | 0x27C5
            | 0x27E6
            | 0x27E8
            | 0x27EA
            | 0x27EC
            | 0x27EE
            | 0x2983
            | 0x2985
            | 0x2987
            | 0x2989
            | 0x298B
            | 0x298D
            | 0x298F
            | 0x2991
            | 0x2993
            | 0x2995
            | 0x2997
            | 0x29D8
            | 0x29DA
            | 0x29FC
            | 0x2E22
            | 0x2E24
            | 0x2E26
            | 0x2E28
            | 0x2E42
            | 0x2E55
            | 0x2E57
            | 0x2E59
            | 0x2E5B
            | 0x3008
            | 0x300A
            | 0x300C
            | 0x300E
            | 0x3010
            | 0x3014
            | 0x3016
            | 0x3018
            | 0x301A
            | 0x301D
            | 0xFD3F
            | 0xFE17
            | 0xFE35
            | 0xFE37
            | 0xFE39
            | 0xFE3B
            | 0xFE3D
            | 0xFE3F
            | 0xFE41
            | 0xFE43
            | 0xFE47
            | 0xFE59
            | 0xFE5B
            | 0xFE5D
            | 0xFF08
            | 0xFF3B
            | 0xFF5B
            | 0xFF5F
            | 0xFF62
    )
}

#[inline]
fn is_gc_pe(cp: u32) -> bool {
    matches!(
        cp,
        0x0029
            | 0x005D
            | 0x007D
            | 0x0F3B
            | 0x0F3D
            | 0x169C
            | 0x2046
            | 0x207E
            | 0x208E
            | 0x2309
            | 0x230B
            | 0x232A
            | 0x2769
            | 0x276B
            | 0x276D
            | 0x276F
            | 0x2771
            | 0x2773
            | 0x2775
            | 0x27C6
            | 0x27E7
            | 0x27E9
            | 0x27EB
            | 0x27ED
            | 0x27EF
            | 0x2984
            | 0x2986
            | 0x2988
            | 0x298A
            | 0x298C
            | 0x298E
            | 0x2990
            | 0x2992
            | 0x2994
            | 0x2996
            | 0x2998
            | 0x29D9
            | 0x29DB
            | 0x29FD
            | 0x2E23
            | 0x2E25
            | 0x2E27
            | 0x2E29
            | 0x2E56
            | 0x2E58
            | 0x2E5A
            | 0x2E5C
            | 0x3009
            | 0x300B
            | 0x300D
            | 0x300F
            | 0x3011
            | 0x3015
            | 0x3017
            | 0x3019
            | 0x301B
            | 0x301E..=0x301F
            | 0xFD3E
            | 0xFE18
            | 0xFE36
            | 0xFE38
            | 0xFE3A
            | 0xFE3C
            | 0xFE3E
            | 0xFE40
            | 0xFE42
            | 0xFE44
            | 0xFE48
            | 0xFE5A
            | 0xFE5C
            | 0xFE5E
            | 0xFF09
            | 0xFF3D
            | 0xFF5D
            | 0xFF60
            | 0xFF63
    )
}

#[inline]
fn is_gc_pi(cp: u32) -> bool {
    matches!(
        cp,
        0x00AB | 0x2018 | 0x201B..=0x201C | 0x201F | 0x2039 | 0x2E02 | 0x2E04 | 0x2E09 | 0x2E0C | 0x2E1C | 0x2E20
    )
}

#[inline]
fn is_gc_pf(cp: u32) -> bool {
    matches!(
        cp,
        0x00BB | 0x2019 | 0x201D | 0x203A | 0x2E03 | 0x2E05 | 0x2E0A | 0x2E0D | 0x2E1D | 0x2E21
    )
}

#[inline]
fn is_gc_po(cp: u32) -> bool {
    if cp < 0x80 {
        return matches!(
            cp as u8,
            b'!' | b'"' | b'#' | b'%' | b'&' | b'\'' | b'*' | b',' | b'.' | b'/' | b':' | b';'
                | b'?' | b'@' | b'\\'
        );
    }
    if is_gc_pc(cp) || is_gc_pd(cp) || is_gc_ps(cp) || is_gc_pe(cp) || is_gc_pi(cp) || is_gc_pf(cp)
    {
        return false;
    }
    matches!(
        cp,
        0x00A1
            | 0x00A7
            | 0x00B6..=0x00B7
            | 0x00BF
            | 0x037E
            | 0x0387
            | 0x055A..=0x055F
            | 0x0589
            | 0x05C0
            | 0x05C3
            | 0x05C6
            | 0x05F3..=0x05F4
            | 0x0609..=0x060A
            | 0x060C..=0x060D
            | 0x061B
            | 0x061D..=0x061F
            | 0x066A..=0x066D
            | 0x06D4
            | 0x0700..=0x070D
            | 0x07F7..=0x07F9
            | 0x0964..=0x0965
            | 0x0970
            | 0x0DF4
            | 0x0E4F
            | 0x0E5A..=0x0E5B
            | 0x0F04..=0x0F12
            | 0x0F85
            | 0x104A..=0x104F
            | 0x10FB
            | 0x1360..=0x1368
            | 0x166E
            | 0x16EB..=0x16ED
            | 0x1735..=0x1736
            | 0x17D4..=0x17D6
            | 0x17D8..=0x17DA
            | 0x1800..=0x1805
            | 0x1807..=0x180A
            | 0x1944..=0x1945
            | 0x2016..=0x2017
            | 0x2020..=0x2027
            | 0x2030..=0x2038
            | 0x203B..=0x203E
            | 0x2041..=0x2043
            | 0x2047..=0x2051
            | 0x2053
            | 0x2055..=0x205E
            | 0x2CF9..=0x2CFC
            | 0x2CFE..=0x2CFF
            | 0x2E00..=0x2E2E
            | 0x2E30..=0x2E4F
            | 0x2E52..=0x2E54
            | 0x3001..=0x3003
            | 0x303D
            | 0x30FB
            | 0xFE10..=0xFE16
            | 0xFE19
            | 0xFE30
            | 0xFE45..=0xFE46
            | 0xFE49..=0xFE4C
            | 0xFE50..=0xFE52
            | 0xFE54..=0xFE57
            | 0xFE5F..=0xFE61
            | 0xFE68
            | 0xFE6A..=0xFE6B
            | 0xFF01..=0xFF03
            | 0xFF05..=0xFF07
            | 0xFF0A
            | 0xFF0C
            | 0xFF0E..=0xFF0F
            | 0xFF1A..=0xFF1B
            | 0xFF1F..=0xFF20
            | 0xFF3C
            | 0xFF61
            | 0xFF64..=0xFF65
    )
}

#[inline]
fn is_gc_p(cp: u32) -> bool {
    is_gc_pc(cp)
        || is_gc_pd(cp)
        || is_gc_ps(cp)
        || is_gc_pe(cp)
        || is_gc_pi(cp)
        || is_gc_pf(cp)
        || is_gc_po(cp)
}

#[inline]
fn is_gc_lt(cp: u32) -> bool {
    matches!(
        cp,
        0x01C5
            | 0x01C8
            | 0x01CB
            | 0x01F2
            | 0x1F88..=0x1F8F
            | 0x1F98..=0x1F9F
            | 0x1FA8..=0x1FAF
            | 0x1FBC
            | 0x1FCC
            | 0x1FFC
    )
}

#[inline]
fn is_gc_lm_range(cp: u32) -> bool {
    matches!(
        cp,
        0x02B0..=0x02C1
            | 0x02C6..=0x02D1
            | 0x02E0..=0x02E4
            | 0x02EC
            | 0x02EE
            | 0x0374
            | 0x037A
            | 0x0559
            | 0x0640
            | 0x06E5..=0x06E6
            | 0x07F4..=0x07F5
            | 0x07FA
            | 0x081A
            | 0x0824
            | 0x0828
            | 0x0971
            | 0x0E46
            | 0x0EC6
            | 0x10FC
            | 0x17D7
            | 0x1843
            | 0x1AA7
            | 0x1C78..=0x1C7D
            | 0x1D2C..=0x1D6A
            | 0x1D78
            | 0x1D9B..=0x1DBF
            | 0x2071
            | 0x207F
            | 0x2090..=0x209C
            | 0x2C7C..=0x2C7D
            | 0x2D6F
            | 0x2E2F
            | 0x3005
            | 0x3031..=0x3035
            | 0x303B
            | 0x309D..=0x309E
            | 0x30FC..=0x30FE
            | 0xA015
            | 0xA4F8..=0xA4FD
            | 0xA60C
            | 0xA67F
            | 0xA69C..=0xA69D
            | 0xA717..=0xA71F
            | 0xA770
            | 0xA788
            | 0xA7F2..=0xA7F4
            | 0xA7F8..=0xA7F9
            | 0xA9CF
            | 0xA9E6
            | 0xAA70
            | 0xAADD
            | 0xAAF3..=0xAAF4
            | 0xAB5C..=0xAB5F
            | 0xAB69
            | 0xFF70
            | 0xFF9E..=0xFF9F
            | 0x10780..=0x107BA
    )
}

#[inline]
fn is_gc_l(cp: u32) -> bool {
    let Some(c) = char::from_u32(cp) else {
        return false;
    };
    if cp == 0x2E2F {
        return true;
    }
    is_unicode_id_start(c)
        && !c.is_numeric()
        && !matches!(cp, 0x1885..=0x1886 | 0x2118 | 0x212E | 0x309B..=0x309C)
}

#[inline]
fn is_gc_lu(cp: u32) -> bool {
    is_gc_l(cp) && char::from_u32(cp).is_some_and(char::is_uppercase)
}

#[inline]
fn is_gc_lm(cp: u32) -> bool {
    is_gc_l(cp) && is_gc_lm_range(cp)
}

#[inline]
fn is_gc_ll(cp: u32) -> bool {
    is_gc_l(cp)
        && char::from_u32(cp).is_some_and(char::is_lowercase)
        && !is_gc_lm_range(cp)
        && !is_gc_lt(cp)
}

#[inline]
fn is_gc_lo(cp: u32) -> bool {
    is_gc_l(cp) && !is_gc_lu(cp) && !is_gc_ll(cp) && !is_gc_lt(cp) && !is_gc_lm_range(cp)
}

#[inline]
fn is_gc_me(cp: u32) -> bool {
    matches!(
        cp,
        0x0488..=0x0489 | 0x1ABE | 0x20DD..=0x20E0 | 0x20E2..=0x20E4 | 0xA670..=0xA672
    )
}

#[inline]
fn is_gc_m(cp: u32) -> bool {
    if is_gc_me(cp) || matches!(cp, 0x1885..=0x1886) {
        return true;
    }
    let Some(c) = char::from_u32(cp) else {
        return false;
    };
    is_unicode_id_continue(c)
        && !is_unicode_id_start(c)
        && !c.is_numeric()
        && !is_gc_pc(cp)
        && !matches!(cp, 0x00B7 | 0x0387 | 0x30FB | 0xFF65)
}

#[inline]
fn is_gc_mc_range(cp: u32) -> bool {
    matches!(
        cp,
        0x0903
            | 0x093B
            | 0x093E..=0x0940
            | 0x0949..=0x094C
            | 0x094E..=0x094F
            | 0x0982..=0x0983
            | 0x09BE..=0x09C0
            | 0x09C7..=0x09C8
            | 0x09CB..=0x09CC
            | 0x09D7
            | 0x0A03
            | 0x0A3E..=0x0A40
            | 0x0A83
            | 0x0ABE..=0x0AC0
            | 0x0AC9
            | 0x0ACB..=0x0ACC
            | 0x0B02..=0x0B03
            | 0x0B3E
            | 0x0B40
            | 0x0B47..=0x0B48
            | 0x0B4B..=0x0B4C
            | 0x0B57
            | 0x0BBE..=0x0BBF
            | 0x0BC1..=0x0BC2
            | 0x0BC6..=0x0BC8
            | 0x0BCA..=0x0BCC
            | 0x0BD7
            | 0x0C01..=0x0C03
            | 0x0C04
            | 0x0C41..=0x0C44
            | 0x0C82..=0x0C83
            | 0x0CBE
            | 0x0CC0..=0x0CC4
            | 0x0CC7..=0x0CC8
            | 0x0CCA..=0x0CCB
            | 0x0CD5..=0x0CD6
            | 0x0D02..=0x0D03
            | 0x0D3E..=0x0D40
            | 0x0D46..=0x0D48
            | 0x0D4A..=0x0D4C
            | 0x0D57
            | 0x0D82..=0x0D83
            | 0x0DCF..=0x0DD1
            | 0x0DD8..=0x0DDF
            | 0x0DF2..=0x0DF3
            | 0x0F3E..=0x0F3F
            | 0x0F7F
            | 0x102B..=0x102C
            | 0x1031
            | 0x1038
            | 0x103B..=0x103C
            | 0x1056..=0x1057
            | 0x17B6
            | 0x17BE..=0x17C5
            | 0x17C7..=0x17C8
            | 0x1D165..=0x1D166
            | 0x1D16D..=0x1D172
    )
}

#[inline]
fn is_gc_mc(cp: u32) -> bool {
    is_gc_m(cp) && !is_gc_me(cp) && is_gc_mc_range(cp)
}

#[inline]
fn is_gc_mn(cp: u32) -> bool {
    is_gc_m(cp) && !is_gc_me(cp) && !is_gc_mc_range(cp)
}

#[inline]
fn is_gc_n(cp: u32) -> bool {
    char::from_u32(cp).is_some_and(char::is_numeric)
}

#[inline]
fn is_gc_nl(cp: u32) -> bool {
    let Some(c) = char::from_u32(cp) else {
        return false;
    };
    c.is_numeric() && is_unicode_id_start(c)
}

#[inline]
fn is_gc_nd(cp: u32) -> bool {
    let Some(c) = char::from_u32(cp) else {
        return false;
    };
    c.is_numeric()
        && is_unicode_id_continue(c)
        && !is_unicode_id_start(c)
        && !matches!(cp, 0x1369..=0x1371 | 0x19DA)
}

#[inline]
fn is_gc_no(cp: u32) -> bool {
    is_gc_n(cp) && !is_gc_nl(cp) && !is_gc_nd(cp)
}

#[inline]
fn is_gc_zs(cp: u32) -> bool {
    char::from_u32(cp).is_some_and(|c| {
        c.is_whitespace() && !matches!(cp, 0x0009..=0x000D | 0x0085 | 0x2028 | 0x2029)
    })
}

#[inline]
fn is_gc_z(cp: u32) -> bool {
    is_gc_zs(cp) || cp == 0x2028 || cp == 0x2029
}

#[inline]
fn is_gc_cc(cp: u32) -> bool {
    char::from_u32(cp).is_some_and(char::is_control)
}

#[inline]
fn is_gc_cs(cp: u32) -> bool {
    (0xD800..=0xDFFF).contains(&cp)
}

#[inline]
fn is_gc_co(cp: u32) -> bool {
    matches!(cp, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

#[inline]
fn is_gc_cf(cp: u32) -> bool {
    matches!(
        cp,
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

#[inline]
fn is_gc_sc(cp: u32) -> bool {
    matches!(
        cp,
        0x0024
            | 0x00A2..=0x00A5
            | 0x058F
            | 0x060B
            | 0x07FE..=0x07FF
            | 0x09F2..=0x09F3
            | 0x09FB
            | 0x0AF1
            | 0x0BF9
            | 0x0E3F
            | 0x17DB
            | 0x20A0..=0x20CF
            | 0xA838
            | 0xFDFC
            | 0xFE69
            | 0xFF04
            | 0xFFE0..=0xFFE1
            | 0xFFE5..=0xFFE6
            | 0x1E2FF
            | 0x1ECB0
    )
}

#[inline]
fn is_gc_sk(cp: u32) -> bool {
    matches!(
        cp,
        0x005E
            | 0x0060
            | 0x00A8
            | 0x00AF
            | 0x00B4
            | 0x00B8
            | 0x02C2..=0x02C5
            | 0x02D2..=0x02DF
            | 0x02E5..=0x02EB
            | 0x02ED
            | 0x02EF..=0x02FF
            | 0x0375
            | 0x0384..=0x0385
            | 0x1FBD
            | 0x1FBF..=0x1FC1
            | 0x1FCD..=0x1FCF
            | 0x1FDD..=0x1FDF
            | 0x1FED..=0x1FEF
            | 0x1FFD..=0x1FFE
            | 0x309B..=0x309C
            | 0xA700..=0xA716
            | 0xA720..=0xA721
            | 0xA789..=0xA78A
            | 0xAB5B
            | 0xAB6A..=0xAB6B
            | 0xFBB2..=0xFBC2
            | 0xFF3E
            | 0xFF40
            | 0xFFE3
            | 0x1F3FB..=0x1F3FF
    )
}

#[inline]
fn is_gc_sm(cp: u32) -> bool {
    if cp < 0x80 {
        return matches!(cp as u8, b'+' | b'<' | b'=' | b'>' | b'|' | b'~');
    }
    if is_gc_p(cp) || is_gc_sc(cp) || is_gc_sk(cp) {
        return false;
    }
    matches!(
        cp,
        0x00AC
            | 0x00B1
            | 0x00D7
            | 0x00F7
            | 0x03F6
            | 0x0606..=0x0608
            | 0x2044
            | 0x2052
            | 0x207A..=0x207C
            | 0x208A..=0x208C
            | 0x2118
            | 0x2140..=0x2144
            | 0x214B
            | 0x2190..=0x2194
            | 0x219A..=0x219B
            | 0x21A0
            | 0x21A3
            | 0x21A6
            | 0x21AE
            | 0x21CE..=0x21CF
            | 0x21D2
            | 0x21D4
            | 0x21F4..=0x22FF
            | 0x2320..=0x2321
            | 0x237C
            | 0x239B..=0x23B3
            | 0x23DC..=0x23E1
            | 0x25B7
            | 0x25C1
            | 0x25F8..=0x25FF
            | 0x266F
            | 0x27C0..=0x27E5
            | 0x27F0..=0x27FF
            | 0x2900..=0x2982
            | 0x2999..=0x29D7
            | 0x29DC..=0x29FB
            | 0x29FE..=0x2AFF
            | 0x2B30..=0x2B44
            | 0x2B47..=0x2B4C
            | 0xFB29
            | 0xFE62
            | 0xFE64..=0xFE66
            | 0xFF0B
            | 0xFF1C..=0xFF1E
            | 0xFF5C
            | 0xFF5E
            | 0xFFE2
            | 0xFFE9..=0xFFEC
            | 0x1EEF0..=0x1EEF1
    )
}

#[inline]
fn is_gc_so(cp: u32) -> bool {
    if cp < 0x80 || is_gc_l(cp) || is_gc_m(cp) || is_gc_n(cp) || is_gc_p(cp) || is_gc_z(cp) {
        return false;
    }
    if is_gc_cc(cp) || is_gc_cf(cp) || is_gc_cs(cp) || is_gc_co(cp) {
        return false;
    }
    if is_gc_sm(cp) || is_gc_sc(cp) || is_gc_sk(cp) {
        return false;
    }
    matches!(
        cp,
        0x00A6
            | 0x00A9
            | 0x00AE
            | 0x00B0
            | 0x0482
            | 0x058D..=0x058E
            | 0x060E..=0x060F
            | 0x06DE
            | 0x06E9
            | 0x06FD..=0x06FE
            | 0x07F6
            | 0x09FA
            | 0x0B70
            | 0x0BF3..=0x0BF8
            | 0x0BFA
            | 0x0C7F
            | 0x0D4F
            | 0x0D79
            | 0x0F01..=0x0F03
            | 0x0F13..=0x0F17
            | 0x0F1A..=0x0F1F
            | 0x0F34
            | 0x0F36
            | 0x0F38
            | 0x0FBE..=0x0FC5
            | 0x0FC7..=0x0FCC
            | 0x0FCE..=0x0FCF
            | 0x0FD5..=0x0FD8
            | 0x109E..=0x109F
            | 0x1390..=0x1399
            | 0x166D
            | 0x1940
            | 0x19DE..=0x19FF
            | 0x1B61..=0x1B6A
            | 0x1B74..=0x1B7C
            | 0x2100..=0x214F
            | 0x218A..=0x218B
            | 0x2195..=0x21F3
            | 0x2300..=0x23FA
            | 0x2400..=0x2426
            | 0x2440..=0x244A
            | 0x249C..=0x24E9
            | 0x2500..=0x27BF
            | 0x2800..=0x28FF
            | 0x2B00..=0x2BFF
            | 0x2CE5..=0x2CEA
            | 0x2E50..=0x2E51
            | 0x2E80..=0x2FFB
            | 0x3004
            | 0x3012..=0x3013
            | 0x3020
            | 0x3036..=0x3037
            | 0x303E..=0x303F
            | 0x3190..=0x319F
            | 0x31C0..=0x31EF
            | 0x3200..=0x33FF
            | 0x4DC0..=0x4DFF
            | 0xA490..=0xA4C6
            | 0xA828..=0xA82B
            | 0xA836..=0xA837
            | 0xA839
            | 0xAA77..=0xAA79
            | 0xFDFD
            | 0xFFE4
            | 0xFFE8
            | 0xFFED..=0xFFEE
            | 0xFFFC..=0xFFFD
            | 0x10100..=0x10102
            | 0x10137..=0x1013F
            | 0x10179..=0x10189
            | 0x1018C..=0x1018E
            | 0x10190..=0x1019C
            | 0x101A0
            | 0x101D0..=0x101FC
            | 0x1D000..=0x1D245
            | 0x1D2E0..=0x1D356
            | 0x1D800..=0x1DAAF
            | 0x1F000..=0x1FAFF
            | 0x1FB00..=0x1FBCA
    )
}

#[inline]
fn is_gc_s(cp: u32) -> bool {
    is_gc_sm(cp) || is_gc_sc(cp) || is_gc_sk(cp) || is_gc_so(cp)
}

#[inline]
fn is_gc_cn(cp: u32) -> bool {
    cp <= 0x10FFFF
        && !is_gc_l(cp)
        && !is_gc_m(cp)
        && !is_gc_n(cp)
        && !is_gc_p(cp)
        && !is_gc_s(cp)
        && !is_gc_z(cp)
        && !is_gc_cc(cp)
        && !is_gc_cf(cp)
        && !is_gc_cs(cp)
        && !is_gc_co(cp)
}

#[inline]
fn is_gc_c(cp: u32) -> bool {
    is_gc_cc(cp) || is_gc_cf(cp) || is_gc_cs(cp) || is_gc_co(cp) || is_gc_cn(cp)
}

#[inline]
fn is_emoji_presentation(cp: u32) -> bool {
    matches!(
        cp,
        0x231A..=0x231B
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x1F004
            | 0x1F0CF
            | 0x1F18E
            | 0x1F191..=0x1F19A
            | 0x1F1E6..=0x1F1FF
            | 0x1F201
            | 0x1F21A
            | 0x1F22F
            | 0x1F232..=0x1F236
            | 0x1F238..=0x1F23A
            | 0x1F250..=0x1F251
            | 0x1F300..=0x1F320
            | 0x1F32D..=0x1F335
            | 0x1F337..=0x1F37C
            | 0x1F37E..=0x1F393
            | 0x1F3A0..=0x1F3CA
            | 0x1F3CF..=0x1F3D3
            | 0x1F3E0..=0x1F3F0
            | 0x1F3F4
            | 0x1F3F8..=0x1F43E
            | 0x1F440
            | 0x1F442..=0x1F4FC
            | 0x1F4FF..=0x1F53D
            | 0x1F54B..=0x1F54E
            | 0x1F550..=0x1F567
            | 0x1F57A
            | 0x1F595..=0x1F596
            | 0x1F5A4
            | 0x1F5FB..=0x1F64F
            | 0x1F680..=0x1F6C5
            | 0x1F6CC
            | 0x1F6D0..=0x1F6D2
            | 0x1F6D5..=0x1F6D7
            | 0x1F6DC..=0x1F6DF
            | 0x1F6EB..=0x1F6EC
            | 0x1F6F4..=0x1F6FC
            | 0x1F7E0..=0x1F7EB
            | 0x1F7F0
            | 0x1F90C..=0x1F93A
            | 0x1F93C..=0x1F945
            | 0x1F947..=0x1F9FF
            | 0x1FA70..=0x1FA7C
            | 0x1FA80..=0x1FA88
            | 0x1FA90..=0x1FABD
            | 0x1FABF..=0x1FAC5
            | 0x1FACE..=0x1FADB
            | 0x1FAE0..=0x1FAE8
            | 0x1FAF0..=0x1FAF8
    )
}

#[inline]
fn is_emoji_cp(cp: u32) -> bool {
    is_emoji_presentation(cp)
        || matches!(
            cp,
            0x0023
                | 0x002A
                | 0x0030..=0x0039
                | 0x00A9
                | 0x00AE
                | 0x203C
                | 0x2049
                | 0x2122
                | 0x2139
                | 0x2194..=0x2199
                | 0x21A9..=0x21AA
                | 0x2328
                | 0x23CF
                | 0x23ED..=0x23EF
                | 0x23F1..=0x23F2
                | 0x23F8..=0x23FA
                | 0x24C2
                | 0x25AA..=0x25AB
                | 0x25B6
                | 0x25C0
                | 0x25FB..=0x25FC
                | 0x2600..=0x2604
                | 0x260E
                | 0x2611
                | 0x2618
                | 0x261D
                | 0x2620
                | 0x2622..=0x2623
                | 0x2626
                | 0x262A
                | 0x262E..=0x262F
                | 0x2638..=0x263A
                | 0x2640
                | 0x2642
                | 0x265F..=0x2660
                | 0x2663
                | 0x2665..=0x2666
                | 0x2668
                | 0x267B
                | 0x267E
                | 0x2692
                | 0x2694..=0x2697
                | 0x2699
                | 0x269B..=0x269C
                | 0x26A0
                | 0x26A7
                | 0x26B0..=0x26B1
                | 0x26C8
                | 0x26CF
                | 0x26D1
                | 0x26D3
                | 0x26E9
                | 0x26F0..=0x26F1
                | 0x26F4
                | 0x26F7..=0x26F9
                | 0x2702
                | 0x2708..=0x2709
                | 0x270C..=0x270D
                | 0x270F
                | 0x2712
                | 0x2714
                | 0x2716
                | 0x271D
                | 0x2721
                | 0x2733..=0x2734
                | 0x2744
                | 0x2747
                | 0x2763..=0x2764
                | 0x27A1
                | 0x2934..=0x2935
                | 0x2B05..=0x2B07
                | 0x3030
                | 0x303D
                | 0x3297
                | 0x3299
                | 0x1F170..=0x1F171
                | 0x1F17E..=0x1F17F
                | 0x1F202
                | 0x1F237
                | 0x1F321..=0x1F32C
                | 0x1F336
                | 0x1F37D
                | 0x1F396..=0x1F397
                | 0x1F399..=0x1F39B
                | 0x1F39E..=0x1F39F
                | 0x1F3CB..=0x1F3CE
                | 0x1F3D4..=0x1F3DF
                | 0x1F3F3
                | 0x1F3F5
                | 0x1F3F7
                | 0x1F43F
                | 0x1F441
                | 0x1F4FD
                | 0x1F549..=0x1F54A
                | 0x1F56F..=0x1F570
                | 0x1F573..=0x1F579
                | 0x1F587
                | 0x1F58A..=0x1F58D
                | 0x1F590
                | 0x1F5A5
                | 0x1F5A8
                | 0x1F5B1..=0x1F5B2
                | 0x1F5BC
                | 0x1F5C2..=0x1F5C4
                | 0x1F5D1..=0x1F5D3
                | 0x1F5DC..=0x1F5DE
                | 0x1F5E1
                | 0x1F5E3
                | 0x1F5E8
                | 0x1F5EF
                | 0x1F5F3
                | 0x1F5FA
                | 0x1F6CB
                | 0x1F6CD..=0x1F6CF
                | 0x1F6E0..=0x1F6E5
                | 0x1F6E9
                | 0x1F6F0
                | 0x1F6F3
        )
}

#[inline]
fn is_emoji_modifier_base(cp: u32) -> bool {
    matches!(
        cp,
        0x261D
            | 0x26F9
            | 0x270A..=0x270D
            | 0x1F385
            | 0x1F3C2..=0x1F3C4
            | 0x1F3C7
            | 0x1F3CA..=0x1F3CC
            | 0x1F442..=0x1F443
            | 0x1F446..=0x1F450
            | 0x1F466..=0x1F478
            | 0x1F47C
            | 0x1F481..=0x1F483
            | 0x1F485..=0x1F487
            | 0x1F48F
            | 0x1F491
            | 0x1F4AA
            | 0x1F574..=0x1F575
            | 0x1F57A
            | 0x1F590
            | 0x1F595..=0x1F596
            | 0x1F645..=0x1F647
            | 0x1F64B..=0x1F64F
            | 0x1F6A3
            | 0x1F6B4..=0x1F6B6
            | 0x1F6C0
            | 0x1F6CC
            | 0x1F90C
            | 0x1F90F
            | 0x1F918..=0x1F91F
            | 0x1F926
            | 0x1F930..=0x1F939
            | 0x1F93C..=0x1F93E
            | 0x1F977
            | 0x1F9B5..=0x1F9B6
            | 0x1F9B8..=0x1F9B9
            | 0x1F9BB
            | 0x1F9CD..=0x1F9CF
            | 0x1F9D1..=0x1F9DD
            | 0x1FAC3..=0x1FAC5
            | 0x1FAF0..=0x1FAF8
    )
}

#[inline]
fn is_unified_ideograph(cp: u32) -> bool {
    matches!(
        cp,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xFA0E..=0xFA0F
            | 0xFA11
            | 0xFA13..=0xFA14
            | 0xFA1F
            | 0xFA21
            | 0xFA23..=0xFA24
            | 0xFA27..=0xFA29
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2B739
            | 0x2B740..=0x2B81D
            | 0x2B820..=0x2CEA1
            | 0x2CEB0..=0x2EBE0
            | 0x2EBF0..=0x2EE5D
            | 0x30000..=0x3134A
            | 0x31350..=0x323AF
    )
}

#[inline]
fn is_ideographic(cp: u32) -> bool {
    is_unified_ideograph(cp)
        || matches!(
            cp,
            0x3006..=0x3007
                | 0x3021..=0x3029
                | 0x3038..=0x303A
                | 0xF900..=0xFA6D
                | 0xFA70..=0xFAD9
                | 0x16FE4
                | 0x17000..=0x187F7
                | 0x18800..=0x18CD5
                | 0x18D00..=0x18D08
                | 0x1B170..=0x1B2FB
                | 0x2F800..=0x2FA1D
        )
}

#[inline]
fn is_pattern_syntax(cp: u32) -> bool {
    matches!(
        cp,
        0x0021..=0x002F
            | 0x003A..=0x0040
            | 0x005B..=0x005E
            | 0x0060
            | 0x007B..=0x007E
            | 0x00A1..=0x00A7
            | 0x00A9
            | 0x00AB..=0x00AC
            | 0x00AE
            | 0x00B0..=0x00B1
            | 0x00B6
            | 0x00BB
            | 0x00BF
            | 0x00D7
            | 0x00F7
            | 0x2010..=0x2027
            | 0x2030..=0x203E
            | 0x2041..=0x2053
            | 0x2055..=0x205E
            | 0x2190..=0x245F
            | 0x2500..=0x2775
            | 0x2794..=0x2BFF
            | 0x2E00..=0x2E7F
            | 0x3001..=0x3003
            | 0x3008..=0x3020
            | 0x3030
            | 0xFD3E..=0xFD3F
            | 0xFE45..=0xFE46
    )
}

fn matches_script(sk: ScriptKind, cp: u32) -> bool {
    match sk {
        ScriptKind::Latin => matches!(
            cp,
            0x0041..=0x005A
                | 0x0061..=0x007A
                | 0x00AA
                | 0x00BA
                | 0x00C0..=0x00D6
                | 0x00D8..=0x00F6
                | 0x00F8..=0x02B8
                | 0x02E0..=0x02E4
                | 0x1D00..=0x1D25
                | 0x1D2C..=0x1D5C
                | 0x1D62..=0x1D65
                | 0x1D6B..=0x1D77
                | 0x1D79..=0x1DBE
                | 0x1E00..=0x1EFF
                | 0x2071
                | 0x207F
                | 0x2090..=0x209C
                | 0x212A..=0x212B
                | 0x2132
                | 0x214E
                | 0x2160..=0x2188
                | 0x2C60..=0x2C7F
                | 0xA722..=0xA787
                | 0xA78B..=0xA7CA
                | 0xA7D0..=0xA7DC
                | 0xA7F2..=0xA7FF
                | 0xAB30..=0xAB5A
                | 0xAB5C..=0xAB64
                | 0xAB66..=0xAB69
                | 0xFB00..=0xFB06
                | 0xFF21..=0xFF3A
                | 0xFF41..=0xFF5A
                | 0x10780..=0x107BA
                | 0x1DF00..=0x1DF2A
        ),
        ScriptKind::Greek => matches!(
            cp,
            0x0370..=0x0373
                | 0x0375..=0x0377
                | 0x037A..=0x037D
                | 0x037F
                | 0x0384
                | 0x0386
                | 0x0388..=0x038A
                | 0x038C
                | 0x038E..=0x03A1
                | 0x03A3..=0x03E1
                | 0x03F0..=0x03FF
                | 0x1D26..=0x1D2A
                | 0x1D5D..=0x1D61
                | 0x1D66..=0x1D6A
                | 0x1DBF
                | 0x1F00..=0x1FFE
                | 0x2126
                | 0xAB65
                | 0x10140..=0x1018E
                | 0x101A0
                | 0x1D200..=0x1D245
        ),
        ScriptKind::Cyrillic => matches!(
            cp,
            0x0400..=0x052F
                | 0x1C80..=0x1C8A
                | 0x1D2B
                | 0x1D78
                | 0x2DE0..=0x2DFF
                | 0xA640..=0xA69F
                | 0xFE2E..=0xFE2F
                | 0x1E030..=0x1E06D
                | 0x1E08F
        ),
        ScriptKind::Arabic => matches!(
            cp,
            0x0600..=0x06FF
                | 0x0750..=0x077F
                | 0x0870..=0x089F
                | 0x08A0..=0x08FF
                | 0xFB50..=0xFDFF
                | 0xFE70..=0xFEFF
                | 0x10E60..=0x10E7E
                | 0x10EC2..=0x10EC4
                | 0x1EE00..=0x1EEFF
        ),
        ScriptKind::Hebrew => matches!(cp, 0x0591..=0x05F4 | 0xFB1D..=0xFB4F),
        ScriptKind::Devanagari => matches!(cp, 0x0900..=0x097F | 0xA8E0..=0xA8FF | 0x11B00..=0x11B09),
        ScriptKind::Bengali => (0x0980..=0x09FE).contains(&cp),
        ScriptKind::Gurmukhi => (0x0A01..=0x0A76).contains(&cp),
        ScriptKind::Gujarati => (0x0A81..=0x0AFF).contains(&cp),
        ScriptKind::Oriya => (0x0B01..=0x0B77).contains(&cp),
        ScriptKind::Tamil => matches!(cp, 0x0B82..=0x0BFA | 0x11FC0..=0x11FFF),
        ScriptKind::Telugu => (0x0C00..=0x0C7F).contains(&cp),
        ScriptKind::Kannada => (0x0C80..=0x0CF3).contains(&cp),
        ScriptKind::Malayalam => (0x0D00..=0x0D7F).contains(&cp),
        ScriptKind::Sinhala => matches!(cp, 0x0D81..=0x0DF4 | 0x111E1..=0x111F4),
        ScriptKind::Thai => (0x0E01..=0x0E5B).contains(&cp),
        ScriptKind::Lao => (0x0E81..=0x0EFF).contains(&cp),
        ScriptKind::Tibetan => (0x0F00..=0x0FDA).contains(&cp),
        ScriptKind::Myanmar => matches!(
            cp,
            0x1000..=0x109F | 0xA9E0..=0xA9FE | 0xAA60..=0xAA7F | 0x116D0..=0x116E3
        ),
        ScriptKind::Georgian => matches!(cp, 0x10A0..=0x10FF | 0x1C90..=0x1CBF | 0x2D00..=0x2D2F),
        ScriptKind::Hangul => matches!(
            cp,
            0x1100..=0x11FF
                | 0x302E..=0x302F
                | 0x3131..=0x318E
                | 0x3200..=0x321E
                | 0x3260..=0x327E
                | 0xA960..=0xA97C
                | 0xAC00..=0xD7FB
                | 0xFFA0..=0xFFDC
        ),
        ScriptKind::Ethiopic => matches!(
            cp,
            0x1200..=0x1399 | 0x2D80..=0x2DDF | 0xAB01..=0xAB2E | 0x1E7E0..=0x1E7FE
        ),
        ScriptKind::Cherokee => matches!(cp, 0x13A0..=0x13F5 | 0x13F8..=0x13FD | 0xAB70..=0xABBF),
        ScriptKind::Khmer => matches!(
            cp,
            0x1780..=0x17DD | 0x17E0..=0x17E9 | 0x17F0..=0x17F9 | 0x19E0..=0x19FF
        ),
        ScriptKind::Armenian => matches!(cp, 0x0531..=0x058F | 0xFB13..=0xFB17),
        ScriptKind::Syriac => matches!(cp, 0x0700..=0x074F | 0x0860..=0x086A),
        ScriptKind::Thaana => (0x0780..=0x07B1).contains(&cp),
        ScriptKind::Hiragana => matches!(
            cp,
            0x3041..=0x3096 | 0x309D..=0x309F | 0x1B001..=0x1B11F | 0x1B132 | 0x1B150..=0x1B152 | 0x1F200
        ),
        ScriptKind::Katakana => matches!(
            cp,
            0x30A1..=0x30FA
                | 0x30FD..=0x30FF
                | 0x31F0..=0x31FF
                | 0x32D0..=0x32FE
                | 0x3300..=0x3357
                | 0xFF66..=0xFF6F
                | 0xFF71..=0xFF9D
                | 0x1AFF0..=0x1AFFE
                | 0x1B000
                | 0x1B120..=0x1B122
                | 0x1B155
                | 0x1B164..=0x1B167
        ),
        ScriptKind::KatakanaOrHiragana => {
            matches_script(ScriptKind::Hiragana, cp) || matches_script(ScriptKind::Katakana, cp)
        }
        ScriptKind::Bopomofo => matches!(cp, 0x02EA..=0x02EB | 0x3105..=0x312F | 0x31A0..=0x31BF),
        ScriptKind::Han => {
            is_ideographic(cp)
                || matches!(
                    cp,
                    0x2E80..=0x2E99
                        | 0x2E9B..=0x2EF3
                        | 0x2F00..=0x2FD5
                        | 0x3005
                        | 0x303B
                        | 0x16FE2..=0x16FE3
                        | 0x16FF0..=0x16FF1
                )
        }
        ScriptKind::Braille => (0x2800..=0x28FF).contains(&cp),
        ScriptKind::Runic => (0x16A0..=0x16F8).contains(&cp),
        ScriptKind::Ogham => (0x1680..=0x169C).contains(&cp),
        ScriptKind::CanadianAboriginal => matches!(cp, 0x1400..=0x167F | 0x18B0..=0x18F5),
        ScriptKind::Mongolian => (0x1800..=0x18AA).contains(&cp),
        ScriptKind::Yi => (0xA000..=0xA4C6).contains(&cp),
        ScriptKind::Tifinagh => (0x2D30..=0x2D7F).contains(&cp),
        ScriptKind::Coptic => matches!(cp, 0x03E2..=0x03EF | 0x2C80..=0x2CFF),
        ScriptKind::Gothic => (0x10330..=0x1034A).contains(&cp),
        ScriptKind::Deseret => (0x10400..=0x1044F).contains(&cp),
        ScriptKind::EgyptianHieroglyphs => (0x13000..=0x13455).contains(&cp),
        ScriptKind::Cuneiform => (0x12000..=0x12543).contains(&cp),
        ScriptKind::Inherited => matches!(
            cp,
            0x0300..=0x036F
                | 0x0485..=0x0486
                | 0x064B..=0x0655
                | 0x0670
                | 0x0951..=0x0954
                | 0x1AB0..=0x1ACE
                | 0x1CD0..=0x1CF9
                | 0x1DC0..=0x1DFF
                | 0x200C..=0x200D
                | 0x20D0..=0x20F0
                | 0x302A..=0x302D
                | 0x3099..=0x309A
                | 0xFE00..=0xFE0F
                | 0xFE20..=0xFE2D
                | 0x101FD
                | 0x102E0
                | 0x1CF00..=0x1CF46
                | 0x1D167..=0x1D169
                | 0x1D17B..=0x1D182
                | 0x1D185..=0x1D18B
                | 0x1D1AA..=0x1D1AD
                | 0xE0100..=0xE01EF
        ),
        ScriptKind::Common => {
            (cp < 0x80 && !matches!(cp, 0x41..=0x5A | 0x61..=0x7A))
                || (!is_gc_l(cp)
                    && !is_gc_m(cp)
                    && !is_gc_cn(cp)
                    && !is_gc_cs(cp)
                    && !is_gc_co(cp))
        }
        ScriptKind::Unknown => is_gc_cn(cp) || is_gc_cs(cp) || is_gc_co(cp),
        ScriptKind::Other => is_gc_l(cp),
    }
}

impl UnicodeProp {
    fn matches(&self, cp: u32) -> bool {
        let hit = match self.kind {
            UnicodePropKind::GcL => is_gc_l(cp),
            UnicodePropKind::GcLC => is_gc_lu(cp) || is_gc_ll(cp) || is_gc_lt(cp),
            UnicodePropKind::GcLu => is_gc_lu(cp),
            UnicodePropKind::GcLl => is_gc_ll(cp),
            UnicodePropKind::GcLt => is_gc_lt(cp),
            UnicodePropKind::GcLm => is_gc_lm(cp),
            UnicodePropKind::GcLo => is_gc_lo(cp),
            UnicodePropKind::GcM => is_gc_m(cp),
            UnicodePropKind::GcMn => is_gc_mn(cp),
            UnicodePropKind::GcMc => is_gc_mc(cp),
            UnicodePropKind::GcMe => is_gc_me(cp),
            UnicodePropKind::GcN => is_gc_n(cp),
            UnicodePropKind::GcNd => is_gc_nd(cp),
            UnicodePropKind::GcNl => is_gc_nl(cp),
            UnicodePropKind::GcNo => is_gc_no(cp),
            UnicodePropKind::GcP => is_gc_p(cp),
            UnicodePropKind::GcPc => is_gc_pc(cp),
            UnicodePropKind::GcPd => is_gc_pd(cp),
            UnicodePropKind::GcPs => is_gc_ps(cp),
            UnicodePropKind::GcPe => is_gc_pe(cp),
            UnicodePropKind::GcPi => is_gc_pi(cp),
            UnicodePropKind::GcPf => is_gc_pf(cp),
            UnicodePropKind::GcPo => is_gc_po(cp),
            UnicodePropKind::GcS => is_gc_s(cp),
            UnicodePropKind::GcSm => is_gc_sm(cp),
            UnicodePropKind::GcSc => is_gc_sc(cp),
            UnicodePropKind::GcSk => is_gc_sk(cp),
            UnicodePropKind::GcSo => is_gc_so(cp),
            UnicodePropKind::GcZ => is_gc_z(cp),
            UnicodePropKind::GcZs => is_gc_zs(cp),
            UnicodePropKind::GcZl => cp == 0x2028,
            UnicodePropKind::GcZp => cp == 0x2029,
            UnicodePropKind::GcC => is_gc_c(cp),
            UnicodePropKind::GcCc => is_gc_cc(cp),
            UnicodePropKind::GcCf => is_gc_cf(cp),
            UnicodePropKind::GcCs => is_gc_cs(cp),
            UnicodePropKind::GcCo => is_gc_co(cp),
            UnicodePropKind::GcCn => is_gc_cn(cp),
            UnicodePropKind::Ascii => cp <= 0x7F,
            UnicodePropKind::AsciiHexDigit => {
                matches!(cp, 0x30..=0x39 | 0x41..=0x46 | 0x61..=0x66)
            }
            UnicodePropKind::Alphabetic => char::from_u32(cp).is_some_and(char::is_alphabetic),
            UnicodePropKind::Any => cp <= 0x10FFFF,
            UnicodePropKind::Assigned => !is_gc_cn(cp),
            UnicodePropKind::BidiControl => {
                matches!(cp, 0x061C | 0x200E..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069)
            }
            UnicodePropKind::BidiMirrored => matches!(
                cp,
                0x0028..=0x0029
                    | 0x003C
                    | 0x003E
                    | 0x005B
                    | 0x005D
                    | 0x007B
                    | 0x007D
                    | 0x00AB
                    | 0x00BB
                    | 0x2039..=0x203A
            ) || is_gc_ps(cp) || is_gc_pe(cp),
            UnicodePropKind::CaseIgnorable => {
                is_gc_mn(cp) || is_gc_me(cp) || is_gc_cf(cp) || is_gc_lm(cp) || is_gc_sk(cp)
                    || matches!(cp, 0x0027 | 0x002E | 0x003A | 0x00B7 | 0x0387 | 0x2018..=0x2019 | 0x2024 | 0x2027)
            }
            UnicodePropKind::Cased => {
                is_gc_lt(cp)
                    || char::from_u32(cp).is_some_and(|c| c.is_lowercase() || c.is_uppercase())
            }
            UnicodePropKind::ChangesWhenLowercased => {
                char::from_u32(cp).is_some_and(|c| c.to_lowercase().ne(std::iter::once(c)))
            }
            UnicodePropKind::ChangesWhenUppercased | UnicodePropKind::ChangesWhenTitlecased => {
                char::from_u32(cp).is_some_and(|c| c.to_uppercase().ne(std::iter::once(c)))
            }
            UnicodePropKind::ChangesWhenCasefolded | UnicodePropKind::ChangesWhenNfkcCasefolded => {
                canonicalize_unicode(cp) != cp
                    || char::from_u32(cp).is_some_and(|c| c.to_lowercase().ne(std::iter::once(c)))
            }
            UnicodePropKind::ChangesWhenCasemapped => {
                char::from_u32(cp).is_some_and(|c| {
                    c.to_lowercase().ne(std::iter::once(c))
                        || c.to_uppercase().ne(std::iter::once(c))
                })
            }
            UnicodePropKind::Dash => {
                is_gc_pd(cp)
                    || matches!(cp, 0x2053 | 0x207B | 0x208B | 0x2212 | 0x2E17 | 0x2E3A..=0x2E3B)
            }
            UnicodePropKind::DefaultIgnorable => {
                is_gc_cf(cp)
                    || matches!(
                        cp,
                        0x034F
                            | 0x115F..=0x1160
                            | 0x17B4..=0x17B5
                            | 0x180B..=0x180F
                            | 0x2065
                            | 0x3164
                            | 0xFE00..=0xFE0F
                            | 0xFFA0
                            | 0xFFF0..=0xFFF8
                            | 0xE0000..=0xE0FFF
                    )
            }
            UnicodePropKind::Deprecated => matches!(
                cp,
                0x0149
                    | 0x0673
                    | 0x0F77
                    | 0x0F79
                    | 0x17A3..=0x17A4
                    | 0x206A..=0x206F
                    | 0x2329..=0x232A
                    | 0xE0001
            ),
            UnicodePropKind::Diacritic => {
                is_gc_sk(cp) || is_gc_lm(cp) || matches!(cp, 0x0300..=0x034E | 0x0350..=0x0362)
            }
            UnicodePropKind::Emoji => is_emoji_cp(cp),
            UnicodePropKind::EmojiComponent => matches!(
                cp,
                0x0023
                    | 0x002A
                    | 0x0030..=0x0039
                    | 0x200D
                    | 0x20E3
                    | 0xFE0F
                    | 0x1F1E6..=0x1F1FF
                    | 0x1F3FB..=0x1F3FF
                    | 0x1F9B0..=0x1F9B3
                    | 0xE0020..=0xE007F
            ),
            UnicodePropKind::EmojiModifier => (0x1F3FB..=0x1F3FF).contains(&cp),
            UnicodePropKind::EmojiModifierBase => is_emoji_modifier_base(cp),
            UnicodePropKind::EmojiPresentation => is_emoji_presentation(cp),
            UnicodePropKind::ExtendedPictographic => {
                is_emoji_presentation(cp) || (0x1F000..=0x1FAFF).contains(&cp)
            }
            UnicodePropKind::Extender => matches!(
                cp,
                0x00B7
                    | 0x02D0..=0x02D1
                    | 0x0640
                    | 0x07FA
                    | 0x0E46
                    | 0x0EC6
                    | 0x1843
                    | 0x3005
                    | 0x3031..=0x3035
                    | 0x309D..=0x309E
                    | 0x30FC..=0x30FE
                    | 0xFF70
            ),
            UnicodePropKind::GraphemeExtend => is_gc_mn(cp) || is_gc_me(cp) || cp == 0x200C,
            UnicodePropKind::GraphemeBase => {
                !is_gc_cc(cp)
                    && !is_gc_cf(cp)
                    && !is_gc_cs(cp)
                    && !is_gc_co(cp)
                    && !is_gc_cn(cp)
                    && !is_gc_mn(cp)
                    && !is_gc_me(cp)
                    && cp != 0x2028
                    && cp != 0x2029
            }
            UnicodePropKind::HexDigit => matches!(
                cp,
                0x30..=0x39
                    | 0x41..=0x46
                    | 0x61..=0x66
                    | 0xFF10..=0xFF19
                    | 0xFF21..=0xFF26
                    | 0xFF41..=0xFF46
            ),
            UnicodePropKind::IdsBinaryOperator => {
                matches!(cp, 0x2FF0..=0x2FF1 | 0x2FF4..=0x2FFB | 0x2FFE..=0x2FFF | 0x31EF)
            }
            UnicodePropKind::IdsTrinaryOperator => matches!(cp, 0x2FF2..=0x2FF3),
            UnicodePropKind::IdContinue | UnicodePropKind::XidContinue => {
                char::from_u32(cp).is_some_and(is_unicode_id_continue)
            }
            UnicodePropKind::IdStart | UnicodePropKind::XidStart => {
                char::from_u32(cp).is_some_and(is_unicode_id_start)
            }
            UnicodePropKind::Ideographic => is_ideographic(cp),
            UnicodePropKind::JoinControl => matches!(cp, 0x200C | 0x200D),
            UnicodePropKind::LogicalOrderException => {
                matches!(cp, 0x0E40..=0x0E44 | 0x0EC0..=0x0EC4 | 0x19B5..=0x19B7 | 0x19BA)
            }
            UnicodePropKind::Lowercase => char::from_u32(cp).is_some_and(char::is_lowercase),
            UnicodePropKind::Math => is_gc_sm(cp),
            UnicodePropKind::NoncharacterCodePoint => {
                (0xFDD0..=0xFDEF).contains(&cp) || ((cp & 0xFFFE) == 0xFFFE && cp <= 0x10FFFF)
            }
            UnicodePropKind::PatternSyntax => is_pattern_syntax(cp),
            UnicodePropKind::PatternWhiteSpace => {
                matches!(cp, 0x0009..=0x000D | 0x0020 | 0x0085 | 0x200E..=0x200F | 0x2028..=0x2029)
            }
            UnicodePropKind::QuotationMark => matches!(
                cp,
                0x0022
                    | 0x0027
                    | 0x00AB
                    | 0x00BB
                    | 0x2018..=0x201F
                    | 0x2039..=0x203A
                    | 0x2E42
                    | 0x300C..=0x300F
                    | 0x301D..=0x301F
                    | 0xFE41..=0xFE44
                    | 0xFF02
                    | 0xFF07
                    | 0xFF62..=0xFF63
            ),
            UnicodePropKind::Radical => matches!(cp, 0x2E80..=0x2E99 | 0x2E9B..=0x2EF3 | 0x2F00..=0x2FD5),
            UnicodePropKind::RegionalIndicator => (0x1F1E6..=0x1F1FF).contains(&cp),
            UnicodePropKind::SentenceTerminal => {
                matches!(cp, 0x0021 | 0x002E | 0x003F | 0x0589 | 0x061F | 0x06D4 | 0x0964..=0x0965 | 0x203C..=0x203D | 0x2047..=0x2049 | 0x3002 | 0xFF01 | 0xFF0E | 0xFF1F | 0xFF61)
            }
            UnicodePropKind::SoftDotted => {
                matches!(cp, 0x0069..=0x006A | 0x012F | 0x0249 | 0x0268 | 0x029D | 0x02B2 | 0x03F3 | 0x0456 | 0x0458 | 0x1D62 | 0x1D96 | 0x1E2D | 0x1ECB | 0x2071)
            }
            UnicodePropKind::TerminalPunctuation => {
                matches!(cp, 0x0021 | 0x002C | 0x002E | 0x003A..=0x003B | 0x003F | 0x037E | 0x0387 | 0x0589 | 0x060C | 0x061B | 0x061F | 0x06D4 | 0x0964..=0x0965 | 0x203C..=0x203D | 0x2047..=0x2049 | 0x3001..=0x3002 | 0xFF01 | 0xFF0C | 0xFF0E | 0xFF1A..=0xFF1B | 0xFF1F | 0xFF61 | 0xFF64)
            }
            UnicodePropKind::UnifiedIdeograph => is_unified_ideograph(cp),
            UnicodePropKind::Uppercase => char::from_u32(cp).is_some_and(char::is_uppercase),
            UnicodePropKind::VariationSelector => {
                matches!(cp, 0x180B..=0x180D | 0x180F | 0xFE00..=0xFE0F | 0xE0100..=0xE01EF)
            }
            UnicodePropKind::WhiteSpace => char::from_u32(cp).is_some_and(char::is_whitespace),
            UnicodePropKind::Script(sk) => matches_script(sk, cp),
        };
        if self.negative { !hit } else { hit }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16s(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn flags_and_empty_pattern() {
        let re = CompiledRegex::compile("", "ymig").unwrap();
        assert_eq!(re.pattern, "(?:)");
        assert_eq!(re.flags, "gimy");
        assert!(re.global && re.ignore_case && re.multiline && re.sticky);
        assert!(!re.unicode && !re.unicode_sets && !re.dot_all && !re.has_indices);

        let m = re.exec(&u16s("abc"), 0).unwrap();
        assert_eq!((m.start, m.end), (0, 0));
        assert!(m.captures.is_empty());

        assert!(CompiledRegex::compile("a", "gg").is_err());
        assert!(CompiledRegex::compile("a", "uv").is_err());
        assert!(CompiledRegex::compile("a", "z").is_err());
        assert!(CompiledRegex::compile("[a-", "").is_err());
    }

    #[test]
    fn surrogates_and_streams_regex() {
        let re = CompiledRegex::compile(r"[\ud800-\udbff]$", "").unwrap();
        let mut buf = u16s("hi");
        assert!(re.exec(&buf, 0).is_none());
        buf.push(0xD83D);
        let m = re.exec(&buf, 0).unwrap();
        assert_eq!((m.start, m.end), (2, 3));
        buf.push(0xDE00);
        assert!(re.exec(&buf, 0).is_none());

        let u_dot = CompiledRegex::compile("^.$", "u").unwrap();
        let emoji = u16s("😀");
        assert_eq!(emoji.len(), 2);
        let m2 = u_dot.exec(&emoji, 0).unwrap();
        assert_eq!((m2.start, m2.end), (0, 2));

        let non_u_dot = CompiledRegex::compile("^.$", "").unwrap();
        assert!(non_u_dot.exec(&emoji, 0).is_none());

        let trail_u = CompiledRegex::compile(r"\ude00", "u").unwrap();
        assert!(trail_u.exec(&emoji, 0).is_none());
        assert!(trail_u.exec(&emoji, 1).is_none());
    }

    #[test]
    fn dom_unicode_properties_and_scripts() {
        let re = CompiledRegex::compile(r"([^\p{L}\p{N}\p{M}'\u2019])(\p{L})", "gu").unwrap();
        let text = u16s("hello world-café 123 αβ");
        let m1 = re.exec(&text, 0).unwrap();
        assert_eq!((m1.start, m1.end), (5, 7));
        assert_eq!(m1.captures, vec![Some((5, 6)), Some((6, 7))]);

        let m2 = re.exec(&text, m1.end).unwrap();
        assert_eq!((m2.start, m2.end), (11, 13));

        let m3 = re.exec(&text, m2.end).unwrap();
        assert_eq!((m3.start, m3.end), (20, 22));

        let sc = CompiledRegex::compile(r"^\p{Script=Greek}+$", "u").unwrap();
        assert!(sc.exec(&u16s("αβγΩ"), 0).is_some());
        assert!(sc.exec(&u16s("abc"), 0).is_none());
    }

    #[test]
    fn quantifiers_captures_and_empty_loop() {
        let re1 = CompiledRegex::compile("(?:a*)*b", "").unwrap();
        let m1 = re1.exec(&u16s("aaab"), 0).unwrap();
        assert_eq!((m1.start, m1.end), (0, 4));

        let re2 = CompiledRegex::compile("((a)|(b))+", "").unwrap();
        let m2 = re2.exec(&u16s("ab"), 0).unwrap();
        assert_eq!((m2.start, m2.end), (0, 2));
        assert_eq!(m2.captures, vec![Some((1, 2)), None, Some((1, 2))]);

        let re3 = CompiledRegex::compile("(a*)+", "").unwrap();
        let m3 = re3.exec(&u16s("a"), 0).unwrap();
        assert_eq!(m3.captures, vec![Some((0, 1))]);

        let re4 = CompiledRegex::compile("()?", "").unwrap();
        let m4 = re4.exec(&u16s(""), 0).unwrap();
        assert_eq!(m4.captures, vec![None]);
    }

    #[test]
    fn named_groups_backrefs_and_lookarounds() {
        let re = CompiledRegex::compile(r"(?<quote>['\x22])(.*?)\k<quote>", "").unwrap();
        assert_eq!(re.group_names, vec![("quote".to_string(), 0)]);
        assert_eq!(re.capture_count, 2);
        let m = re.exec(&u16s("x='hi' y"), 0).unwrap();
        assert_eq!((m.start, m.end), (2, 6));
        assert_eq!(m.captures, vec![Some((2, 3)), Some((3, 5))]);

        let lb = CompiledRegex::compile(r"(?<=(a+))b", "").unwrap();
        let mlb = lb.exec(&u16s("aaab"), 0).unwrap();
        assert_eq!((mlb.start, mlb.end), (3, 4));
        assert_eq!(mlb.captures, vec![Some((0, 3))]);

        let nlb = CompiledRegex::compile(r"(?<![\w-])(\d+)", "").unwrap();
        let mnlb = nlb.exec(&u16s("a1 42"), 0).unwrap();
        assert_eq!((mnlb.start, mnlb.end), (3, 5));
        assert_eq!(mnlb.captures, vec![Some((3, 5))]);
    }

    #[test]
    fn sticky_multiline_dotall_ignorecase_and_step_cap() {
        let sticky = CompiledRegex::compile("[a-z]+", "y").unwrap();
        assert!(sticky.exec(&u16s("123abc"), 0).is_none());
        let ms = sticky.exec(&u16s("123abc"), 3).unwrap();
        assert_eq!((ms.start, ms.end), (3, 6));

        let ml = CompiledRegex::compile("^bar$", "m").unwrap();
        let mml = ml.exec(&u16s("foo\u{2028}bar\r\nbaz"), 0).unwrap();
        assert_eq!((mml.start, mml.end), (4, 7));

        let ws = CompiledRegex::compile(r"^\s+$", "").unwrap();
        assert!(ws.exec(&u16s(" \t\n\r\u{00a0}\u{feff}\u{2028}\u{2029}"), 0).is_some());

        let evil = CompiledRegex::compile("(a+)+$", "").unwrap();
        let slow_in = u16s("aaaaaaaaaaaaaaaaaaaaaaaaaaaa!");
        assert!(evil.exec(&slow_in, 0).is_none());
    }

    #[test]
    fn unicode_sets_modifiers_and_advanced_lookbehind() {
        let v_sub = CompiledRegex::compile("^[[a-z]--[aeiou]]+$", "v").unwrap();
        assert!(v_sub.exec(&u16s("bcdfg"), 0).is_some());
        assert!(v_sub.exec(&u16s("bca"), 0).is_none());

        let v_q = CompiledRegex::compile(r"^[\q{ab|a}]b$", "v").unwrap();
        let mq = v_q.exec(&u16s("ab"), 0).unwrap();
        assert_eq!((mq.start, mq.end), (0, 2));

        let v_emoji = CompiledRegex::compile(r"^[\p{RGI_Emoji}]+$", "v").unwrap();
        assert!(v_emoji.exec(&u16s("😀👍🏽🇺🇸"), 0).is_some());
        assert!(v_emoji.exec(&u16s("abc"), 0).is_none());

        let mods = CompiledRegex::compile("^(?i:abc)def$", "").unwrap();
        assert!(mods.exec(&u16s("ABCdef"), 0).is_some());
        assert!(mods.exec(&u16s("ABCDEF"), 0).is_none());

        let dup_named = CompiledRegex::compile(r"(?:(?<k>a)|(?<k>b))\k<k>", "").unwrap();
        assert_eq!(
            dup_named.group_names,
            vec![("k".to_string(), 0), ("k".to_string(), 1)]
        );
        let md = dup_named.exec(&u16s("bb"), 0).unwrap();
        assert_eq!(md.captures, vec![None, Some((0, 1))]);

        let lb_order = CompiledRegex::compile(r"(?<=(a)(b))c", "").unwrap();
        let mlb = lb_order.exec(&u16s("abc"), 0).unwrap();
        assert_eq!(mlb.captures, vec![Some((0, 1)), Some((1, 2))]);

        let lb_ref = CompiledRegex::compile(r"(?<=\1(a))b", "").unwrap();
        let mlbr = lb_ref.exec(&u16s("aab"), 0).unwrap();
        assert_eq!((mlbr.start, mlbr.end), (2, 3));
        assert_eq!(mlbr.captures, vec![Some((1, 2))]);

        let iu_word = CompiledRegex::compile(r"^\w+$", "iu").unwrap();
        assert!(iu_word.exec(&u16s("s\u{017f}k\u{212a}"), 0).is_some());
        let iu_not_word = CompiledRegex::compile(r"\W", "iu").unwrap();
        assert!(iu_not_word.exec(&u16s("s\u{017f}k\u{212a}"), 0).is_none());

        let cross_case = CompiledRegex::compile("^[W-c]+$", "i").unwrap();
        assert!(cross_case.exec(&u16s("wXYZ[bC"), 0).is_some());
        assert!(cross_case.exec(&u16s("d"), 0).is_none());
    }
}
