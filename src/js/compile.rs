use crate::js::bytecode::{
    CHUNK_ARROW, CHUNK_ASYNC, CHUNK_CAPTURES_ENV, CHUNK_CLASS_CTOR, CHUNK_DERIVED_CTOR,
    CHUNK_GENERATOR, CHUNK_HAS_WITH, CHUNK_METHOD, CHUNK_STRICT, CHUNK_USES_ARGUMENTS, Chunk,
    ChunkExtras, DecodedOp, Op, RegexConst, ScriptSource, SharedStr, TemplateConst, ThinSlice,
    TryEntry,
};
use crate::js::val::{
    Atom, AtomTable, ATOM_ARGUMENTS, ATOM_DEFAULT, ATOM_DONE, ATOM_EMPTY, ATOM_LENGTH, ATOM_VALUE,
};
use num_bigint::BigInt;
use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_parser::{ParseOptions, Parser};
use oxc_semantic::SemanticBuilder;
use oxc_span::{GetSpan, SourceType, Span};
use oxc_str::JSStr;
use oxc_syntax::operator::{
    AssignmentOperator, BinaryOperator, LogicalOperator, UnaryOperator, UpdateOperator,
};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FnCompileKind {
    Normal,
    Async,
    Generator,
    AsyncGenerator,
}

static NEXT_PRIVATE_ID: AtomicU32 = AtomicU32::new(1);

fn alloc_private_id() -> u32 {
    NEXT_PRIVATE_ID.fetch_add(1, Ordering::Relaxed)
}

fn js_str_to_utf16(s: JSStr<'_>) -> Arc<[u16]> {
    let v: Vec<u16> = s.encode_utf16().collect();
    Arc::from(v)
}

fn js_str_to_shared(s: JSStr<'_>) -> SharedStr {
    if let Some(utf8) = s.as_str() {
        SharedStr::from_str(utf8)
    } else {
        let v: Vec<u16> = s.encode_utf16().collect();
        SharedStr::from_utf16(&v)
    }
}

fn str_to_utf16(s: &str) -> Arc<[u16]> {
    let v: Vec<u16> = s.encode_utf16().collect();
    Arc::from(v)
}

fn intern_js_str(atoms: &mut AtomTable, s: JSStr<'_>) -> Atom {
    let v: Vec<u16> = s.encode_utf16().collect();
    atoms.intern_utf16(&v)
}

fn normalize_raw_template(raw: &str) -> Arc<[u16]> {
    if !raw.as_bytes().contains(&b'\r') {
        return str_to_utf16(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    str_to_utf16(&out)
}

struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    fn new(src: &str) -> Self {
        let mut starts = Vec::with_capacity(64);
        starts.push(0);
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                starts.push((i + 1) as u32);
            }
        }
        Self { starts }
    }

    fn line_of(&self, offset: u32) -> u32 {
        self.starts.partition_point(|&s| s <= offset).max(1) as u32
    }
}

fn has_block_lexicals(stmts: &[Statement<'_>]) -> bool {
    stmts.iter().any(|s| match s {
        Statement::VariableDeclaration(d) => !d.declare && !d.kind.is_var(),
        Statement::FunctionDeclaration(f) => !f.is_typescript_syntax(),
        Statement::ClassDeclaration(c) => !c.declare,
        Statement::ExportDeclaration(_) => true,
        _ => false,
    })
}

fn node_ptr<T>(n: &T) -> usize {
    (n as *const T) as usize
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct FuncId(u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct ScopeId(u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum BindingKey {
    Ident(Atom),
    Synthetic(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BindingKind {
    Var,
    Param,
    Let,
    Const,
    ClassOuter,
    ClassInner,
    FnDecl,
    BlockFnDecl,
    FnExprName,
    CatchParam,
    Arguments,
    Synthetic,
}

impl BindingKind {
    fn is_lexical_tdz(self) -> bool {
        matches!(self, Self::Let | Self::Const | Self::ClassOuter | Self::ClassInner)
    }

    fn is_immutable(self) -> bool {
        matches!(self, Self::Const | Self::ClassInner)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BindingStorage {
    Unassigned,
    Local(u16),
    Env(u16),
    Global,
    WithOrGlobal,
}

#[derive(Clone, Debug)]
struct BindingInfo {
    key: BindingKey,
    kind: BindingKind,
    storage: BindingStorage,
    captured: bool,
    simple_param_idx: Option<u16>,
}

const SCOPE_FUNC_ROOT: u8 = 1 << 0;
const SCOPE_GLOBAL_SCRIPT_ROOT: u8 = 1 << 1;
const SCOPE_SLOPPY_EVAL_ROOT: u8 = 1 << 2;
const SCOPE_WITH: u8 = 1 << 3;

struct ScopeInfo {
    parent: Option<ScopeId>,
    owner_func: FuncId,
    with_obj_syn: Option<u32>,
    bindings: Vec<BindingInfo>,
    by_key: Option<Box<HashMap<BindingKey, u32>>>,
    env_size: u16,
    flags: u8,
}

impl ScopeInfo {
    #[inline]
    fn is_func_root(&self) -> bool {
        (self.flags & SCOPE_FUNC_ROOT) != 0
    }

    #[inline]
    fn is_global_script_root(&self) -> bool {
        (self.flags & SCOPE_GLOBAL_SCRIPT_ROOT) != 0
    }

    #[inline]
    fn is_sloppy_eval_root(&self) -> bool {
        (self.flags & SCOPE_SLOPPY_EVAL_ROOT) != 0
    }

    #[inline]
    fn is_with(&self) -> bool {
        (self.flags & SCOPE_WITH) != 0
    }

    #[inline]
    fn find_binding(&self, key: BindingKey) -> Option<usize> {
        if let Some(map) = &self.by_key {
            map.get(&key).map(|&idx| idx as usize)
        } else {
            self.bindings.iter().position(|b| b.key == key)
        }
    }

    fn insert_binding(&mut self, info: BindingInfo) -> usize {
        let idx = self.bindings.len();
        let key = info.key;
        self.bindings.push(info);
        if let Some(map) = &mut self.by_key {
            map.insert(key, idx as u32);
        } else if self.bindings.len() > 16 {
            let mut map = HashMap::with_capacity(self.bindings.len() * 2);
            for (i, b) in self.bindings.iter().enumerate() {
                map.insert(b.key, i as u32);
            }
            self.by_key = Some(Box::new(map));
        }
        idx
    }
}

const FN_STRICT: u16 = 1 << 0;
const FN_ARROW: u16 = 1 << 1;
const FN_ASYNC: u16 = 1 << 2;
const FN_GENERATOR: u16 = 1 << 3;
const FN_CLASS_CTOR: u16 = 1 << 4;
const FN_DERIVED_CTOR: u16 = 1 << 5;
const FN_METHOD: u16 = 1 << 6;
const FN_CAN_BIND_ARGUMENTS: u16 = 1 << 7;
const FN_USES_ARGUMENTS: u16 = 1 << 8;
const FN_HAS_REST_PARAM: u16 = 1 << 9;
const FN_HAS_DIRECT_EVAL: u16 = 1 << 10;
const FN_HAS_WITH: u16 = 1 << 11;
const FN_USE_WITH_OR_GLOBAL: u16 = 1 << 12;
const FN_CAPTURES_OUTER: u16 = 1 << 13;

struct FuncInfo {
    parent_func: Option<FuncId>,
    wrapper_scope: Option<ScopeId>,
    root_scope: ScopeId,
    flags: u16,
    param_count: u16,
    length: u16,
    base_local_count: u16,
    args_local_slot: Option<u16>,
    base_init_inst: Option<(ScopeId, u32)>,
    derived_init_inst: Option<(ScopeId, u32)>,
}

impl FuncInfo {
    #[inline]
    fn get_flag(&self, bit: u16) -> bool {
        (self.flags & bit) != 0
    }

    #[inline]
    fn set_flag(&mut self, bit: u16, val: bool) {
        if val {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    #[inline]
    fn strict(&self) -> bool {
        self.get_flag(FN_STRICT)
    }

    #[inline]
    fn is_arrow(&self) -> bool {
        self.get_flag(FN_ARROW)
    }

    #[inline]
    fn is_async(&self) -> bool {
        self.get_flag(FN_ASYNC)
    }

    #[inline]
    fn is_generator(&self) -> bool {
        self.get_flag(FN_GENERATOR)
    }

    #[inline]
    fn is_class_ctor(&self) -> bool {
        self.get_flag(FN_CLASS_CTOR)
    }

    #[inline]
    fn is_derived_ctor(&self) -> bool {
        self.get_flag(FN_DERIVED_CTOR)
    }

    #[inline]
    fn is_method(&self) -> bool {
        self.get_flag(FN_METHOD)
    }

    #[inline]
    fn can_bind_arguments(&self) -> bool {
        self.get_flag(FN_CAN_BIND_ARGUMENTS)
    }

    #[inline]
    fn uses_arguments(&self) -> bool {
        self.get_flag(FN_USES_ARGUMENTS)
    }

    #[inline]
    fn has_rest_param(&self) -> bool {
        self.get_flag(FN_HAS_REST_PARAM)
    }

    #[inline]
    fn has_direct_eval(&self) -> bool {
        self.get_flag(FN_HAS_DIRECT_EVAL)
    }

    #[inline]
    fn has_with(&self) -> bool {
        self.get_flag(FN_HAS_WITH)
    }

    #[inline]
    fn use_with_or_global(&self) -> bool {
        self.get_flag(FN_USE_WITH_OR_GLOBAL)
    }

    #[inline]
    fn captures_outer(&self) -> bool {
        self.get_flag(FN_CAPTURES_OUTER)
    }

    #[inline]
    fn set_uses_arguments(&mut self, v: bool) {
        self.set_flag(FN_USES_ARGUMENTS, v);
    }

    #[inline]
    fn set_has_direct_eval(&mut self, v: bool) {
        self.set_flag(FN_HAS_DIRECT_EVAL, v);
    }

    #[inline]
    fn set_has_with(&mut self, v: bool) {
        self.set_flag(FN_HAS_WITH, v);
    }

    #[inline]
    fn set_use_with_or_global(&mut self, v: bool) {
        self.set_flag(FN_USE_WITH_OR_GLOBAL, v);
    }

    #[inline]
    fn set_captures_outer(&mut self, v: bool) {
        self.set_flag(FN_CAPTURES_OUTER, v);
    }
}

struct ReferenceRecord {
    from_func: FuncId,
    from_scope: ScopeId,
    key: BindingKey,
}

struct ClassPlan {
    class_scope: ScopeId,
    private_ids: HashMap<Atom, u32>,
    accessor_backing_ids: HashMap<usize, u32>,
    computed_field_keys: HashMap<usize, u32>,
    init_inst: Option<(u32, FuncId)>,
    default_ctor_func: Option<FuncId>,
    static_inits: HashMap<usize, FuncId>,
}

struct ScopeTree {
    scopes: Vec<ScopeInfo>,
    funcs: Vec<FuncInfo>,
    node_scopes: HashMap<usize, ScopeId>,
    node_funcs: HashMap<usize, FuncId>,
    classes: HashMap<usize, ClassPlan>,
    annex_b_hoisted: HashSet<(FuncId, Atom)>,
    references: Vec<ReferenceRecord>,
    next_synthetic_id: u32,
    early_error: Option<String>,
}

impl ScopeTree {
    fn new() -> Self {
        Self {
            scopes: Vec::new(),
            funcs: Vec::new(),
            node_scopes: HashMap::new(),
            node_funcs: HashMap::new(),
            classes: HashMap::new(),
            annex_b_hoisted: HashSet::new(),
            references: Vec::new(),
            next_synthetic_id: 1,
            early_error: None,
        }
    }

    fn set_error(&mut self, msg: impl Into<String>) {
        if self.early_error.is_none() {
            self.early_error = Some(msg.into());
        }
    }

    fn alloc_synthetic(&mut self) -> u32 {
        let id = self.next_synthetic_id;
        self.next_synthetic_id += 1;
        id
    }

    fn release_scope(&mut self, sid: ScopeId) {
        let sc = &mut self.scopes[sid.0 as usize];
        sc.bindings = Vec::new();
        sc.by_key = None;
    }

    fn new_scope(
        &mut self,
        parent: Option<ScopeId>,
        owner_func: FuncId,
        is_func_root: bool,
        is_global_script_root: bool,
        is_sloppy_eval_root: bool,
        is_with: bool,
    ) -> ScopeId {
        let id = ScopeId(self.scopes.len() as u32);
        let mut flags = 0u8;
        if is_func_root {
            flags |= SCOPE_FUNC_ROOT;
        }
        if is_global_script_root {
            flags |= SCOPE_GLOBAL_SCRIPT_ROOT;
        }
        if is_sloppy_eval_root {
            flags |= SCOPE_SLOPPY_EVAL_ROOT;
        }
        if is_with {
            flags |= SCOPE_WITH;
        }
        self.scopes.push(ScopeInfo {
            parent,
            owner_func,
            with_obj_syn: None,
            bindings: Vec::new(),
            by_key: None,
            env_size: 0,
            flags,
        });
        id
    }

    fn add_binding(
        &mut self,
        scope_id: ScopeId,
        key: BindingKey,
        kind: BindingKind,
        simple_param_idx: Option<u16>,
    ) {
        let scope = &mut self.scopes[scope_id.0 as usize];
        if let Some(existing_idx) = scope.find_binding(key) {
            let existing = &mut scope.bindings[existing_idx];
            match (existing.kind, kind) {
                (BindingKind::Param, BindingKind::Param) => {
                    existing.simple_param_idx = simple_param_idx;
                    return;
                }
                (BindingKind::Param, BindingKind::Var) => {
                    return;
                }
                (BindingKind::Param, BindingKind::FnDecl) => {
                    existing.simple_param_idx = None;
                    return;
                }
                (BindingKind::Var, BindingKind::Var)
                | (BindingKind::Var, BindingKind::FnDecl)
                | (BindingKind::FnDecl, BindingKind::Var)
                | (BindingKind::FnDecl, BindingKind::FnDecl)
                | (BindingKind::BlockFnDecl, BindingKind::BlockFnDecl) => {
                    if kind == BindingKind::FnDecl {
                        existing.kind = BindingKind::FnDecl;
                    }
                    return;
                }
                _ => {
                    self.set_error("SyntaxError: Identifier has already been declared");
                    return;
                }
            }
        }
        scope.insert_binding(BindingInfo {
            key,
            kind,
            storage: BindingStorage::Unassigned,
            captured: false,
            simple_param_idx,
        });
    }

    fn has_lexical_between(&self, from_scope: ScopeId, root_scope: ScopeId, atom: Atom) -> bool {
        let key = BindingKey::Ident(atom);
        let mut cur = Some(from_scope);
        while let Some(sid) = cur {
            let sc = &self.scopes[sid.0 as usize];
            if let Some(bidx) = sc.find_binding(key) {
                let bkind = sc.bindings[bidx].kind;
                if sid == root_scope {
                    if matches!(
                        bkind,
                        BindingKind::Let
                            | BindingKind::Const
                            | BindingKind::ClassOuter
                            | BindingKind::Param
                    ) {
                        return true;
                    }
                } else if bkind != BindingKind::BlockFnDecl {
                    return true;
                }
            }
            if sid == root_scope {
                break;
            }
            cur = sc.parent;
        }
        false
    }

    fn check_var_vs_lexical_conflict(&mut self, from_scope: ScopeId, root_scope: ScopeId, atom: Atom) {
        let key = BindingKey::Ident(atom);
        let mut cur = Some(from_scope);
        while let Some(sid) = cur {
            let sc = &self.scopes[sid.0 as usize];
            if let Some(bidx) = sc.find_binding(key) {
                let bkind = sc.bindings[bidx].kind;
                if matches!(
                    bkind,
                    BindingKind::Let
                        | BindingKind::Const
                        | BindingKind::ClassOuter
                        | BindingKind::CatchParam
                ) {
                    self.set_error("SyntaxError: Identifier has already been declared");
                    return;
                }
                if bkind == BindingKind::BlockFnDecl && sid != root_scope {
                    self.set_error("SyntaxError: Identifier has already been declared");
                    return;
                }
            }
            if sid == root_scope {
                break;
            }
            cur = sc.parent;
        }
    }

    fn record_ref(&mut self, from_func: FuncId, from_scope: ScopeId, key: BindingKey) {
        if key != BindingKey::Ident(ATOM_ARGUMENTS) {
            let mut cur = Some(from_scope);
            let mut saw_with = false;
            while let Some(sid) = cur {
                let sc = &self.scopes[sid.0 as usize];
                if sc.with_obj_syn.is_some() {
                    saw_with = true;
                    break;
                }
                if sc.owner_func != from_func {
                    break;
                }
                if sc.find_binding(key).is_some() {
                    return;
                }
                cur = sc.parent;
            }
            if !saw_with && cur.is_none() {
                return;
            }
        }
        self.references.push(ReferenceRecord {
            from_func,
            from_scope,
            key,
        });
    }

    fn finalize(&mut self, in_direct_eval: bool) {
        if in_direct_eval && !self.funcs.is_empty() {
            self.funcs[0].set_use_with_or_global(true);
        }
        for i in 0..self.funcs.len() {
            if self.funcs[i].has_direct_eval() || self.funcs[i].has_with() {
                self.funcs[i].set_use_with_or_global(true);
            }
            if let Some(pf) = self.funcs[i].parent_func {
                if self.funcs[pf.0 as usize].use_with_or_global() {
                    self.funcs[i].set_use_with_or_global(true);
                }
            }
        }
        for i in 0..self.scopes.len() {
            if self.scopes[i].is_with() {
                let owner = self.scopes[i].owner_func;
                self.funcs[owner.0 as usize].set_has_with(true);
            }
        }
        for i in 0..self.funcs.len() {
            if self.funcs[i].use_with_or_global() {
                self.funcs[i].set_has_with(true);
            }
        }

        let refs = std::mem::take(&mut self.references);
        let mut extra_with_refs: Vec<ReferenceRecord> = Vec::new();
        for r in &refs {
            let mut cur = Some(r.from_scope);
            let mut crossed_withs: Vec<(ScopeId, u32)> = Vec::new();
            while let Some(sid) = cur {
                if let Some(wsyn) = self.scopes[sid.0 as usize].with_obj_syn {
                    crossed_withs.push((sid, wsyn));
                }
                let found_idx = self.scopes[sid.0 as usize].find_binding(r.key);
                if let Some(bidx) = found_idx {
                    let owner = self.scopes[sid.0 as usize].owner_func;
                    let is_global = self.scopes[sid.0 as usize].is_global_script_root();
                    let is_sloppy_eval_var = self.scopes[sid.0 as usize].is_sloppy_eval_root()
                        && matches!(
                            self.scopes[sid.0 as usize].bindings[bidx].kind,
                            BindingKind::Var | BindingKind::FnDecl
                        );
                    if owner != r.from_func && !is_global && !is_sloppy_eval_var {
                        self.scopes[sid.0 as usize].bindings[bidx].captured = true;
                        let mut cur_f = Some(r.from_func);
                        while let Some(cf) = cur_f {
                            if cf == owner {
                                break;
                            }
                            self.funcs[cf.0 as usize].set_captures_outer(true);
                            cur_f = self.funcs[cf.0 as usize].parent_func;
                        }
                    }
                    if matches!(r.key, BindingKey::Ident(_)) && !is_global && !is_sloppy_eval_var {
                        for &(_wsid, wsyn) in &crossed_withs {
                            extra_with_refs.push(ReferenceRecord {
                                from_func: r.from_func,
                                from_scope: r.from_scope,
                                key: BindingKey::Synthetic(wsyn),
                            });
                        }
                    }
                    break;
                }
                if r.key == BindingKey::Ident(ATOM_ARGUMENTS)
                    && self.scopes[sid.0 as usize].is_func_root()
                {
                    let owner = self.scopes[sid.0 as usize].owner_func;
                    if self.funcs[owner.0 as usize].can_bind_arguments() {
                        self.funcs[owner.0 as usize].set_uses_arguments(true);
                        let sc = &mut self.scopes[sid.0 as usize];
                        let bidx = if let Some(existing) = sc.find_binding(r.key) {
                            existing
                        } else {
                            sc.insert_binding(BindingInfo {
                                key: r.key,
                                kind: BindingKind::Arguments,
                                storage: BindingStorage::Unassigned,
                                captured: false,
                                simple_param_idx: None,
                            })
                        };
                        if owner != r.from_func {
                            sc.bindings[bidx].captured = true;
                            let mut cur_f = Some(r.from_func);
                            while let Some(cf) = cur_f {
                                if cf == owner {
                                    break;
                                }
                                self.funcs[cf.0 as usize].set_captures_outer(true);
                                cur_f = self.funcs[cf.0 as usize].parent_func;
                            }
                        }
                        break;
                    }
                }
                cur = self.scopes[sid.0 as usize].parent;
            }
        }
        drop(refs);
        for r in &extra_with_refs {
            let mut cur = Some(r.from_scope);
            while let Some(sid) = cur {
                if let Some(bidx) = self.scopes[sid.0 as usize].find_binding(r.key) {
                    let owner = self.scopes[sid.0 as usize].owner_func;
                    if owner != r.from_func {
                        self.scopes[sid.0 as usize].bindings[bidx].captured = true;
                        let mut cur_f = Some(r.from_func);
                        while let Some(cf) = cur_f {
                            if cf == owner {
                                break;
                            }
                            self.funcs[cf.0 as usize].set_captures_outer(true);
                            cur_f = self.funcs[cf.0 as usize].parent_func;
                        }
                    }
                    break;
                }
                cur = self.scopes[sid.0 as usize].parent;
            }
        }
        drop(extra_with_refs);

        for fid in 0..self.funcs.len() {
            if self.funcs[fid].has_direct_eval()
                || self.funcs[fid].has_with()
                || self.funcs[fid].use_with_or_global()
            {
                let mut cur_f = Some(FuncId(fid as u32));
                while let Some(cf) = cur_f {
                    self.funcs[cf.0 as usize].set_captures_outer(true);
                    cur_f = self.funcs[cf.0 as usize].parent_func;
                }
            }
            if self.funcs[fid].has_direct_eval() && self.funcs[fid].can_bind_arguments() {
                self.funcs[fid].set_uses_arguments(true);
                let root_sid = self.funcs[fid].root_scope;
                let key = BindingKey::Ident(ATOM_ARGUMENTS);
                if self.scopes[root_sid.0 as usize].find_binding(key).is_none() {
                    self.add_binding(root_sid, key, BindingKind::Arguments, None);
                }
            }
            if self.funcs[fid].has_rest_param() {
                self.funcs[fid].set_uses_arguments(true);
            }
        }

        let mut func_scopes: Vec<Vec<ScopeId>> = vec![Vec::new(); self.funcs.len()];
        for (sid_idx, sc) in self.scopes.iter().enumerate() {
            func_scopes[sc.owner_func.0 as usize].push(ScopeId(sid_idx as u32));
        }

        for fid in 0..self.funcs.len() {
            let param_count = self.funcs[fid].param_count;
            let uses_args = self.funcs[fid].uses_arguments();
            let args_slot = if uses_args { Some(param_count) } else { None };
            self.funcs[fid].args_local_slot = args_slot;
            let mut next_local = param_count + u16::from(uses_args);

            for &sid in &func_scopes[fid] {
                let sc = &mut self.scopes[sid.0 as usize];
                let is_global_root = sc.is_global_script_root();
                let is_sloppy_eval = sc.is_sloppy_eval_root();
                let mut env_size: u16 = 0;

                for b in &mut sc.bindings {
                    if is_global_root && matches!(b.key, BindingKey::Ident(_)) {
                        b.storage = BindingStorage::Global;
                    } else if is_sloppy_eval
                        && matches!(b.key, BindingKey::Ident(_))
                        && matches!(b.kind, BindingKind::Var | BindingKind::FnDecl)
                    {
                        b.storage = BindingStorage::WithOrGlobal;
                    } else if b.captured {
                        let slot = env_size;
                        env_size = env_size.saturating_add(1);
                        b.storage = BindingStorage::Env(slot);
                    } else if b.kind == BindingKind::Arguments {
                        if let Some(aslot) = args_slot {
                            b.storage = BindingStorage::Local(aslot);
                        } else {
                            let slot = next_local;
                            next_local = next_local.saturating_add(1);
                            b.storage = BindingStorage::Local(slot);
                        }
                    } else if let Some(pidx) = b.simple_param_idx {
                        b.storage = BindingStorage::Local(pidx);
                    } else {
                        let slot = next_local;
                        next_local = next_local.saturating_add(1);
                        b.storage = BindingStorage::Local(slot);
                    }
                }
                sc.env_size = env_size;
            }
            self.funcs[fid].base_local_count = next_local;
        }
        self.references = Vec::new();
    }
}

struct Analyzer<'a, 'b> {
    tree: ScopeTree,
    atoms: &'b mut AtomTable,
    private_stack: Vec<HashSet<Atom>>,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a, 'b> Analyzer<'a, 'b> {
    fn new(atoms: &'b mut AtomTable) -> Self {
        Self {
            tree: ScopeTree::new(),
            atoms,
            private_stack: Vec::new(),
            _marker: std::marker::PhantomData,
        }
    }

    fn intern_ident(&mut self, s: &str) -> Atom {
        self.atoms.intern_str(s)
    }

    fn check_strict_binding_name(&mut self, strict: bool, name: &str) {
        if strict && (name == "eval" || name == "arguments") {
            self.tree
                .set_error("SyntaxError: Unexpected eval or arguments in strict mode");
        }
    }

    fn compute_fn_length(params: &FormalParameters<'a>) -> u16 {
        let mut len: u16 = 0;
        for p in &params.items {
            if p.initializer.is_some() || matches!(p.pattern, BindingPattern::AssignmentPattern(_))
            {
                break;
            }
            len = len.saturating_add(1);
        }
        len
    }

    fn analyze_top_program(
        &mut self,
        program: &'a Program<'a>,
        inherit_strict: bool,
        is_script: bool,
        in_direct_eval: bool,
    ) -> FuncId {
        let strict = inherit_strict
            || program.source_type.is_strict()
            || program.has_use_strict_directive();
        let fid = FuncId(self.tree.funcs.len() as u32);
        let placeholder_scope = ScopeId(self.tree.scopes.len() as u32);
        let mut flags = 0u16;
        if strict {
            flags |= FN_STRICT;
        }
        if in_direct_eval {
            flags |= FN_USE_WITH_OR_GLOBAL;
        }
        self.tree.funcs.push(FuncInfo {
            parent_func: None,
            wrapper_scope: None,
            root_scope: placeholder_scope,
            flags,
            param_count: 0,
            length: 0,
            base_local_count: 0,
            args_local_slot: None,
            base_init_inst: None,
            derived_init_inst: None,
        });
        let root_scope = self.tree.new_scope(
            None,
            fid,
            true,
            is_script,
            !is_script && !strict,
            false,
        );
        self.tree.funcs[fid.0 as usize].root_scope = root_scope;
        self.tree.node_funcs.insert(node_ptr(program), fid);
        self.tree.node_scopes.insert(node_ptr(program), root_scope);

        self.predeclare_statement_list_lexicals(&program.body, root_scope, strict, true);
        self.walk_statements(&program.body, fid, root_scope);
        fid
    }

    fn analyze_function_node(
        &mut self,
        func: &'a Function<'a>,
        parent_func: Option<FuncId>,
        outer_scope: Option<ScopeId>,
        inherit_strict: bool,
        is_expr_with_self_name: bool,
        is_method: bool,
        is_class_ctor: bool,
        is_derived_ctor: bool,
        base_init_inst: Option<(ScopeId, u32)>,
        derived_init_inst: Option<(ScopeId, u32)>,
    ) -> FuncId {
        let strict = inherit_strict || func.has_use_strict_directive();
        let fid = FuncId(self.tree.funcs.len() as u32);
        let wrapper_scope = if is_expr_with_self_name && func.id.is_some() {
            let wrap_owner = parent_func.unwrap_or(fid);
            let ws = self
                .tree
                .new_scope(outer_scope, wrap_owner, false, false, false, false);
            if let Some(id) = &func.id {
                self.check_strict_binding_name(strict, id.name.as_str());
                let atom = self.intern_ident(id.name.as_str());
                self.tree
                    .add_binding(ws, BindingKey::Ident(atom), BindingKind::FnExprName, None);
            }
            Some(ws)
        } else {
            None
        };
        let root_parent = wrapper_scope.or(outer_scope);
        let root_scope = self
            .tree
            .new_scope(root_parent, fid, true, false, false, false);

        let param_count = func.params.items.len() as u16;
        let length = Self::compute_fn_length(&func.params);
        let has_rest = func.params.rest.is_some();

        let mut flags = FN_CAN_BIND_ARGUMENTS;
        if strict {
            flags |= FN_STRICT;
        }
        if func.r#async {
            flags |= FN_ASYNC;
        }
        if func.generator {
            flags |= FN_GENERATOR;
        }
        if is_class_ctor {
            flags |= FN_CLASS_CTOR;
        }
        if is_derived_ctor {
            flags |= FN_DERIVED_CTOR;
        }
        if is_method {
            flags |= FN_METHOD;
        }
        if has_rest {
            flags |= FN_HAS_REST_PARAM;
        }

        self.tree.funcs.push(FuncInfo {
            parent_func,
            wrapper_scope,
            root_scope,
            flags,
            param_count,
            length,
            base_local_count: 0,
            args_local_slot: None,
            base_init_inst,
            derived_init_inst,
        });
        self.tree.node_funcs.insert(node_ptr(func), fid);
        self.tree.node_scopes.insert(node_ptr(func), root_scope);

        if let Some((init_sc, init_syn)) = base_init_inst {
            let _ = init_sc;
            self.tree
                .record_ref(fid, root_scope, BindingKey::Synthetic(init_syn));
        }

        self.analyze_formal_params(&func.params, fid, root_scope, strict);

        if let Some(body) = &func.body {
            self.predeclare_statement_list_lexicals(&body.statements, root_scope, strict, true);
            self.walk_statements(&body.statements, fid, root_scope);
        }
        fid
    }

    fn analyze_arrow_node(
        &mut self,
        arrow: &'a ArrowFunctionExpression<'a>,
        parent_func: FuncId,
        outer_scope: ScopeId,
        inherit_strict: bool,
    ) -> FuncId {
        let strict = inherit_strict || arrow.has_use_strict_directive();
        let inherited_derived_init = self.tree.funcs[parent_func.0 as usize].derived_init_inst;
        let fid = FuncId(self.tree.funcs.len() as u32);
        let root_scope = self
            .tree
            .new_scope(Some(outer_scope), fid, true, false, false, false);
        let param_count = arrow.params.items.len() as u16;
        let length = Self::compute_fn_length(&arrow.params);
        let has_rest = arrow.params.rest.is_some();

        let mut flags = FN_ARROW;
        if strict {
            flags |= FN_STRICT;
        }
        if arrow.r#async {
            flags |= FN_ASYNC;
        }
        if self.tree.funcs[parent_func.0 as usize].is_derived_ctor() {
            flags |= FN_DERIVED_CTOR;
        }
        if has_rest {
            flags |= FN_HAS_REST_PARAM;
        }

        self.tree.funcs.push(FuncInfo {
            parent_func: Some(parent_func),
            wrapper_scope: None,
            root_scope,
            flags,
            param_count,
            length,
            base_local_count: 0,
            args_local_slot: None,
            base_init_inst: None,
            derived_init_inst: inherited_derived_init,
        });
        self.tree.node_funcs.insert(node_ptr(arrow), fid);
        self.tree.node_scopes.insert(node_ptr(arrow), root_scope);

        self.analyze_formal_params(&arrow.params, fid, root_scope, strict);

        match &arrow.body {
            ArrowFunctionBody::FunctionBody(body) => {
                self.predeclare_statement_list_lexicals(&body.statements, root_scope, strict, true);
                self.walk_statements(&body.statements, fid, root_scope);
            }
            _ => {
                if let Some(expr) = arrow.body.as_expression() {
                    self.walk_expr(expr, fid, root_scope);
                }
            }
        }
        fid
    }

    fn analyze_formal_params(
        &mut self,
        params: &'a FormalParameters<'a>,
        fid: FuncId,
        root_scope: ScopeId,
        strict: bool,
    ) {
        let mut rest_names = HashSet::new();
        if let Some(rest) = &params.rest {
            let mut ids = Vec::new();
            Self::collect_pattern_idents(&rest.rest.argument, &mut ids);
            for id in ids {
                rest_names.insert(self.intern_ident(id.name.as_str()));
            }
        }

        let mut last_idx_for_atom: HashMap<Atom, usize> = HashMap::new();
        let mut counts_for_atom: HashMap<Atom, usize> = HashMap::new();
        let mut has_non_simple = params.rest.is_some();
        for (i, p) in params.items.iter().enumerate() {
            if p.initializer.is_some() || !matches!(p.pattern, BindingPattern::BindingIdentifier(_))
            {
                has_non_simple = true;
            }
            let mut ids = Vec::new();
            Self::collect_pattern_idents(&p.pattern, &mut ids);
            for id in ids {
                let a = self.intern_ident(id.name.as_str());
                last_idx_for_atom.insert(a, i);
                *counts_for_atom.entry(a).or_insert(0) += 1;
            }
        }
        if let Some(rest) = &params.rest {
            let mut ids = Vec::new();
            Self::collect_pattern_idents(&rest.rest.argument, &mut ids);
            for id in ids {
                let a = self.intern_ident(id.name.as_str());
                *counts_for_atom.entry(a).or_insert(0) += 1;
            }
        }
        if strict || has_non_simple {
            if counts_for_atom.values().any(|&c| c > 1) {
                self.tree
                    .set_error("SyntaxError: Duplicate parameter name not allowed in this context");
            }
        }

        for (i, p) in params.items.iter().enumerate() {
            let simple_ident = if p.initializer.is_none() {
                if let BindingPattern::BindingIdentifier(id) = &p.pattern {
                    let a = self.intern_ident(id.name.as_str());
                    if last_idx_for_atom.get(&a) == Some(&i) && !rest_names.contains(&a) {
                        Some((a, i as u16))
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };

            if let Some((atom, idx)) = simple_ident {
                if let BindingPattern::BindingIdentifier(id) = &p.pattern {
                    self.check_strict_binding_name(strict, id.name.as_str());
                }
                self.tree.add_binding(
                    root_scope,
                    BindingKey::Ident(atom),
                    BindingKind::Param,
                    Some(idx),
                );
            } else {
                self.declare_binding_pattern(&p.pattern, fid, root_scope, BindingKind::Param, strict);
                if let Some(init) = &p.initializer {
                    self.walk_expr(init, fid, root_scope);
                }
            }
        }

        if let Some(rest) = &params.rest {
            self.declare_binding_pattern(
                &rest.rest.argument,
                fid,
                root_scope,
                BindingKind::Param,
                strict,
            );
        }
    }

    fn collect_pattern_idents<'p>(
        pat: &'p BindingPattern<'a>,
        out: &mut Vec<&'p BindingIdentifier<'a>>,
    ) {
        match pat {
            BindingPattern::BindingIdentifier(id) => out.push(id),
            BindingPattern::AssignmentPattern(ap) => Self::collect_pattern_idents(&ap.left, out),
            BindingPattern::ArrayPattern(arr) => {
                for el in &arr.elements {
                    if let Some(sub) = el.as_binding_pattern() {
                        Self::collect_pattern_idents(sub, out);
                    }
                }
                if let Some(rest) = &arr.rest {
                    Self::collect_pattern_idents(&rest.argument, out);
                }
            }
            BindingPattern::ObjectPattern(obj) => {
                for prop in &obj.properties {
                    Self::collect_pattern_idents(&prop.value, out);
                }
                if let Some(rest) = &obj.rest {
                    Self::collect_pattern_idents(&rest.argument, out);
                }
            }
        }
    }

    fn declare_binding_pattern(
        &mut self,
        pat: &'a BindingPattern<'a>,
        fid: FuncId,
        target_scope: ScopeId,
        kind: BindingKind,
        strict: bool,
    ) {
        let mut idents = Vec::new();
        Self::collect_pattern_idents(pat, &mut idents);
        let root_scope = self.tree.funcs[fid.0 as usize].root_scope;
        for id in idents {
            self.check_strict_binding_name(strict, id.name.as_str());
            let atom = self.intern_ident(id.name.as_str());
            if kind == BindingKind::Var {
                self.tree
                    .check_var_vs_lexical_conflict(target_scope, root_scope, atom);
                self.tree
                    .add_binding(root_scope, BindingKey::Ident(atom), BindingKind::Var, None);
            } else {
                self.tree
                    .add_binding(target_scope, BindingKey::Ident(atom), kind, None);
            }
        }
        self.walk_pattern_expressions(pat, fid, target_scope);
    }

    fn walk_pattern_expressions(
        &mut self,
        pat: &'a BindingPattern<'a>,
        fid: FuncId,
        scope: ScopeId,
    ) {
        match pat {
            BindingPattern::BindingIdentifier(_) => {}
            BindingPattern::AssignmentPattern(ap) => {
                self.walk_pattern_expressions(&ap.left, fid, scope);
                self.walk_expr(&ap.right, fid, scope);
            }
            BindingPattern::ArrayPattern(arr) => {
                for el in &arr.elements {
                    if let Some(sub) = el.as_binding_pattern() {
                        self.walk_pattern_expressions(sub, fid, scope);
                    }
                }
                if let Some(rest) = &arr.rest {
                    self.walk_pattern_expressions(&rest.argument, fid, scope);
                }
            }
            BindingPattern::ObjectPattern(obj) => {
                for prop in &obj.properties {
                    if let Some(kexpr) = prop.key.as_expression() {
                        self.walk_expr(kexpr, fid, scope);
                    }
                    self.walk_pattern_expressions(&prop.value, fid, scope);
                }
                if let Some(rest) = &obj.rest {
                    self.walk_pattern_expressions(&rest.argument, fid, scope);
                }
            }
        }
    }

    fn predeclare_statement_list_lexicals(
        &mut self,
        stmts: &'a [Statement<'a>],
        scope: ScopeId,
        strict: bool,
        is_root: bool,
    ) {
        for stmt in stmts {
            self.predeclare_single_stmt_lexical(stmt, scope, strict, is_root);
        }
    }

    fn predeclare_single_stmt_lexical(
        &mut self,
        stmt: &'a Statement<'a>,
        scope: ScopeId,
        strict: bool,
        is_root: bool,
    ) {
        match stmt {
            Statement::VariableDeclaration(decl) => {
                if decl.declare || decl.kind.is_var() {
                    return;
                }
                let bkind = if decl.kind.is_const() {
                    BindingKind::Const
                } else {
                    BindingKind::Let
                };
                for d in &decl.declarations {
                    let mut ids = Vec::new();
                    Self::collect_pattern_idents(&d.id, &mut ids);
                    for id in ids {
                        self.check_strict_binding_name(strict, id.name.as_str());
                        let atom = self.intern_ident(id.name.as_str());
                        self.tree
                            .add_binding(scope, BindingKey::Ident(atom), bkind, None);
                    }
                }
            }
            Statement::FunctionDeclaration(func) => {
                if func.is_typescript_syntax() {
                    return;
                }
                if let Some(id) = &func.id {
                    self.check_strict_binding_name(strict, id.name.as_str());
                    let atom = self.intern_ident(id.name.as_str());
                    let bkind = if is_root {
                        BindingKind::FnDecl
                    } else {
                        BindingKind::BlockFnDecl
                    };
                    self.tree
                        .add_binding(scope, BindingKey::Ident(atom), bkind, None);
                    if !is_root && !strict {
                        let owner_func = self.tree.scopes[scope.0 as usize].owner_func;
                        let root_scope = self.tree.funcs[owner_func.0 as usize].root_scope;
                        if !self.tree.has_lexical_between(scope, root_scope, atom) {
                            self.tree.add_binding(
                                root_scope,
                                BindingKey::Ident(atom),
                                BindingKind::Var,
                                None,
                            );
                            self.tree.annex_b_hoisted.insert((owner_func, atom));
                        }
                    }
                }
            }
            Statement::ClassDeclaration(cls) => {
                if cls.declare {
                    return;
                }
                if let Some(id) = &cls.id {
                    self.check_strict_binding_name(strict, id.name.as_str());
                    let atom = self.intern_ident(id.name.as_str());
                    self.tree
                        .add_binding(scope, BindingKey::Ident(atom), BindingKind::ClassOuter, None);
                }
            }
            Statement::ExportDeclaration(exp) => match &exp.declaration {
                Declaration::VariableDeclaration(decl) if !decl.declare && !decl.kind.is_var() => {
                    let bkind = if decl.kind.is_const() {
                        BindingKind::Const
                    } else {
                        BindingKind::Let
                    };
                    for d in &decl.declarations {
                        let mut ids = Vec::new();
                        Self::collect_pattern_idents(&d.id, &mut ids);
                        for id in ids {
                            self.check_strict_binding_name(strict, id.name.as_str());
                            let atom = self.intern_ident(id.name.as_str());
                            self.tree
                                .add_binding(scope, BindingKey::Ident(atom), bkind, None);
                        }
                    }
                }
                Declaration::FunctionDeclaration(func) if !func.is_typescript_syntax() => {
                    if let Some(id) = &func.id {
                        let atom = self.intern_ident(id.name.as_str());
                        self.tree
                            .add_binding(scope, BindingKey::Ident(atom), BindingKind::FnDecl, None);
                    }
                }
                Declaration::ClassDeclaration(cls) if !cls.declare => {
                    if let Some(id) = &cls.id {
                        let atom = self.intern_ident(id.name.as_str());
                        self.tree.add_binding(
                            scope,
                            BindingKey::Ident(atom),
                            BindingKind::ClassOuter,
                            None,
                        );
                    }
                }
                _ => {}
            },
            Statement::ExportDefaultDeclaration(exp) => match &exp.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(func)
                    if !func.is_typescript_syntax() =>
                {
                    if let Some(id) = &func.id {
                        let atom = self.intern_ident(id.name.as_str());
                        self.tree
                            .add_binding(scope, BindingKey::Ident(atom), BindingKind::FnDecl, None);
                    }
                }
                ExportDefaultDeclarationKind::ClassDeclaration(cls) if !cls.declare => {
                    if let Some(id) = &cls.id {
                        let atom = self.intern_ident(id.name.as_str());
                        self.tree.add_binding(
                            scope,
                            BindingKey::Ident(atom),
                            BindingKind::ClassOuter,
                            None,
                        );
                    }
                }
                _ => {}
            },
            Statement::LabeledStatement(lbl) => {
                if matches!(lbl.body, Statement::FunctionDeclaration(_)) && !strict {
                    self.predeclare_single_stmt_lexical(&lbl.body, scope, strict, is_root);
                }
            }
            _ => {}
        }
    }

    fn walk_statements(&mut self, stmts: &'a [Statement<'a>], fid: FuncId, scope: ScopeId) {
        for stmt in stmts {
            self.walk_stmt(stmt, fid, scope);
        }
    }

    fn walk_stmt(&mut self, stmt: &'a Statement<'a>, fid: FuncId, scope: ScopeId) {
        let strict = self.tree.funcs[fid.0 as usize].strict();
        match stmt {
            Statement::BlockStatement(blk) => {
                if has_block_lexicals(&blk.body) {
                    let bscope = self
                        .tree
                        .new_scope(Some(scope), fid, false, false, false, false);
                    self.tree.node_scopes.insert(node_ptr(blk.as_ref()), bscope);
                    self.predeclare_statement_list_lexicals(&blk.body, bscope, strict, false);
                    self.walk_statements(&blk.body, fid, bscope);
                } else {
                    self.walk_statements(&blk.body, fid, scope);
                }
            }
            Statement::EmptyStatement(_) | Statement::DebuggerStatement(_) => {}
            Statement::ExpressionStatement(es) => {
                self.walk_expr(&es.expression, fid, scope);
            }
            Statement::IfStatement(ifs) => {
                self.walk_expr(&ifs.test, fid, scope);
                self.walk_sub_stmt_maybe_func(&ifs.consequent, fid, scope);
                if let Some(alt) = &ifs.alternate {
                    self.walk_sub_stmt_maybe_func(alt, fid, scope);
                }
            }
            Statement::WhileStatement(ws) => {
                self.walk_expr(&ws.test, fid, scope);
                self.walk_stmt(&ws.body, fid, scope);
            }
            Statement::DoWhileStatement(dws) => {
                self.walk_stmt(&dws.body, fid, scope);
                self.walk_expr(&dws.test, fid, scope);
            }
            Statement::ForStatement(fs) => {
                let fscope = self
                    .tree
                    .new_scope(Some(scope), fid, false, false, false, false);
                self.tree.node_scopes.insert(node_ptr(fs.as_ref()), fscope);
                if let Some(init) = &fs.init {
                    match init {
                        ForStatementInit::VariableDeclaration(decl) => {
                            if !decl.declare {
                                if decl.kind.is_var() {
                                    self.walk_var_decl(decl, fid, fscope);
                                } else {
                                    let bkind = if decl.kind.is_const() {
                                        BindingKind::Const
                                    } else {
                                        BindingKind::Let
                                    };
                                    for d in &decl.declarations {
                                        self.declare_binding_pattern(
                                            &d.id, fid, fscope, bkind, strict,
                                        );
                                        if let Some(init_e) = &d.init {
                                            self.walk_expr(init_e, fid, fscope);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {
                            if let Some(expr) = init.as_expression() {
                                self.walk_expr(expr, fid, fscope);
                            }
                        }
                    }
                }
                if let Some(test) = &fs.test {
                    self.walk_expr(test, fid, fscope);
                }
                if let Some(upd) = &fs.update {
                    self.walk_expr(upd, fid, fscope);
                }
                self.walk_stmt(&fs.body, fid, fscope);
            }
            Statement::ForInStatement(fis) => {
                let fscope = self
                    .tree
                    .new_scope(Some(scope), fid, false, false, false, false);
                self.tree.node_scopes.insert(node_ptr(fis.as_ref()), fscope);
                self.walk_for_left(&fis.left, fid, scope, fscope);
                self.walk_expr(&fis.right, fid, scope);
                self.walk_stmt(&fis.body, fid, fscope);
            }
            Statement::ForOfStatement(fos) => {
                let fscope = self
                    .tree
                    .new_scope(Some(scope), fid, false, false, false, false);
                self.tree.node_scopes.insert(node_ptr(fos.as_ref()), fscope);
                self.walk_for_left(&fos.left, fid, scope, fscope);
                self.walk_expr(&fos.right, fid, scope);
                self.walk_stmt(&fos.body, fid, fscope);
            }
            Statement::ContinueStatement(_) | Statement::BreakStatement(_) => {}
            Statement::ReturnStatement(rs) => {
                if let Some(arg) = &rs.argument {
                    self.walk_expr(arg, fid, scope);
                }
            }
            Statement::WithStatement(ws) => {
                if strict {
                    self.tree
                        .set_error("SyntaxError: Strict mode code may not include a with statement");
                }
                self.walk_expr(&ws.object, fid, scope);
                let wscope = self
                    .tree
                    .new_scope(Some(scope), fid, false, false, false, true);
                let wsyn = self.tree.alloc_synthetic();
                self.tree.scopes[wscope.0 as usize].with_obj_syn = Some(wsyn);
                self.tree.add_binding(
                    wscope,
                    BindingKey::Synthetic(wsyn),
                    BindingKind::Synthetic,
                    None,
                );
                self.tree.node_scopes.insert(node_ptr(ws.as_ref()), wscope);
                self.tree.funcs[fid.0 as usize].set_has_with(true);
                self.walk_stmt(&ws.body, fid, wscope);
            }
            Statement::SwitchStatement(ss) => {
                self.walk_expr(&ss.discriminant, fid, scope);
                let sscope = self
                    .tree
                    .new_scope(Some(scope), fid, false, false, false, false);
                self.tree.node_scopes.insert(node_ptr(ss.as_ref()), sscope);
                for c in &ss.cases {
                    self.predeclare_statement_list_lexicals(&c.consequent, sscope, strict, false);
                }
                for c in &ss.cases {
                    if let Some(t) = &c.test {
                        self.walk_expr(t, fid, sscope);
                    }
                    self.walk_statements(&c.consequent, fid, sscope);
                }
            }
            Statement::LabeledStatement(ls) => {
                self.walk_stmt(&ls.body, fid, scope);
            }
            Statement::ThrowStatement(ts) => {
                self.walk_expr(&ts.argument, fid, scope);
            }
            Statement::TryStatement(ts) => {
                self.walk_block_direct(&ts.block, fid, scope);
                if let Some(handler) = &ts.handler {
                    let cscope = self
                        .tree
                        .new_scope(Some(scope), fid, false, false, false, false);
                    self.tree
                        .node_scopes
                        .insert(node_ptr(handler.as_ref()), cscope);
                    if let Some(param) = &handler.param {
                        self.declare_binding_pattern(
                            &param.pattern,
                            fid,
                            cscope,
                            BindingKind::CatchParam,
                            strict,
                        );
                    }
                    let bscope = self
                        .tree
                        .new_scope(Some(cscope), fid, false, false, false, false);
                    self.tree
                        .node_scopes
                        .insert(node_ptr(handler.body.as_ref()), bscope);
                    self.predeclare_statement_list_lexicals(
                        &handler.body.body,
                        bscope,
                        strict,
                        false,
                    );
                    if let Some(param) = &handler.param {
                        let mut cids = Vec::new();
                        Self::collect_pattern_idents(&param.pattern, &mut cids);
                        for cid in cids {
                            let ca = self.intern_ident(cid.name.as_str());
                            if self.tree.scopes[bscope.0 as usize]
                                .find_binding(BindingKey::Ident(ca))
                                .is_some()
                            {
                                self.tree
                                    .set_error("SyntaxError: Identifier has already been declared");
                            }
                        }
                    }
                    self.walk_statements(&handler.body.body, fid, bscope);
                }
                if let Some(fin) = &ts.finalizer {
                    self.walk_block_direct(fin, fid, scope);
                }
            }
            Statement::VariableDeclaration(decl) => {
                self.walk_var_decl(decl, fid, scope);
            }
            Statement::FunctionDeclaration(func) => {
                if !func.is_typescript_syntax() {
                    self.analyze_function_node(
                        func,
                        Some(fid),
                        Some(scope),
                        strict,
                        false,
                        false,
                        false,
                        false,
                        None,
                        None,
                    );
                }
            }
            Statement::ClassDeclaration(cls) => {
                if !cls.declare {
                    self.analyze_class_node(cls, fid, scope);
                }
            }
            Statement::ExportDeclaration(exp) => match &exp.declaration {
                Declaration::VariableDeclaration(decl) => self.walk_var_decl(decl, fid, scope),
                Declaration::FunctionDeclaration(func) => {
                    if !func.is_typescript_syntax() {
                        self.analyze_function_node(
                            func,
                            Some(fid),
                            Some(scope),
                            strict,
                            false,
                            false,
                            false,
                            false,
                            None,
                            None,
                        );
                    }
                }
                Declaration::ClassDeclaration(cls) => {
                    if !cls.declare {
                        self.analyze_class_node(cls, fid, scope);
                    }
                }
                _ => {}
            },
            Statement::ExportDefaultDeclaration(exp) => match &exp.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(func) => {
                    if !func.is_typescript_syntax() {
                        let self_named = func.id.is_none();
                        self.analyze_function_node(
                            func,
                            Some(fid),
                            Some(scope),
                            strict,
                            self_named,
                            false,
                            false,
                            false,
                            None,
                            None,
                        );
                    }
                }
                ExportDefaultDeclarationKind::ClassDeclaration(cls) => {
                    if !cls.declare {
                        self.analyze_class_node(cls, fid, scope);
                    }
                }
                _ => {
                    if let Some(expr) = exp.declaration.as_expression() {
                        self.walk_expr(expr, fid, scope);
                    }
                }
            },
            _ => {}
        }
    }

    fn walk_sub_stmt_maybe_func(&mut self, stmt: &'a Statement<'a>, fid: FuncId, scope: ScopeId) {
        let strict = self.tree.funcs[fid.0 as usize].strict();
        if let Statement::FunctionDeclaration(_) = stmt {
            if strict {
                self.tree.set_error(
                    "SyntaxError: In strict mode code, functions can only be declared at top level or inside a block",
                );
                return;
            }
            let bscope = self
                .tree
                .new_scope(Some(scope), fid, false, false, false, false);
            self.tree.node_scopes.insert(node_ptr(stmt), bscope);
            self.predeclare_single_stmt_lexical(stmt, bscope, strict, false);
            self.walk_stmt(stmt, fid, bscope);
        } else {
            self.walk_stmt(stmt, fid, scope);
        }
    }

    fn walk_block_direct(&mut self, blk: &'a BlockStatement<'a>, fid: FuncId, scope: ScopeId) {
        if has_block_lexicals(&blk.body) {
            let strict = self.tree.funcs[fid.0 as usize].strict();
            let bscope = self
                .tree
                .new_scope(Some(scope), fid, false, false, false, false);
            self.tree.node_scopes.insert(node_ptr(blk), bscope);
            self.predeclare_statement_list_lexicals(&blk.body, bscope, strict, false);
            self.walk_statements(&blk.body, fid, bscope);
        } else {
            self.walk_statements(&blk.body, fid, scope);
        }
    }

    fn walk_for_left(
        &mut self,
        left: &'a ForStatementLeft<'a>,
        fid: FuncId,
        outer_scope: ScopeId,
        loop_scope: ScopeId,
    ) {
        let strict = self.tree.funcs[fid.0 as usize].strict();
        match left {
            ForStatementLeft::VariableDeclaration(decl) => {
                if decl.kind.is_var() {
                    for d in &decl.declarations {
                        self.declare_binding_pattern(
                            &d.id,
                            fid,
                            outer_scope,
                            BindingKind::Var,
                            strict,
                        );
                        if let Some(init) = &d.init {
                            self.walk_expr(init, fid, outer_scope);
                        }
                    }
                } else {
                    let bkind = if decl.kind.is_const() {
                        BindingKind::Const
                    } else {
                        BindingKind::Let
                    };
                    for d in &decl.declarations {
                        self.declare_binding_pattern(&d.id, fid, loop_scope, bkind, strict);
                        if let Some(init) = &d.init {
                            self.walk_expr(init, fid, loop_scope);
                        }
                    }
                }
            }
            _ => {
                if let Some(target) = left.as_assignment_target() {
                    self.walk_assignment_target(target, fid, loop_scope);
                }
            }
        }
    }

    fn walk_var_decl(&mut self, decl: &'a VariableDeclaration<'a>, fid: FuncId, scope: ScopeId) {
        if decl.declare {
            return;
        }
        let strict = self.tree.funcs[fid.0 as usize].strict();
        if decl.kind.is_var() {
            for d in &decl.declarations {
                self.declare_binding_pattern(&d.id, fid, scope, BindingKind::Var, strict);
                if let Some(init) = &d.init {
                    self.walk_expr(init, fid, scope);
                }
            }
        } else {
            for d in &decl.declarations {
                self.walk_pattern_expressions(&d.id, fid, scope);
                if let Some(init) = &d.init {
                    self.walk_expr(init, fid, scope);
                }
            }
        }
    }

    fn analyze_class_node(&mut self, cls: &'a Class<'a>, fid: FuncId, outer_scope: ScopeId) {
        let class_scope = self
            .tree
            .new_scope(Some(outer_scope), fid, false, false, false, false);
        self.tree.node_scopes.insert(node_ptr(cls), class_scope);

        if let Some(id) = &cls.id {
            self.check_strict_binding_name(true, id.name.as_str());
            let atom = self.intern_ident(id.name.as_str());
            self.tree.add_binding(
                class_scope,
                BindingKey::Ident(atom),
                BindingKind::ClassInner,
                None,
            );
        }

        if let Some(heritage) = &cls.heritage {
            self.walk_expr(&heritage.expression, fid, class_scope);
        }

        let mut private_ids: HashMap<Atom, u32> = HashMap::new();
        let mut private_set: HashSet<Atom> = HashSet::new();
        let mut accessor_backing_ids: HashMap<usize, u32> = HashMap::new();
        for el in &cls.body.body {
            match el {
                ClassElement::MethodDefinition(m) => {
                    if let PropertyKey::PrivateIdentifier(pid) = &m.key {
                        let atom = self.intern_ident(pid.name.as_str());
                        private_ids.entry(atom).or_insert_with(alloc_private_id);
                        private_set.insert(atom);
                    }
                }
                ClassElement::PropertyDefinition(p) => {
                    if !p.declare && !p.r#type.is_abstract() {
                        if let PropertyKey::PrivateIdentifier(pid) = &p.key {
                            let atom = self.intern_ident(pid.name.as_str());
                            private_ids.entry(atom).or_insert_with(alloc_private_id);
                            private_set.insert(atom);
                        }
                    }
                }
                ClassElement::AccessorProperty(ap) => {
                    if !ap.r#type.is_abstract() {
                        accessor_backing_ids.insert(node_ptr(ap.as_ref()), alloc_private_id());
                        if let PropertyKey::PrivateIdentifier(pid) = &ap.key {
                            let atom = self.intern_ident(pid.name.as_str());
                            private_ids.entry(atom).or_insert_with(alloc_private_id);
                            private_set.insert(atom);
                        }
                    }
                }
                _ => {}
            }
        }
        self.private_stack.push(private_set);

        let mut has_inst_init = false;
        let mut computed_field_keys: HashMap<usize, u32> = HashMap::new();
        for el in &cls.body.body {
            match el {
                ClassElement::MethodDefinition(m) => {
                    if m.value.is_typescript_syntax() || m.r#type.is_abstract() {
                        continue;
                    }
                    if let Some(kexpr) = m.key.as_expression() {
                        self.walk_expr(kexpr, fid, class_scope);
                    }
                    if !m.r#static && matches!(m.key, PropertyKey::PrivateIdentifier(_)) {
                        has_inst_init = true;
                    }
                }
                ClassElement::PropertyDefinition(p) => {
                    if p.declare || p.r#type.is_abstract() {
                        continue;
                    }
                    if let Some(kexpr) = p.key.as_expression() {
                        self.walk_expr(kexpr, fid, class_scope);
                        let syn = self.tree.alloc_synthetic();
                        self.tree.add_binding(
                            class_scope,
                            BindingKey::Synthetic(syn),
                            BindingKind::Synthetic,
                            None,
                        );
                        computed_field_keys.insert(node_ptr(p.as_ref()), syn);
                    }
                    if !p.r#static {
                        has_inst_init = true;
                    }
                }
                ClassElement::AccessorProperty(ap) => {
                    if ap.r#type.is_abstract() {
                        continue;
                    }
                    if let Some(kexpr) = ap.key.as_expression() {
                        self.walk_expr(kexpr, fid, class_scope);
                        let syn = self.tree.alloc_synthetic();
                        self.tree.add_binding(
                            class_scope,
                            BindingKey::Synthetic(syn),
                            BindingKind::Synthetic,
                            None,
                        );
                        computed_field_keys.insert(node_ptr(ap.as_ref()), syn);
                    }
                    if !ap.r#static {
                        has_inst_init = true;
                    }
                }
                _ => {}
            }
        }

        let init_inst = if has_inst_init {
            let syn = self.tree.alloc_synthetic();
            self.tree.add_binding(
                class_scope,
                BindingKey::Synthetic(syn),
                BindingKind::Synthetic,
                None,
            );
            let init_fid = FuncId(self.tree.funcs.len() as u32);
            let init_root =
                self.tree
                    .new_scope(Some(class_scope), init_fid, true, false, false, false);
            self.tree.funcs.push(FuncInfo {
                parent_func: Some(fid),
                wrapper_scope: None,
                root_scope: init_root,
                flags: FN_STRICT | FN_METHOD,
                param_count: 0,
                length: 0,
                base_local_count: 0,
                args_local_slot: None,
                base_init_inst: None,
                derived_init_inst: None,
            });
            for el in &cls.body.body {
                match el {
                    ClassElement::MethodDefinition(m)
                        if !m.r#static
                            && !m.value.is_typescript_syntax()
                            && !m.r#type.is_abstract()
                            && matches!(m.key, PropertyKey::PrivateIdentifier(_)) =>
                    {
                        self.analyze_function_node(
                            &m.value,
                            Some(init_fid),
                            Some(init_root),
                            true,
                            false,
                            true,
                            false,
                            false,
                            None,
                            None,
                        );
                    }
                    ClassElement::PropertyDefinition(p)
                        if !p.r#static && !p.declare && !p.r#type.is_abstract() =>
                    {
                        if let Some(&ckey_syn) = computed_field_keys.get(&node_ptr(p.as_ref())) {
                            self.tree
                                .record_ref(init_fid, init_root, BindingKey::Synthetic(ckey_syn));
                        }
                        if let Some(val) = &p.value {
                            self.walk_expr(val, init_fid, init_root);
                        }
                    }
                    ClassElement::AccessorProperty(ap)
                        if !ap.r#static && !ap.r#type.is_abstract() =>
                    {
                        if let Some(val) = &ap.value {
                            self.walk_expr(val, init_fid, init_root);
                        }
                    }
                    _ => {}
                }
            }
            Some((syn, init_fid))
        } else {
            None
        };

        let is_derived = cls.heritage.is_some();
        let base_init = if !is_derived {
            init_inst.map(|(syn, _)| (class_scope, syn))
        } else {
            None
        };
        let derived_init = if is_derived {
            init_inst.map(|(syn, _)| (class_scope, syn))
        } else {
            None
        };

        let mut has_explicit_ctor = false;
        let mut static_inits: HashMap<usize, FuncId> = HashMap::new();

        for el in &cls.body.body {
            match el {
                ClassElement::MethodDefinition(m) => {
                    if m.value.is_typescript_syntax() || m.r#type.is_abstract() {
                        continue;
                    }
                    if m.kind == MethodDefinitionKind::Constructor {
                        has_explicit_ctor = true;
                        self.analyze_function_node(
                            &m.value,
                            Some(fid),
                            Some(class_scope),
                            true,
                            false,
                            true,
                            true,
                            is_derived,
                            base_init,
                            derived_init,
                        );
                    } else if m.r#static || !matches!(m.key, PropertyKey::PrivateIdentifier(_)) {
                        self.analyze_function_node(
                            &m.value,
                            Some(fid),
                            Some(class_scope),
                            true,
                            false,
                            true,
                            false,
                            false,
                            None,
                            None,
                        );
                    }
                }
                ClassElement::PropertyDefinition(p) => {
                    if p.declare || p.r#type.is_abstract() || !p.r#static {
                        continue;
                    }
                    let sfid = FuncId(self.tree.funcs.len() as u32);
                    let sroot =
                        self.tree
                            .new_scope(Some(class_scope), sfid, true, false, false, false);
                    self.tree.funcs.push(FuncInfo {
                        parent_func: Some(fid),
                        wrapper_scope: None,
                        root_scope: sroot,
                        flags: FN_STRICT | FN_METHOD,
                        param_count: 0,
                        length: 0,
                        base_local_count: 0,
                        args_local_slot: None,
                        base_init_inst: None,
                        derived_init_inst: None,
                    });
                    if let Some(&ckey_syn) = computed_field_keys.get(&node_ptr(p.as_ref())) {
                        self.tree
                            .record_ref(sfid, sroot, BindingKey::Synthetic(ckey_syn));
                    }
                    if let Some(val) = &p.value {
                        self.walk_expr(val, sfid, sroot);
                    }
                    static_inits.insert(node_ptr(p.as_ref()), sfid);
                }
                ClassElement::AccessorProperty(ap) => {
                    if ap.r#type.is_abstract() || !ap.r#static {
                        continue;
                    }
                    let sfid = FuncId(self.tree.funcs.len() as u32);
                    let sroot =
                        self.tree
                            .new_scope(Some(class_scope), sfid, true, false, false, false);
                    self.tree.funcs.push(FuncInfo {
                        parent_func: Some(fid),
                        wrapper_scope: None,
                        root_scope: sroot,
                        flags: FN_STRICT | FN_METHOD,
                        param_count: 0,
                        length: 0,
                        base_local_count: 0,
                        args_local_slot: None,
                        base_init_inst: None,
                        derived_init_inst: None,
                    });
                    if let Some(val) = &ap.value {
                        self.walk_expr(val, sfid, sroot);
                    }
                    static_inits.insert(node_ptr(ap.as_ref()), sfid);
                }
                ClassElement::StaticBlock(sb) => {
                    let sbfid = FuncId(self.tree.funcs.len() as u32);
                    let sbroot =
                        self.tree
                            .new_scope(Some(class_scope), sbfid, true, false, false, false);
                    self.tree.funcs.push(FuncInfo {
                        parent_func: Some(fid),
                        wrapper_scope: None,
                        root_scope: sbroot,
                        flags: FN_STRICT | FN_METHOD,
                        param_count: 0,
                        length: 0,
                        base_local_count: 0,
                        args_local_slot: None,
                        base_init_inst: None,
                        derived_init_inst: None,
                    });
                    self.tree.node_funcs.insert(node_ptr(sb.as_ref()), sbfid);
                    self.tree.node_scopes.insert(node_ptr(sb.as_ref()), sbroot);
                    self.predeclare_statement_list_lexicals(&sb.body, sbroot, true, true);
                    self.walk_statements(&sb.body, sbfid, sbroot);
                    static_inits.insert(node_ptr(sb.as_ref()), sbfid);
                }
                ClassElement::TSIndexSignature(_) => {}
            }
        }

        let default_ctor_func = if !has_explicit_ctor {
            let cfid = FuncId(self.tree.funcs.len() as u32);
            let croot = self
                .tree
                .new_scope(Some(class_scope), cfid, true, false, false, false);
            let mut flags = FN_STRICT | FN_CLASS_CTOR | FN_METHOD | FN_CAN_BIND_ARGUMENTS;
            if is_derived {
                flags |= FN_DERIVED_CTOR | FN_USES_ARGUMENTS | FN_HAS_REST_PARAM;
            }
            self.tree.funcs.push(FuncInfo {
                parent_func: Some(fid),
                wrapper_scope: None,
                root_scope: croot,
                flags,
                param_count: 0,
                length: 0,
                base_local_count: 0,
                args_local_slot: None,
                base_init_inst: base_init,
                derived_init_inst: derived_init,
            });
            if let Some((_, init_syn)) = base_init.or(derived_init) {
                self.tree
                    .record_ref(cfid, croot, BindingKey::Synthetic(init_syn));
            }
            Some(cfid)
        } else {
            None
        };

        self.private_stack.pop();

        self.tree.classes.insert(
            node_ptr(cls),
            ClassPlan {
                class_scope,
                private_ids,
                accessor_backing_ids,
                computed_field_keys,
                init_inst,
                default_ctor_func,
                static_inits,
            },
        );
    }

    fn check_private_in_scope(&mut self, name: &str) {
        let atom = self.intern_ident(name);
        if !self.private_stack.iter().any(|s| s.contains(&atom)) {
            self.tree
                .set_error("SyntaxError: Private field must be declared in an enclosing class");
        }
    }

    fn walk_expr(&mut self, expr: &'a Expression<'a>, fid: FuncId, scope: ScopeId) {
        let strict = self.tree.funcs[fid.0 as usize].strict();
        match expr {
            Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BigIntLiteral(_)
            | Expression::RegExpLiteral(_)
            | Expression::StringLiteral(_)
            | Expression::ThisExpression(_)
            | Expression::Super(_)
            | Expression::ImportMeta(_)
            | Expression::NewTarget(_) => {}
            Expression::Identifier(id) => {
                let atom = self.intern_ident(id.name.as_str());
                self.tree.record_ref(fid, scope, BindingKey::Ident(atom));
            }
            Expression::TemplateLiteral(tl) => {
                for e in &tl.expressions {
                    self.walk_expr(e, fid, scope);
                }
            }
            Expression::TaggedTemplateExpression(tt) => {
                self.walk_expr(&tt.tag, fid, scope);
                for e in &tt.quasi.expressions {
                    self.walk_expr(e, fid, scope);
                }
            }
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(sp) => {
                            self.walk_expr(&sp.argument, fid, scope);
                        }
                        ArrayExpressionElement::Elision(_) => {}
                        _ => {
                            if let Some(e) = el.as_expression() {
                                self.walk_expr(e, fid, scope);
                            }
                        }
                    }
                }
            }
            Expression::ObjectExpression(obj) => {
                for prop in &obj.properties {
                    match prop {
                        ObjectPropertyKind::ObjectProperty(p) => {
                            if let Some(kexpr) = p.key.as_expression() {
                                self.walk_expr(kexpr, fid, scope);
                            }
                            self.walk_expr(&p.value, fid, scope);
                        }
                        ObjectPropertyKind::MethodProperty(m) => {
                            if let Some(kexpr) = m.key.as_expression() {
                                self.walk_expr(kexpr, fid, scope);
                            }
                            self.analyze_function_node(
                                &m.value,
                                Some(fid),
                                Some(scope),
                                strict,
                                false,
                                true,
                                false,
                                false,
                                None,
                                None,
                            );
                        }
                        ObjectPropertyKind::SpreadProperty(sp) => {
                            self.walk_expr(&sp.argument, fid, scope);
                        }
                    }
                }
            }
            Expression::FunctionExpression(func) => {
                self.analyze_function_node(
                    func,
                    Some(fid),
                    Some(scope),
                    strict,
                    true,
                    false,
                    false,
                    false,
                    None,
                    None,
                );
            }
            Expression::ArrowFunctionExpression(arrow) => {
                self.analyze_arrow_node(arrow, fid, scope, strict);
            }
            Expression::ClassExpression(cls) => {
                self.analyze_class_node(cls, fid, scope);
            }
            Expression::SequenceExpression(seq) => {
                for e in &seq.expressions {
                    self.walk_expr(e, fid, scope);
                }
            }
            Expression::ParenthesizedExpression(pe) => {
                self.walk_expr(&pe.expression, fid, scope);
            }
            Expression::TSAsExpression(e) => self.walk_expr(&e.expression, fid, scope),
            Expression::TSSatisfiesExpression(e) => self.walk_expr(&e.expression, fid, scope),
            Expression::TSTypeAssertion(e) => self.walk_expr(&e.expression, fid, scope),
            Expression::TSNonNullExpression(e) => self.walk_expr(&e.expression, fid, scope),
            Expression::TSInstantiationExpression(e) => self.walk_expr(&e.expression, fid, scope),
            Expression::UnaryExpression(ue) => {
                if ue.operator == UnaryOperator::Delete {
                    let inner = ue.argument.get_inner_expression();
                    if matches!(inner, Expression::Identifier(_)) && strict {
                        self.tree.set_error(
                            "SyntaxError: Delete of an unqualified identifier in strict mode",
                        );
                    }
                }
                self.walk_expr(&ue.argument, fid, scope);
            }
            Expression::UpdateExpression(up) => {
                self.walk_simple_assignment_target(&up.argument, fid, scope);
            }
            Expression::BinaryExpression(be) => {
                self.walk_expr(&be.left, fid, scope);
                self.walk_expr(&be.right, fid, scope);
            }
            Expression::PrivateInExpression(pie) => {
                self.check_private_in_scope(pie.left.name.as_str());
                self.walk_expr(&pie.right, fid, scope);
            }
            Expression::LogicalExpression(le) => {
                self.walk_expr(&le.left, fid, scope);
                self.walk_expr(&le.right, fid, scope);
            }
            Expression::ConditionalExpression(ce) => {
                self.walk_expr(&ce.test, fid, scope);
                self.walk_expr(&ce.consequent, fid, scope);
                self.walk_expr(&ce.alternate, fid, scope);
            }
            Expression::AssignmentExpression(ae) => {
                self.walk_assignment_target(&ae.left, fid, scope);
                self.walk_expr(&ae.right, fid, scope);
            }
            Expression::CallExpression(ce) => {
                if !ce.optional {
                    if let Expression::Identifier(id) = ce.callee.get_inner_expression() {
                        if id.name == "eval" {
                            self.tree.funcs[fid.0 as usize].set_has_direct_eval(true);
                        }
                    }
                    if matches!(ce.callee, Expression::Super(_)) {
                        if let Some((_, init_syn)) = self.tree.funcs[fid.0 as usize].derived_init_inst {
                            self.tree
                                .record_ref(fid, scope, BindingKey::Synthetic(init_syn));
                        }
                    }
                }
                self.walk_expr(&ce.callee, fid, scope);
                for arg in &ce.arguments {
                    match arg {
                        Argument::SpreadElement(sp) => self.walk_expr(&sp.argument, fid, scope),
                        _ => {
                            if let Some(e) = arg.as_expression() {
                                self.walk_expr(e, fid, scope);
                            }
                        }
                    }
                }
            }
            Expression::NewExpression(ne) => {
                self.walk_expr(&ne.callee, fid, scope);
                for arg in &ne.arguments {
                    match arg {
                        Argument::SpreadElement(sp) => self.walk_expr(&sp.argument, fid, scope),
                        _ => {
                            if let Some(e) = arg.as_expression() {
                                self.walk_expr(e, fid, scope);
                            }
                        }
                    }
                }
            }
            Expression::ChainExpression(ce) => {
                self.walk_chain_element(&ce.expression, fid, scope);
            }
            Expression::ComputedMemberExpression(cm) => {
                self.walk_expr(&cm.object, fid, scope);
                self.walk_expr(&cm.expression, fid, scope);
            }
            Expression::StaticMemberExpression(sm) => {
                self.walk_expr(&sm.object, fid, scope);
            }
            Expression::PrivateFieldExpression(pf) => {
                self.check_private_in_scope(pf.field.name.as_str());
                self.walk_expr(&pf.object, fid, scope);
            }
            Expression::AwaitExpression(ae) => {
                self.walk_expr(&ae.argument, fid, scope);
            }
            Expression::YieldExpression(ye) => {
                if let Some(arg) = &ye.argument {
                    self.walk_expr(arg, fid, scope);
                }
            }
            Expression::ImportExpression(ie) => {
                self.walk_expr(&ie.source, fid, scope);
                if let Some(opts) = &ie.options {
                    self.walk_expr(opts, fid, scope);
                }
            }
            Expression::V8IntrinsicExpression(v8) => {
                for arg in &v8.arguments {
                    match arg {
                        Argument::SpreadElement(sp) => self.walk_expr(&sp.argument, fid, scope),
                        _ => {
                            if let Some(e) = arg.as_expression() {
                                self.walk_expr(e, fid, scope);
                            }
                        }
                    }
                }
            }
            Expression::JSXElement(_) | Expression::JSXFragment(_) => {}
        }
    }

    fn walk_chain_element(&mut self, el: &'a ChainElement<'a>, fid: FuncId, scope: ScopeId) {
        match el {
            ChainElement::CallExpression(ce) => {
                self.walk_expr(&ce.callee, fid, scope);
                for arg in &ce.arguments {
                    match arg {
                        Argument::SpreadElement(sp) => self.walk_expr(&sp.argument, fid, scope),
                        _ => {
                            if let Some(e) = arg.as_expression() {
                                self.walk_expr(e, fid, scope);
                            }
                        }
                    }
                }
            }
            ChainElement::TSNonNullExpression(e) => {
                self.walk_expr(&e.expression, fid, scope);
            }
            ChainElement::ComputedMemberExpression(cm) => {
                self.walk_expr(&cm.object, fid, scope);
                self.walk_expr(&cm.expression, fid, scope);
            }
            ChainElement::StaticMemberExpression(sm) => {
                self.walk_expr(&sm.object, fid, scope);
            }
            ChainElement::PrivateFieldExpression(pf) => {
                self.check_private_in_scope(pf.field.name.as_str());
                self.walk_expr(&pf.object, fid, scope);
            }
        }
    }

    fn walk_assignment_target(
        &mut self,
        target: &'a AssignmentTarget<'a>,
        fid: FuncId,
        scope: ScopeId,
    ) {
        if let Some(simple) = target.as_simple_assignment_target() {
            self.walk_simple_assignment_target(simple, fid, scope);
        } else if let Some(pat) = target.as_assignment_target_pattern() {
            match pat {
                AssignmentTargetPattern::ArrayAssignmentTarget(arr) => {
                    for el in &arr.elements {
                        if let Some(md) = el.as_assignment_target_maybe_default() {
                            self.walk_assignment_target_maybe_default(md, fid, scope);
                        }
                    }
                    if let Some(rest) = &arr.rest {
                        self.walk_assignment_target(&rest.target, fid, scope);
                    }
                }
                AssignmentTargetPattern::ObjectAssignmentTarget(obj) => {
                    for prop in &obj.properties {
                        match prop {
                            AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(id_p) => {
                                let strict = self.tree.funcs[fid.0 as usize].strict();
                                self.check_strict_binding_name(strict, id_p.binding.name.as_str());
                                let atom = self.intern_ident(id_p.binding.name.as_str());
                                self.tree.record_ref(fid, scope, BindingKey::Ident(atom));
                                if let Some(init) = &id_p.init {
                                    self.walk_expr(init, fid, scope);
                                }
                            }
                            AssignmentTargetProperty::AssignmentTargetPropertyProperty(pp) => {
                                if let Some(kexpr) = pp.name.as_expression() {
                                    self.walk_expr(kexpr, fid, scope);
                                }
                                self.walk_assignment_target_maybe_default(&pp.binding, fid, scope);
                            }
                        }
                    }
                    if let Some(rest) = &obj.rest {
                        self.walk_assignment_target(&rest.target, fid, scope);
                    }
                }
            }
        }
    }

    fn walk_assignment_target_maybe_default(
        &mut self,
        md: &'a AssignmentTargetMaybeDefault<'a>,
        fid: FuncId,
        scope: ScopeId,
    ) {
        match md {
            AssignmentTargetMaybeDefault::AssignmentTargetWithDefault(wd) => {
                self.walk_assignment_target(&wd.binding, fid, scope);
                self.walk_expr(&wd.init, fid, scope);
            }
            _ => {
                if let Some(t) = md.as_assignment_target() {
                    self.walk_assignment_target(t, fid, scope);
                }
            }
        }
    }

    fn walk_simple_assignment_target(
        &mut self,
        simple: &'a SimpleAssignmentTarget<'a>,
        fid: FuncId,
        scope: ScopeId,
    ) {
        let strict = self.tree.funcs[fid.0 as usize].strict();
        match simple {
            SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => {
                self.check_strict_binding_name(strict, id.name.as_str());
                let atom = self.intern_ident(id.name.as_str());
                self.tree.record_ref(fid, scope, BindingKey::Ident(atom));
            }
            SimpleAssignmentTarget::TSAsExpression(e) => {
                self.walk_expr(&e.expression, fid, scope);
            }
            SimpleAssignmentTarget::TSSatisfiesExpression(e) => {
                self.walk_expr(&e.expression, fid, scope);
            }
            SimpleAssignmentTarget::TSNonNullExpression(e) => {
                self.walk_expr(&e.expression, fid, scope);
            }
            SimpleAssignmentTarget::TSTypeAssertion(e) => {
                self.walk_expr(&e.expression, fid, scope);
            }
            SimpleAssignmentTarget::ComputedMemberExpression(cm) => {
                self.walk_expr(&cm.object, fid, scope);
                self.walk_expr(&cm.expression, fid, scope);
            }
            SimpleAssignmentTarget::StaticMemberExpression(sm) => {
                self.walk_expr(&sm.object, fid, scope);
            }
            SimpleAssignmentTarget::PrivateFieldExpression(pf) => {
                self.check_private_in_scope(pf.field.name.as_str());
                self.walk_expr(&pf.object, fid, scope);
            }
        }
    }
}

fn op_stack_delta(op: &DecodedOp) -> i32 {
    match *op {
        DecodedOp::ConstUndef
        | DecodedOp::ConstNull
        | DecodedOp::ConstTrue
        | DecodedOp::ConstFalse
        | DecodedOp::ConstNum(_)
        | DecodedOp::ConstInt(_)
        | DecodedOp::ConstStr(_)
        | DecodedOp::ConstBigInt(_)
        | DecodedOp::ConstRegex(_)
        | DecodedOp::ConstEmpty
        | DecodedOp::ConstTdz => 1,
        DecodedOp::Pop => -1,
        DecodedOp::Dup => 1,
        DecodedOp::Dup2 => 2,
        DecodedOp::Swap | DecodedOp::Rot3 => 0,
        DecodedOp::GetLocal(_)
        | DecodedOp::GetEnv(_, _)
        | DecodedOp::GetGlobal(_)
        | DecodedOp::GetGlobalTypeof(_)
        | DecodedOp::GetWithOrGlobal(_)
        | DecodedOp::GetWithOrGlobalTypeof(_) => 1,
        DecodedOp::SetLocal(_)
        | DecodedOp::SetEnv(_, _)
        | DecodedOp::SetGlobal(_, _)
        | DecodedOp::SetWithOrGlobal(_, _) => 0,
        DecodedOp::InitLocal(_) | DecodedOp::InitEnv(_, _) => -1,
        DecodedOp::DeleteGlobal(_) | DecodedOp::DeleteWithOrGlobal(_) => 1,
        DecodedOp::PushEnv(_) | DecodedOp::PopEnv | DecodedOp::CloneEnv(_) => 0,
        DecodedOp::PushWithEnv => -1,
        DecodedOp::This | DecodedOp::NewTarget | DecodedOp::SuperConstructor | DecodedOp::SuperBase => 1,
        DecodedOp::SetThis => 0,
        DecodedOp::NewObject | DecodedOp::NewArray(_) => 1,
        DecodedOp::ArrayPush
        | DecodedOp::ArraySpread
        | DecodedOp::ObjectSpread
        | DecodedOp::InitProp(_)
        | DecodedOp::SetProto
        | DecodedOp::DefineMethod(_, _)
        | DecodedOp::DefineGetter(_, _)
        | DecodedOp::DefineSetter(_, _) => -1,
        DecodedOp::InitPropComputed
        | DecodedOp::DefineMethodComputed(_)
        | DecodedOp::DefineGetterComputed(_)
        | DecodedOp::DefineSetterComputed(_) => -2,
        DecodedOp::GetProp(_)
        | DecodedOp::GetSuperProp(_)
        | DecodedOp::DeleteProp(_, _)
        | DecodedOp::GetPrivate(_)
        | DecodedOp::HasPrivate(_) => 0,
        DecodedOp::SetProp(_, _)
        | DecodedOp::SetSuperProp(_, _)
        | DecodedOp::SetPrivate(_)
        | DecodedOp::DefinePrivateField(_)
        | DecodedOp::DefinePrivateMethod(_)
        | DecodedOp::DefinePrivateAccessor(_, _) => -1,
        DecodedOp::GetElem | DecodedOp::GetSuperElem | DecodedOp::DeleteElem(_) => -1,
        DecodedOp::SetElem(_) | DecodedOp::SetSuperElem(_) => -2,
        DecodedOp::Closure(_) => 1,
        DecodedOp::BuildClass { has_heritage } => {
            if has_heritage {
                0
            } else {
                1
            }
        }
        DecodedOp::SetHomeObject | DecodedOp::SetFunctionNameComputed => -1,
        DecodedOp::SetFunctionName(_) => 0,
        DecodedOp::Add
        | DecodedOp::Sub
        | DecodedOp::Mul
        | DecodedOp::Div
        | DecodedOp::Rem
        | DecodedOp::Pow
        | DecodedOp::BitAnd
        | DecodedOp::BitOr
        | DecodedOp::BitXor
        | DecodedOp::Shl
        | DecodedOp::Shr
        | DecodedOp::Ushr
        | DecodedOp::Eq
        | DecodedOp::Ne
        | DecodedOp::StrictEq
        | DecodedOp::StrictNe
        | DecodedOp::Lt
        | DecodedOp::Le
        | DecodedOp::Gt
        | DecodedOp::Ge
        | DecodedOp::In
        | DecodedOp::InstanceOf => -1,
        DecodedOp::Neg
        | DecodedOp::Pos
        | DecodedOp::BitNot
        | DecodedOp::Not
        | DecodedOp::ToNumeric
        | DecodedOp::Inc
        | DecodedOp::Dec
        | DecodedOp::TypeOf => 0,
        DecodedOp::Jump(_) => 0,
        DecodedOp::JumpIfFalse(_)
        | DecodedOp::JumpIfTrue(_)
        | DecodedOp::JumpIfNullish(_)
        | DecodedOp::JumpIfNotNullish(_)
        | DecodedOp::JumpIfUndef(_)
        | DecodedOp::JumpIfEmpty(_) => -1,
        DecodedOp::Call(argc) | DecodedOp::CallDirectEval(argc) | DecodedOp::CallSuper(argc) | DecodedOp::New(argc) => {
            -(argc as i32)
        }
        DecodedOp::CallElem(argc) => -(argc as i32) - 1,
        DecodedOp::CallSpread | DecodedOp::CallSuperSpread | DecodedOp::NewSpread => -1,
        DecodedOp::CallMethodSpread(_) | DecodedOp::CallElemSpread => -2,
        DecodedOp::Return | DecodedOp::Throw => -1,
        DecodedOp::ThrowTdz(_) | DecodedOp::ThrowConst(_) => 0,
        DecodedOp::EnterTry(_) | DecodedOp::LeaveTry => 0,
        DecodedOp::GetIterator | DecodedOp::GetAsyncIterator | DecodedOp::IteratorNext => 1,
        DecodedOp::IteratorClose => -2,
        DecodedOp::ForInKeys => 0,
        DecodedOp::RestObject(idx) => {
            if idx == u16::MAX {
                -1
            } else {
                0
            }
        }
        DecodedOp::Yield | DecodedOp::Await => 0,
        DecodedOp::CreateTemplateObject(_) => 1,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BindMode {
    Init,
    Assign,
}

#[derive(Clone)]
struct ResolvedBinding {
    kind: BindingKind,
    storage: ResolvedStorage,
    crossed_with_syns: Vec<(Atom, u32)>,
}

#[derive(Clone, Copy)]
enum ResolvedStorage {
    Local(u16),
    Env { hops: u16, slot: u16 },
    Global(Atom),
    WithOrGlobal(Atom),
    Unresolved(Atom),
}

#[derive(Clone)]
enum ControlItem<'a> {
    DeclEnv,
    WithEnv,
    TryHandler,
    ForOfIterator {
        iter_local: u16,
        next_local: u16,
    },
    Finally {
        finalizer: &'a BlockStatement<'a>,
        saved_scope_len: usize,
        saved_env_depth: u16,
    },
    Breakable {
        labels: Vec<Atom>,
        is_loop: bool,
        break_jumps: Vec<usize>,
        continue_jumps: Vec<usize>,
    },
}

struct SharedCtx<'a, 'b> {
    tree: &'b mut ScopeTree,
    atoms: &'b mut AtomTable,
    lines: &'b LineIndex,
    full_source: &'a str,
    script: Arc<ScriptSource>,
    str_pool: HashSet<SharedStr>,
    private_scopes: Vec<HashMap<Atom, u32>>,
    in_finally_depth: u32,
}

impl<'a, 'b> SharedCtx<'a, 'b> {
    fn intern_shared_str(&mut self, s: SharedStr) -> SharedStr {
        if let Some(existing) = self.str_pool.get(&s) {
            existing.clone()
        } else {
            self.str_pool.insert(s.clone());
            s
        }
    }

    fn intern_str_arc(&self, s: Arc<[u16]>) -> Arc<[u16]> {
        if let Some(a) = self.atoms.lookup_utf16(&s) {
            return self.atoms.get_arc(a);
        }
        s
    }
}

struct FuncEmitter<'a, 'b, 'c> {
    ctx: &'c mut SharedCtx<'a, 'b>,
    func_id: FuncId,
    name: Option<Atom>,
    source_span: Option<Span>,
    code: Vec<Op>,
    chunk_lines: Vec<(u32, u32)>,
    nums: Vec<f64>,
    num_map: Option<HashMap<u64, u16>>,
    strs: Vec<SharedStr>,
    str_map: Option<HashMap<SharedStr, u16>>,
    bigints: Vec<Arc<BigInt>>,
    regexes: Vec<RegexConst>,
    templates: Vec<TemplateConst>,
    funcs: Vec<Arc<Chunk>>,
    tries: Vec<TryEntry>,
    rest_exclusions: Vec<Vec<Atom>>,
    max_local: u16,
    free_temps: Vec<u16>,
    stack_depth: i32,
    env_depth: u16,
    cur_line: u32,
    scope_stack: Vec<ScopeId>,
    control_stack: Vec<ControlItem<'a>>,
    completion_slot: Option<u16>,
    pending_labels: Vec<Atom>,
    has_emitted_await: bool,
    error: Option<String>,
}

impl<'a, 'b, 'c> FuncEmitter<'a, 'b, 'c> {
    fn new(
        ctx: &'c mut SharedCtx<'a, 'b>,
        func_id: FuncId,
        name: Option<Atom>,
        source_span: Option<Span>,
        track_completion: bool,
    ) -> Self {
        let finfo = &ctx.tree.funcs[func_id.0 as usize];
        let mut scope_stack = Vec::with_capacity(8);
        scope_stack.push(finfo.root_scope);
        let mut max_local = finfo.base_local_count;
        let completion_slot = if track_completion {
            let slot = max_local;
            max_local = max_local.saturating_add(1);
            Some(slot)
        } else {
            None
        };
        let start_line = source_span
            .map(|sp| ctx.lines.line_of(sp.start))
            .unwrap_or(1);

        Self {
            ctx,
            func_id,
            name,
            source_span,
            code: Vec::new(),
            chunk_lines: Vec::new(),
            nums: Vec::new(),
            num_map: None,
            strs: Vec::new(),
            str_map: None,
            bigints: Vec::new(),
            regexes: Vec::new(),
            templates: Vec::new(),
            funcs: Vec::new(),
            tries: Vec::new(),
            rest_exclusions: Vec::new(),
            max_local,
            free_temps: Vec::new(),
            stack_depth: 0,
            env_depth: 0,
            cur_line: start_line,
            scope_stack,
            control_stack: Vec::new(),
            completion_slot,
            pending_labels: Vec::new(),
            has_emitted_await: false,
            error: None,
        }
    }

    fn set_err(&mut self, msg: impl Into<String>) {
        if self.error.is_none() {
            self.error = Some(msg.into());
        }
    }

    fn strict(&self) -> bool {
        self.ctx.tree.funcs[self.func_id.0 as usize].strict()
    }

    fn is_async(&self) -> bool {
        self.ctx.tree.funcs[self.func_id.0 as usize].is_async()
    }

    fn is_generator(&self) -> bool {
        self.ctx.tree.funcs[self.func_id.0 as usize].is_generator()
    }

    fn is_arrow(&self) -> bool {
        self.ctx.tree.funcs[self.func_id.0 as usize].is_arrow()
    }

    fn is_derived_ctor(&self) -> bool {
        self.ctx.tree.funcs[self.func_id.0 as usize].is_derived_ctor()
    }

    fn current_scope(&self) -> ScopeId {
        *self.scope_stack.last().unwrap()
    }

    fn set_span(&mut self, span: Span) {
        self.cur_line = self.ctx.lines.line_of(span.start);
    }

    fn here(&self) -> usize {
        self.code.len()
    }

    fn alloc_temp(&mut self) -> u16 {
        if let Some(slot) = self.free_temps.pop() {
            slot
        } else {
            let slot = self.max_local;
            self.max_local = self.max_local.saturating_add(1);
            slot
        }
    }

    fn free_temp(&mut self, slot: u16) {
        self.free_temps.push(slot);
    }

    fn emit(&mut self, op: DecodedOp) -> usize {
        if matches!(op, DecodedOp::Await) {
            self.has_emitted_await = true;
        }
        let ip = self.code.len();
        let line = self.cur_line;
        if self.chunk_lines.last().map(|&(_, l)| l) != Some(line) {
            self.chunk_lines.push((ip as u32, line));
        }
        self.stack_depth += op_stack_delta(&op);
        self.code.push(Op::encode(op));
        ip
    }

    fn emit_get_prop(&mut self, atom: Atom) -> usize {
        self.emit(DecodedOp::GetProp(atom))
    }

    fn patch_jump(&mut self, jump_ip: usize, target_ip: usize) {
        self.code[jump_ip] = self.code[jump_ip].with_jump_target(target_ip as u32);
    }

    fn add_num_const(&mut self, n: f64) -> u16 {
        let bits = n.to_bits();
        if let Some(map) = &self.num_map {
            if let Some(&idx) = map.get(&bits) {
                return idx;
            }
        } else if let Some(idx) = self.nums.iter().position(|x| x.to_bits() == bits) {
            return idx as u16;
        }
        let idx = self.nums.len() as u16;
        self.nums.push(n);
        if let Some(map) = &mut self.num_map {
            map.insert(bits, idx);
        } else if self.nums.len() > 8 {
            let mut map = HashMap::with_capacity(self.nums.len() * 2);
            for (i, &x) in self.nums.iter().enumerate() {
                map.insert(x.to_bits(), i as u16);
            }
            self.num_map = Some(map);
        }
        idx
    }

    fn emit_num(&mut self, n: f64) {
        if !(n == 0.0 && n.is_sign_negative())
            && n.fract() == 0.0
            && n >= -8_388_608.0
            && n <= 8_388_607.0
        {
            let i = n as i32;
            if (i as f64) == n {
                self.emit(DecodedOp::ConstInt(i));
                return;
            }
        }
        let idx = self.add_num_const(n);
        self.emit(DecodedOp::ConstNum(idx));
    }

    fn add_str_const(&mut self, s: SharedStr) -> u16 {
        let interned = self.ctx.intern_shared_str(s);
        if let Some(map) = &self.str_map {
            if let Some(&idx) = map.get(&interned) {
                return idx;
            }
        } else if let Some(idx) = self
            .strs
            .iter()
            .position(|x| SharedStr::ptr_eq(x, &interned) || *x == interned)
        {
            return idx as u16;
        }
        let idx = self.strs.len() as u16;
        if let Some(map) = &mut self.str_map {
            self.strs.push(interned.clone());
            map.insert(interned, idx);
        } else {
            self.strs.push(interned);
            if self.strs.len() > 8 {
                let mut map = HashMap::with_capacity(self.strs.len() * 2);
                for (i, x) in self.strs.iter().enumerate() {
                    map.insert(x.clone(), i as u16);
                }
                self.str_map = Some(map);
            }
        }
        idx
    }

    fn emit_str(&mut self, s: SharedStr) {
        let idx = self.add_str_const(s);
        self.emit(DecodedOp::ConstStr(idx));
    }

    fn emit_str_ref(&mut self, s: &str) {
        self.emit_str(SharedStr::from_str(s));
    }

    fn emit_js_str(&mut self, s: JSStr<'_>) {
        self.emit_str(js_str_to_shared(s));
    }

    fn emit_atom_str(&mut self, atom: Atom) {
        let s = SharedStr::from_utf16(self.ctx.atoms.get(atom));
        self.emit_str(s);
    }

    fn add_child_chunk(&mut self, chunk: Arc<Chunk>) -> u16 {
        let idx = self.funcs.len() as u16;
        self.funcs.push(chunk);
        idx
    }

    fn env_hops_to(&self, target_scope: ScopeId) -> u16 {
        let mut hops: u16 = 0;
        let mut cur = Some(self.current_scope());
        while let Some(sid) = cur {
            if sid == target_scope {
                return hops;
            }
            if self.ctx.tree.scopes[sid.0 as usize].env_size > 0 {
                hops = hops.saturating_add(1);
            }
            cur = self.ctx.tree.scopes[sid.0 as usize].parent;
        }
        hops
    }

    fn active_with_in_scope_chain(&self) -> bool {
        if self.ctx.tree.funcs[self.func_id.0 as usize].use_with_or_global() {
            for &sid in self.scope_stack.iter().rev() {
                if self.ctx.tree.scopes[sid.0 as usize].is_with() {
                    return true;
                }
            }
            let mut cur = self.ctx.tree.scopes[self.scope_stack[0].0 as usize].parent;
            while let Some(sid) = cur {
                if self.ctx.tree.scopes[sid.0 as usize].is_with() {
                    return true;
                }
                cur = self.ctx.tree.scopes[sid.0 as usize].parent;
            }
            if self.ctx.tree.funcs[self.func_id.0 as usize].use_with_or_global() {
                return true;
            }
        }
        self.scope_stack
            .iter()
            .any(|&sid| self.ctx.tree.scopes[sid.0 as usize].is_with())
    }

    fn resolve_key(&self, key: BindingKey) -> ResolvedBinding {
        let check_with = matches!(key, BindingKey::Ident(_))
            && self
                .scope_stack
                .iter()
                .any(|&sid| self.ctx.tree.scopes[sid.0 as usize].is_with());

        let mut crossed_with_syns: Vec<(Atom, u32)> = Vec::new();
        let mut cur = Some(self.current_scope());
        while let Some(sid) = cur {
            let sc = &self.ctx.tree.scopes[sid.0 as usize];
            if let (Some(wsyn), BindingKey::Ident(atom)) = (sc.with_obj_syn, key) {
                crossed_with_syns.push((atom, wsyn));
            }
            if let Some(bidx) = sc.find_binding(key) {
                let b = &sc.bindings[bidx];
                let storage = match b.storage {
                    BindingStorage::Local(slot) => ResolvedStorage::Local(slot),
                    BindingStorage::Env(slot) => {
                        let hops = self.env_hops_to(sid);
                        ResolvedStorage::Env { hops, slot }
                    }
                    BindingStorage::Global => match key {
                        BindingKey::Ident(atom) => {
                            crossed_with_syns.clear();
                            if check_with {
                                ResolvedStorage::WithOrGlobal(atom)
                            } else {
                                ResolvedStorage::Global(atom)
                            }
                        }
                        BindingKey::Synthetic(_) => unreachable!(),
                    },
                    BindingStorage::WithOrGlobal => match key {
                        BindingKey::Ident(atom) => {
                            crossed_with_syns.clear();
                            ResolvedStorage::WithOrGlobal(atom)
                        }
                        BindingKey::Synthetic(_) => unreachable!(),
                    },
                    BindingStorage::Unassigned => unreachable!(),
                };
                return ResolvedBinding {
                    kind: b.kind,
                    storage,
                    crossed_with_syns,
                };
            }
            cur = sc.parent;
        }

        match key {
            BindingKey::Ident(atom) => {
                if self.active_with_in_scope_chain() {
                    ResolvedBinding {
                        kind: BindingKind::Var,
                        storage: ResolvedStorage::WithOrGlobal(atom),
                        crossed_with_syns: Vec::new(),
                    }
                } else {
                    ResolvedBinding {
                        kind: BindingKind::Var,
                        storage: ResolvedStorage::Unresolved(atom),
                        crossed_with_syns: Vec::new(),
                    }
                }
            }
            BindingKey::Synthetic(_) => unreachable!(),
        }
    }

    fn resolve_in_exact_scope(&self, sid: ScopeId, key: BindingKey) -> ResolvedBinding {
        let sc = &self.ctx.tree.scopes[sid.0 as usize];
        let bidx = sc.find_binding(key).unwrap();
        let b = &sc.bindings[bidx];
        let storage = match b.storage {
            BindingStorage::Local(slot) => ResolvedStorage::Local(slot),
            BindingStorage::Env(slot) => {
                let hops = self.env_hops_to(sid);
                ResolvedStorage::Env { hops, slot }
            }
            BindingStorage::Global => match key {
                BindingKey::Ident(atom) => ResolvedStorage::Global(atom),
                BindingKey::Synthetic(_) => unreachable!(),
            },
            BindingStorage::WithOrGlobal => match key {
                BindingKey::Ident(atom) => ResolvedStorage::WithOrGlobal(atom),
                BindingKey::Synthetic(_) => unreachable!(),
            },
            BindingStorage::Unassigned => unreachable!(),
        };
        ResolvedBinding {
            kind: b.kind,
            storage,
            crossed_with_syns: Vec::new(),
        }
    }

    fn emit_get_resolved(&mut self, rb: ResolvedBinding) {
        if !rb.crossed_with_syns.is_empty() {
            let base = self.stack_depth;
            let mut done_jumps = Vec::with_capacity(rb.crossed_with_syns.len());
            for &(atom, wsyn) in &rb.crossed_with_syns {
                let wrb = self.resolve_key(BindingKey::Synthetic(wsyn));
                self.emit_atom_str(atom);
                self.emit_get_resolved(wrb.clone());
                self.emit(DecodedOp::In);
                let j_next = self.emit(DecodedOp::JumpIfFalse(0));
                self.emit_get_resolved(wrb);
                self.emit_get_prop(atom);
                done_jumps.push(self.emit(DecodedOp::Jump(0)));
                let next_ip = self.here();
                self.patch_jump(j_next, next_ip);
                self.stack_depth = base;
            }
            let plain = ResolvedBinding {
                kind: rb.kind,
                storage: rb.storage,
                crossed_with_syns: Vec::new(),
            };
            self.emit_get_resolved(plain);
            let end_ip = self.here();
            for dj in done_jumps {
                self.patch_jump(dj, end_ip);
            }
            self.stack_depth = base + 1;
            return;
        }
        match rb.storage {
            ResolvedStorage::Local(slot) => {
                self.emit(DecodedOp::GetLocal(slot));
            }
            ResolvedStorage::Env { hops, slot } => {
                self.emit(DecodedOp::GetEnv(hops, slot));
            }
            ResolvedStorage::Global(atom) | ResolvedStorage::Unresolved(atom) => {
                self.emit(DecodedOp::GetGlobal(atom));
            }
            ResolvedStorage::WithOrGlobal(atom) => {
                self.emit(DecodedOp::GetWithOrGlobal(atom));
            }
        }
    }

    fn emit_store_resolved(&mut self, rb: ResolvedBinding, mode: BindMode, atom_for_err: Atom) {
        let strict = self.strict();
        if mode == BindMode::Assign && !rb.crossed_with_syns.is_empty() {
            let base = self.stack_depth;
            let val_tmp = self.alloc_temp();
            self.emit(DecodedOp::InitLocal(val_tmp));
            let mut done_jumps = Vec::with_capacity(rb.crossed_with_syns.len());
            for &(atom, wsyn) in &rb.crossed_with_syns {
                let wrb = self.resolve_key(BindingKey::Synthetic(wsyn));
                self.emit_atom_str(atom);
                self.emit_get_resolved(wrb.clone());
                self.emit(DecodedOp::In);
                let j_next = self.emit(DecodedOp::JumpIfFalse(0));
                self.emit_get_resolved(wrb);
                self.emit(DecodedOp::GetLocal(val_tmp));
                self.emit(DecodedOp::SetProp(atom, strict));
                done_jumps.push(self.emit(DecodedOp::Jump(0)));
                let next_ip = self.here();
                self.patch_jump(j_next, next_ip);
                self.stack_depth = base - 1;
            }
            self.emit(DecodedOp::GetLocal(val_tmp));
            let plain = ResolvedBinding {
                kind: rb.kind,
                storage: rb.storage,
                crossed_with_syns: Vec::new(),
            };
            self.emit_store_resolved(plain, BindMode::Assign, atom_for_err);
            let end_ip = self.here();
            for dj in done_jumps {
                self.patch_jump(dj, end_ip);
            }
            self.stack_depth = base;
            self.free_temp(val_tmp);
            return;
        }
        if mode == BindMode::Init {
            match rb.storage {
                ResolvedStorage::Local(slot) => {
                    self.emit(DecodedOp::InitLocal(slot));
                }
                ResolvedStorage::Env { hops, slot } => {
                    self.emit(DecodedOp::InitEnv(hops, slot));
                }
                ResolvedStorage::Global(atom) => {
                    self.emit(DecodedOp::SetGlobal(atom, false));
                    self.emit(DecodedOp::Pop);
                }
                ResolvedStorage::WithOrGlobal(atom) => {
                    self.emit(DecodedOp::SetWithOrGlobal(atom, false));
                    self.emit(DecodedOp::Pop);
                }
                ResolvedStorage::Unresolved(atom) => {
                    self.emit(DecodedOp::SetGlobal(atom, strict));
                    self.emit(DecodedOp::Pop);
                }
            }
            return;
        }

        if rb.kind.is_immutable() {
            self.emit(DecodedOp::ThrowConst(atom_for_err));
            return;
        }
        if rb.kind == BindingKind::FnExprName {
            if strict {
                self.emit(DecodedOp::ThrowConst(atom_for_err));
            }
            return;
        }

        match rb.storage {
            ResolvedStorage::Local(slot) => {
                self.emit(DecodedOp::SetLocal(slot));
            }
            ResolvedStorage::Env { hops, slot } => {
                self.emit(DecodedOp::SetEnv(hops, slot));
            }
            ResolvedStorage::Global(atom) | ResolvedStorage::Unresolved(atom) => {
                self.emit(DecodedOp::SetGlobal(atom, strict));
            }
            ResolvedStorage::WithOrGlobal(atom) => {
                self.emit(DecodedOp::SetWithOrGlobal(atom, strict));
            }
        }
    }

    fn resolve_private_id(&mut self, name: &str) -> u32 {
        let atom = self.ctx.atoms.intern_str(name);
        for map in self.ctx.private_scopes.iter().rev() {
            if let Some(&id) = map.get(&atom) {
                return id;
            }
        }
        self.set_err("SyntaxError: Private field must be declared in an enclosing class");
        0
    }

    fn enter_decl_scope(&mut self, sid: ScopeId) {
        self.scope_stack.push(sid);
        let env_size = self.ctx.tree.scopes[sid.0 as usize].env_size;
        if env_size > 0 {
            self.emit(DecodedOp::PushEnv(env_size));
            self.env_depth += 1;
            self.control_stack.push(ControlItem::DeclEnv);
        }
        self.init_scope_tdz(sid);
    }

    fn leave_decl_scope(&mut self, sid: ScopeId) {
        let env_size = self.ctx.tree.scopes[sid.0 as usize].env_size;
        if env_size > 0 {
            let popped = self.control_stack.pop();
            debug_assert!(matches!(popped, Some(ControlItem::DeclEnv)));
            self.emit(DecodedOp::PopEnv);
            self.env_depth -= 1;
        }
        let popped_sc = self.scope_stack.pop();
        debug_assert_eq!(popped_sc, Some(sid));
        let root_scope = self.ctx.tree.funcs[self.func_id.0 as usize].root_scope;
        if self.ctx.in_finally_depth == 0 && sid != root_scope {
            self.ctx.tree.release_scope(sid);
        }
    }

    fn init_scope_tdz(&mut self, sid: ScopeId) {
        let bindings = self.ctx.tree.scopes[sid.0 as usize].bindings.clone();
        for b in &bindings {
            if b.kind.is_lexical_tdz() {
                match b.storage {
                    BindingStorage::Local(slot) => {
                        self.emit(DecodedOp::ConstTdz);
                        self.emit(DecodedOp::InitLocal(slot));
                    }
                    BindingStorage::Env(slot) => {
                        self.emit(DecodedOp::ConstTdz);
                        self.emit(DecodedOp::InitEnv(0, slot));
                    }
                    _ => {}
                }
            }
        }
    }

    fn emit_root_prologue(&mut self, stmts: &'a [Statement<'a>]) {
        if let Some(cslot) = self.completion_slot {
            self.emit(DecodedOp::ConstUndef);
            self.emit(DecodedOp::InitLocal(cslot));
        }

        let root_sid = self.ctx.tree.funcs[self.func_id.0 as usize].root_scope;

        self.init_scope_tdz(root_sid);

        let is_global_root = self.ctx.tree.scopes[root_sid.0 as usize].is_global_script_root();
        let is_sloppy_eval = self.ctx.tree.scopes[root_sid.0 as usize].is_sloppy_eval_root();
        let root_bindings = self.ctx.tree.scopes[root_sid.0 as usize].bindings.clone();
        let args_slot = self.ctx.tree.funcs[self.func_id.0 as usize].args_local_slot;

        for b in &root_bindings {
            if b.kind == BindingKind::Arguments {
                if let BindingStorage::Env(env_slot) = b.storage {
                    if let Some(aslot) = args_slot {
                        self.emit(DecodedOp::GetLocal(aslot));
                        self.emit(DecodedOp::InitEnv(0, env_slot));
                    }
                }
            } else if b.kind == BindingKind::Var {
                match b.storage {
                    BindingStorage::Env(env_slot) => {
                        self.emit(DecodedOp::ConstUndef);
                        self.emit(DecodedOp::InitEnv(0, env_slot));
                    }
                    BindingStorage::Global => {
                        if is_global_root {
                            if let BindingKey::Ident(atom) = b.key {
                                self.emit_atom_str(atom);
                                self.emit(DecodedOp::This);
                                self.emit(DecodedOp::In);
                                let skip = self.emit(DecodedOp::JumpIfTrue(0));
                                self.emit(DecodedOp::ConstUndef);
                                self.emit(DecodedOp::SetGlobal(atom, false));
                                self.emit(DecodedOp::Pop);
                                let end = self.here();
                                self.patch_jump(skip, end);
                            }
                        }
                    }
                    BindingStorage::WithOrGlobal => {
                        if is_sloppy_eval {
                            if let BindingKey::Ident(atom) = b.key {
                                let undef_atom = self.ctx.atoms.intern_str("undefined");
                                if atom != undef_atom {
                                    let saved_d = self.stack_depth;
                                    self.emit(DecodedOp::GetWithOrGlobalTypeof(atom));
                                    let j_def = self.emit(DecodedOp::JumpIfUndef(0));
                                    let j_skip = self.emit(DecodedOp::Jump(0));
                                    let def_ip = self.here();
                                    self.patch_jump(j_def, def_ip);
                                    self.stack_depth = saved_d;
                                    self.emit(DecodedOp::ConstUndef);
                                    self.emit(DecodedOp::SetWithOrGlobal(atom, false));
                                    self.emit(DecodedOp::Pop);
                                    let end = self.here();
                                    self.patch_jump(j_skip, end);
                                    self.stack_depth = saved_d;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        self.hoist_functions_in_list(stmts, root_sid);
    }

    fn emit_params_prologue(&mut self, params: &'a FormalParameters<'a>) {
        let root_sid = self.ctx.tree.funcs[self.func_id.0 as usize].root_scope;

        for (i, p) in params.items.iter().enumerate() {
            let incoming_slot = i as u16;
            if p.initializer.is_none() {
                if let BindingPattern::BindingIdentifier(id) = &p.pattern {
                    let atom = self.ctx.atoms.intern_str(id.name.as_str());
                    let rb = self.resolve_in_exact_scope(root_sid, BindingKey::Ident(atom));
                    if let ResolvedStorage::Local(lslot) = rb.storage {
                        if lslot == incoming_slot {
                            continue;
                        }
                    }
                    self.emit(DecodedOp::GetLocal(incoming_slot));
                    self.emit_store_resolved(rb, BindMode::Init, atom);
                    continue;
                }
            }

            self.emit(DecodedOp::GetLocal(incoming_slot));
            if let Some(init_expr) = &p.initializer {
                let saved_depth = self.stack_depth;
                self.emit(DecodedOp::Dup);
                let j_undef = self.emit(DecodedOp::JumpIfUndef(0));
                let j_done = self.emit(DecodedOp::Jump(0));
                let def_start = self.here();
                self.patch_jump(j_undef, def_start);
                self.stack_depth = saved_depth;
                self.emit(DecodedOp::Pop);
                let name_hint = p
                    .pattern
                    .get_binding_identifier()
                    .map(|id| self.ctx.atoms.intern_str(id.name.as_str()));
                self.compile_expr_named(init_expr, name_hint);
                let done_ip = self.here();
                self.patch_jump(j_done, done_ip);
                self.stack_depth = saved_depth;
            }
            self.compile_binding_pattern(&p.pattern, BindMode::Init);
        }

        if let Some(rest) = &params.rest {
            let start_idx = params.items.len() as i32;
            let args_slot = self.ctx.tree.funcs[self.func_id.0 as usize]
                .args_local_slot
                .unwrap_or(params.items.len() as u16);
            let rest_arr = self.alloc_temp();
            let idx_tmp = self.alloc_temp();
            let len_tmp = self.alloc_temp();

            self.emit(DecodedOp::NewArray(0));
            self.emit(DecodedOp::InitLocal(rest_arr));

            self.emit(DecodedOp::ConstInt(start_idx));
            self.emit(DecodedOp::InitLocal(idx_tmp));

            self.emit(DecodedOp::GetLocal(args_slot));
            self.emit_get_prop(ATOM_LENGTH);
            self.emit(DecodedOp::InitLocal(len_tmp));

            let loop_top = self.here();
            self.emit(DecodedOp::GetLocal(idx_tmp));
            self.emit(DecodedOp::GetLocal(len_tmp));
            self.emit(DecodedOp::Lt);
            let j_exit = self.emit(DecodedOp::JumpIfFalse(0));

            self.emit(DecodedOp::GetLocal(rest_arr));
            self.emit(DecodedOp::GetLocal(args_slot));
            self.emit(DecodedOp::GetLocal(idx_tmp));
            self.emit(DecodedOp::GetElem);
            self.emit(DecodedOp::ArrayPush);
            self.emit(DecodedOp::Pop);

            self.emit(DecodedOp::GetLocal(idx_tmp));
            self.emit(DecodedOp::Inc);
            self.emit(DecodedOp::InitLocal(idx_tmp));
            self.emit(DecodedOp::Jump(loop_top as i32));

            let exit_ip = self.here();
            self.patch_jump(j_exit, exit_ip);

            self.emit(DecodedOp::GetLocal(rest_arr));
            self.compile_binding_pattern(&rest.rest.argument, BindMode::Init);

            self.free_temp(len_tmp);
            self.free_temp(idx_tmp);
            self.free_temp(rest_arr);
        }

        if let Some((_, init_syn)) = self.ctx.tree.funcs[self.func_id.0 as usize].base_init_inst {
            self.emit(DecodedOp::This);
            let rb = self.resolve_key(BindingKey::Synthetic(init_syn));
            self.emit_get_resolved(rb);
            self.emit(DecodedOp::CallElem(0));
            self.emit(DecodedOp::Pop);
        }
    }

    fn hoist_functions_in_list(&mut self, stmts: &'a [Statement<'a>], scope_sid: ScopeId) {
        let mut last_for_name: HashMap<Atom, &'a Function<'a>> = HashMap::new();
        let mut order: Vec<Atom> = Vec::new();

        for stmt in stmts {
            let func_opt: Option<&'a Function<'a>> = match stmt {
                Statement::FunctionDeclaration(f) if !f.is_typescript_syntax() => Some(f),
                Statement::ExportDeclaration(exp) => match &exp.declaration {
                    Declaration::FunctionDeclaration(f) if !f.is_typescript_syntax() => Some(f),
                    _ => None,
                },
                Statement::ExportDefaultDeclaration(exp) => match &exp.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f)
                        if !f.is_typescript_syntax() && f.id.is_some() =>
                    {
                        Some(f)
                    }
                    _ => None,
                },
                Statement::LabeledStatement(ls) if !self.strict() => {
                    if let Statement::FunctionDeclaration(f) = &ls.body {
                        if !f.is_typescript_syntax() {
                            Some(f)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };

            if let Some(func) = func_opt {
                if let Some(id) = &func.id {
                    let atom = self.ctx.atoms.intern_str(id.name.as_str());
                    if !last_for_name.contains_key(&atom) {
                        order.push(atom);
                    }
                    last_for_name.insert(atom, func);
                }
            }
        }

        for atom in order {
            let func = last_for_name[&atom];
            let child_chunk = self.compile_child_function(func, Some(atom), Some(func.span));
            let cidx = self.add_child_chunk(child_chunk);
            self.emit(DecodedOp::Closure(cidx));
            let rb = self.resolve_in_exact_scope(scope_sid, BindingKey::Ident(atom));
            self.emit_store_resolved(rb, BindMode::Init, atom);
        }
    }

    fn compile_child_function(
        &mut self,
        func: &'a Function<'a>,
        name: Option<Atom>,
        span_override: Option<Span>,
    ) -> Arc<Chunk> {
        let child_fid = self.ctx.tree.node_funcs[&node_ptr(func)];
        let span = span_override.unwrap_or(func.span);
        let mut sub = FuncEmitter::new(self.ctx, child_fid, name, Some(span), false);

        let self_bind = if let Some(ws) = sub.ctx.tree.funcs[child_fid.0 as usize].wrapper_scope {
            if let Some(id) = &func.id {
                let atom = sub.ctx.atoms.intern_str(id.name.as_str());
                Some((ws, atom))
            } else {
                None
            }
        } else {
            None
        };
        let _ = self_bind;

        let empty_stmts: &[Statement<'a>] = &[];
        let body_stmts = func
            .body
            .as_ref()
            .map(|b| b.statements.as_slice())
            .unwrap_or(empty_stmts);

        sub.emit_params_prologue(&func.params);
        sub.emit_root_prologue(body_stmts);
        sub.compile_statements(body_stmts);
        sub.emit_implicit_return();

        let sub_err = sub.error.take();
        let out = sub.into_chunk();
        if let Some(err) = sub_err {
            self.set_err(err);
        }
        out
    }

    fn compile_child_arrow(
        &mut self,
        arrow: &'a ArrowFunctionExpression<'a>,
        name: Option<Atom>,
    ) -> Arc<Chunk> {
        let child_fid = self.ctx.tree.node_funcs[&node_ptr(arrow)];
        let mut sub = FuncEmitter::new(self.ctx, child_fid, name, Some(arrow.span), false);
        sub.emit_params_prologue(&arrow.params);
        match &arrow.body {
            ArrowFunctionBody::FunctionBody(body) => {
                sub.emit_root_prologue(&body.statements);
                sub.compile_statements(&body.statements);
                sub.emit_implicit_return();
            }
            _ => {
                if let Some(expr) = arrow.body.as_expression() {
                    sub.emit_root_prologue(&[]);
                    sub.compile_expr(expr);
                    sub.emit(DecodedOp::Return);
                } else {
                    sub.emit_implicit_return();
                }
            }
        }
        let sub_err = sub.error.take();
        let out = sub.into_chunk();
        if let Some(err) = sub_err {
            self.set_err(err);
        }
        out
    }

    fn emit_implicit_return(&mut self) {
        if self.is_derived_ctor() && !self.is_arrow() {
            self.emit(DecodedOp::This);
            self.emit(DecodedOp::Return);
        } else if let Some(cslot) = self.completion_slot {
            self.emit(DecodedOp::GetLocal(cslot));
            self.emit(DecodedOp::Return);
        } else {
            self.emit(DecodedOp::ConstUndef);
            self.emit(DecodedOp::Return);
        }
    }

    fn into_chunk(self) -> Arc<Chunk> {
        let finfo = &self.ctx.tree.funcs[self.func_id.0 as usize];
        let root_scope = finfo.root_scope;
        let root_env_size = self.ctx.tree.scopes[root_scope.0 as usize].env_size;
        let (source_start, source_end) = if let Some(sp) = self.source_span {
            let start = (sp.start as usize).min(self.ctx.full_source.len());
            let end = (sp.end as usize).min(self.ctx.full_source.len());
            if start <= end {
                (start as u32, end as u32)
            } else {
                (0, 0)
            }
        } else {
            (0, self.ctx.full_source.len() as u32)
        };

        let is_async =
            finfo.is_async() || (finfo.parent_func.is_none() && self.has_emitted_await);
        let start_line = self.chunk_lines.first().map_or(self.cur_line, |&(_, l)| l);
        let lines = if self.chunk_lines.len() > 1 {
            ThinSlice::from_vec(self.chunk_lines)
        } else {
            ThinSlice::default()
        };
        let extras = if lines.is_empty()
            && self.nums.is_empty()
            && self.bigints.is_empty()
            && self.regexes.is_empty()
            && self.templates.is_empty()
            && self.tries.is_empty()
            && self.rest_exclusions.is_empty()
        {
            None
        } else {
            Some(Box::new(ChunkExtras {
                lines,
                nums: ThinSlice::from_vec(self.nums),
                bigints: ThinSlice::from_vec(self.bigints),
                regexes: ThinSlice::from_vec(self.regexes),
                templates: ThinSlice::from_vec(self.templates),
                tries: ThinSlice::from_vec(self.tries),
                rest_exclusions: ThinSlice::from_vec(
                    self.rest_exclusions
                        .into_iter()
                        .map(ThinSlice::from_vec)
                        .collect(),
                ),
            }))
        };
        let mut flags = 0u16;
        if finfo.strict() {
            flags |= CHUNK_STRICT;
        }
        if finfo.is_arrow() {
            flags |= CHUNK_ARROW;
        }
        if is_async {
            flags |= CHUNK_ASYNC;
        }
        if finfo.is_generator() {
            flags |= CHUNK_GENERATOR;
        }
        if finfo.is_derived_ctor() {
            flags |= CHUNK_DERIVED_CTOR;
        }
        if finfo.is_class_ctor() {
            flags |= CHUNK_CLASS_CTOR;
        }
        if finfo.is_method() {
            flags |= CHUNK_METHOD;
        }
        if finfo.uses_arguments() {
            flags |= CHUNK_USES_ARGUMENTS;
        }
        if finfo.has_with() {
            flags |= CHUNK_HAS_WITH;
        }
        if finfo.captures_outer() {
            flags |= CHUNK_CAPTURES_ENV;
        }

        let chunk = Arc::new(Chunk {
            script: self.ctx.script.clone(),
            code: ThinSlice::from_vec(self.code),
            strs: ThinSlice::from_vec(self.strs),
            funcs: ThinSlice::from_vec(self.funcs),
            extras,
            name: self.name,
            source_start,
            source_end,
            start_line,
            param_count: finfo.param_count,
            length: finfo.length,
            local_count: self.max_local,
            root_env_size,
            flags,
        });
        if self.ctx.in_finally_depth == 0 {
            self.ctx.tree.release_scope(root_scope);
        }
        chunk
    }

    fn compile_statements(&mut self, stmts: &'a [Statement<'a>]) {
        for stmt in stmts {
            self.compile_stmt(stmt);
        }
    }

    fn reset_completion_if_tracked(&mut self) {
        if let Some(cslot) = self.completion_slot {
            self.emit(DecodedOp::ConstUndef);
            self.emit(DecodedOp::InitLocal(cslot));
        }
    }

    fn emit_unwind_range(&mut self, bottom_exclusive: usize) {
        let top = self.control_stack.len();
        let mut idx = top;
        while idx > bottom_exclusive {
            idx -= 1;
            let item = self.control_stack[idx].clone();
            match item {
                ControlItem::DeclEnv | ControlItem::WithEnv => {
                    self.emit(DecodedOp::PopEnv);
                }
                ControlItem::TryHandler => {
                    self.emit(DecodedOp::LeaveTry);
                }
                ControlItem::ForOfIterator {
                    iter_local,
                    next_local,
                } => {
                    self.emit(DecodedOp::GetLocal(iter_local));
                    let j_skip = self.emit(DecodedOp::JumpIfUndef(0));
                    self.emit(DecodedOp::GetLocal(iter_local));
                    self.emit(DecodedOp::GetLocal(next_local));
                    self.emit(DecodedOp::IteratorClose);
                    let end = self.here();
                    self.patch_jump(j_skip, end);
                }
                ControlItem::Finally {
                    finalizer,
                    saved_scope_len,
                    saved_env_depth,
                } => {
                    let full_controls = self.control_stack.clone();
                    let full_scopes = self.scope_stack.clone();
                    let full_env_depth = self.env_depth;
                    let full_stack_depth = self.stack_depth;

                    self.control_stack.truncate(idx);
                    self.scope_stack.truncate(saved_scope_len);
                    self.env_depth = saved_env_depth;

                    self.ctx.in_finally_depth += 1;
                    self.compile_block_direct(finalizer);
                    self.ctx.in_finally_depth -= 1;

                    self.control_stack = full_controls;
                    self.scope_stack = full_scopes;
                    self.env_depth = full_env_depth;
                    self.stack_depth = full_stack_depth;
                }
                ControlItem::Breakable { .. } => {}
            }
        }
    }

    fn compile_stmt(&mut self, stmt: &'a Statement<'a>) {
        self.set_span(stmt.span());
        let entry_depth = self.stack_depth;

        if !matches!(
            stmt,
            Statement::LabeledStatement(_)
                | Statement::WhileStatement(_)
                | Statement::DoWhileStatement(_)
                | Statement::ForStatement(_)
                | Statement::ForInStatement(_)
                | Statement::ForOfStatement(_)
                | Statement::SwitchStatement(_)
        ) && !self.pending_labels.is_empty()
        {
            let labels = std::mem::take(&mut self.pending_labels);
            self.control_stack.push(ControlItem::Breakable {
                labels,
                is_loop: false,
                break_jumps: Vec::new(),
                continue_jumps: Vec::new(),
            });
            self.compile_stmt_inner(stmt);
            if let Some(ControlItem::Breakable { break_jumps, .. }) = self.control_stack.pop() {
                let end = self.here();
                for j in break_jumps {
                    self.patch_jump(j, end);
                }
            }
            self.stack_depth = entry_depth;
            return;
        }

        self.compile_stmt_inner(stmt);
        self.stack_depth = entry_depth;
    }

    fn compile_block_direct(&mut self, blk: &'a BlockStatement<'a>) {
        if let Some(&sid) = self.ctx.tree.node_scopes.get(&node_ptr(blk)) {
            self.enter_decl_scope(sid);
            self.hoist_functions_in_list(&blk.body, sid);
            self.compile_statements(&blk.body);
            self.leave_decl_scope(sid);
        } else {
            self.compile_statements(&blk.body);
        }
    }

    fn compile_sub_stmt_maybe_func(&mut self, stmt: &'a Statement<'a>) {
        if let Statement::FunctionDeclaration(_) = stmt {
            if let Some(&sid) = self.ctx.tree.node_scopes.get(&node_ptr(stmt)) {
                self.enter_decl_scope(sid);
                self.hoist_functions_in_list(std::slice::from_ref(stmt), sid);
                self.compile_stmt(stmt);
                self.leave_decl_scope(sid);
                return;
            }
        }
        self.compile_stmt(stmt);
    }

    fn compile_stmt_inner(&mut self, stmt: &'a Statement<'a>) {
        match stmt {
            Statement::BlockStatement(blk) => {
                self.compile_block_direct(blk);
            }
            Statement::EmptyStatement(_) | Statement::DebuggerStatement(_) => {}
            Statement::ExpressionStatement(es) => {
                self.compile_expr(&es.expression);
                if let Some(cslot) = self.completion_slot {
                    self.emit(DecodedOp::InitLocal(cslot));
                } else {
                    self.emit(DecodedOp::Pop);
                }
            }
            Statement::IfStatement(ifs) => {
                self.reset_completion_if_tracked();
                let base = self.stack_depth;
                self.compile_expr(&ifs.test);
                let j_false = self.emit(DecodedOp::JumpIfFalse(0));
                self.compile_sub_stmt_maybe_func(&ifs.consequent);
                if let Some(alt) = &ifs.alternate {
                    let j_end = self.emit(DecodedOp::Jump(0));
                    let else_ip = self.here();
                    self.patch_jump(j_false, else_ip);
                    self.stack_depth = base;
                    self.compile_sub_stmt_maybe_func(alt);
                    let end_ip = self.here();
                    self.patch_jump(j_end, end_ip);
                } else {
                    let end_ip = self.here();
                    self.patch_jump(j_false, end_ip);
                }
                self.stack_depth = base;
            }
            Statement::LabeledStatement(ls) => {
                let atom = self.ctx.atoms.intern_str(ls.label.name.as_str());
                self.pending_labels.push(atom);
                self.compile_stmt(&ls.body);
            }
            Statement::WhileStatement(ws) => {
                self.reset_completion_if_tracked();
                let labels = std::mem::take(&mut self.pending_labels);
                self.control_stack.push(ControlItem::Breakable {
                    labels,
                    is_loop: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });
                let loop_top = self.here();
                self.compile_expr(&ws.test);
                let j_exit = self.emit(DecodedOp::JumpIfFalse(0));
                self.compile_stmt(&ws.body);
                self.emit(DecodedOp::Jump(loop_top as i32));
                let exit_ip = self.here();
                self.patch_jump(j_exit, exit_ip);
                if let Some(ControlItem::Breakable {
                    break_jumps,
                    continue_jumps,
                    ..
                }) = self.control_stack.pop()
                {
                    for j in continue_jumps {
                        self.patch_jump(j, loop_top);
                    }
                    for j in break_jumps {
                        self.patch_jump(j, exit_ip);
                    }
                }
            }
            Statement::DoWhileStatement(dws) => {
                self.reset_completion_if_tracked();
                let labels = std::mem::take(&mut self.pending_labels);
                self.control_stack.push(ControlItem::Breakable {
                    labels,
                    is_loop: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });
                let body_top = self.here();
                self.compile_stmt(&dws.body);
                let cond_ip = self.here();
                self.compile_expr(&dws.test);
                self.emit(DecodedOp::JumpIfTrue(body_top as i32));
                let exit_ip = self.here();
                if let Some(ControlItem::Breakable {
                    break_jumps,
                    continue_jumps,
                    ..
                }) = self.control_stack.pop()
                {
                    for j in continue_jumps {
                        self.patch_jump(j, cond_ip);
                    }
                    for j in break_jumps {
                        self.patch_jump(j, exit_ip);
                    }
                }
            }
            Statement::ForStatement(fs) => {
                self.reset_completion_if_tracked();
                let labels = std::mem::take(&mut self.pending_labels);
                let fscope = self.ctx.tree.node_scopes[&node_ptr(fs.as_ref())];
                let loop_env_size = self.ctx.tree.scopes[fscope.0 as usize].env_size;
                self.enter_decl_scope(fscope);

                if let Some(init) = &fs.init {
                    match init {
                        ForStatementInit::VariableDeclaration(decl) => {
                            self.compile_var_decl(decl);
                        }
                        _ => {
                            if let Some(expr) = init.as_expression() {
                                self.compile_expr(expr);
                                self.emit(DecodedOp::Pop);
                            }
                        }
                    }
                }

                self.control_stack.push(ControlItem::Breakable {
                    labels,
                    is_loop: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });

                let cond_ip = self.here();
                let j_exit = if let Some(test) = &fs.test {
                    self.compile_expr(test);
                    Some(self.emit(DecodedOp::JumpIfFalse(0)))
                } else {
                    None
                };

                self.compile_stmt(&fs.body);

                let update_ip = self.here();
                if loop_env_size > 0 {
                    self.emit(DecodedOp::CloneEnv(loop_env_size));
                }
                if let Some(upd) = &fs.update {
                    self.compile_expr(upd);
                    self.emit(DecodedOp::Pop);
                }
                self.emit(DecodedOp::Jump(cond_ip as i32));

                let exit_ip = self.here();
                if let Some(jx) = j_exit {
                    self.patch_jump(jx, exit_ip);
                }
                if let Some(ControlItem::Breakable {
                    break_jumps,
                    continue_jumps,
                    ..
                }) = self.control_stack.pop()
                {
                    for j in continue_jumps {
                        self.patch_jump(j, update_ip);
                    }
                    for j in break_jumps {
                        self.patch_jump(j, exit_ip);
                    }
                }
                self.leave_decl_scope(fscope);
            }
            Statement::ForInStatement(fis) => {
                self.reset_completion_if_tracked();
                let labels = std::mem::take(&mut self.pending_labels);
                if let ForStatementLeft::VariableDeclaration(decl) = &fis.left {
                    if decl.kind.is_var() && !self.strict() {
                        if let Some(d0) = decl.declarations.first() {
                            if let Some(init_e) = &d0.init {
                                let hint = d0
                                    .id
                                    .get_binding_identifier()
                                    .map(|id| self.ctx.atoms.intern_str(id.name.as_str()));
                                self.compile_expr_named(init_e, hint);
                                self.compile_binding_pattern(&d0.id, BindMode::Assign);
                            }
                        }
                    }
                }

                self.compile_expr(&fis.right);
                self.emit(DecodedOp::ForInKeys);
                let keys_local = self.alloc_temp();
                let len_local = self.alloc_temp();
                let idx_local = self.alloc_temp();

                self.emit(DecodedOp::InitLocal(keys_local));
                self.emit(DecodedOp::GetLocal(keys_local));
                self.emit_get_prop(ATOM_LENGTH);
                self.emit(DecodedOp::InitLocal(len_local));
                self.emit(DecodedOp::ConstInt(0));
                self.emit(DecodedOp::InitLocal(idx_local));

                let fscope = self.ctx.tree.node_scopes[&node_ptr(fis.as_ref())];
                let loop_env_size = self.ctx.tree.scopes[fscope.0 as usize].env_size;
                self.enter_decl_scope(fscope);

                self.control_stack.push(ControlItem::Breakable {
                    labels,
                    is_loop: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });

                let loop_top = self.here();
                self.emit(DecodedOp::GetLocal(idx_local));
                self.emit(DecodedOp::GetLocal(len_local));
                self.emit(DecodedOp::Lt);
                let j_exit = self.emit(DecodedOp::JumpIfFalse(0));

                if loop_env_size > 0 {
                    self.emit(DecodedOp::CloneEnv(loop_env_size));
                }

                self.emit(DecodedOp::GetLocal(keys_local));
                self.emit(DecodedOp::GetLocal(idx_local));
                self.emit(DecodedOp::GetElem);
                self.compile_for_left_assign(&fis.left);

                self.compile_stmt(&fis.body);

                let cont_ip = self.here();
                self.emit(DecodedOp::GetLocal(idx_local));
                self.emit(DecodedOp::Inc);
                self.emit(DecodedOp::InitLocal(idx_local));
                self.emit(DecodedOp::Jump(loop_top as i32));

                let exit_ip = self.here();
                self.patch_jump(j_exit, exit_ip);
                if let Some(ControlItem::Breakable {
                    break_jumps,
                    continue_jumps,
                    ..
                }) = self.control_stack.pop()
                {
                    for j in continue_jumps {
                        self.patch_jump(j, cont_ip);
                    }
                    for j in break_jumps {
                        self.patch_jump(j, exit_ip);
                    }
                }
                self.leave_decl_scope(fscope);

                self.free_temp(idx_local);
                self.free_temp(len_local);
                self.free_temp(keys_local);
            }
            Statement::ForOfStatement(fos) => {
                self.reset_completion_if_tracked();
                let labels = std::mem::take(&mut self.pending_labels);
                self.compile_expr(&fos.right);
                if fos.r#await {
                    self.emit(DecodedOp::GetAsyncIterator);
                } else {
                    self.emit(DecodedOp::GetIterator);
                }

                let iter_local = self.alloc_temp();
                let next_local = self.alloc_temp();
                let res_local = self.alloc_temp();
                let exc_local = self.alloc_temp();

                self.emit(DecodedOp::InitLocal(next_local));
                self.emit(DecodedOp::InitLocal(iter_local));

                self.control_stack.push(ControlItem::ForOfIterator {
                    iter_local,
                    next_local,
                });

                let try_stack_depth = self.stack_depth as u16;
                let try_env_depth = self.env_depth;
                let try_idx = self.tries.len() as u16;
                self.tries.push(TryEntry {
                    catch_ip: None,
                    finally_ip: None,
                    stack_depth: try_stack_depth,
                    env_depth: try_env_depth,
                });
                self.emit(DecodedOp::EnterTry(try_idx));
                self.control_stack.push(ControlItem::TryHandler);

                let fscope = self.ctx.tree.node_scopes[&node_ptr(fos.as_ref())];
                let loop_env_size = self.ctx.tree.scopes[fscope.0 as usize].env_size;
                self.enter_decl_scope(fscope);

                self.control_stack.push(ControlItem::Breakable {
                    labels,
                    is_loop: true,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });

                let loop_top = self.here();
                self.emit(DecodedOp::GetLocal(iter_local));
                self.emit(DecodedOp::GetLocal(next_local));
                self.emit(DecodedOp::IteratorNext);
                self.emit(DecodedOp::InitLocal(res_local));
                self.emit(DecodedOp::Pop);
                self.emit(DecodedOp::Pop);

                if fos.r#await {
                    self.emit(DecodedOp::GetLocal(res_local));
                    self.emit(DecodedOp::Await);
                    self.emit(DecodedOp::InitLocal(res_local));
                }

                self.emit(DecodedOp::GetLocal(res_local));
                self.emit_get_prop(ATOM_DONE);
                let j_exhausted = self.emit(DecodedOp::JumpIfTrue(0));

                if loop_env_size > 0 {
                    self.emit(DecodedOp::CloneEnv(loop_env_size));
                }

                self.emit(DecodedOp::GetLocal(res_local));
                self.emit_get_prop(ATOM_VALUE);
                self.compile_for_left_assign(&fos.left);

                self.compile_stmt(&fos.body);
                self.emit(DecodedOp::Jump(loop_top as i32));

                let exhausted_ip = self.here();
                self.patch_jump(j_exhausted, exhausted_ip);
                self.emit(DecodedOp::ConstUndef);
                self.emit(DecodedOp::InitLocal(iter_local));

                let break_ip = self.here();
                if let Some(ControlItem::Breakable {
                    break_jumps,
                    continue_jumps,
                    ..
                }) = self.control_stack.pop()
                {
                    for j in continue_jumps {
                        self.patch_jump(j, loop_top);
                    }
                    for j in break_jumps {
                        self.patch_jump(j, break_ip);
                    }
                }

                self.leave_decl_scope(fscope);

                let popped_try = self.control_stack.pop();
                debug_assert!(matches!(popped_try, Some(ControlItem::TryHandler)));
                self.emit(DecodedOp::LeaveTry);

                let popped_iter = self.control_stack.pop();
                debug_assert!(matches!(popped_iter, Some(ControlItem::ForOfIterator { .. })));

                self.emit(DecodedOp::GetLocal(iter_local));
                let j_skip_normal_close = self.emit(DecodedOp::JumpIfUndef(0));
                self.emit(DecodedOp::GetLocal(iter_local));
                self.emit(DecodedOp::GetLocal(next_local));
                self.emit(DecodedOp::IteratorClose);
                let j_over_catch = self.emit(DecodedOp::Jump(0));

                let catch_ip = self.here();
                self.tries[try_idx as usize].catch_ip = Some(catch_ip as u32);
                self.stack_depth = (try_stack_depth as i32) + 1;
                self.emit(DecodedOp::InitLocal(exc_local));

                self.emit(DecodedOp::GetLocal(iter_local));
                let j_skip_exc_close = self.emit(DecodedOp::JumpIfUndef(0));

                let inner_try_idx = self.tries.len() as u16;
                self.tries.push(TryEntry {
                    catch_ip: None,
                    finally_ip: None,
                    stack_depth: try_stack_depth,
                    env_depth: try_env_depth,
                });
                self.emit(DecodedOp::EnterTry(inner_try_idx));
                self.emit(DecodedOp::GetLocal(iter_local));
                self.emit(DecodedOp::GetLocal(next_local));
                self.emit(DecodedOp::IteratorClose);
                self.emit(DecodedOp::LeaveTry);
                let j_after_inner = self.emit(DecodedOp::Jump(0));

                let inner_catch = self.here();
                self.tries[inner_try_idx as usize].catch_ip = Some(inner_catch as u32);
                self.stack_depth = (try_stack_depth as i32) + 1;
                self.emit(DecodedOp::Pop);

                let rethrow_ip = self.here();
                self.patch_jump(j_skip_exc_close, rethrow_ip);
                self.patch_jump(j_after_inner, rethrow_ip);
                self.emit(DecodedOp::GetLocal(exc_local));
                self.emit(DecodedOp::Throw);

                let end_ip = self.here();
                self.patch_jump(j_skip_normal_close, end_ip);
                self.patch_jump(j_over_catch, end_ip);
                self.stack_depth = try_stack_depth as i32;

                self.free_temp(exc_local);
                self.free_temp(res_local);
                self.free_temp(next_local);
                self.free_temp(iter_local);
            }
            Statement::SwitchStatement(ss) => {
                self.reset_completion_if_tracked();
                let labels = std::mem::take(&mut self.pending_labels);
                self.compile_expr(&ss.discriminant);
                let disc_local = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(disc_local));

                let sscope = self.ctx.tree.node_scopes[&node_ptr(ss.as_ref())];
                self.enter_decl_scope(sscope);
                for c in &ss.cases {
                    self.hoist_functions_in_list(&c.consequent, sscope);
                }

                self.control_stack.push(ControlItem::Breakable {
                    labels,
                    is_loop: false,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });

                let mut case_jumps: Vec<Option<usize>> = vec![None; ss.cases.len()];
                let mut default_idx: Option<usize> = None;

                for (i, c) in ss.cases.iter().enumerate() {
                    if let Some(test_expr) = &c.test {
                        self.emit(DecodedOp::GetLocal(disc_local));
                        self.compile_expr(test_expr);
                        self.emit(DecodedOp::StrictEq);
                        case_jumps[i] = Some(self.emit(DecodedOp::JumpIfTrue(0)));
                    } else {
                        default_idx = Some(i);
                    }
                }

                let default_or_end_jump = self.emit(DecodedOp::Jump(0));

                for (i, c) in ss.cases.iter().enumerate() {
                    let clause_ip = self.here();
                    if let Some(cj) = case_jumps[i] {
                        self.patch_jump(cj, clause_ip);
                    }
                    if default_idx == Some(i) {
                        self.patch_jump(default_or_end_jump, clause_ip);
                    }
                    self.compile_statements(&c.consequent);
                }

                let end_ip = self.here();
                if default_idx.is_none() {
                    self.patch_jump(default_or_end_jump, end_ip);
                }
                if let Some(ControlItem::Breakable { break_jumps, .. }) = self.control_stack.pop() {
                    for j in break_jumps {
                        self.patch_jump(j, end_ip);
                    }
                }

                self.leave_decl_scope(sscope);
                self.free_temp(disc_local);
            }
            Statement::BreakStatement(bs) => {
                let target_label = bs
                    .label
                    .as_ref()
                    .map(|l| self.ctx.atoms.intern_str(l.name.as_str()));
                let found_idx = self.control_stack.iter().rposition(|item| match item {
                    ControlItem::Breakable { labels, .. } => match target_label {
                        Some(lbl) => labels.contains(&lbl),
                        None => true,
                    },
                    _ => false,
                });
                if let Some(bidx) = found_idx {
                    self.emit_unwind_range(bidx + 1);
                    let j = self.emit(DecodedOp::Jump(0));
                    if let ControlItem::Breakable { break_jumps, .. } = &mut self.control_stack[bidx]
                    {
                        break_jumps.push(j);
                    }
                } else {
                    self.set_err("SyntaxError: Illegal break statement");
                }
            }
            Statement::ContinueStatement(cs) => {
                let target_label = cs
                    .label
                    .as_ref()
                    .map(|l| self.ctx.atoms.intern_str(l.name.as_str()));
                let found_idx = self.control_stack.iter().rposition(|item| match item {
                    ControlItem::Breakable {
                        labels, is_loop, ..
                    } if *is_loop => match target_label {
                        Some(lbl) => labels.contains(&lbl),
                        None => true,
                    },
                    _ => false,
                });
                if let Some(bidx) = found_idx {
                    self.emit_unwind_range(bidx + 1);
                    let j = self.emit(DecodedOp::Jump(0));
                    if let ControlItem::Breakable { continue_jumps, .. } =
                        &mut self.control_stack[bidx]
                    {
                        continue_jumps.push(j);
                    }
                } else {
                    self.set_err("SyntaxError: Illegal continue statement");
                }
            }
            Statement::ReturnStatement(rs) => {
                if self.ctx.tree.funcs[self.func_id.0 as usize].parent_func.is_none()
                    && !self.ctx.tree.funcs[self.func_id.0 as usize].can_bind_arguments()
                {
                    self.set_err("SyntaxError: Illegal return statement");
                    return;
                }
                if let Some(arg) = &rs.argument {
                    self.compile_expr(arg);
                    if self.is_async() && self.is_generator() {
                        self.emit(DecodedOp::Await);
                    }
                    if self.is_derived_ctor() && !self.is_arrow() {
                        let base = self.stack_depth;
                        self.emit(DecodedOp::Dup);
                        let j_undef = self.emit(DecodedOp::JumpIfUndef(0));
                        let j_ok = self.emit(DecodedOp::Jump(0));
                        let undef_ip = self.here();
                        self.patch_jump(j_undef, undef_ip);
                        self.stack_depth = base;
                        self.emit(DecodedOp::Pop);
                        self.emit(DecodedOp::This);
                        let ok_ip = self.here();
                        self.patch_jump(j_ok, ok_ip);
                        self.stack_depth = base;
                    }
                } else if self.is_derived_ctor() && !self.is_arrow() {
                    self.emit(DecodedOp::This);
                } else {
                    self.emit(DecodedOp::ConstUndef);
                }

                if self.control_stack.is_empty() {
                    self.emit(DecodedOp::Return);
                } else {
                    let ret_tmp = self.alloc_temp();
                    self.emit(DecodedOp::InitLocal(ret_tmp));
                    self.emit_unwind_range(0);
                    self.emit(DecodedOp::GetLocal(ret_tmp));
                    self.emit(DecodedOp::Return);
                    self.free_temp(ret_tmp);
                }
            }
            Statement::ThrowStatement(ts) => {
                self.compile_expr(&ts.argument);
                self.emit(DecodedOp::Throw);
            }
            Statement::WithStatement(ws) => {
                self.compile_expr(&ws.object);
                let wscope = self.ctx.tree.node_scopes[&node_ptr(ws.as_ref())];
                let wenv_size = self.ctx.tree.scopes[wscope.0 as usize].env_size;
                let obj_tmp = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(obj_tmp));

                if wenv_size > 0 {
                    self.emit(DecodedOp::PushEnv(wenv_size));
                    self.env_depth += 1;
                    self.control_stack.push(ControlItem::DeclEnv);
                }
                self.scope_stack.push(wscope);

                if let Some(wsyn) = self.ctx.tree.scopes[wscope.0 as usize].with_obj_syn {
                    let wrb = self.resolve_in_exact_scope(wscope, BindingKey::Synthetic(wsyn));
                    self.emit(DecodedOp::GetLocal(obj_tmp));
                    self.emit_store_resolved(wrb, BindMode::Init, ATOM_EMPTY);
                }

                self.emit(DecodedOp::GetLocal(obj_tmp));
                self.free_temp(obj_tmp);
                self.emit(DecodedOp::PushWithEnv);
                self.env_depth += 1;
                self.control_stack.push(ControlItem::WithEnv);

                self.compile_stmt(&ws.body);

                let popped = self.control_stack.pop();
                debug_assert!(matches!(popped, Some(ControlItem::WithEnv)));
                self.emit(DecodedOp::PopEnv);
                self.env_depth -= 1;

                self.scope_stack.pop();
                if self.ctx.in_finally_depth == 0 {
                    self.ctx.tree.release_scope(wscope);
                }
                if wenv_size > 0 {
                    let popped_d = self.control_stack.pop();
                    debug_assert!(matches!(popped_d, Some(ControlItem::DeclEnv)));
                    self.emit(DecodedOp::PopEnv);
                    self.env_depth -= 1;
                }
            }
            Statement::TryStatement(ts) => {
                self.reset_completion_if_tracked();
                self.compile_try_stmt(ts);
            }
            Statement::VariableDeclaration(decl) => {
                self.compile_var_decl(decl);
            }
            Statement::FunctionDeclaration(func) => {
                if !func.is_typescript_syntax() && !self.strict() {
                    if let Some(id) = &func.id {
                        let atom = self.ctx.atoms.intern_str(id.name.as_str());
                        let cur_sid = self.current_scope();
                        let root_sid = self.ctx.tree.funcs[self.func_id.0 as usize].root_scope;
                        if cur_sid != root_sid
                            && self
                                .ctx
                                .tree
                                .annex_b_hoisted
                                .contains(&(self.func_id, atom))
                        {
                            let block_rb =
                                self.resolve_in_exact_scope(cur_sid, BindingKey::Ident(atom));
                            let root_rb =
                                self.resolve_in_exact_scope(root_sid, BindingKey::Ident(atom));
                            self.emit_get_resolved(block_rb);
                            self.emit_store_resolved(root_rb, BindMode::Assign, atom);
                            self.emit(DecodedOp::Pop);
                        }
                    }
                }
            }
            Statement::ClassDeclaration(cls) => {
                if !cls.declare {
                    self.compile_class(cls, None);
                    if let Some(id) = &cls.id {
                        let atom = self.ctx.atoms.intern_str(id.name.as_str());
                        let cur_sid = self.current_scope();
                        let rb = self.resolve_in_exact_scope(cur_sid, BindingKey::Ident(atom));
                        self.emit_store_resolved(rb, BindMode::Init, atom);
                    } else {
                        self.emit(DecodedOp::Pop);
                    }
                }
            }
            Statement::ExportDeclaration(exp) => match &exp.declaration {
                Declaration::VariableDeclaration(decl) => self.compile_var_decl(decl),
                Declaration::ClassDeclaration(cls) if !cls.declare => {
                    self.compile_class(cls, None);
                    if let Some(id) = &cls.id {
                        let atom = self.ctx.atoms.intern_str(id.name.as_str());
                        let cur_sid = self.current_scope();
                        let rb = self.resolve_in_exact_scope(cur_sid, BindingKey::Ident(atom));
                        self.emit_store_resolved(rb, BindMode::Init, atom);
                    } else {
                        self.emit(DecodedOp::Pop);
                    }
                }
                _ => {}
            },
            Statement::ExportDefaultDeclaration(exp) => match &exp.declaration {
                ExportDefaultDeclarationKind::FunctionDeclaration(func)
                    if !func.is_typescript_syntax() =>
                {
                    if func.id.is_none() {
                        let chunk =
                            self.compile_child_function(func, Some(ATOM_DEFAULT), Some(func.span));
                        let idx = self.add_child_chunk(chunk);
                        self.emit(DecodedOp::Closure(idx));
                        if let Some(cslot) = self.completion_slot {
                            self.emit(DecodedOp::InitLocal(cslot));
                        } else {
                            self.emit(DecodedOp::Pop);
                        }
                    }
                }
                ExportDefaultDeclarationKind::ClassDeclaration(cls) if !cls.declare => {
                    let hint = if cls.id.is_none() {
                        Some(ATOM_DEFAULT)
                    } else {
                        None
                    };
                    self.compile_class(cls, hint);
                    if let Some(id) = &cls.id {
                        let atom = self.ctx.atoms.intern_str(id.name.as_str());
                        let cur_sid = self.current_scope();
                        let rb = self.resolve_in_exact_scope(cur_sid, BindingKey::Ident(atom));
                        self.emit_store_resolved(rb, BindMode::Init, atom);
                    } else if let Some(cslot) = self.completion_slot {
                        self.emit(DecodedOp::InitLocal(cslot));
                    } else {
                        self.emit(DecodedOp::Pop);
                    }
                }
                _ => {
                    if let Some(expr) = exp.declaration.as_expression() {
                        self.compile_expr_named(expr, Some(ATOM_DEFAULT));
                        if let Some(cslot) = self.completion_slot {
                            self.emit(DecodedOp::InitLocal(cslot));
                        } else {
                            self.emit(DecodedOp::Pop);
                        }
                    }
                }
            },
            _ => {}
        }
    }

    fn compile_try_stmt(&mut self, ts: &'a TryStatement<'a>) {
        let base_stack = self.stack_depth as u16;
        let base_env = self.env_depth;

        if let Some(finalizer) = &ts.finalizer {
            let saved_scope_len = self.scope_stack.len();
            let saved_env_depth = self.env_depth;
            self.control_stack.push(ControlItem::Finally {
                finalizer,
                saved_scope_len,
                saved_env_depth,
            });

            let outer_try_idx = self.tries.len() as u16;
            self.tries.push(TryEntry {
                catch_ip: None,
                finally_ip: None,
                stack_depth: base_stack,
                env_depth: base_env,
            });
            self.emit(DecodedOp::EnterTry(outer_try_idx));
            self.control_stack.push(ControlItem::TryHandler);

            if let Some(handler) = &ts.handler {
                self.compile_try_catch_pair(&ts.block, handler, base_stack, base_env);
            } else {
                self.compile_block_direct(&ts.block);
            }

            let p_try = self.control_stack.pop();
            debug_assert!(matches!(p_try, Some(ControlItem::TryHandler)));
            self.emit(DecodedOp::LeaveTry);

            let p_fin = self.control_stack.pop();
            debug_assert!(matches!(p_fin, Some(ControlItem::Finally { .. })));

            let j_normal = self.emit(DecodedOp::Jump(0));

            let outer_catch_ip = self.here();
            self.tries[outer_try_idx as usize].catch_ip = Some(outer_catch_ip as u32);
            self.stack_depth = (base_stack as i32) + 1;
            let exc_tmp = self.alloc_temp();
            self.emit(DecodedOp::InitLocal(exc_tmp));
            self.ctx.in_finally_depth += 1;
            self.compile_block_direct(finalizer);
            self.ctx.in_finally_depth -= 1;
            self.emit(DecodedOp::GetLocal(exc_tmp));
            self.emit(DecodedOp::Throw);
            self.free_temp(exc_tmp);

            let normal_fin_ip = self.here();
            self.patch_jump(j_normal, normal_fin_ip);
            self.stack_depth = base_stack as i32;
            self.compile_block_direct(finalizer);
        } else if let Some(handler) = &ts.handler {
            self.compile_try_catch_pair(&ts.block, handler, base_stack, base_env);
        } else {
            self.compile_block_direct(&ts.block);
        }
    }

    fn compile_try_catch_pair(
        &mut self,
        try_blk: &'a BlockStatement<'a>,
        handler: &'a CatchClause<'a>,
        base_stack: u16,
        base_env: u16,
    ) {
        let try_idx = self.tries.len() as u16;
        self.tries.push(TryEntry {
            catch_ip: None,
            finally_ip: None,
            stack_depth: base_stack,
            env_depth: base_env,
        });
        self.emit(DecodedOp::EnterTry(try_idx));
        self.control_stack.push(ControlItem::TryHandler);

        self.compile_block_direct(try_blk);

        let p_try = self.control_stack.pop();
        debug_assert!(matches!(p_try, Some(ControlItem::TryHandler)));
        self.emit(DecodedOp::LeaveTry);
        let j_after_catch = self.emit(DecodedOp::Jump(0));

        let catch_ip = self.here();
        self.tries[try_idx as usize].catch_ip = Some(catch_ip as u32);
        self.stack_depth = (base_stack as i32) + 1;

        let cscope = self.ctx.tree.node_scopes[&node_ptr(handler)];
        if let Some(param) = &handler.param {
            let exc_tmp = self.alloc_temp();
            self.emit(DecodedOp::InitLocal(exc_tmp));
            self.enter_decl_scope(cscope);
            self.emit(DecodedOp::GetLocal(exc_tmp));
            self.compile_binding_pattern(&param.pattern, BindMode::Init);
            self.free_temp(exc_tmp);
        } else {
            self.emit(DecodedOp::Pop);
            self.enter_decl_scope(cscope);
        }

        self.compile_block_direct(&handler.body);
        self.leave_decl_scope(cscope);

        let end_ip = self.here();
        self.patch_jump(j_after_catch, end_ip);
        self.stack_depth = base_stack as i32;
    }

    fn compile_for_left_assign(&mut self, left: &'a ForStatementLeft<'a>) {
        match left {
            ForStatementLeft::VariableDeclaration(decl) => {
                let mode = if decl.kind.is_var() {
                    BindMode::Assign
                } else {
                    BindMode::Init
                };
                if let Some(d0) = decl.declarations.first() {
                    self.compile_binding_pattern(&d0.id, mode);
                } else {
                    self.emit(DecodedOp::Pop);
                }
            }
            _ => {
                if let Some(target) = left.as_assignment_target() {
                    self.compile_assign_value_to_target(target);
                    self.emit(DecodedOp::Pop);
                } else {
                    self.emit(DecodedOp::Pop);
                }
            }
        }
    }

    fn compile_var_decl(&mut self, decl: &'a VariableDeclaration<'a>) {
        if decl.declare {
            return;
        }
        let is_var = decl.kind.is_var();
        let mode = if is_var {
            BindMode::Assign
        } else {
            BindMode::Init
        };
        for d in &decl.declarations {
            if let Some(init) = &d.init {
                let hint = d
                    .id
                    .get_binding_identifier()
                    .map(|id| self.ctx.atoms.intern_str(id.name.as_str()));
                self.compile_expr_named(init, hint);
                self.compile_binding_pattern(&d.id, mode);
            } else if !is_var {
                self.emit(DecodedOp::ConstUndef);
                self.compile_binding_pattern(&d.id, BindMode::Init);
            }
        }
    }

    fn compile_binding_pattern(&mut self, pat: &'a BindingPattern<'a>, mode: BindMode) {
        match pat {
            BindingPattern::BindingIdentifier(id) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = if mode == BindMode::Init {
                    self.resolve_in_exact_scope(self.current_scope(), BindingKey::Ident(atom))
                } else {
                    self.resolve_key(BindingKey::Ident(atom))
                };
                self.emit_store_resolved(rb, mode, atom);
                if mode == BindMode::Assign {
                    self.emit(DecodedOp::Pop);
                }
            }
            BindingPattern::AssignmentPattern(ap) => {
                let base = self.stack_depth;
                self.emit(DecodedOp::Dup);
                let j_undef = self.emit(DecodedOp::JumpIfUndef(0));
                let j_done = self.emit(DecodedOp::Jump(0));
                let def_ip = self.here();
                self.patch_jump(j_undef, def_ip);
                self.stack_depth = base;
                self.emit(DecodedOp::Pop);
                let hint = ap
                    .left
                    .get_binding_identifier()
                    .map(|id| self.ctx.atoms.intern_str(id.name.as_str()));
                self.compile_expr_named(&ap.right, hint);
                let done_ip = self.here();
                self.patch_jump(j_done, done_ip);
                self.stack_depth = base;
                self.compile_binding_pattern(&ap.left, mode);
            }
            BindingPattern::ObjectPattern(obj) => {
                self.compile_object_binding_pattern(obj, mode);
            }
            BindingPattern::ArrayPattern(arr) => {
                self.compile_array_binding_pattern(arr, mode);
            }
        }
    }

    fn emit_require_object_coercible(&mut self) {
        let base = self.stack_depth;
        self.emit(DecodedOp::Dup);
        let j_ok = self.emit(DecodedOp::JumpIfNotNullish(0));
        self.emit_get_prop(ATOM_EMPTY);
        let ok_ip = self.here();
        self.patch_jump(j_ok, ok_ip);
        self.stack_depth = base;
    }

    fn property_key_static_atom(&mut self, key: &'a PropertyKey<'a>) -> Option<Atom> {
        key.literal_name()
            .map(|spn| intern_js_str(self.ctx.atoms, spn.as_js_str()))
    }

    fn compile_object_binding_pattern(&mut self, obj: &'a ObjectPattern<'a>, mode: BindMode) {
        self.emit_require_object_coercible();
        let src_local = self.alloc_temp();
        self.emit(DecodedOp::InitLocal(src_local));

        let has_computed = obj.properties.iter().any(|p| p.key.is_computed());
        let dyn_keys_local = if obj.rest.is_some() && has_computed {
            let dk = self.alloc_temp();
            self.emit(DecodedOp::NewArray(0));
            self.emit(DecodedOp::InitLocal(dk));
            Some(dk)
        } else {
            None
        };
        let mut static_excl: Vec<Atom> = Vec::new();

        for prop in &obj.properties {
            if let Some(atom) = self.property_key_static_atom(&prop.key) {
                if let Some(dk) = dyn_keys_local {
                    self.emit(DecodedOp::GetLocal(dk));
                    self.emit_atom_str(atom);
                    self.emit(DecodedOp::ArrayPush);
                    self.emit(DecodedOp::Pop);
                } else if obj.rest.is_some() {
                    static_excl.push(atom);
                }
                self.emit(DecodedOp::GetLocal(src_local));
                self.emit_get_prop(atom);
            } else if let Some(kexpr) = prop.key.as_expression() {
                let key_tmp = self.alloc_temp();
                self.compile_expr(kexpr);
                self.emit(DecodedOp::InitLocal(key_tmp));
                if let Some(dk) = dyn_keys_local {
                    self.emit(DecodedOp::GetLocal(dk));
                    self.emit(DecodedOp::GetLocal(key_tmp));
                    self.emit(DecodedOp::ArrayPush);
                    self.emit(DecodedOp::Pop);
                }
                self.emit(DecodedOp::GetLocal(src_local));
                self.emit(DecodedOp::GetLocal(key_tmp));
                self.emit(DecodedOp::GetElem);
                self.free_temp(key_tmp);
            } else {
                self.emit(DecodedOp::ConstUndef);
            }
            self.compile_binding_pattern(&prop.value, mode);
        }

        if let Some(rest) = &obj.rest {
            self.emit(DecodedOp::GetLocal(src_local));
            if let Some(dk) = dyn_keys_local {
                self.emit(DecodedOp::GetLocal(dk));
                self.emit(DecodedOp::RestObject(u16::MAX));
                self.free_temp(dk);
            } else {
                let excl_idx = self.rest_exclusions.len() as u16;
                self.rest_exclusions.push(static_excl);
                self.emit(DecodedOp::RestObject(excl_idx));
            }
            self.compile_binding_pattern(&rest.argument, mode);
        }

        self.free_temp(src_local);
    }

    fn emit_iterator_step(
        &mut self,
        iter_local: u16,
        next_local: u16,
        done_local: u16,
        res_local: u16,
    ) {
        let base = self.stack_depth;
        self.emit(DecodedOp::GetLocal(done_local));
        let j_already_done = self.emit(DecodedOp::JumpIfTrue(0));

        self.emit(DecodedOp::GetLocal(iter_local));
        self.emit(DecodedOp::GetLocal(next_local));
        self.emit(DecodedOp::IteratorNext);
        self.emit(DecodedOp::InitLocal(res_local));
        self.emit(DecodedOp::Pop);
        self.emit(DecodedOp::Pop);

        self.emit(DecodedOp::GetLocal(res_local));
        self.emit_get_prop(ATOM_DONE);
        let j_not_done = self.emit(DecodedOp::JumpIfFalse(0));

        self.emit(DecodedOp::ConstTrue);
        self.emit(DecodedOp::InitLocal(done_local));
        let already_ip = self.here();
        self.patch_jump(j_already_done, already_ip);
        self.stack_depth = base;
        self.emit(DecodedOp::ConstUndef);
        let j_end = self.emit(DecodedOp::Jump(0));

        let not_done_ip = self.here();
        self.patch_jump(j_not_done, not_done_ip);
        self.stack_depth = base;
        self.emit(DecodedOp::GetLocal(res_local));
        self.emit_get_prop(ATOM_VALUE);

        let end_ip = self.here();
        self.patch_jump(j_end, end_ip);
        self.stack_depth = base + 1;
    }

    fn emit_iterator_drain_rest(
        &mut self,
        iter_local: u16,
        next_local: u16,
        done_local: u16,
        res_local: u16,
    ) {
        let rest_arr = self.alloc_temp();
        self.emit(DecodedOp::NewArray(0));
        self.emit(DecodedOp::InitLocal(rest_arr));

        let loop_top = self.here();
        self.emit(DecodedOp::GetLocal(done_local));
        let j_done = self.emit(DecodedOp::JumpIfTrue(0));

        self.emit(DecodedOp::GetLocal(iter_local));
        self.emit(DecodedOp::GetLocal(next_local));
        self.emit(DecodedOp::IteratorNext);
        self.emit(DecodedOp::InitLocal(res_local));
        self.emit(DecodedOp::Pop);
        self.emit(DecodedOp::Pop);

        self.emit(DecodedOp::GetLocal(res_local));
        self.emit_get_prop(ATOM_DONE);
        let j_mark_done = self.emit(DecodedOp::JumpIfTrue(0));

        self.emit(DecodedOp::GetLocal(rest_arr));
        self.emit(DecodedOp::GetLocal(res_local));
        self.emit_get_prop(ATOM_VALUE);
        self.emit(DecodedOp::ArrayPush);
        self.emit(DecodedOp::Pop);
        self.emit(DecodedOp::Jump(loop_top as i32));

        let mark_ip = self.here();
        self.patch_jump(j_mark_done, mark_ip);
        self.emit(DecodedOp::ConstTrue);
        self.emit(DecodedOp::InitLocal(done_local));

        let end_ip = self.here();
        self.patch_jump(j_done, end_ip);
        self.emit(DecodedOp::GetLocal(rest_arr));
        self.free_temp(rest_arr);
    }

    fn compile_array_binding_pattern(&mut self, arr: &'a ArrayPattern<'a>, mode: BindMode) {
        self.emit(DecodedOp::GetIterator);
        let iter_local = self.alloc_temp();
        let next_local = self.alloc_temp();
        let done_local = self.alloc_temp();
        let res_local = self.alloc_temp();
        let exc_local = self.alloc_temp();

        self.emit(DecodedOp::InitLocal(next_local));
        self.emit(DecodedOp::InitLocal(iter_local));
        self.emit(DecodedOp::ConstFalse);
        self.emit(DecodedOp::InitLocal(done_local));

        let try_stack = self.stack_depth as u16;
        let try_env = self.env_depth;
        let try_idx = self.tries.len() as u16;
        self.tries.push(TryEntry {
            catch_ip: None,
            finally_ip: None,
            stack_depth: try_stack,
            env_depth: try_env,
        });
        self.emit(DecodedOp::EnterTry(try_idx));
        self.control_stack.push(ControlItem::TryHandler);

        for el in &arr.elements {
            self.emit_iterator_step(iter_local, next_local, done_local, res_local);
            if let Some(sub) = el.as_binding_pattern() {
                self.compile_binding_pattern(sub, mode);
            } else {
                self.emit(DecodedOp::Pop);
            }
        }

        if let Some(rest) = &arr.rest {
            self.emit_iterator_drain_rest(iter_local, next_local, done_local, res_local);
            self.compile_binding_pattern(&rest.argument, mode);
        }

        let p_try = self.control_stack.pop();
        debug_assert!(matches!(p_try, Some(ControlItem::TryHandler)));
        self.emit(DecodedOp::LeaveTry);

        self.emit(DecodedOp::GetLocal(done_local));
        let j_skip_close = self.emit(DecodedOp::JumpIfTrue(0));
        self.emit(DecodedOp::GetLocal(iter_local));
        self.emit(DecodedOp::GetLocal(next_local));
        self.emit(DecodedOp::IteratorClose);
        let j_over_catch = self.emit(DecodedOp::Jump(0));

        let catch_ip = self.here();
        self.tries[try_idx as usize].catch_ip = Some(catch_ip as u32);
        self.stack_depth = (try_stack as i32) + 1;
        self.emit(DecodedOp::InitLocal(exc_local));

        self.emit(DecodedOp::GetLocal(done_local));
        let j_skip_exc_close = self.emit(DecodedOp::JumpIfTrue(0));

        let inner_try = self.tries.len() as u16;
        self.tries.push(TryEntry {
            catch_ip: None,
            finally_ip: None,
            stack_depth: try_stack,
            env_depth: try_env,
        });
        self.emit(DecodedOp::EnterTry(inner_try));
        self.emit(DecodedOp::GetLocal(iter_local));
        self.emit(DecodedOp::GetLocal(next_local));
        self.emit(DecodedOp::IteratorClose);
        self.emit(DecodedOp::LeaveTry);
        let j_after_inner = self.emit(DecodedOp::Jump(0));

        let inner_catch = self.here();
        self.tries[inner_try as usize].catch_ip = Some(inner_catch as u32);
        self.stack_depth = (try_stack as i32) + 1;
        self.emit(DecodedOp::Pop);

        let rethrow_ip = self.here();
        self.patch_jump(j_skip_exc_close, rethrow_ip);
        self.patch_jump(j_after_inner, rethrow_ip);
        self.emit(DecodedOp::GetLocal(exc_local));
        self.emit(DecodedOp::Throw);

        let end_ip = self.here();
        self.patch_jump(j_skip_close, end_ip);
        self.patch_jump(j_over_catch, end_ip);
        self.stack_depth = try_stack as i32;

        self.free_temp(exc_local);
        self.free_temp(res_local);
        self.free_temp(done_local);
        self.free_temp(next_local);
        self.free_temp(iter_local);
    }

    fn compile_expr(&mut self, expr: &'a Expression<'a>) {
        self.compile_expr_named(expr, None);
    }

    fn compile_expr_named(&mut self, expr: &'a Expression<'a>, name_hint: Option<Atom>) {
        self.set_span(expr.span());
        let base_depth = self.stack_depth;

        match expr {
            Expression::ParenthesizedExpression(pe) => {
                self.compile_expr_named(&pe.expression, name_hint);
            }
            Expression::TSAsExpression(e) => {
                self.compile_expr_named(&e.expression, name_hint);
            }
            Expression::TSSatisfiesExpression(e) => {
                self.compile_expr_named(&e.expression, name_hint);
            }
            Expression::TSTypeAssertion(e) => {
                self.compile_expr_named(&e.expression, name_hint);
            }
            Expression::TSNonNullExpression(e) => {
                self.compile_expr_named(&e.expression, name_hint);
            }
            Expression::TSInstantiationExpression(e) => {
                self.compile_expr_named(&e.expression, name_hint);
            }
            Expression::BooleanLiteral(b) => {
                self.emit(if b.value {
                    DecodedOp::ConstTrue
                } else {
                    DecodedOp::ConstFalse
                });
            }
            Expression::NullLiteral(_) => {
                self.emit(DecodedOp::ConstNull);
            }
            Expression::NumericLiteral(n) => {
                self.emit_num(n.value);
            }
            Expression::BigIntLiteral(bi) => {
                let parsed = BigInt::parse_bytes(bi.value.as_bytes(), 10)
                    .unwrap_or_else(|| BigInt::from(0));
                let idx = self.bigints.len() as u16;
                self.bigints.push(Arc::new(parsed));
                self.emit(DecodedOp::ConstBigInt(idx));
            }
            Expression::RegExpLiteral(re) => {
                let pattern = re.regex.pattern.text.as_str().to_string();
                let flags = re.regex.flags.to_string();
                let idx = self.regexes.len() as u16;
                self.regexes.push(RegexConst { pattern, flags });
                self.emit(DecodedOp::ConstRegex(idx));
            }
            Expression::StringLiteral(s) => {
                self.emit_js_str(s.value);
            }
            Expression::TemplateLiteral(tl) => {
                let q0 = tl.quasis[0]
                    .value
                    .cooked
                    .map(js_str_to_shared)
                    .unwrap_or_else(|| SharedStr::from_str(""));
                self.emit_str(q0);
                for (i, sub_expr) in tl.expressions.iter().enumerate() {
                    self.compile_expr(sub_expr);
                    self.emit(DecodedOp::Add);
                    if let Some(qnext) = tl.quasis.get(i + 1) {
                        if let Some(cooked) = qnext.value.cooked {
                            if !cooked.is_empty() {
                                self.emit_js_str(cooked);
                                self.emit(DecodedOp::Add);
                            }
                        }
                    }
                }
            }
            Expression::TaggedTemplateExpression(tt) => {
                self.compile_tagged_template(tt);
            }
            Expression::Identifier(id) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                self.emit_get_resolved(rb);
            }
            Expression::ThisExpression(_) => {
                self.emit(DecodedOp::This);
            }
            Expression::NewTarget(_) => {
                self.emit(DecodedOp::NewTarget);
            }
            Expression::ImportMeta(_) => {
                self.emit(DecodedOp::NewObject);
                let url_atom = self.ctx.atoms.intern_str("url");
                let url_s = SharedStr::from_str(&self.ctx.script.url);
                self.emit_str(url_s);
                self.emit(DecodedOp::InitProp(url_atom));
            }
            Expression::Super(_) => {
                self.emit(DecodedOp::SuperBase);
            }
            Expression::ArrayExpression(arr) => {
                let cap = arr.elements.len().min(u16::MAX as usize) as u16;
                self.emit(DecodedOp::NewArray(cap));
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(sp) => {
                            self.compile_expr(&sp.argument);
                            self.emit(DecodedOp::ArraySpread);
                        }
                        ArrayExpressionElement::Elision(_) => {
                            self.emit(DecodedOp::ConstEmpty);
                            self.emit(DecodedOp::ArrayPush);
                        }
                        _ => {
                            if let Some(e) = el.as_expression() {
                                self.compile_expr(e);
                                self.emit(DecodedOp::ArrayPush);
                            }
                        }
                    }
                }
            }
            Expression::ObjectExpression(obj) => {
                self.compile_object_expr(obj);
            }
            Expression::FunctionExpression(func) => {
                let explicit_name = func
                    .id
                    .as_ref()
                    .map(|id| self.ctx.atoms.intern_str(id.name.as_str()));
                let fn_name = explicit_name.or(name_hint);
                let child_fid = self.ctx.tree.node_funcs[&node_ptr(func.as_ref())];
                let wrap_sid = self.ctx.tree.funcs[child_fid.0 as usize].wrapper_scope;

                if let (Some(ws), Some(ename)) = (wrap_sid, explicit_name) {
                    let w_env_size = self.ctx.tree.scopes[ws.0 as usize].env_size;
                    if w_env_size > 0 {
                        self.enter_decl_scope(ws);
                        let chunk = self.compile_child_function(func, fn_name, Some(func.span));
                        let idx = self.add_child_chunk(chunk);
                        self.emit(DecodedOp::Closure(idx));
                        self.emit(DecodedOp::Dup);
                        let rb = self.resolve_in_exact_scope(ws, BindingKey::Ident(ename));
                        self.emit_store_resolved(rb, BindMode::Init, ename);
                        self.leave_decl_scope(ws);
                    } else {
                        let chunk = self.compile_child_function(func, fn_name, Some(func.span));
                        if self.ctx.in_finally_depth == 0 {
                            self.ctx.tree.release_scope(ws);
                        }
                        let idx = self.add_child_chunk(chunk);
                        self.emit(DecodedOp::Closure(idx));
                    }
                } else {
                    let chunk = self.compile_child_function(func, fn_name, Some(func.span));
                    let idx = self.add_child_chunk(chunk);
                    self.emit(DecodedOp::Closure(idx));
                }
            }
            Expression::ArrowFunctionExpression(arrow) => {
                let chunk = self.compile_child_arrow(arrow, name_hint);
                let idx = self.add_child_chunk(chunk);
                self.emit(DecodedOp::Closure(idx));
            }
            Expression::ClassExpression(cls) => {
                self.compile_class(cls, name_hint);
            }
            Expression::SequenceExpression(seq) => {
                let len = seq.expressions.len();
                if len == 0 {
                    self.emit(DecodedOp::ConstUndef);
                } else {
                    for (i, e) in seq.expressions.iter().enumerate() {
                        self.compile_expr(e);
                        if i + 1 < len {
                            self.emit(DecodedOp::Pop);
                        }
                    }
                }
            }
            Expression::UnaryExpression(ue) => {
                self.compile_unary_expr(ue);
            }
            Expression::UpdateExpression(up) => {
                self.compile_update_expr(up);
            }
            Expression::BinaryExpression(be) => {
                self.compile_expr(&be.left);
                self.compile_expr(&be.right);
                self.emit(Self::binary_op(be.operator));
            }
            Expression::PrivateInExpression(pie) => {
                let pid = self.resolve_private_id(pie.left.name.as_str());
                self.compile_expr(&pie.right);
                self.emit(DecodedOp::HasPrivate(pid));
            }
            Expression::LogicalExpression(le) => {
                self.compile_expr(&le.left);
                self.emit(DecodedOp::Dup);
                let j_short = match le.operator {
                    LogicalOperator::And => self.emit(DecodedOp::JumpIfFalse(0)),
                    LogicalOperator::Or => self.emit(DecodedOp::JumpIfTrue(0)),
                    LogicalOperator::Coalesce => self.emit(DecodedOp::JumpIfNotNullish(0)),
                };
                self.emit(DecodedOp::Pop);
                self.compile_expr(&le.right);
                let end_ip = self.here();
                self.patch_jump(j_short, end_ip);
                self.stack_depth = base_depth + 1;
            }
            Expression::ConditionalExpression(ce) => {
                self.compile_expr(&ce.test);
                let j_false = self.emit(DecodedOp::JumpIfFalse(0));
                self.compile_expr(&ce.consequent);
                let j_end = self.emit(DecodedOp::Jump(0));
                let else_ip = self.here();
                self.patch_jump(j_false, else_ip);
                self.stack_depth = base_depth;
                self.compile_expr(&ce.alternate);
                let end_ip = self.here();
                self.patch_jump(j_end, end_ip);
                self.stack_depth = base_depth + 1;
            }
            Expression::AssignmentExpression(ae) => {
                self.compile_assignment_expr(ae);
            }
            Expression::StaticMemberExpression(sm) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::GetSuperProp(atom));
                } else {
                    self.compile_expr(&sm.object);
                    self.emit_get_prop(atom);
                }
            }
            Expression::ComputedMemberExpression(cm) => {
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetSuperElem);
                } else {
                    self.compile_expr(&cm.object);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetElem);
                }
            }
            Expression::PrivateFieldExpression(pf) => {
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_expr(&pf.object);
                self.emit(DecodedOp::GetPrivate(pid));
            }
            Expression::CallExpression(ce) => {
                self.compile_call_expr(ce);
            }
            Expression::NewExpression(ne) => {
                self.compile_new_expr(ne);
            }
            Expression::ChainExpression(ce) => {
                self.compile_chain_top(&ce.expression, false);
            }
            Expression::AwaitExpression(ae) => {
                self.compile_expr(&ae.argument);
                self.emit(DecodedOp::Await);
            }
            Expression::YieldExpression(ye) => {
                self.compile_yield_expr(ye);
            }
            Expression::ImportExpression(ie) => {
                self.compile_dynamic_import(ie);
            }
            Expression::V8IntrinsicExpression(_)
            | Expression::JSXElement(_)
            | Expression::JSXFragment(_) => {
                self.emit(DecodedOp::ConstUndef);
            }
        }

        if name_hint.is_some()
            && !matches!(
                expr.without_parentheses(),
                Expression::FunctionExpression(_)
                    | Expression::ArrowFunctionExpression(_)
                    | Expression::ClassExpression(_)
            )
            && expr.is_anonymous_function_definition()
        {
            if let Some(hint) = name_hint {
                self.emit(DecodedOp::SetFunctionName(hint));
            }
        }

        debug_assert_eq!(self.stack_depth, base_depth + 1);
    }

    fn binary_op(op: BinaryOperator) -> DecodedOp {
        match op {
            BinaryOperator::Equality => DecodedOp::Eq,
            BinaryOperator::Inequality => DecodedOp::Ne,
            BinaryOperator::StrictEquality => DecodedOp::StrictEq,
            BinaryOperator::StrictInequality => DecodedOp::StrictNe,
            BinaryOperator::LessThan => DecodedOp::Lt,
            BinaryOperator::LessEqualThan => DecodedOp::Le,
            BinaryOperator::GreaterThan => DecodedOp::Gt,
            BinaryOperator::GreaterEqualThan => DecodedOp::Ge,
            BinaryOperator::Addition => DecodedOp::Add,
            BinaryOperator::Subtraction => DecodedOp::Sub,
            BinaryOperator::Multiplication => DecodedOp::Mul,
            BinaryOperator::Division => DecodedOp::Div,
            BinaryOperator::Remainder => DecodedOp::Rem,
            BinaryOperator::Exponential => DecodedOp::Pow,
            BinaryOperator::ShiftLeft => DecodedOp::Shl,
            BinaryOperator::ShiftRight => DecodedOp::Shr,
            BinaryOperator::ShiftRightZeroFill => DecodedOp::Ushr,
            BinaryOperator::BitwiseOR => DecodedOp::BitOr,
            BinaryOperator::BitwiseXOR => DecodedOp::BitXor,
            BinaryOperator::BitwiseAnd => DecodedOp::BitAnd,
            BinaryOperator::In => DecodedOp::In,
            BinaryOperator::Instanceof => DecodedOp::InstanceOf,
        }
    }

    fn compile_object_expr(&mut self, obj: &'a ObjectExpression<'a>) {
        self.emit(DecodedOp::NewObject);
        for prop in &obj.properties {
            match prop {
                ObjectPropertyKind::SpreadProperty(sp) => {
                    self.compile_expr(&sp.argument);
                    self.emit(DecodedOp::ObjectSpread);
                }
                ObjectPropertyKind::ObjectProperty(p) => {
                    if !p.shorthand && p.key.literal_name().is_some_and(|n| n == "__proto__") {
                        self.compile_expr(&p.value);
                        self.emit(DecodedOp::SetProto);
                    } else if let Some(atom) = self.property_key_static_atom(&p.key) {
                        let hint = if p.value.is_anonymous_function_definition() {
                            Some(atom)
                        } else {
                            None
                        };
                        self.compile_expr_named(&p.value, hint);
                        self.emit(DecodedOp::InitProp(atom));
                    } else if let Some(kexpr) = p.key.as_expression() {
                        self.compile_expr(kexpr);
                        if p.value.is_anonymous_function_definition() {
                            self.emit(DecodedOp::Dup);
                            self.compile_expr(&p.value);
                            self.emit(DecodedOp::SetFunctionNameComputed);
                        } else {
                            self.compile_expr(&p.value);
                        }
                        self.emit(DecodedOp::InitPropComputed);
                    }
                }
                ObjectPropertyKind::MethodProperty(m) => {
                    self.compile_object_or_class_method(
                        &m.key,
                        &m.value,
                        m.span,
                        match m.kind {
                            ObjectMethodKind::Method => MethodDefinitionKind::Method,
                            ObjectMethodKind::Get => MethodDefinitionKind::Get,
                            ObjectMethodKind::Set => MethodDefinitionKind::Set,
                        },
                        true,
                        None,
                    );
                }
            }
        }
    }

    fn method_display_atom(&mut self, base_atom: Atom, kind: MethodDefinitionKind) -> Atom {
        match kind {
            MethodDefinitionKind::Get => {
                let name_str = format!("get {}", self.ctx.atoms.to_utf8(base_atom));
                self.ctx.atoms.intern_str(&name_str)
            }
            MethodDefinitionKind::Set => {
                let name_str = format!("set {}", self.ctx.atoms.to_utf8(base_atom));
                self.ctx.atoms.intern_str(&name_str)
            }
            _ => base_atom,
        }
    }

    fn compile_object_or_class_method(
        &mut self,
        key: &'a PropertyKey<'a>,
        func: &'a Function<'a>,
        span: Span,
        kind: MethodDefinitionKind,
        enumerable: bool,
        home_local: Option<u16>,
    ) {
        if let Some(atom) = self.property_key_static_atom(key) {
            let fn_name = self.method_display_atom(atom, kind);
            let chunk = self.compile_child_function(func, Some(fn_name), Some(span));
            let cidx = self.add_child_chunk(chunk);

            if let Some(hslot) = home_local {
                self.emit(DecodedOp::Closure(cidx));
                self.emit(DecodedOp::GetLocal(hslot));
                self.emit(DecodedOp::SetHomeObject);
            } else {
                self.emit(DecodedOp::Dup);
                self.emit(DecodedOp::Closure(cidx));
                self.emit(DecodedOp::Swap);
                self.emit(DecodedOp::SetHomeObject);
            }

            match kind {
                MethodDefinitionKind::Get => {
                    self.emit(DecodedOp::DefineGetter(atom, enumerable));
                }
                MethodDefinitionKind::Set => {
                    self.emit(DecodedOp::DefineSetter(atom, enumerable));
                }
                _ => {
                    self.emit(DecodedOp::DefineMethod(atom, enumerable));
                }
            }
        } else if let Some(kexpr) = key.as_expression() {
            let chunk = self.compile_child_function(func, None, Some(span));
            let cidx = self.add_child_chunk(chunk);

            if let Some(hslot) = home_local {
                self.compile_expr(kexpr);
                if kind == MethodDefinitionKind::Method {
                    self.emit(DecodedOp::Dup);
                    self.emit(DecodedOp::Closure(cidx));
                    self.emit(DecodedOp::SetFunctionNameComputed);
                } else {
                    self.emit(DecodedOp::Closure(cidx));
                }
                self.emit(DecodedOp::GetLocal(hslot));
                self.emit(DecodedOp::SetHomeObject);
            } else {
                let obj_tmp = self.alloc_temp();
                self.emit(DecodedOp::Dup);
                self.emit(DecodedOp::InitLocal(obj_tmp));
                self.compile_expr(kexpr);
                if kind == MethodDefinitionKind::Method {
                    self.emit(DecodedOp::Dup);
                    self.emit(DecodedOp::Closure(cidx));
                    self.emit(DecodedOp::SetFunctionNameComputed);
                } else {
                    self.emit(DecodedOp::Closure(cidx));
                }
                self.emit(DecodedOp::GetLocal(obj_tmp));
                self.emit(DecodedOp::SetHomeObject);
                self.free_temp(obj_tmp);
            }

            match kind {
                MethodDefinitionKind::Get => {
                    self.emit(DecodedOp::DefineGetterComputed(enumerable));
                }
                MethodDefinitionKind::Set => {
                    self.emit(DecodedOp::DefineSetterComputed(enumerable));
                }
                _ => {
                    self.emit(DecodedOp::DefineMethodComputed(enumerable));
                }
            }
        }
    }

    fn build_accessor_getter_chunk(&self, priv_id: u32, name: Option<Atom>) -> Arc<Chunk> {
        Arc::new(Chunk {
            script: self.ctx.script.clone(),
            code: ThinSlice::from([
                Op::encode(DecodedOp::This),
                Op::encode(DecodedOp::GetPrivate(priv_id)),
                Op::encode(DecodedOp::Return),
            ]),
            strs: ThinSlice::default(),
            funcs: ThinSlice::default(),
            extras: None,
            name,
            source_start: 0,
            source_end: 0,
            start_line: self.cur_line,
            param_count: 0,
            length: 0,
            local_count: 0,
            root_env_size: 0,
            flags: CHUNK_STRICT | CHUNK_METHOD,
        })
    }

    fn build_accessor_setter_chunk(&self, priv_id: u32, name: Option<Atom>) -> Arc<Chunk> {
        Arc::new(Chunk {
            script: self.ctx.script.clone(),
            code: ThinSlice::from([
                Op::encode(DecodedOp::This),
                Op::encode(DecodedOp::GetLocal(0)),
                Op::encode(DecodedOp::SetPrivate(priv_id)),
                Op::encode(DecodedOp::Pop),
                Op::encode(DecodedOp::ConstUndef),
                Op::encode(DecodedOp::Return),
            ]),
            strs: ThinSlice::default(),
            funcs: ThinSlice::default(),
            extras: None,
            name,
            source_start: 0,
            source_end: 0,
            start_line: self.cur_line,
            param_count: 1,
            length: 1,
            local_count: 1,
            root_env_size: 0,
            flags: CHUNK_STRICT | CHUNK_METHOD,
        })
    }

    fn compile_class(&mut self, cls: &'a Class<'a>, name_hint: Option<Atom>) {
        let cls_ptr = node_ptr(cls);
        let class_scope = self.ctx.tree.classes[&cls_ptr].class_scope;
        let private_ids = self.ctx.tree.classes[&cls_ptr].private_ids.clone();
        let accessor_backing_ids = self.ctx.tree.classes[&cls_ptr].accessor_backing_ids.clone();
        let computed_field_keys = self.ctx.tree.classes[&cls_ptr].computed_field_keys.clone();
        let init_inst_plan = self.ctx.tree.classes[&cls_ptr].init_inst;
        let default_ctor_fid = self.ctx.tree.classes[&cls_ptr].default_ctor_func;
        let static_inits = self.ctx.tree.classes[&cls_ptr].static_inits.clone();

        let class_name_atom = cls
            .id
            .as_ref()
            .map(|id| self.ctx.atoms.intern_str(id.name.as_str()))
            .or(name_hint);

        self.enter_decl_scope(class_scope);
        self.ctx.private_scopes.push(private_ids.clone());

        let has_heritage = if let Some(heritage) = &cls.heritage {
            self.compile_expr(&heritage.expression);
            true
        } else {
            false
        };

        let explicit_ctor = cls.body.body.iter().find_map(|el| match el {
            ClassElement::MethodDefinition(m)
                if m.kind == MethodDefinitionKind::Constructor
                    && !m.value.is_typescript_syntax()
                    && !m.r#type.is_abstract() =>
            {
                Some(m)
            }
            _ => None,
        });

        let ctor_chunk = if let Some(ctor_m) = explicit_ctor {
            self.compile_child_function(&ctor_m.value, class_name_atom, Some(cls.span))
        } else {
            let cfid = default_ctor_fid.unwrap();
            self.compile_default_ctor_chunk(cfid, class_name_atom, cls.span, has_heritage)
        };
        let ctor_idx = self.add_child_chunk(ctor_chunk);
        self.emit(DecodedOp::Closure(ctor_idx));
        self.emit(DecodedOp::BuildClass { has_heritage });

        let ctor_tmp = self.alloc_temp();
        let proto_tmp = self.alloc_temp();
        self.emit(DecodedOp::InitLocal(proto_tmp));
        self.emit(DecodedOp::InitLocal(ctor_tmp));

        if let Some(id) = &cls.id {
            let atom = self.ctx.atoms.intern_str(id.name.as_str());
            let rb = self.resolve_in_exact_scope(class_scope, BindingKey::Ident(atom));
            self.emit(DecodedOp::GetLocal(ctor_tmp));
            self.emit_store_resolved(rb, BindMode::Init, atom);
        }

        for el in &cls.body.body {
            match el {
                ClassElement::MethodDefinition(m) => {
                    if m.value.is_typescript_syntax()
                        || m.r#type.is_abstract()
                        || m.kind == MethodDefinitionKind::Constructor
                    {
                        continue;
                    }
                    if let PropertyKey::PrivateIdentifier(pid) = &m.key {
                        if m.r#static {
                            let patom = self.ctx.atoms.intern_str(pid.name.as_str());
                            let priv_id = private_ids[&patom];
                            let disp_base = self.ctx.atoms.intern_str(&format!("#{}", pid.name));
                            let fn_name = self.method_display_atom(disp_base, m.kind);
                            let mchunk =
                                self.compile_child_function(&m.value, Some(fn_name), Some(m.span));
                            let mcidx = self.add_child_chunk(mchunk);
                            self.emit(DecodedOp::GetLocal(ctor_tmp));
                            self.emit(DecodedOp::Closure(mcidx));
                            self.emit(DecodedOp::GetLocal(ctor_tmp));
                            self.emit(DecodedOp::SetHomeObject);
                            match m.kind {
                                MethodDefinitionKind::Get => {
                                    self.emit(DecodedOp::DefinePrivateAccessor(priv_id, false));
                                }
                                MethodDefinitionKind::Set => {
                                    self.emit(DecodedOp::DefinePrivateAccessor(priv_id, true));
                                }
                                _ => {
                                    self.emit(DecodedOp::DefinePrivateMethod(priv_id));
                                }
                            }
                            self.emit(DecodedOp::Pop);
                        }
                    } else {
                        let target_local = if m.r#static { ctor_tmp } else { proto_tmp };
                        self.emit(DecodedOp::GetLocal(target_local));
                        self.compile_object_or_class_method(
                            &m.key,
                            &m.value,
                            m.span,
                            m.kind,
                            false,
                            Some(target_local),
                        );
                        self.emit(DecodedOp::Pop);
                    }
                }
                ClassElement::PropertyDefinition(p) => {
                    if p.declare || p.r#type.is_abstract() {
                        continue;
                    }
                    if let Some(&ckey_syn) = computed_field_keys.get(&node_ptr(p.as_ref())) {
                        if let Some(kexpr) = p.key.as_expression() {
                            self.compile_expr(kexpr);
                            let rb =
                                self.resolve_in_exact_scope(class_scope, BindingKey::Synthetic(ckey_syn));
                            self.emit_store_resolved(rb, BindMode::Init, ATOM_EMPTY);
                        }
                    }
                }
                ClassElement::AccessorProperty(ap) => {
                    if ap.r#type.is_abstract() {
                        continue;
                    }
                    let backing_id = accessor_backing_ids[&node_ptr(ap.as_ref())];
                    let target_local = if ap.r#static { ctor_tmp } else { proto_tmp };
                    if let PropertyKey::PrivateIdentifier(pid) = &ap.key {
                        let patom = self.ctx.atoms.intern_str(pid.name.as_str());
                        let acc_priv_id = private_ids[&patom];
                        if ap.r#static {
                            let gchunk = self.build_accessor_getter_chunk(backing_id, None);
                            let schunk = self.build_accessor_setter_chunk(backing_id, None);
                            let gidx = self.add_child_chunk(gchunk);
                            let sidx = self.add_child_chunk(schunk);
                            self.emit(DecodedOp::GetLocal(ctor_tmp));
                            self.emit(DecodedOp::Closure(gidx));
                            self.emit(DecodedOp::DefinePrivateAccessor(acc_priv_id, false));
                            self.emit(DecodedOp::Closure(sidx));
                            self.emit(DecodedOp::DefinePrivateAccessor(acc_priv_id, true));
                            self.emit(DecodedOp::Pop);
                        }
                    } else if let Some(atom) = self.property_key_static_atom(&ap.key) {
                        let gname = self.method_display_atom(atom, MethodDefinitionKind::Get);
                        let sname = self.method_display_atom(atom, MethodDefinitionKind::Set);
                        let gchunk = self.build_accessor_getter_chunk(backing_id, Some(gname));
                        let schunk = self.build_accessor_setter_chunk(backing_id, Some(sname));
                        let gidx = self.add_child_chunk(gchunk);
                        let sidx = self.add_child_chunk(schunk);
                        self.emit(DecodedOp::GetLocal(target_local));
                        self.emit(DecodedOp::Closure(gidx));
                        self.emit(DecodedOp::DefineGetter(atom, false));
                        self.emit(DecodedOp::Closure(sidx));
                        self.emit(DecodedOp::DefineSetter(atom, false));
                        self.emit(DecodedOp::Pop);
                    } else if let Some(&ckey_syn) = computed_field_keys.get(&node_ptr(ap.as_ref())) {
                        if let Some(kexpr) = ap.key.as_expression() {
                            self.compile_expr(kexpr);
                            let rb =
                                self.resolve_in_exact_scope(class_scope, BindingKey::Synthetic(ckey_syn));
                            self.emit_store_resolved(rb.clone(), BindMode::Init, ATOM_EMPTY);
                            let gchunk = self.build_accessor_getter_chunk(backing_id, None);
                            let schunk = self.build_accessor_setter_chunk(backing_id, None);
                            let gidx = self.add_child_chunk(gchunk);
                            let sidx = self.add_child_chunk(schunk);
                            self.emit(DecodedOp::GetLocal(target_local));
                            self.emit_get_resolved(rb.clone());
                            self.emit(DecodedOp::Closure(gidx));
                            self.emit(DecodedOp::DefineGetterComputed(false));
                            self.emit_get_resolved(rb);
                            self.emit(DecodedOp::Closure(sidx));
                            self.emit(DecodedOp::DefineSetterComputed(false));
                            self.emit(DecodedOp::Pop);
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some((init_syn, init_fid)) = init_inst_plan {
            let init_chunk = self.compile_instance_init_chunk(
                cls,
                init_fid,
                &private_ids,
                &accessor_backing_ids,
                &computed_field_keys,
            );
            let init_cidx = self.add_child_chunk(init_chunk);
            self.emit(DecodedOp::Closure(init_cidx));
            self.emit(DecodedOp::GetLocal(proto_tmp));
            self.emit(DecodedOp::SetHomeObject);
            let rb = self.resolve_in_exact_scope(class_scope, BindingKey::Synthetic(init_syn));
            self.emit_store_resolved(rb, BindMode::Init, ATOM_EMPTY);
        }

        for el in &cls.body.body {
            match el {
                ClassElement::PropertyDefinition(p)
                    if p.r#static && !p.declare && !p.r#type.is_abstract() =>
                {
                    let sfid = static_inits[&node_ptr(p.as_ref())];
                    let schunk = self.compile_static_field_chunk(
                        p,
                        sfid,
                        &private_ids,
                        &computed_field_keys,
                    );
                    let scidx = self.add_child_chunk(schunk);
                    self.emit(DecodedOp::GetLocal(ctor_tmp));
                    self.emit(DecodedOp::Closure(scidx));
                    self.emit(DecodedOp::GetLocal(ctor_tmp));
                    self.emit(DecodedOp::SetHomeObject);
                    self.emit(DecodedOp::CallElem(0));
                    self.emit(DecodedOp::Pop);
                }
                ClassElement::AccessorProperty(ap)
                    if ap.r#static && !ap.r#type.is_abstract() =>
                {
                    let sfid = static_inits[&node_ptr(ap.as_ref())];
                    let backing_id = accessor_backing_ids[&node_ptr(ap.as_ref())];
                    let schunk = self.compile_static_accessor_init_chunk(ap, sfid, backing_id);
                    let scidx = self.add_child_chunk(schunk);
                    self.emit(DecodedOp::GetLocal(ctor_tmp));
                    self.emit(DecodedOp::Closure(scidx));
                    self.emit(DecodedOp::GetLocal(ctor_tmp));
                    self.emit(DecodedOp::SetHomeObject);
                    self.emit(DecodedOp::CallElem(0));
                    self.emit(DecodedOp::Pop);
                }
                ClassElement::StaticBlock(sb) => {
                    let sbfid = static_inits[&node_ptr(sb.as_ref())];
                    let sbchunk = self.compile_static_block_chunk(sb, sbfid);
                    let sbcidx = self.add_child_chunk(sbchunk);
                    self.emit(DecodedOp::GetLocal(ctor_tmp));
                    self.emit(DecodedOp::Closure(sbcidx));
                    self.emit(DecodedOp::GetLocal(ctor_tmp));
                    self.emit(DecodedOp::SetHomeObject);
                    self.emit(DecodedOp::CallElem(0));
                    self.emit(DecodedOp::Pop);
                }
                _ => {}
            }
        }

        self.ctx.private_scopes.pop();
        self.leave_decl_scope(class_scope);

        if class_name_atom.is_some() && cls.id.is_none() {
            if let Some(hint) = name_hint {
                self.emit(DecodedOp::GetLocal(ctor_tmp));
                self.emit(DecodedOp::SetFunctionName(hint));
                self.free_temp(proto_tmp);
                self.free_temp(ctor_tmp);
                return;
            }
        }

        self.emit(DecodedOp::GetLocal(ctor_tmp));
        self.free_temp(proto_tmp);
        self.free_temp(ctor_tmp);
    }

    fn compile_default_ctor_chunk(
        &mut self,
        cfid: FuncId,
        name: Option<Atom>,
        span: Span,
        is_derived: bool,
    ) -> Arc<Chunk> {
        let mut sub = FuncEmitter::new(self.ctx, cfid, name, Some(span), false);
        if is_derived {
            let args_slot = sub.ctx.tree.funcs[cfid.0 as usize].args_local_slot.unwrap_or(0);
            let arr_tmp = sub.alloc_temp();
            let idx_tmp = sub.alloc_temp();
            let len_tmp = sub.alloc_temp();

            sub.emit(DecodedOp::NewArray(0));
            sub.emit(DecodedOp::InitLocal(arr_tmp));
            sub.emit(DecodedOp::ConstInt(0));
            sub.emit(DecodedOp::InitLocal(idx_tmp));
            sub.emit(DecodedOp::GetLocal(args_slot));
            sub.emit_get_prop(ATOM_LENGTH);
            sub.emit(DecodedOp::InitLocal(len_tmp));

            let loop_top = sub.here();
            sub.emit(DecodedOp::GetLocal(idx_tmp));
            sub.emit(DecodedOp::GetLocal(len_tmp));
            sub.emit(DecodedOp::Lt);
            let j_exit = sub.emit(DecodedOp::JumpIfFalse(0));

            sub.emit(DecodedOp::GetLocal(arr_tmp));
            sub.emit(DecodedOp::GetLocal(args_slot));
            sub.emit(DecodedOp::GetLocal(idx_tmp));
            sub.emit(DecodedOp::GetElem);
            sub.emit(DecodedOp::ArrayPush);
            sub.emit(DecodedOp::Pop);

            sub.emit(DecodedOp::GetLocal(idx_tmp));
            sub.emit(DecodedOp::Inc);
            sub.emit(DecodedOp::InitLocal(idx_tmp));
            sub.emit(DecodedOp::Jump(loop_top as i32));

            let exit_ip = sub.here();
            sub.patch_jump(j_exit, exit_ip);

            sub.emit(DecodedOp::SuperConstructor);
            sub.emit(DecodedOp::GetLocal(arr_tmp));
            sub.emit(DecodedOp::CallSuperSpread);
            sub.emit(DecodedOp::SetThis);

            if let Some((_, init_syn)) = sub.ctx.tree.funcs[cfid.0 as usize].derived_init_inst {
                sub.emit(DecodedOp::Dup);
                let rb = sub.resolve_key(BindingKey::Synthetic(init_syn));
                sub.emit_get_resolved(rb);
                sub.emit(DecodedOp::CallElem(0));
                sub.emit(DecodedOp::Pop);
            }
            sub.emit(DecodedOp::Return);

            sub.free_temp(len_tmp);
            sub.free_temp(idx_tmp);
            sub.free_temp(arr_tmp);
        } else {
            if let Some((_, init_syn)) = sub.ctx.tree.funcs[cfid.0 as usize].base_init_inst {
                sub.emit(DecodedOp::This);
                let rb = sub.resolve_key(BindingKey::Synthetic(init_syn));
                sub.emit_get_resolved(rb);
                sub.emit(DecodedOp::CallElem(0));
                sub.emit(DecodedOp::Pop);
            }
            sub.emit(DecodedOp::ConstUndef);
            sub.emit(DecodedOp::Return);
        }
        sub.into_chunk()
    }

    fn compile_instance_init_chunk(
        &mut self,
        cls: &'a Class<'a>,
        init_fid: FuncId,
        private_ids: &HashMap<Atom, u32>,
        accessor_backing_ids: &HashMap<usize, u32>,
        computed_field_keys: &HashMap<usize, u32>,
    ) -> Arc<Chunk> {
        let mut sub = FuncEmitter::new(self.ctx, init_fid, None, Some(cls.body.span), false);
        sub.emit(DecodedOp::This);

        for el in &cls.body.body {
            match el {
                ClassElement::MethodDefinition(m)
                    if !m.r#static
                        && !m.value.is_typescript_syntax()
                        && !m.r#type.is_abstract() =>
                {
                    if let PropertyKey::PrivateIdentifier(pid) = &m.key {
                        let patom = sub.ctx.atoms.intern_str(pid.name.as_str());
                        let priv_id = private_ids[&patom];
                        let disp_base = sub.ctx.atoms.intern_str(&format!("#{}", pid.name));
                        let fn_name = sub.method_display_atom(disp_base, m.kind);
                        let mchunk =
                            sub.compile_child_function(&m.value, Some(fn_name), Some(m.span));
                        let mcidx = sub.add_child_chunk(mchunk);
                        sub.emit(DecodedOp::Dup);
                        sub.emit(DecodedOp::Closure(mcidx));
                        sub.emit(DecodedOp::Swap);
                        sub.emit(DecodedOp::SetHomeObject);
                        match m.kind {
                            MethodDefinitionKind::Get => {
                                sub.emit(DecodedOp::DefinePrivateAccessor(priv_id, false));
                            }
                            MethodDefinitionKind::Set => {
                                sub.emit(DecodedOp::DefinePrivateAccessor(priv_id, true));
                            }
                            _ => {
                                sub.emit(DecodedOp::DefinePrivateMethod(priv_id));
                            }
                        }
                    }
                }
                ClassElement::AccessorProperty(ap)
                    if !ap.r#static && !ap.r#type.is_abstract() =>
                {
                    if let PropertyKey::PrivateIdentifier(pid) = &ap.key {
                        let patom = sub.ctx.atoms.intern_str(pid.name.as_str());
                        let acc_priv_id = private_ids[&patom];
                        let backing_id = accessor_backing_ids[&node_ptr(ap.as_ref())];
                        let gchunk = sub.build_accessor_getter_chunk(backing_id, None);
                        let schunk = sub.build_accessor_setter_chunk(backing_id, None);
                        let gidx = sub.add_child_chunk(gchunk);
                        let sidx = sub.add_child_chunk(schunk);
                        sub.emit(DecodedOp::Closure(gidx));
                        sub.emit(DecodedOp::DefinePrivateAccessor(acc_priv_id, false));
                        sub.emit(DecodedOp::Closure(sidx));
                        sub.emit(DecodedOp::DefinePrivateAccessor(acc_priv_id, true));
                    }
                }
                _ => {}
            }
        }

        for el in &cls.body.body {
            match el {
                ClassElement::PropertyDefinition(p)
                    if !p.r#static && !p.declare && !p.r#type.is_abstract() =>
                {
                    sub.emit_field_init_on_top_target(p, private_ids, computed_field_keys);
                }
                ClassElement::AccessorProperty(ap)
                    if !ap.r#static && !ap.r#type.is_abstract() =>
                {
                    let backing_id = accessor_backing_ids[&node_ptr(ap.as_ref())];
                    if let Some(val) = &ap.value {
                        sub.compile_expr(val);
                    } else {
                        sub.emit(DecodedOp::ConstUndef);
                    }
                    sub.emit(DecodedOp::DefinePrivateField(backing_id));
                }
                _ => {}
            }
        }

        sub.emit(DecodedOp::Pop);
        sub.emit(DecodedOp::ConstUndef);
        sub.emit(DecodedOp::Return);

        let sub_err = sub.error.take();
        let out = sub.into_chunk();
        if let Some(err) = sub_err {
            self.set_err(err);
        }
        out
    }

    fn emit_field_init_on_top_target(
        &mut self,
        p: &'a PropertyDefinition<'a>,
        private_ids: &HashMap<Atom, u32>,
        computed_field_keys: &HashMap<usize, u32>,
    ) {
        if let PropertyKey::PrivateIdentifier(pid) = &p.key {
            let patom = self.ctx.atoms.intern_str(pid.name.as_str());
            let priv_id = private_ids[&patom];
            if let Some(val) = &p.value {
                let hint = if val.is_anonymous_function_definition() {
                    Some(self.ctx.atoms.intern_str(&format!("#{}", pid.name)))
                } else {
                    None
                };
                self.compile_expr_named(val, hint);
            } else {
                self.emit(DecodedOp::ConstUndef);
            }
            self.emit(DecodedOp::DefinePrivateField(priv_id));
        } else if let Some(atom) = self.property_key_static_atom(&p.key) {
            if let Some(val) = &p.value {
                let hint = if val.is_anonymous_function_definition() {
                    Some(atom)
                } else {
                    None
                };
                self.compile_expr_named(val, hint);
            } else {
                self.emit(DecodedOp::ConstUndef);
            }
            self.emit(DecodedOp::InitProp(atom));
        } else if let Some(&ckey_syn) = computed_field_keys.get(&node_ptr(p)) {
            let rb = self.resolve_key(BindingKey::Synthetic(ckey_syn));
            self.emit_get_resolved(rb);
            if let Some(val) = &p.value {
                if val.is_anonymous_function_definition() {
                    self.emit(DecodedOp::Dup);
                    self.compile_expr(val);
                    self.emit(DecodedOp::SetFunctionNameComputed);
                } else {
                    self.compile_expr(val);
                }
            } else {
                self.emit(DecodedOp::ConstUndef);
            }
            self.emit(DecodedOp::InitPropComputed);
        }
    }

    fn compile_static_field_chunk(
        &mut self,
        p: &'a PropertyDefinition<'a>,
        sfid: FuncId,
        private_ids: &HashMap<Atom, u32>,
        computed_field_keys: &HashMap<usize, u32>,
    ) -> Arc<Chunk> {
        let mut sub = FuncEmitter::new(self.ctx, sfid, None, Some(p.span), false);
        sub.emit(DecodedOp::This);
        sub.emit_field_init_on_top_target(p, private_ids, computed_field_keys);
        sub.emit(DecodedOp::Pop);
        sub.emit(DecodedOp::ConstUndef);
        sub.emit(DecodedOp::Return);
        let sub_err = sub.error.take();
        let out = sub.into_chunk();
        if let Some(err) = sub_err {
            self.set_err(err);
        }
        out
    }

    fn compile_static_accessor_init_chunk(
        &mut self,
        ap: &'a AccessorProperty<'a>,
        sfid: FuncId,
        backing_id: u32,
    ) -> Arc<Chunk> {
        let mut sub = FuncEmitter::new(self.ctx, sfid, None, Some(ap.span), false);
        sub.emit(DecodedOp::This);
        if let Some(val) = &ap.value {
            sub.compile_expr(val);
        } else {
            sub.emit(DecodedOp::ConstUndef);
        }
        sub.emit(DecodedOp::DefinePrivateField(backing_id));
        sub.emit(DecodedOp::Pop);
        sub.emit(DecodedOp::ConstUndef);
        sub.emit(DecodedOp::Return);
        let sub_err = sub.error.take();
        let out = sub.into_chunk();
        if let Some(err) = sub_err {
            self.set_err(err);
        }
        out
    }

    fn compile_static_block_chunk(&mut self, sb: &'a StaticBlock<'a>, sbfid: FuncId) -> Arc<Chunk> {
        let mut sub = FuncEmitter::new(self.ctx, sbfid, None, Some(sb.span), false);
        sub.emit_root_prologue(&sb.body);
        sub.compile_statements(&sb.body);
        sub.emit(DecodedOp::ConstUndef);
        sub.emit(DecodedOp::Return);
        let sub_err = sub.error.take();
        let out = sub.into_chunk();
        if let Some(err) = sub_err {
            self.set_err(err);
        }
        out
    }

    fn compile_tagged_template(&mut self, tt: &'a TaggedTemplateExpression<'a>) {
        let mut cooked = Vec::with_capacity(tt.quasi.quasis.len());
        let mut raw = Vec::with_capacity(tt.quasi.quasis.len());
        for q in &tt.quasi.quasis {
            cooked.push(
                q.value
                    .cooked
                    .map(|c| self.ctx.intern_str_arc(js_str_to_utf16(c))),
            );
            let r = normalize_raw_template(q.value.raw.as_str());
            raw.push(self.ctx.intern_str_arc(r));
        }
        let tmpl_idx = self.templates.len() as u16;
        self.templates.push(TemplateConst { cooked, raw });

        let argc = (1 + tt.quasi.expressions.len()) as u16;
        let is_member = self.try_emit_call_member_receiver(&tt.tag);
        self.emit(DecodedOp::CreateTemplateObject(tmpl_idx));
        for e in &tt.quasi.expressions {
            self.compile_expr(e);
        }
        if is_member {
            self.emit(DecodedOp::CallElem(argc));
        } else {
            self.emit(DecodedOp::Call(argc));
        }
    }

    fn strip_ts_wrappers<'e>(mut expr: &'e Expression<'a>) -> &'e Expression<'a> {
        loop {
            match expr {
                Expression::TSAsExpression(e) => expr = &e.expression,
                Expression::TSSatisfiesExpression(e) => expr = &e.expression,
                Expression::TSTypeAssertion(e) => expr = &e.expression,
                Expression::TSNonNullExpression(e) => expr = &e.expression,
                Expression::TSInstantiationExpression(e) => expr = &e.expression,
                _ => return expr,
            }
        }
    }

    fn try_emit_call_member_receiver(&mut self, callee: &'a Expression<'a>) -> bool {
        let stripped = Self::strip_ts_wrappers(callee);
        match stripped {
            Expression::StaticMemberExpression(sm) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::Dup);
                    self.emit(DecodedOp::GetSuperProp(atom));
                } else {
                    self.compile_expr(&sm.object);
                    self.emit(DecodedOp::Dup);
                    self.emit_get_prop(atom);
                }
                true
            }
            Expression::ComputedMemberExpression(cm) => {
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::Dup);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetSuperElem);
                } else {
                    self.compile_expr(&cm.object);
                    self.emit(DecodedOp::Dup);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetElem);
                }
                true
            }
            Expression::PrivateFieldExpression(pf) => {
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_expr(&pf.object);
                self.emit(DecodedOp::Dup);
                self.emit(DecodedOp::GetPrivate(pid));
                true
            }
            _ => {
                self.compile_expr(callee);
                false
            }
        }
    }

    fn has_spread_arg(args: &'a [Argument<'a>]) -> bool {
        args.iter().any(Argument::is_spread)
    }

    fn emit_spread_args_array(&mut self, args: &'a [Argument<'a>]) {
        self.emit(DecodedOp::NewArray(args.len().min(u16::MAX as usize) as u16));
        for arg in args {
            match arg {
                Argument::SpreadElement(sp) => {
                    self.compile_expr(&sp.argument);
                    self.emit(DecodedOp::ArraySpread);
                }
                _ => {
                    if let Some(e) = arg.as_expression() {
                        self.compile_expr(e);
                        self.emit(DecodedOp::ArrayPush);
                    }
                }
            }
        }
    }

    fn emit_positional_args(&mut self, args: &'a [Argument<'a>]) -> u16 {
        for arg in args {
            if let Some(e) = arg.as_expression() {
                self.compile_expr(e);
            }
        }
        args.len() as u16
    }

    fn compile_call_expr(&mut self, ce: &'a CallExpression<'a>) {
        if matches!(ce.callee, Expression::Super(_)) {
            self.emit(DecodedOp::SuperConstructor);
            if Self::has_spread_arg(&ce.arguments) {
                self.emit_spread_args_array(&ce.arguments);
                self.emit(DecodedOp::CallSuperSpread);
            } else {
                let argc = self.emit_positional_args(&ce.arguments);
                self.emit(DecodedOp::CallSuper(argc));
            }
            self.emit(DecodedOp::SetThis);
            if let Some((_, init_syn)) = self.ctx.tree.funcs[self.func_id.0 as usize].derived_init_inst {
                self.emit(DecodedOp::Dup);
                let rb = self.resolve_key(BindingKey::Synthetic(init_syn));
                self.emit_get_resolved(rb);
                self.emit(DecodedOp::CallElem(0));
                self.emit(DecodedOp::Pop);
            }
            return;
        }

        let is_direct_eval = !ce.optional
            && matches!(
                Self::strip_ts_wrappers(&ce.callee),
                Expression::Identifier(id) if id.name == "eval"
            );

        if is_direct_eval && !Self::has_spread_arg(&ce.arguments) {
            self.compile_expr(&ce.callee);
            let argc = self.emit_positional_args(&ce.arguments);
            self.emit(DecodedOp::CallDirectEval(argc));
            return;
        }

        let is_member = self.try_emit_call_member_receiver(&ce.callee);
        if Self::has_spread_arg(&ce.arguments) {
            self.emit_spread_args_array(&ce.arguments);
            if is_member {
                self.emit(DecodedOp::CallElemSpread);
            } else {
                self.emit(DecodedOp::CallSpread);
            }
        } else {
            let argc = self.emit_positional_args(&ce.arguments);
            if is_member {
                self.emit(DecodedOp::CallElem(argc));
            } else {
                self.emit(DecodedOp::Call(argc));
            }
        }
    }

    fn compile_new_expr(&mut self, ne: &'a NewExpression<'a>) {
        self.compile_expr(&ne.callee);
        if Self::has_spread_arg(&ne.arguments) {
            self.emit_spread_args_array(&ne.arguments);
            self.emit(DecodedOp::NewSpread);
        } else {
            let argc = self.emit_positional_args(&ne.arguments);
            self.emit(DecodedOp::New(argc));
        }
    }

    fn compile_chain_top(&mut self, el: &'a ChainElement<'a>, for_delete: bool) {
        let base_depth = self.stack_depth;
        let mut nullish_jumps: Vec<(usize, u16)> = Vec::new();
        self.compile_chain_element(el, &mut nullish_jumps, for_delete);

        if nullish_jumps.is_empty() {
            debug_assert_eq!(self.stack_depth, base_depth + 1);
            return;
        }

        let j_done = self.emit(DecodedOp::Jump(0));
        let has_extra_2 = nullish_jumps.iter().any(|&(_, extra)| extra == 2);

        let pop2_ip = if has_extra_2 {
            let ip = self.here();
            self.stack_depth = base_depth + 2;
            self.emit(DecodedOp::Pop);
            Some(ip)
        } else {
            None
        };

        let pop1_ip = self.here();
        self.stack_depth = base_depth + 1;
        self.emit(DecodedOp::Pop);
        if for_delete {
            self.emit(DecodedOp::ConstTrue);
        } else {
            self.emit(DecodedOp::ConstUndef);
        }

        for (j, extra) in nullish_jumps {
            if extra == 2 {
                self.patch_jump(j, pop2_ip.unwrap());
            } else {
                self.patch_jump(j, pop1_ip);
            }
        }

        let end_ip = self.here();
        self.patch_jump(j_done, end_ip);
        self.stack_depth = base_depth + 1;
    }

    fn compile_chain_spine_expr(
        &mut self,
        expr: &'a Expression<'a>,
        nullish_jumps: &mut Vec<(usize, u16)>,
    ) {
        let stripped = Self::strip_ts_wrappers(expr);
        match stripped {
            Expression::StaticMemberExpression(sm) => {
                self.compile_chain_static_member(sm, nullish_jumps, false);
            }
            Expression::ComputedMemberExpression(cm) => {
                self.compile_chain_computed_member(cm, nullish_jumps, false);
            }
            Expression::PrivateFieldExpression(pf) => {
                self.compile_chain_private_member(pf, nullish_jumps);
            }
            Expression::CallExpression(ce) => {
                self.compile_chain_call(ce, nullish_jumps);
            }
            _ => {
                self.compile_expr(expr);
            }
        }
    }

    fn compile_chain_element(
        &mut self,
        el: &'a ChainElement<'a>,
        nullish_jumps: &mut Vec<(usize, u16)>,
        for_delete: bool,
    ) {
        match el {
            ChainElement::StaticMemberExpression(sm) => {
                self.compile_chain_static_member(sm, nullish_jumps, for_delete);
            }
            ChainElement::ComputedMemberExpression(cm) => {
                self.compile_chain_computed_member(cm, nullish_jumps, for_delete);
            }
            ChainElement::PrivateFieldExpression(pf) => {
                self.compile_chain_private_member(pf, nullish_jumps);
                if for_delete {
                    self.emit(DecodedOp::Pop);
                    self.emit(DecodedOp::ConstTrue);
                }
            }
            ChainElement::CallExpression(ce) => {
                self.compile_chain_call(ce, nullish_jumps);
                if for_delete {
                    self.emit(DecodedOp::Pop);
                    self.emit(DecodedOp::ConstTrue);
                }
            }
            ChainElement::TSNonNullExpression(ts) => {
                self.compile_chain_spine_expr(&ts.expression, nullish_jumps);
                if for_delete {
                    self.emit(DecodedOp::Pop);
                    self.emit(DecodedOp::ConstTrue);
                }
            }
        }
    }

    fn compile_chain_static_member(
        &mut self,
        sm: &'a StaticMemberExpression<'a>,
        nullish_jumps: &mut Vec<(usize, u16)>,
        for_delete: bool,
    ) {
        let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
        if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
            if for_delete {
                self.emit(DecodedOp::ThrowTdz(ATOM_EMPTY));
                self.emit(DecodedOp::ConstFalse);
            } else {
                self.emit(DecodedOp::This);
                self.emit(DecodedOp::GetSuperProp(atom));
            }
            return;
        }
        self.compile_chain_spine_expr(&sm.object, nullish_jumps);
        if sm.optional {
            self.emit(DecodedOp::Dup);
            let j = self.emit(DecodedOp::JumpIfNullish(0));
            nullish_jumps.push((j, 1));
        }
        if for_delete {
            let strict = self.strict();
            self.emit(DecodedOp::DeleteProp(atom, strict));
        } else {
            self.emit_get_prop(atom);
        }
    }

    fn compile_chain_computed_member(
        &mut self,
        cm: &'a ComputedMemberExpression<'a>,
        nullish_jumps: &mut Vec<(usize, u16)>,
        for_delete: bool,
    ) {
        if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
            self.compile_expr(&cm.expression);
            if for_delete {
                self.emit(DecodedOp::Pop);
                self.emit(DecodedOp::ThrowTdz(ATOM_EMPTY));
                self.emit(DecodedOp::ConstFalse);
            } else {
                let ktmp = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(ktmp));
                self.emit(DecodedOp::This);
                self.emit(DecodedOp::GetLocal(ktmp));
                self.emit(DecodedOp::GetSuperElem);
                self.free_temp(ktmp);
            }
            return;
        }
        self.compile_chain_spine_expr(&cm.object, nullish_jumps);
        if cm.optional {
            self.emit(DecodedOp::Dup);
            let j = self.emit(DecodedOp::JumpIfNullish(0));
            nullish_jumps.push((j, 1));
        }
        self.compile_expr(&cm.expression);
        if for_delete {
            let strict = self.strict();
            self.emit(DecodedOp::DeleteElem(strict));
        } else {
            self.emit(DecodedOp::GetElem);
        }
    }

    fn compile_chain_private_member(
        &mut self,
        pf: &'a PrivateFieldExpression<'a>,
        nullish_jumps: &mut Vec<(usize, u16)>,
    ) {
        let pid = self.resolve_private_id(pf.field.name.as_str());
        self.compile_chain_spine_expr(&pf.object, nullish_jumps);
        if pf.optional {
            self.emit(DecodedOp::Dup);
            let j = self.emit(DecodedOp::JumpIfNullish(0));
            nullish_jumps.push((j, 1));
        }
        self.emit(DecodedOp::GetPrivate(pid));
    }

    fn compile_chain_call(
        &mut self,
        ce: &'a CallExpression<'a>,
        nullish_jumps: &mut Vec<(usize, u16)>,
    ) {
        let stripped_callee = Self::strip_ts_wrappers(&ce.callee);
        let is_member = match stripped_callee {
            Expression::StaticMemberExpression(sm) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::Dup);
                    self.emit(DecodedOp::GetSuperProp(atom));
                } else {
                    self.compile_chain_spine_expr(&sm.object, nullish_jumps);
                    if sm.optional {
                        self.emit(DecodedOp::Dup);
                        let j = self.emit(DecodedOp::JumpIfNullish(0));
                        nullish_jumps.push((j, 1));
                    }
                    self.emit(DecodedOp::Dup);
                    self.emit_get_prop(atom);
                }
                true
            }
            Expression::ComputedMemberExpression(cm) => {
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::Dup);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetSuperElem);
                } else {
                    self.compile_chain_spine_expr(&cm.object, nullish_jumps);
                    if cm.optional {
                        self.emit(DecodedOp::Dup);
                        let j = self.emit(DecodedOp::JumpIfNullish(0));
                        nullish_jumps.push((j, 1));
                    }
                    self.emit(DecodedOp::Dup);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetElem);
                }
                true
            }
            Expression::PrivateFieldExpression(pf) => {
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_chain_spine_expr(&pf.object, nullish_jumps);
                if pf.optional {
                    self.emit(DecodedOp::Dup);
                    let j = self.emit(DecodedOp::JumpIfNullish(0));
                    nullish_jumps.push((j, 1));
                }
                self.emit(DecodedOp::Dup);
                self.emit(DecodedOp::GetPrivate(pid));
                true
            }
            _ => {
                self.compile_chain_spine_expr(&ce.callee, nullish_jumps);
                false
            }
        };

        if ce.optional {
            self.emit(DecodedOp::Dup);
            let j = self.emit(DecodedOp::JumpIfNullish(0));
            nullish_jumps.push((j, if is_member { 2 } else { 1 }));
        }

        let is_direct_eval = !ce.optional
            && !is_member
            && matches!(stripped_callee, Expression::Identifier(id) if id.name == "eval");

        if is_direct_eval && !Self::has_spread_arg(&ce.arguments) {
            let argc = self.emit_positional_args(&ce.arguments);
            self.emit(DecodedOp::CallDirectEval(argc));
            return;
        }

        if Self::has_spread_arg(&ce.arguments) {
            self.emit_spread_args_array(&ce.arguments);
            if is_member {
                self.emit(DecodedOp::CallElemSpread);
            } else {
                self.emit(DecodedOp::CallSpread);
            }
        } else {
            let argc = self.emit_positional_args(&ce.arguments);
            if is_member {
                self.emit(DecodedOp::CallElem(argc));
            } else {
                self.emit(DecodedOp::Call(argc));
            }
        }
    }

    fn compile_unary_expr(&mut self, ue: &'a UnaryExpression<'a>) {
        match ue.operator {
            UnaryOperator::UnaryPlus => {
                self.compile_expr(&ue.argument);
                self.emit(DecodedOp::Pos);
            }
            UnaryOperator::UnaryNegation => {
                self.compile_expr(&ue.argument);
                self.emit(DecodedOp::Neg);
            }
            UnaryOperator::BitwiseNot => {
                self.compile_expr(&ue.argument);
                self.emit(DecodedOp::BitNot);
            }
            UnaryOperator::LogicalNot => {
                self.compile_expr(&ue.argument);
                self.emit(DecodedOp::Not);
            }
            UnaryOperator::Void => {
                self.compile_expr(&ue.argument);
                self.emit(DecodedOp::Pop);
                self.emit(DecodedOp::ConstUndef);
            }
            UnaryOperator::Typeof => {
                if let Expression::Identifier(id) = ue.argument.get_inner_expression() {
                    let atom = self.ctx.atoms.intern_str(id.name.as_str());
                    let rb = self.resolve_key(BindingKey::Ident(atom));
                    match rb.storage {
                        ResolvedStorage::Unresolved(a) => {
                            self.emit(DecodedOp::GetGlobalTypeof(a));
                            self.emit(DecodedOp::TypeOf);
                            return;
                        }
                        ResolvedStorage::Global(a) if !rb.kind.is_lexical_tdz() => {
                            self.emit(DecodedOp::GetGlobalTypeof(a));
                            self.emit(DecodedOp::TypeOf);
                            return;
                        }
                        ResolvedStorage::WithOrGlobal(a) if !rb.kind.is_lexical_tdz() => {
                            self.emit(DecodedOp::GetWithOrGlobalTypeof(a));
                            self.emit(DecodedOp::TypeOf);
                            return;
                        }
                        _ => {}
                    }
                }
                self.compile_expr(&ue.argument);
                self.emit(DecodedOp::TypeOf);
            }
            UnaryOperator::Delete => {
                self.compile_delete_expr(&ue.argument);
            }
        }
    }

    fn compile_delete_expr(&mut self, arg: &'a Expression<'a>) {
        let inner = arg.get_inner_expression();
        let strict = self.strict();
        match inner {
            Expression::Identifier(id) => {
                if strict {
                    self.set_err("SyntaxError: Delete of an unqualified identifier in strict mode");
                    self.emit(DecodedOp::ConstFalse);
                    return;
                }
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                match rb.storage {
                    ResolvedStorage::Local(_) | ResolvedStorage::Env { .. } => {
                        self.emit(DecodedOp::ConstFalse);
                    }
                    ResolvedStorage::Global(_) => {
                        self.emit(DecodedOp::ConstFalse);
                    }
                    ResolvedStorage::WithOrGlobal(a) => {
                        self.emit(DecodedOp::DeleteWithOrGlobal(a));
                    }
                    ResolvedStorage::Unresolved(a) => {
                        self.emit(DecodedOp::DeleteGlobal(a));
                    }
                }
            }
            Expression::StaticMemberExpression(sm) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::ThrowTdz(ATOM_EMPTY));
                    self.emit(DecodedOp::ConstFalse);
                } else {
                    self.compile_expr(&sm.object);
                    self.emit(DecodedOp::DeleteProp(atom, strict));
                }
            }
            Expression::ComputedMemberExpression(cm) => {
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::Pop);
                    self.emit(DecodedOp::ThrowTdz(ATOM_EMPTY));
                    self.emit(DecodedOp::ConstFalse);
                } else {
                    self.compile_expr(&cm.object);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::DeleteElem(strict));
                }
            }
            Expression::PrivateFieldExpression(_) => {
                self.set_err("SyntaxError: Private fields can not be deleted");
                self.emit(DecodedOp::ConstFalse);
            }
            Expression::ChainExpression(ce) => {
                self.compile_chain_top(&ce.expression, true);
            }
            _ => {
                self.compile_expr(arg);
                self.emit(DecodedOp::Pop);
                self.emit(DecodedOp::ConstTrue);
            }
        }
    }

    fn unwrap_simple_target<'t>(
        target: &'t SimpleAssignmentTarget<'a>,
    ) -> Result<&'t SimpleAssignmentTarget<'a>, &'t Expression<'a>> {
        match target {
            SimpleAssignmentTarget::TSAsExpression(e) => Self::expr_to_simple_target(&e.expression),
            SimpleAssignmentTarget::TSSatisfiesExpression(e) => {
                Self::expr_to_simple_target(&e.expression)
            }
            SimpleAssignmentTarget::TSNonNullExpression(e) => {
                Self::expr_to_simple_target(&e.expression)
            }
            SimpleAssignmentTarget::TSTypeAssertion(e) => {
                Self::expr_to_simple_target(&e.expression)
            }
            _ => Ok(target),
        }
    }

    fn expr_to_simple_target<'t>(
        expr: &'t Expression<'a>,
    ) -> Result<&'t SimpleAssignmentTarget<'a>, &'t Expression<'a>> {
        let inner = expr.get_inner_expression();
        Err(inner)
    }

    fn compile_update_expr(&mut self, up: &'a UpdateExpression<'a>) {
        let step_op = match up.operator {
            UpdateOperator::Increment => DecodedOp::Inc,
            UpdateOperator::Decrement => DecodedOp::Dec,
        };
        let prefix = up.prefix;

        match Self::unwrap_simple_target(&up.argument) {
            Ok(SimpleAssignmentTarget::AssignmentTargetIdentifier(id)) => {
                self.emit_update_ident(id.name.as_str(), step_op, prefix);
            }
            Ok(SimpleAssignmentTarget::StaticMemberExpression(sm)) => {
                self.emit_update_static_member(sm, step_op, prefix);
            }
            Ok(SimpleAssignmentTarget::ComputedMemberExpression(cm)) => {
                self.emit_update_computed_member(cm, step_op, prefix);
            }
            Ok(SimpleAssignmentTarget::PrivateFieldExpression(pf)) => {
                self.emit_update_private_member(pf, step_op, prefix);
            }
            Err(Expression::Identifier(id)) => {
                self.emit_update_ident(id.name.as_str(), step_op, prefix);
            }
            Err(Expression::StaticMemberExpression(sm)) => {
                self.emit_update_static_member(sm, step_op, prefix);
            }
            Err(Expression::ComputedMemberExpression(cm)) => {
                self.emit_update_computed_member(cm, step_op, prefix);
            }
            Err(Expression::PrivateFieldExpression(pf)) => {
                self.emit_update_private_member(pf, step_op, prefix);
            }
            _ => {
                self.set_err("SyntaxError: Invalid left-hand side expression in update operation");
                self.emit(DecodedOp::ConstUndef);
            }
        }
    }

    fn emit_update_ident(&mut self, name: &str, step_op: DecodedOp, prefix: bool) {
        let atom = self.ctx.atoms.intern_str(name);
        let rb = self.resolve_key(BindingKey::Ident(atom));
        self.emit_get_resolved(rb.clone());
        self.emit(DecodedOp::ToNumeric);
        if prefix {
            self.emit(step_op);
            self.emit_store_resolved(rb, BindMode::Assign, atom);
        } else {
            let old_tmp = self.alloc_temp();
            self.emit(DecodedOp::Dup);
            self.emit(DecodedOp::InitLocal(old_tmp));
            self.emit(step_op);
            self.emit_store_resolved(rb, BindMode::Assign, atom);
            self.emit(DecodedOp::Pop);
            self.emit(DecodedOp::GetLocal(old_tmp));
            self.free_temp(old_tmp);
        }
    }

    fn emit_update_static_member(
        &mut self,
        sm: &'a StaticMemberExpression<'a>,
        step_op: DecodedOp,
        prefix: bool,
    ) {
        let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
        let strict = self.strict();
        let is_super = matches!(sm.object.without_parentheses(), Expression::Super(_));
        if is_super {
            self.emit(DecodedOp::This);
            self.emit(DecodedOp::Dup);
            self.emit(DecodedOp::GetSuperProp(atom));
        } else {
            self.compile_expr(&sm.object);
            self.emit(DecodedOp::Dup);
            self.emit_get_prop(atom);
        }
        self.emit(DecodedOp::ToNumeric);
        if prefix {
            self.emit(step_op);
            if is_super {
                self.emit(DecodedOp::SetSuperProp(atom, strict));
            } else {
                self.emit(DecodedOp::SetProp(atom, strict));
            }
        } else {
            let old_tmp = self.alloc_temp();
            self.emit(DecodedOp::Dup);
            self.emit(DecodedOp::InitLocal(old_tmp));
            self.emit(step_op);
            if is_super {
                self.emit(DecodedOp::SetSuperProp(atom, strict));
            } else {
                self.emit(DecodedOp::SetProp(atom, strict));
            }
            self.emit(DecodedOp::Pop);
            self.emit(DecodedOp::GetLocal(old_tmp));
            self.free_temp(old_tmp);
        }
    }

    fn emit_update_computed_member(
        &mut self,
        cm: &'a ComputedMemberExpression<'a>,
        step_op: DecodedOp,
        prefix: bool,
    ) {
        let strict = self.strict();
        let is_super = matches!(cm.object.without_parentheses(), Expression::Super(_));
        if is_super {
            self.emit(DecodedOp::This);
            self.compile_expr(&cm.expression);
            self.emit(DecodedOp::Dup2);
            self.emit(DecodedOp::GetSuperElem);
        } else {
            self.compile_expr(&cm.object);
            self.compile_expr(&cm.expression);
            self.emit(DecodedOp::Dup2);
            self.emit(DecodedOp::GetElem);
        }
        self.emit(DecodedOp::ToNumeric);
        if prefix {
            self.emit(step_op);
            if is_super {
                self.emit(DecodedOp::SetSuperElem(strict));
            } else {
                self.emit(DecodedOp::SetElem(strict));
            }
        } else {
            let old_tmp = self.alloc_temp();
            self.emit(DecodedOp::Dup);
            self.emit(DecodedOp::InitLocal(old_tmp));
            self.emit(step_op);
            if is_super {
                self.emit(DecodedOp::SetSuperElem(strict));
            } else {
                self.emit(DecodedOp::SetElem(strict));
            }
            self.emit(DecodedOp::Pop);
            self.emit(DecodedOp::GetLocal(old_tmp));
            self.free_temp(old_tmp);
        }
    }

    fn emit_update_private_member(
        &mut self,
        pf: &'a PrivateFieldExpression<'a>,
        step_op: DecodedOp,
        prefix: bool,
    ) {
        let pid = self.resolve_private_id(pf.field.name.as_str());
        self.compile_expr(&pf.object);
        self.emit(DecodedOp::Dup);
        self.emit(DecodedOp::GetPrivate(pid));
        self.emit(DecodedOp::ToNumeric);
        if prefix {
            self.emit(step_op);
            self.emit(DecodedOp::SetPrivate(pid));
        } else {
            let old_tmp = self.alloc_temp();
            self.emit(DecodedOp::Dup);
            self.emit(DecodedOp::InitLocal(old_tmp));
            self.emit(step_op);
            self.emit(DecodedOp::SetPrivate(pid));
            self.emit(DecodedOp::Pop);
            self.emit(DecodedOp::GetLocal(old_tmp));
            self.free_temp(old_tmp);
        }
    }

    fn compile_assignment_expr(&mut self, ae: &'a AssignmentExpression<'a>) {
        if ae.operator == AssignmentOperator::Assign {
            if let Some(simple) = ae.left.as_simple_assignment_target() {
                self.compile_simple_assign(simple, &ae.right);
            } else if let Some(pat) = ae.left.as_assignment_target_pattern() {
                self.compile_expr(&ae.right);
                self.emit(DecodedOp::Dup);
                self.compile_assignment_target_pattern(pat);
            }
            return;
        }

        let Some(simple) = ae.left.as_simple_assignment_target() else {
            self.set_err("SyntaxError: Invalid left-hand side in assignment");
            self.emit(DecodedOp::ConstUndef);
            return;
        };

        if let Some(bin_op) = ae.operator.to_binary_operator() {
            self.compile_compound_binary_assign(simple, bin_op, &ae.right);
        } else if let Some(log_op) = ae.operator.to_logical_operator() {
            self.compile_logical_assign(simple, log_op, &ae.right);
        }
    }

    fn compile_simple_assign(
        &mut self,
        simple: &'a SimpleAssignmentTarget<'a>,
        rhs: &'a Expression<'a>,
    ) {
        let strict = self.strict();
        match Self::unwrap_simple_target(simple) {
            Ok(SimpleAssignmentTarget::AssignmentTargetIdentifier(id)) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                let hint = if rhs.is_anonymous_function_definition() {
                    Some(atom)
                } else {
                    None
                };
                self.compile_expr_named(rhs, hint);
                self.emit_store_resolved(rb, BindMode::Assign, atom);
            }
            Ok(SimpleAssignmentTarget::StaticMemberExpression(sm)) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.compile_expr(rhs);
                    self.emit(DecodedOp::SetSuperProp(atom, strict));
                } else {
                    self.compile_expr(&sm.object);
                    self.compile_expr(rhs);
                    self.emit(DecodedOp::SetProp(atom, strict));
                }
            }
            Ok(SimpleAssignmentTarget::ComputedMemberExpression(cm)) => {
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.compile_expr(&cm.expression);
                    self.compile_expr(rhs);
                    self.emit(DecodedOp::SetSuperElem(strict));
                } else {
                    self.compile_expr(&cm.object);
                    self.compile_expr(&cm.expression);
                    self.compile_expr(rhs);
                    self.emit(DecodedOp::SetElem(strict));
                }
            }
            Ok(SimpleAssignmentTarget::PrivateFieldExpression(pf)) => {
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_expr(&pf.object);
                self.compile_expr(rhs);
                self.emit(DecodedOp::SetPrivate(pid));
            }
            Err(expr) => {
                self.compile_expr(rhs);
                self.compile_assign_top_val_to_expr_target(expr);
            }
            _ => {
                self.compile_expr(rhs);
            }
        }
    }

    fn compile_assign_top_val_to_expr_target(&mut self, target_expr: &'a Expression<'a>) {
        let strict = self.strict();
        match target_expr {
            Expression::Identifier(id) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                self.emit_store_resolved(rb, BindMode::Assign, atom);
            }
            Expression::StaticMemberExpression(sm) => {
                let val_tmp = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(val_tmp));
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::GetLocal(val_tmp));
                    self.emit(DecodedOp::SetSuperProp(atom, strict));
                } else {
                    self.compile_expr(&sm.object);
                    self.emit(DecodedOp::GetLocal(val_tmp));
                    self.emit(DecodedOp::SetProp(atom, strict));
                }
                self.free_temp(val_tmp);
            }
            Expression::ComputedMemberExpression(cm) => {
                let val_tmp = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(val_tmp));
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetLocal(val_tmp));
                    self.emit(DecodedOp::SetSuperElem(strict));
                } else {
                    self.compile_expr(&cm.object);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::GetLocal(val_tmp));
                    self.emit(DecodedOp::SetElem(strict));
                }
                self.free_temp(val_tmp);
            }
            Expression::PrivateFieldExpression(pf) => {
                let val_tmp = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(val_tmp));
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_expr(&pf.object);
                self.emit(DecodedOp::GetLocal(val_tmp));
                self.emit(DecodedOp::SetPrivate(pid));
                self.free_temp(val_tmp);
            }
            _ => {
                self.set_err("SyntaxError: Invalid left-hand side in assignment");
            }
        }
    }

    fn compile_compound_binary_assign(
        &mut self,
        simple: &'a SimpleAssignmentTarget<'a>,
        bin_op: BinaryOperator,
        rhs: &'a Expression<'a>,
    ) {
        let op = Self::binary_op(bin_op);
        let strict = self.strict();
        match Self::unwrap_simple_target(simple) {
            Ok(SimpleAssignmentTarget::AssignmentTargetIdentifier(id)) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                self.emit_get_resolved(rb.clone());
                self.compile_expr(rhs);
                self.emit(op);
                self.emit_store_resolved(rb, BindMode::Assign, atom);
            }
            Ok(SimpleAssignmentTarget::StaticMemberExpression(sm)) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::Dup);
                    self.emit(DecodedOp::GetSuperProp(atom));
                    self.compile_expr(rhs);
                    self.emit(op);
                    self.emit(DecodedOp::SetSuperProp(atom, strict));
                } else {
                    self.compile_expr(&sm.object);
                    self.emit(DecodedOp::Dup);
                    self.emit_get_prop(atom);
                    self.compile_expr(rhs);
                    self.emit(op);
                    self.emit(DecodedOp::SetProp(atom, strict));
                }
            }
            Ok(SimpleAssignmentTarget::ComputedMemberExpression(cm)) => {
                if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                    self.emit(DecodedOp::This);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::Dup2);
                    self.emit(DecodedOp::GetSuperElem);
                    self.compile_expr(rhs);
                    self.emit(op);
                    self.emit(DecodedOp::SetSuperElem(strict));
                } else {
                    self.compile_expr(&cm.object);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::Dup2);
                    self.emit(DecodedOp::GetElem);
                    self.compile_expr(rhs);
                    self.emit(op);
                    self.emit(DecodedOp::SetElem(strict));
                }
            }
            Ok(SimpleAssignmentTarget::PrivateFieldExpression(pf)) => {
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_expr(&pf.object);
                self.emit(DecodedOp::Dup);
                self.emit(DecodedOp::GetPrivate(pid));
                self.compile_expr(rhs);
                self.emit(op);
                self.emit(DecodedOp::SetPrivate(pid));
            }
            Err(Expression::Identifier(id)) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                self.emit_get_resolved(rb.clone());
                self.compile_expr(rhs);
                self.emit(op);
                self.emit_store_resolved(rb, BindMode::Assign, atom);
            }
            _ => {
                self.set_err("SyntaxError: Invalid left-hand side in assignment");
                self.emit(DecodedOp::ConstUndef);
            }
        }
    }

    fn emit_logical_skip_jump(&mut self, log_op: LogicalOperator) -> usize {
        match log_op {
            LogicalOperator::Or => self.emit(DecodedOp::JumpIfTrue(0)),
            LogicalOperator::And => self.emit(DecodedOp::JumpIfFalse(0)),
            LogicalOperator::Coalesce => self.emit(DecodedOp::JumpIfNotNullish(0)),
        }
    }

    fn compile_logical_assign(
        &mut self,
        simple: &'a SimpleAssignmentTarget<'a>,
        log_op: LogicalOperator,
        rhs: &'a Expression<'a>,
    ) {
        let base = self.stack_depth;
        let strict = self.strict();
        match Self::unwrap_simple_target(simple) {
            Ok(SimpleAssignmentTarget::AssignmentTargetIdentifier(id)) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                self.emit_get_resolved(rb.clone());
                self.emit(DecodedOp::Dup);
                let j_skip = self.emit_logical_skip_jump(log_op);
                self.emit(DecodedOp::Pop);
                let hint = if rhs.is_anonymous_function_definition() {
                    Some(atom)
                } else {
                    None
                };
                self.compile_expr_named(rhs, hint);
                self.emit_store_resolved(rb, BindMode::Assign, atom);
                let end_ip = self.here();
                self.patch_jump(j_skip, end_ip);
                self.stack_depth = base + 1;
            }
            Ok(SimpleAssignmentTarget::StaticMemberExpression(sm)) => {
                let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                let is_super = matches!(sm.object.without_parentheses(), Expression::Super(_));
                if is_super {
                    self.emit(DecodedOp::This);
                    self.emit(DecodedOp::Dup);
                    self.emit(DecodedOp::GetSuperProp(atom));
                } else {
                    self.compile_expr(&sm.object);
                    self.emit(DecodedOp::Dup);
                    self.emit_get_prop(atom);
                }
                self.emit(DecodedOp::Dup);
                let j_skip = self.emit_logical_skip_jump(log_op);
                self.emit(DecodedOp::Pop);
                self.compile_expr(rhs);
                if is_super {
                    self.emit(DecodedOp::SetSuperProp(atom, strict));
                } else {
                    self.emit(DecodedOp::SetProp(atom, strict));
                }
                let j_done = self.emit(DecodedOp::Jump(0));

                let skip_ip = self.here();
                self.patch_jump(j_skip, skip_ip);
                self.stack_depth = base + 2;
                self.emit(DecodedOp::Swap);
                self.emit(DecodedOp::Pop);

                let done_ip = self.here();
                self.patch_jump(j_done, done_ip);
                self.stack_depth = base + 1;
            }
            Ok(SimpleAssignmentTarget::ComputedMemberExpression(cm)) => {
                let is_super = matches!(cm.object.without_parentheses(), Expression::Super(_));
                if is_super {
                    self.emit(DecodedOp::This);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::Dup2);
                    self.emit(DecodedOp::GetSuperElem);
                } else {
                    self.compile_expr(&cm.object);
                    self.compile_expr(&cm.expression);
                    self.emit(DecodedOp::Dup2);
                    self.emit(DecodedOp::GetElem);
                }
                self.emit(DecodedOp::Dup);
                let j_skip = self.emit_logical_skip_jump(log_op);
                self.emit(DecodedOp::Pop);
                self.compile_expr(rhs);
                if is_super {
                    self.emit(DecodedOp::SetSuperElem(strict));
                } else {
                    self.emit(DecodedOp::SetElem(strict));
                }
                let j_done = self.emit(DecodedOp::Jump(0));

                let skip_ip = self.here();
                self.patch_jump(j_skip, skip_ip);
                self.stack_depth = base + 3;
                let tmp = self.alloc_temp();
                self.emit(DecodedOp::InitLocal(tmp));
                self.emit(DecodedOp::Pop);
                self.emit(DecodedOp::Pop);
                self.emit(DecodedOp::GetLocal(tmp));
                self.free_temp(tmp);

                let done_ip = self.here();
                self.patch_jump(j_done, done_ip);
                self.stack_depth = base + 1;
            }
            Ok(SimpleAssignmentTarget::PrivateFieldExpression(pf)) => {
                let pid = self.resolve_private_id(pf.field.name.as_str());
                self.compile_expr(&pf.object);
                self.emit(DecodedOp::Dup);
                self.emit(DecodedOp::GetPrivate(pid));
                self.emit(DecodedOp::Dup);
                let j_skip = self.emit_logical_skip_jump(log_op);
                self.emit(DecodedOp::Pop);
                self.compile_expr(rhs);
                self.emit(DecodedOp::SetPrivate(pid));
                let j_done = self.emit(DecodedOp::Jump(0));

                let skip_ip = self.here();
                self.patch_jump(j_skip, skip_ip);
                self.stack_depth = base + 2;
                self.emit(DecodedOp::Swap);
                self.emit(DecodedOp::Pop);

                let done_ip = self.here();
                self.patch_jump(j_done, done_ip);
                self.stack_depth = base + 1;
            }
            Err(Expression::Identifier(id)) => {
                let atom = self.ctx.atoms.intern_str(id.name.as_str());
                let rb = self.resolve_key(BindingKey::Ident(atom));
                self.emit_get_resolved(rb.clone());
                self.emit(DecodedOp::Dup);
                let j_skip = self.emit_logical_skip_jump(log_op);
                self.emit(DecodedOp::Pop);
                self.compile_expr(rhs);
                self.emit_store_resolved(rb, BindMode::Assign, atom);
                let end_ip = self.here();
                self.patch_jump(j_skip, end_ip);
                self.stack_depth = base + 1;
            }
            _ => {
                self.set_err("SyntaxError: Invalid left-hand side in assignment");
                self.emit(DecodedOp::ConstUndef);
            }
        }
    }

    fn compile_assign_value_to_target(&mut self, target: &'a AssignmentTarget<'a>) {
        if let Some(simple) = target.as_simple_assignment_target() {
            match Self::unwrap_simple_target(simple) {
                Ok(SimpleAssignmentTarget::AssignmentTargetIdentifier(id)) => {
                    let atom = self.ctx.atoms.intern_str(id.name.as_str());
                    let rb = self.resolve_key(BindingKey::Ident(atom));
                    self.emit_store_resolved(rb, BindMode::Assign, atom);
                }
                Ok(SimpleAssignmentTarget::StaticMemberExpression(sm)) => {
                    let val_tmp = self.alloc_temp();
                    self.emit(DecodedOp::InitLocal(val_tmp));
                    let atom = self.ctx.atoms.intern_str(sm.property.name.as_str());
                    let strict = self.strict();
                    if matches!(sm.object.without_parentheses(), Expression::Super(_)) {
                        self.emit(DecodedOp::This);
                        self.emit(DecodedOp::GetLocal(val_tmp));
                        self.emit(DecodedOp::SetSuperProp(atom, strict));
                    } else {
                        self.compile_expr(&sm.object);
                        self.emit(DecodedOp::GetLocal(val_tmp));
                        self.emit(DecodedOp::SetProp(atom, strict));
                    }
                    self.free_temp(val_tmp);
                }
                Ok(SimpleAssignmentTarget::ComputedMemberExpression(cm)) => {
                    let val_tmp = self.alloc_temp();
                    self.emit(DecodedOp::InitLocal(val_tmp));
                    let strict = self.strict();
                    if matches!(cm.object.without_parentheses(), Expression::Super(_)) {
                        self.emit(DecodedOp::This);
                        self.compile_expr(&cm.expression);
                        self.emit(DecodedOp::GetLocal(val_tmp));
                        self.emit(DecodedOp::SetSuperElem(strict));
                    } else {
                        self.compile_expr(&cm.object);
                        self.compile_expr(&cm.expression);
                        self.emit(DecodedOp::GetLocal(val_tmp));
                        self.emit(DecodedOp::SetElem(strict));
                    }
                    self.free_temp(val_tmp);
                }
                Ok(SimpleAssignmentTarget::PrivateFieldExpression(pf)) => {
                    let val_tmp = self.alloc_temp();
                    self.emit(DecodedOp::InitLocal(val_tmp));
                    let pid = self.resolve_private_id(pf.field.name.as_str());
                    self.compile_expr(&pf.object);
                    self.emit(DecodedOp::GetLocal(val_tmp));
                    self.emit(DecodedOp::SetPrivate(pid));
                    self.free_temp(val_tmp);
                }
                Err(expr) => {
                    self.compile_assign_top_val_to_expr_target(expr);
                }
                _ => {}
            }
        } else if let Some(pat) = target.as_assignment_target_pattern() {
            self.emit(DecodedOp::Dup);
            self.compile_assignment_target_pattern(pat);
        }
    }

    fn compile_assignment_target_pattern(&mut self, pat: &'a AssignmentTargetPattern<'a>) {
        match pat {
            AssignmentTargetPattern::ObjectAssignmentTarget(obj) => {
                self.compile_object_assignment_target(obj);
            }
            AssignmentTargetPattern::ArrayAssignmentTarget(arr) => {
                self.compile_array_assignment_target(arr);
            }
        }
    }

    fn compile_assign_maybe_default(&mut self, md: &'a AssignmentTargetMaybeDefault<'a>) {
        match md {
            AssignmentTargetMaybeDefault::AssignmentTargetWithDefault(wd) => {
                let base = self.stack_depth;
                self.emit(DecodedOp::Dup);
                let j_undef = self.emit(DecodedOp::JumpIfUndef(0));
                let j_done = self.emit(DecodedOp::Jump(0));
                let def_ip = self.here();
                self.patch_jump(j_undef, def_ip);
                self.stack_depth = base;
                self.emit(DecodedOp::Pop);
                let hint = match &wd.binding {
                    AssignmentTarget::AssignmentTargetIdentifier(id) => {
                        Some(self.ctx.atoms.intern_str(id.name.as_str()))
                    }
                    _ => None,
                };
                self.compile_expr_named(&wd.init, hint);
                let done_ip = self.here();
                self.patch_jump(j_done, done_ip);
                self.stack_depth = base;
                self.compile_assign_value_to_target(&wd.binding);
                self.emit(DecodedOp::Pop);
            }
            _ => {
                if let Some(t) = md.as_assignment_target() {
                    self.compile_assign_value_to_target(t);
                    self.emit(DecodedOp::Pop);
                } else {
                    self.emit(DecodedOp::Pop);
                }
            }
        }
    }

    fn compile_object_assignment_target(&mut self, obj: &'a ObjectAssignmentTarget<'a>) {
        self.emit_require_object_coercible();
        let src_local = self.alloc_temp();
        self.emit(DecodedOp::InitLocal(src_local));

        let has_computed = obj.properties.iter().any(|p| match p {
            AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(_) => false,
            AssignmentTargetProperty::AssignmentTargetPropertyProperty(pp) => pp.name.is_computed(),
        });
        let dyn_keys_local = if obj.rest.is_some() && has_computed {
            let dk = self.alloc_temp();
            self.emit(DecodedOp::NewArray(0));
            self.emit(DecodedOp::InitLocal(dk));
            Some(dk)
        } else {
            None
        };
        let mut static_excl: Vec<Atom> = Vec::new();

        for prop in &obj.properties {
            match prop {
                AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(idp) => {
                    let atom = self.ctx.atoms.intern_str(idp.binding.name.as_str());
                    if let Some(dk) = dyn_keys_local {
                        self.emit(DecodedOp::GetLocal(dk));
                        self.emit_atom_str(atom);
                        self.emit(DecodedOp::ArrayPush);
                        self.emit(DecodedOp::Pop);
                    } else if obj.rest.is_some() {
                        static_excl.push(atom);
                    }
                    self.emit(DecodedOp::GetLocal(src_local));
                    self.emit_get_prop(atom);
                    if let Some(init_e) = &idp.init {
                        let base = self.stack_depth;
                        self.emit(DecodedOp::Dup);
                        let j_undef = self.emit(DecodedOp::JumpIfUndef(0));
                        let j_done = self.emit(DecodedOp::Jump(0));
                        let def_ip = self.here();
                        self.patch_jump(j_undef, def_ip);
                        self.stack_depth = base;
                        self.emit(DecodedOp::Pop);
                        self.compile_expr_named(init_e, Some(atom));
                        let done_ip = self.here();
                        self.patch_jump(j_done, done_ip);
                        self.stack_depth = base;
                    }
                    let rb = self.resolve_key(BindingKey::Ident(atom));
                    self.emit_store_resolved(rb, BindMode::Assign, atom);
                    self.emit(DecodedOp::Pop);
                }
                AssignmentTargetProperty::AssignmentTargetPropertyProperty(pp) => {
                    if let Some(atom) = self.property_key_static_atom(&pp.name) {
                        if let Some(dk) = dyn_keys_local {
                            self.emit(DecodedOp::GetLocal(dk));
                            self.emit_atom_str(atom);
                            self.emit(DecodedOp::ArrayPush);
                            self.emit(DecodedOp::Pop);
                        } else if obj.rest.is_some() {
                            static_excl.push(atom);
                        }
                        self.emit(DecodedOp::GetLocal(src_local));
                        self.emit_get_prop(atom);
                    } else if let Some(kexpr) = pp.name.as_expression() {
                        let key_tmp = self.alloc_temp();
                        self.compile_expr(kexpr);
                        self.emit(DecodedOp::InitLocal(key_tmp));
                        if let Some(dk) = dyn_keys_local {
                            self.emit(DecodedOp::GetLocal(dk));
                            self.emit(DecodedOp::GetLocal(key_tmp));
                            self.emit(DecodedOp::ArrayPush);
                            self.emit(DecodedOp::Pop);
                        }
                        self.emit(DecodedOp::GetLocal(src_local));
                        self.emit(DecodedOp::GetLocal(key_tmp));
                        self.emit(DecodedOp::GetElem);
                        self.free_temp(key_tmp);
                    } else {
                        self.emit(DecodedOp::ConstUndef);
                    }
                    self.compile_assign_maybe_default(&pp.binding);
                }
            }
        }

        if let Some(rest) = &obj.rest {
            self.emit(DecodedOp::GetLocal(src_local));
            if let Some(dk) = dyn_keys_local {
                self.emit(DecodedOp::GetLocal(dk));
                self.emit(DecodedOp::RestObject(u16::MAX));
                self.free_temp(dk);
            } else {
                let excl_idx = self.rest_exclusions.len() as u16;
                self.rest_exclusions.push(static_excl);
                self.emit(DecodedOp::RestObject(excl_idx));
            }
            self.compile_assign_value_to_target(&rest.target);
            self.emit(DecodedOp::Pop);
        }

        self.free_temp(src_local);
    }

    fn compile_array_assignment_target(&mut self, arr: &'a ArrayAssignmentTarget<'a>) {
        self.emit(DecodedOp::GetIterator);
        let iter_local = self.alloc_temp();
        let next_local = self.alloc_temp();
        let done_local = self.alloc_temp();
        let res_local = self.alloc_temp();
        let exc_local = self.alloc_temp();

        self.emit(DecodedOp::InitLocal(next_local));
        self.emit(DecodedOp::InitLocal(iter_local));
        self.emit(DecodedOp::ConstFalse);
        self.emit(DecodedOp::InitLocal(done_local));

        let try_stack = self.stack_depth as u16;
        let try_env = self.env_depth;
        let try_idx = self.tries.len() as u16;
        self.tries.push(TryEntry {
            catch_ip: None,
            finally_ip: None,
            stack_depth: try_stack,
            env_depth: try_env,
        });
        self.emit(DecodedOp::EnterTry(try_idx));
        self.control_stack.push(ControlItem::TryHandler);

        for el in &arr.elements {
            self.emit_iterator_step(iter_local, next_local, done_local, res_local);
            if let Some(md) = el.as_assignment_target_maybe_default() {
                self.compile_assign_maybe_default(md);
            } else {
                self.emit(DecodedOp::Pop);
            }
        }

        if let Some(rest) = &arr.rest {
            self.emit_iterator_drain_rest(iter_local, next_local, done_local, res_local);
            self.compile_assign_value_to_target(&rest.target);
            self.emit(DecodedOp::Pop);
        }

        let p_try = self.control_stack.pop();
        debug_assert!(matches!(p_try, Some(ControlItem::TryHandler)));
        self.emit(DecodedOp::LeaveTry);

        self.emit(DecodedOp::GetLocal(done_local));
        let j_skip_close = self.emit(DecodedOp::JumpIfTrue(0));
        self.emit(DecodedOp::GetLocal(iter_local));
        self.emit(DecodedOp::GetLocal(next_local));
        self.emit(DecodedOp::IteratorClose);
        let j_over_catch = self.emit(DecodedOp::Jump(0));

        let catch_ip = self.here();
        self.tries[try_idx as usize].catch_ip = Some(catch_ip as u32);
        self.stack_depth = (try_stack as i32) + 1;
        self.emit(DecodedOp::InitLocal(exc_local));

        self.emit(DecodedOp::GetLocal(done_local));
        let j_skip_exc_close = self.emit(DecodedOp::JumpIfTrue(0));

        let inner_try = self.tries.len() as u16;
        self.tries.push(TryEntry {
            catch_ip: None,
            finally_ip: None,
            stack_depth: try_stack,
            env_depth: try_env,
        });
        self.emit(DecodedOp::EnterTry(inner_try));
        self.emit(DecodedOp::GetLocal(iter_local));
        self.emit(DecodedOp::GetLocal(next_local));
        self.emit(DecodedOp::IteratorClose);
        self.emit(DecodedOp::LeaveTry);
        let j_after_inner = self.emit(DecodedOp::Jump(0));

        let inner_catch = self.here();
        self.tries[inner_try as usize].catch_ip = Some(inner_catch as u32);
        self.stack_depth = (try_stack as i32) + 1;
        self.emit(DecodedOp::Pop);

        let rethrow_ip = self.here();
        self.patch_jump(j_skip_exc_close, rethrow_ip);
        self.patch_jump(j_after_inner, rethrow_ip);
        self.emit(DecodedOp::GetLocal(exc_local));
        self.emit(DecodedOp::Throw);

        let end_ip = self.here();
        self.patch_jump(j_skip_close, end_ip);
        self.patch_jump(j_over_catch, end_ip);
        self.stack_depth = try_stack as i32;

        self.free_temp(exc_local);
        self.free_temp(res_local);
        self.free_temp(done_local);
        self.free_temp(next_local);
        self.free_temp(iter_local);
    }

    fn compile_yield_expr(&mut self, ye: &'a YieldExpression<'a>) {
        if !ye.delegate {
            if let Some(arg) = &ye.argument {
                self.compile_expr(arg);
            } else {
                self.emit(DecodedOp::ConstUndef);
            }
            if self.is_async() && self.is_generator() {
                self.emit(DecodedOp::Await);
            }
            self.emit(DecodedOp::Yield);
            return;
        }

        let base = self.stack_depth;
        if let Some(arg) = &ye.argument {
            self.compile_expr(arg);
        } else {
            self.emit(DecodedOp::ConstUndef);
        }
        if self.is_async() {
            self.emit(DecodedOp::GetAsyncIterator);
        } else {
            self.emit(DecodedOp::GetIterator);
        }

        let iter_tmp = self.alloc_temp();
        let next_tmp = self.alloc_temp();
        let recv_tmp = self.alloc_temp();
        let res_tmp = self.alloc_temp();

        self.emit(DecodedOp::InitLocal(next_tmp));
        self.emit(DecodedOp::InitLocal(iter_tmp));
        self.emit(DecodedOp::ConstUndef);
        self.emit(DecodedOp::InitLocal(recv_tmp));

        let loop_top = self.here();
        self.emit(DecodedOp::GetLocal(iter_tmp));
        self.emit(DecodedOp::GetLocal(next_tmp));
        self.emit(DecodedOp::GetLocal(recv_tmp));
        self.emit(DecodedOp::CallElem(1));
        if self.is_async() {
            self.emit(DecodedOp::Await);
        }
        self.emit(DecodedOp::InitLocal(res_tmp));

        self.emit(DecodedOp::GetLocal(res_tmp));
        self.emit_get_prop(ATOM_DONE);
        let j_done = self.emit(DecodedOp::JumpIfTrue(0));

        self.emit(DecodedOp::GetLocal(res_tmp));
        self.emit_get_prop(ATOM_VALUE);
        self.emit(DecodedOp::Yield);
        self.emit(DecodedOp::InitLocal(recv_tmp));
        self.emit(DecodedOp::Jump(loop_top as i32));

        let done_ip = self.here();
        self.patch_jump(j_done, done_ip);
        self.stack_depth = base;
        self.emit(DecodedOp::GetLocal(res_tmp));
        self.emit_get_prop(ATOM_VALUE);

        self.free_temp(res_tmp);
        self.free_temp(recv_tmp);
        self.free_temp(next_tmp);
        self.free_temp(iter_tmp);
    }

    fn compile_dynamic_import(&mut self, ie: &'a ImportExpression<'a>) {
        let base = self.stack_depth;
        self.compile_expr(&ie.source);
        let src_tmp = self.alloc_temp();
        self.emit(DecodedOp::InitLocal(src_tmp));
        if let Some(opts) = &ie.options {
            self.compile_expr(opts);
            self.emit(DecodedOp::Pop);
        }

        let hook_atom = self.ctx.atoms.intern_str("__import");
        self.emit(DecodedOp::GetGlobalTypeof(hook_atom));
        self.emit(DecodedOp::TypeOf);
        self.emit_str_ref("function");
        self.emit(DecodedOp::StrictEq);
        let j_no_hook = self.emit(DecodedOp::JumpIfFalse(0));

        self.emit(DecodedOp::GetGlobal(hook_atom));
        self.emit(DecodedOp::GetLocal(src_tmp));
        self.emit(DecodedOp::Call(1));
        let j_done = self.emit(DecodedOp::Jump(0));

        let no_hook_ip = self.here();
        self.patch_jump(j_no_hook, no_hook_ip);
        self.stack_depth = base;

        let prom_atom = self.ctx.atoms.intern_str("Promise");
        let rej_atom = self.ctx.atoms.intern_str("reject");
        let te_atom = self.ctx.atoms.intern_str("TypeError");
        self.emit(DecodedOp::GetGlobal(prom_atom));
        self.emit(DecodedOp::Dup);
        self.emit_get_prop(rej_atom);
        self.emit(DecodedOp::GetGlobal(te_atom));
        self.emit_str_ref("Dynamic import is not supported");
        self.emit(DecodedOp::New(1));
        self.emit(DecodedOp::CallElem(1));

        let done_ip = self.here();
        self.patch_jump(j_done, done_ip);
        self.stack_depth = base + 1;
        self.free_temp(src_tmp);
    }
}

fn compile_program_entry(
    code: &str,
    url: &str,
    atoms: &mut AtomTable,
    inherit_strict: bool,
    is_script: bool,
    in_direct_eval: bool,
) -> Result<Arc<Chunk>, String> {
    let chunk = {
        let allocator = Allocator::default();
        let source_type = if is_script && inherit_strict {
            SourceType::unambiguous()
        } else {
            SourceType::script()
        };

        let ret = Parser::new(&allocator, code, source_type)
            .with_options(ParseOptions::default())
            .parse();

        if ret.fatal_error || !ret.diagnostics.is_empty() {
            let msg = ret
                .diagnostics
                .first()
                .map(|d| format!("SyntaxError: {d}"))
                .unwrap_or_else(|| "SyntaxError: Parse error".to_string());
            return Err(msg);
        }

        if !in_direct_eval && code.len() <= 32_768 {
            let sem = SemanticBuilder::new()
                .with_check_syntax_error(true)
                .build(&ret.program);
            if let Some(d) = sem.diagnostics.first() {
                return Err(format!("SyntaxError: {d}"));
            }
        }

        let mut analyzer = Analyzer::new(atoms);
        let root_fid =
            analyzer.analyze_top_program(&ret.program, inherit_strict, is_script, in_direct_eval);
        if let Some(err) = analyzer.tree.early_error {
            return Err(err);
        }
        analyzer.tree.finalize(in_direct_eval);

        let line_idx = LineIndex::new(code);
        let script = ScriptSource::new(url, code);
        let mut tree = analyzer.tree;

        let mut shared = SharedCtx {
            tree: &mut tree,
            atoms,
            lines: &line_idx,
            full_source: code,
            script,
            str_pool: HashSet::new(),
            private_scopes: Vec::new(),
            in_finally_depth: 0,
        };

        let mut emitter = FuncEmitter::new(&mut shared, root_fid, None, None, true);
        emitter.emit_root_prologue(&ret.program.body);
        emitter.compile_statements(&ret.program.body);
        emitter.emit_implicit_return();

        if let Some(err) = emitter.error.take() {
            return Err(err);
        }

        emitter.into_chunk()
    };

    if code.len() > 32_768 {
        crate::collect_memory(true);
    }

    Ok(chunk)
}

pub fn compile_script(
    code: &str,
    url: &str,
    atoms: &mut AtomTable,
    inherit_strict: bool,
) -> Result<Arc<Chunk>, String> {
    compile_program_entry(code, url, atoms, inherit_strict, true, false)
}

pub fn compile_eval(
    code: &str,
    url: &str,
    atoms: &mut AtomTable,
    inherit_strict: bool,
    in_direct_eval: bool,
) -> Result<Arc<Chunk>, String> {
    compile_program_entry(code, url, atoms, inherit_strict, false, in_direct_eval)
}

pub fn compile_function(
    params_src: &str,
    body_src: &str,
    kind: FnCompileKind,
    atoms: &mut AtomTable,
) -> Result<Arc<Chunk>, String> {
    let prefix = match kind {
        FnCompileKind::Normal => "function anonymous(",
        FnCompileKind::Async => "async function anonymous(",
        FnCompileKind::Generator => "function* anonymous(",
        FnCompileKind::AsyncGenerator => "async function* anonymous(",
    };

    {
        let param_allocator = Allocator::default();
        let param_check_src = format!("({prefix}{params_src}\n) {{}})");
        let param_ret = Parser::new(&param_allocator, &param_check_src, SourceType::script())
            .with_options(ParseOptions::default())
            .parse();
        if param_ret.fatal_error
            || !param_ret.diagnostics.is_empty()
            || param_ret.program.body.len() != 1
        {
            let msg = param_ret
                .diagnostics
                .first()
                .map(|d| format!("SyntaxError: {d}"))
                .unwrap_or_else(|| "SyntaxError: Invalid function parameter list".to_string());
            return Err(msg);
        }
    }

    let wrapped = format!("({prefix}{params_src}\n) {{\n{body_src}\n}})");
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, &wrapped, SourceType::script())
        .with_options(ParseOptions::default())
        .parse();

    if ret.fatal_error || !ret.diagnostics.is_empty() {
        let msg = ret
            .diagnostics
            .first()
            .map(|d| format!("SyntaxError: {d}"))
            .unwrap_or_else(|| "SyntaxError: Invalid function body".to_string());
        return Err(msg);
    }

    if wrapped.len() <= 32_768 {
        let sem = SemanticBuilder::new()
            .with_check_syntax_error(true)
            .build(&ret.program);
        if let Some(d) = sem.diagnostics.first() {
            return Err(format!("SyntaxError: {d}"));
        }
    }

    if ret.program.body.len() != 1 {
        return Err("SyntaxError: Invalid dynamic function".to_string());
    }
    let Statement::ExpressionStatement(es) = &ret.program.body[0] else {
        return Err("SyntaxError: Invalid dynamic function".to_string());
    };
    let Expression::FunctionExpression(func) = es.expression.without_parentheses() else {
        return Err("SyntaxError: Invalid dynamic function".to_string());
    };

    let mut analyzer = Analyzer::new(atoms);
    let fid = analyzer.analyze_function_node(
        func, None, None, false, false, false, false, false, None, None,
    );
    if let Some(err) = analyzer.tree.early_error {
        return Err(err);
    }
    analyzer.tree.finalize(false);

    let line_idx = LineIndex::new(&wrapped);
    let script = ScriptSource::new("<anonymous>", wrapped.as_str());
    let mut tree = analyzer.tree;
    let anon_atom = atoms.intern_str("anonymous");

    let mut shared = SharedCtx {
        tree: &mut tree,
        atoms,
        lines: &line_idx,
        full_source: &wrapped,
        script,
        str_pool: HashSet::new(),
        private_scopes: Vec::new(),
        in_finally_depth: 0,
    };

    let mut emitter = FuncEmitter::new(&mut shared, fid, Some(anon_atom), Some(func.span), false);
    let empty_stmts: &[Statement<'_>] = &[];
    let body_stmts = func
        .body
        .as_ref()
        .map(|b| b.statements.as_slice())
        .unwrap_or(empty_stmts);

    emitter.emit_params_prologue(&func.params);
    emitter.emit_root_prologue(body_stmts);
    emitter.compile_statements(body_stmts);
    emitter.emit_implicit_return();

    if let Some(err) = emitter.error.take() {
        return Err(err);
    }

    Ok(emitter.into_chunk())
}
