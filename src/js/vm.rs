#![allow(dead_code)]
use crate::js::bytecode::{Chunk, DecodedOp, SharedStr, TryEntry};
use crate::js::compile;
use crate::js::jit;
use crate::js::regex::CompiledRegex;
use crate::js::val::*;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

pub type NativeFnPtr = fn(&mut Vm, Val, &[Val], Val) -> Result<Val, Val>;

pub const LAZY_PROTO_NONE: u8 = 0;
pub const LAZY_PROTO_ORDINARY: u8 = 1;
pub const LAZY_PROTO_GENERATOR: u8 = 2;
pub const LAZY_PROTO_ASYNC_GENERATOR: u8 = 3;
pub const LAZY_PROTO_MASK: u8 = 0x03;
pub const LAZY_FN_LENGTH: u8 = 1 << 2;
pub const LAZY_FN_NAME: u8 = 1 << 3;

pub const MAX_DENSE_ARRAY_LEN: u32 = 65_536;
pub const MAX_SPARSE_GAP: usize = 1024;
pub const GC_ALLOC_BYTES_THRESHOLD: usize = 4 * 1024 * 1024;

#[inline(always)]
fn can_store_dense(idx: u32, current_elems_len: usize) -> bool {
    let i = idx as usize;
    if i < current_elems_len {
        return true;
    }
    idx < MAX_DENSE_ARRAY_LEN && !(i > current_elems_len + MAX_SPARSE_GAP && idx > 1024)
}

#[derive(Clone)]
pub struct BytecodeFn {
    pub chunk: Arc<Chunk>,
    pub captured: Option<Box<(Val, Val)>>,
    pub env: u32,
    pub home_object: u32,
    pub is_constructor: bool,
    pub lazy_flags: u8,
}

const _: () = assert!(std::mem::size_of::<BytecodeFn>() <= 32);

impl BytecodeFn {
    #[inline]
    pub fn pack_captured(this_val: Option<Val>, new_target: Val) -> Option<Box<(Val, Val)>> {
        if this_val.is_none() && new_target == VAL_UNDEFINED {
            None
        } else {
            Some(Box::new((this_val.unwrap_or(VAL_EMPTY), new_target)))
        }
    }

    #[inline]
    pub fn env(&self) -> Option<EnvId> {
        (self.env != u32::MAX).then_some(self.env)
    }

    #[inline]
    pub fn home_object(&self) -> Option<ObjId> {
        (self.home_object != u32::MAX).then_some(self.home_object)
    }

    #[inline]
    pub fn captured_this(&self) -> Option<Val> {
        self.captured
            .as_deref()
            .and_then(|&(t, _)| (!t.is_empty()).then_some(t))
    }

    #[inline]
    pub fn captured_new_target(&self) -> Val {
        self.captured.as_deref().map_or(VAL_UNDEFINED, |&(_, nt)| nt)
    }
}

#[derive(Clone, Copy)]
pub struct NativeFn {
    pub func: NativeFnPtr,
    pub name: Atom,
    pub is_constructor: bool,
}

#[derive(Clone, Copy)]
pub struct HostFn {
    pub callback: super::Native,
    pub name: Atom,
}

#[derive(Clone)]
pub struct BoundFn {
    pub target: ObjId,
    pub bound_this: Val,
    pub bound_args: Vec<Val>,
    pub is_constructor: bool,
}

#[derive(Clone)]
pub enum BuiltinClosure {
    AsyncStep {
        gen_obj: ObjId,
        is_throw: bool,
    },
    AsyncGenAwait {
        gen_obj: ObjId,
        is_throw: bool,
    },
    PromiseResolve {
        promise: ObjId,
        already: Rc<Cell<bool>>,
    },
    PromiseReject {
        promise: ObjId,
        already: Rc<Cell<bool>>,
    },
    PromiseAllElem {
        index: usize,
        values: ObjId,
        remaining: Rc<Cell<usize>>,
        resolve: ObjId,
        already: Rc<Cell<bool>>,
    },
    PromiseAllSettledElem {
        index: usize,
        values: ObjId,
        remaining: Rc<Cell<usize>>,
        resolve: ObjId,
        is_reject: bool,
        already: Rc<Cell<bool>>,
    },
    PromiseAnyRejectElem {
        index: usize,
        errors: ObjId,
        remaining: Rc<Cell<usize>>,
        reject: ObjId,
        already: Rc<Cell<bool>>,
    },
    PromiseFinally {
        on_finally: ObjId,
        is_throw: bool,
    },
    PromiseFinallyConst {
        val: Val,
        is_throw: bool,
    },
    ProxyRevoke {
        proxy: ObjId,
    },
    IntlBoundFormat {
        formatter: ObjId,
        is_date: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrKind {
    Error,
    TypeError,
    RangeError,
    ReferenceError,
    SyntaxError,
    URIError,
    EvalError,
    AggregateError,
}

impl ErrKind {
    pub fn name(self) -> &'static str {
        match self {
            ErrKind::Error => "Error",
            ErrKind::TypeError => "TypeError",
            ErrKind::RangeError => "RangeError",
            ErrKind::ReferenceError => "ReferenceError",
            ErrKind::SyntaxError => "SyntaxError",
            ErrKind::URIError => "URIError",
            ErrKind::EvalError => "EvalError",
            ErrKind::AggregateError => "AggregateError",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IterKind {
    Keys,
    Values,
    Entries,
}

#[derive(Clone)]
pub struct OrderedMap {
    pub entries: Vec<Option<(MapKey, Val, Val)>>,
    pub index: HashMap<MapKey, usize>,
    pub live_count: usize,
}

impl OrderedMap {
    pub fn new() -> Self {
        OrderedMap {
            entries: Vec::new(),
            index: HashMap::new(),
            live_count: 0,
        }
    }
    pub fn get(&self, k: &MapKey) -> Option<Val> {
        let &idx = self.index.get(k)?;
        self.entries[idx].as_ref().map(|e| e.2)
    }
    pub fn has(&self, k: &MapKey) -> bool {
        self.index.contains_key(k)
    }
    pub fn set(&mut self, mk: MapKey, raw_k: Val, v: Val) {
        let canon_k = if raw_k.as_num() == Some(0.0) {
            val_num(0.0)
        } else {
            raw_k
        };
        if let Some(&idx) = self.index.get(&mk) {
            if let Some(entry) = &mut self.entries[idx] {
                entry.2 = v;
            }
        } else {
            let idx = self.entries.len();
            self.entries.push(Some((mk.clone(), canon_k, v)));
            self.index.insert(mk, idx);
            self.live_count += 1;
        }
    }
    pub fn delete(&mut self, k: &MapKey) -> bool {
        if let Some(idx) = self.index.remove(k) {
            self.entries[idx] = None;
            self.live_count -= 1;
            true
        } else {
            false
        }
    }
    pub fn clear(&mut self) {
        self.entries = Vec::new();
        self.index = HashMap::new();
        self.live_count = 0;
    }
    pub fn compact(&mut self) {
        let mut new_entries = Vec::with_capacity(self.live_count);
        self.index.clear();
        for item in self.entries.drain(..) {
            if let Some((mk, raw_k, v)) = item {
                let idx = new_entries.len();
                self.index.insert(mk.clone(), idx);
                new_entries.push(Some((mk, raw_k, v)));
            }
        }
        self.entries = new_entries;
        if self.index.capacity() > self.index.len() * 2 + 16 {
            self.index.shrink_to_fit();
        }
    }
}

#[derive(Clone)]
pub struct OrderedSet {
    pub entries: Vec<Option<(MapKey, Val)>>,
    pub index: HashMap<MapKey, usize>,
    pub live_count: usize,
}

impl OrderedSet {
    pub fn new() -> Self {
        OrderedSet {
            entries: Vec::new(),
            index: HashMap::new(),
            live_count: 0,
        }
    }
    pub fn has(&self, k: &MapKey) -> bool {
        self.index.contains_key(k)
    }
    pub fn add(&mut self, mk: MapKey, raw_v: Val) {
        if self.index.contains_key(&mk) {
            return;
        }
        let canon_v = if raw_v.as_num() == Some(0.0) {
            val_num(0.0)
        } else {
            raw_v
        };
        let idx = self.entries.len();
        self.entries.push(Some((mk.clone(), canon_v)));
        self.index.insert(mk, idx);
        self.live_count += 1;
    }
    pub fn delete(&mut self, k: &MapKey) -> bool {
        if let Some(idx) = self.index.remove(k) {
            self.entries[idx] = None;
            self.live_count -= 1;
            true
        } else {
            false
        }
    }
    pub fn clear(&mut self) {
        self.entries = Vec::new();
        self.index = HashMap::new();
        self.live_count = 0;
    }
    pub fn compact(&mut self) {
        let mut new_entries = Vec::with_capacity(self.live_count);
        self.index.clear();
        for item in self.entries.drain(..) {
            if let Some((mk, raw_v)) = item {
                let idx = new_entries.len();
                self.index.insert(mk.clone(), idx);
                new_entries.push(Some((mk, raw_v)));
            }
        }
        self.entries = new_entries;
        if self.index.capacity() > self.index.len() * 2 + 16 {
            self.index.shrink_to_fit();
        }
    }
}

#[derive(Clone)]
pub enum PromiseState {
    Pending,
    Fulfilled(Val),
    Rejected(Val),
}

#[derive(Clone)]
pub struct PromiseReaction {
    pub on_fulfilled: Option<ObjId>,
    pub on_rejected: Option<ObjId>,
    pub resolve: Option<ObjId>,
    pub reject: Option<ObjId>,
}

#[derive(Clone)]
pub struct PromiseData {
    pub state: PromiseState,
    pub reactions: Vec<PromiseReaction>,
    pub handled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GenStatus {
    SuspendedStart,
    SuspendedYield,
    Executing,
    Awaiting,
    Completed,
}

#[derive(Clone)]
pub struct ActiveTry {
    pub entry: TryEntry,
    pub stack_base: usize,
}

#[derive(Clone)]
pub struct SuspendedFrame {
    pub func_obj: ObjId,
    pub chunk: Arc<Chunk>,
    pub ip: usize,
    pub locals: Vec<Val>,
    pub expr_stack: Vec<Val>,
    pub env: Option<EnvId>,
    pub env_stack: Vec<Option<EnvId>>,
    pub tries: Vec<ActiveTry>,
    pub this_val: Val,
    pub new_target: Val,
    pub home_object: Option<ObjId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResumeKind {
    Next,
    Throw,
    Return,
}

#[derive(Clone)]
pub struct GenData {
    pub status: GenStatus,
    pub frame: Option<SuspendedFrame>,
    pub async_promise: Option<ObjId>,
}

#[derive(Clone)]
pub struct AsyncGenReq {
    pub kind: ResumeKind,
    pub arg: Val,
    pub promise: ObjId,
}

#[derive(Clone)]
pub struct AsyncGenData {
    pub status: GenStatus,
    pub frame: Option<SuspendedFrame>,
    pub queue: VecDeque<AsyncGenReq>,
}

#[derive(Clone)]
pub struct RegExpData {
    pub compiled: Arc<CompiledRegex>,
}

#[derive(Clone, Default)]
pub struct IntlNumOpts {
    pub locale: String,
    pub style: String,
    pub currency: String,
    pub use_grouping: bool,
    pub min_int: usize,
    pub min_frac: usize,
    pub max_frac: usize,
    pub notation: String,
}

#[derive(Clone, Default)]
pub struct IntlDateOpts {
    pub locale: String,
    pub time_zone: String,
    pub hour12: Option<bool>,
    pub year: String,
    pub month: String,
    pub day: String,
    pub hour: String,
    pub minute: String,
    pub second: String,
    pub weekday: String,
}

#[derive(Clone, Copy)]
pub struct ProxyData {
    pub target: Option<ObjId>,
    pub handler: Option<ObjId>,
}

#[derive(Clone)]
pub struct StringIterData {
    pub data: Arc<[u16]>,
    pub pos: usize,
}

#[derive(Clone, Copy)]
pub struct RegExpStringIterData {
    pub regexp: ObjId,
    pub str_val: Val,
    pub global: bool,
    pub unicode: bool,
    pub done: bool,
}

#[derive(Clone, Copy)]
pub struct TypedArrayData {
    pub buf: BufId,
    pub kind: TypedKind,
    pub byte_offset: usize,
    pub len: usize,
}

#[derive(Clone, Copy)]
pub struct DataViewData {
    pub buf: BufId,
    pub byte_offset: usize,
    pub byte_len: usize,
}

#[derive(Clone)]
pub enum ObjectKind {
    Ordinary,
    Array { len: u32 },
    BytecodeFn(Box<BytecodeFn>),
    NativeFn(Box<NativeFn>),
    HostFn(Box<HostFn>),
    BoundFn(Box<BoundFn>),
    BuiltinClosure(Box<BuiltinClosure>),
    Arguments,
    StringBox(Box<Arc<[u16]>>),
    NumberBox(f64),
    BoolBox(bool),
    SymbolBox(SymId),
    BigIntBox(BigIntId),
    Date(f64),
    RegExp(Box<RegExpData>),
    Error(ErrKind),
    Promise(Box<PromiseData>),
    Generator(Box<GenData>),
    AsyncGenerator(Box<AsyncGenData>),
    Proxy(Box<ProxyData>),
    Map(Box<OrderedMap>),
    Set(Box<OrderedSet>),
    MapIter { map: ObjId, cursor: u32, kind: IterKind },
    SetIter { set: ObjId, cursor: u32, kind: IterKind },
    ArrayIter { target: ObjId, index: u32, kind: IterKind, done: bool },
    StringIter(Box<StringIterData>),
    RegExpStringIter(Box<RegExpStringIterData>),
    WeakMap(Box<HashMap<ObjId, Val>>),
    WeakSet(Box<HashSet<ObjId>>),
    WeakRef(Option<ObjId>),
    FinalizationRegistry,
    ArrayBuffer(BufId),
    SharedArrayBuffer(BufId),
    TypedArray(Box<TypedArrayData>),
    DataView(Box<DataViewData>),
    IntlNumberFormat(Box<IntlNumOpts>),
    IntlDateTimeFormat(Box<IntlDateOpts>),
    IntlGeneric(Box<String>),
}

pub struct ObjectExtras {
    pub prop_map: Option<HashMap<PropKey, u32>>,
    pub privates: Vec<(u32, PrivateSlot)>,
}

pub struct JsObject {
    pub proto_id: ObjId,
    pub extensible: bool,
    pub is_htmldda: bool,
    pub elements: Option<Box<Vec<Val>>>,
    pub props: Vec<PropEntry>,
    pub extras: Option<Box<ObjectExtras>>,
    pub kind: ObjectKind,
}

impl JsObject {
    pub fn new(proto: Option<ObjId>, kind: ObjectKind) -> Self {
        JsObject {
            proto_id: proto.unwrap_or(0),
            extensible: true,
            is_htmldda: false,
            elements: None,
            props: Vec::new(),
            extras: None,
            kind,
        }
    }

    #[inline(always)]
    pub fn proto(&self) -> Option<ObjId> {
        (self.proto_id != 0).then_some(self.proto_id)
    }

    #[inline(always)]
    pub fn set_proto(&mut self, proto: Option<ObjId>) {
        self.proto_id = proto.unwrap_or(0);
    }

    #[inline(always)]
    pub fn elements(&self) -> &[Val] {
        self.elements.as_deref().map_or(&[], Vec::as_slice)
    }

    #[inline(always)]
    pub fn elements_mut(&mut self) -> &mut Vec<Val> {
        self.elements.get_or_insert_with(|| Box::new(Vec::new()))
    }

    #[inline(always)]
    pub fn set_elements(&mut self, v: Vec<Val>) {
        if v.is_empty() {
            self.elements = None;
        } else {
            self.elements = Some(Box::new(v));
        }
    }

    #[inline(always)]
    pub fn take_elements(&mut self) -> Vec<Val> {
        self.elements.take().map_or_else(Vec::new, |b| *b)
    }

    #[inline(always)]
    pub fn privates(&self) -> &[(u32, PrivateSlot)] {
        self.extras.as_deref().map_or(&[], |e| e.privates.as_slice())
    }

    #[inline(always)]
    pub fn privates_mut(&mut self) -> &mut Vec<(u32, PrivateSlot)> {
        &mut self
            .extras
            .get_or_insert_with(|| {
                Box::new(ObjectExtras {
                    prop_map: None,
                    privates: Vec::new(),
                })
            })
            .privates
    }

    #[inline]
    pub fn find_own_prop(&self, key: PropKey) -> Option<usize> {
        if let Some(m) = self.extras.as_deref().and_then(|e| e.prop_map.as_ref()) {
            m.get(&key).map(|&i| i as usize)
        } else {
            let (target_id, target_sym) = match key {
                PropKey::Atom(a) => (a.0, 0u8),
                PropKey::Sym(s) => (s, PROP_KEY_SYM),
            };
            self.props.iter().position(|e| {
                (e.flags & (PROP_DELETED | PROP_KEY_SYM)) == target_sym && e.key_id == target_id
            })
        }
    }

    pub fn upsert_own_prop(&mut self, key: PropKey, slot: PropSlot, flags: u8) -> usize {
        if let ObjectKind::BytecodeFn(bf) = &mut self.kind {
            if bf.lazy_flags != 0 {
                if key == PropKey::Atom(ATOM_LENGTH) {
                    bf.lazy_flags &= !LAZY_FN_LENGTH;
                } else if key == PropKey::Atom(ATOM_NAME) {
                    bf.lazy_flags &= !LAZY_FN_NAME;
                } else if key == PropKey::Atom(ATOM_PROTOTYPE) {
                    bf.lazy_flags &= !LAZY_PROTO_MASK;
                }
            }
        }
        if let Some(idx) = self.find_own_prop(key) {
            self.props[idx] = PropEntry::new(key, slot, flags);
            return idx;
        }
        if self.props.len() == self.props.capacity() {
            match self.props.capacity() {
                0 | 1 | 3 => self.props.reserve_exact(1),
                2 => self.props.reserve_exact(2),
                _ => {}
            }
        }
        let idx = self.props.len();
        self.props.push(PropEntry::new(key, slot, flags));
        if let Some(m) = self.extras.as_deref_mut().and_then(|e| e.prop_map.as_mut()) {
            m.insert(key, idx as u32);
        } else if self.props.len() > 24 {
            let mut m = HashMap::with_capacity(32);
            for (i, e) in self.props.iter().enumerate() {
                if (e.flags & PROP_DELETED) == 0 {
                    m.insert(e.key(), i as u32);
                }
            }
            self.extras
                .get_or_insert_with(|| {
                    Box::new(ObjectExtras {
                        prop_map: None,
                        privates: Vec::new(),
                    })
                })
                .prop_map = Some(m);
        }
        idx
    }

    pub fn remove_own_prop(&mut self, key: PropKey) -> Result<bool, ()> {
        let Some(idx) = self.find_own_prop(key) else {
            return Ok(true);
        };
        if (self.props[idx].flags & PROP_CONFIGURABLE) == 0 {
            return Err(());
        }
        self.props[idx].flags |= PROP_DELETED;
        self.props[idx].set_slot(PropSlot::Data(VAL_UNDEFINED));
        if let Some(m) = self.extras.as_deref_mut().and_then(|e| e.prop_map.as_mut()) {
            m.remove(&key);
        }
        if self.props.len() > 16 {
            let deleted = self
                .props
                .iter()
                .filter(|e| (e.flags & PROP_DELETED) != 0)
                .count();
            if deleted * 2 > self.props.len() {
                self.props.retain(|e| (e.flags & PROP_DELETED) == 0);
                if self.props.capacity() > self.props.len() * 2 + 16 {
                    self.props.shrink_to_fit();
                }
                if let Some(ex) = self.extras.as_deref_mut() {
                    if self.props.len() <= 24 {
                        ex.prop_map = None;
                    } else if let Some(m) = &mut ex.prop_map {
                        m.clear();
                        for (i, e) in self.props.iter().enumerate() {
                            m.insert(e.key(), i as u32);
                        }
                    }
                }
            }
        }
        Ok(true)
    }
}

pub enum EnvKind {
    Declarative(Vec<Val>),
    With(ObjId),
}

pub struct Env {
    pub parent: Option<EnvId>,
    pub kind: EnvKind,
}

const SLAB_SHIFT: usize = 8;
const SLAB_PAGE: usize = 1 << SLAB_SHIFT;
const SLAB_MASK: usize = SLAB_PAGE - 1;

fn alloc_empty_page<T>() -> Box<[Option<T>; SLAB_PAGE]> {
    let mut v: Vec<Option<T>> = Vec::with_capacity(SLAB_PAGE);
    v.resize_with(SLAB_PAGE, || None);
    let boxed: Box<[Option<T>]> = v.into_boxed_slice();
    boxed.try_into().ok().expect("exact slab page")
}

pub struct PagedSlab<T> {
    pages: Vec<Option<Box<[Option<T>; SLAB_PAGE]>>>,
    len: usize,
    free: Vec<u32>,
}

impl<T> PagedSlab<T> {
    pub fn new() -> Self {
        PagedSlab {
            pages: Vec::new(),
            len: 0,
            free: Vec::new(),
        }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub fn get(&self, idx: usize) -> Option<&T> {
        if idx >= self.len {
            return None;
        }
        let p = idx >> SLAB_SHIFT;
        let o = idx & SLAB_MASK;
        self.pages[p].as_deref()?[o].as_ref()
    }

    #[inline(always)]
    pub fn get_mut(&mut self, idx: usize) -> Option<&mut T> {
        if idx >= self.len {
            return None;
        }
        let p = idx >> SLAB_SHIFT;
        let o = idx & SLAB_MASK;
        self.pages[p].as_deref_mut()?[o].as_mut()
    }

    pub fn push_reserved_none(&mut self) {
        let idx = self.len;
        let p = idx >> SLAB_SHIFT;
        if p >= self.pages.len() {
            self.pages.resize_with(p + 1, || None);
        }
        if self.pages[p].is_none() {
            self.pages[p] = Some(alloc_empty_page());
        }
        self.len += 1;
    }

    pub fn push_immortal(&mut self, val: T) -> u32 {
        let idx = self.len;
        let p = idx >> SLAB_SHIFT;
        let o = idx & SLAB_MASK;
        if p >= self.pages.len() {
            self.pages.resize_with(p + 1, || None);
        }
        let page = self.pages[p].get_or_insert_with(alloc_empty_page);
        page[o] = Some(val);
        self.len += 1;
        idx as u32
    }

    #[inline]
    pub fn alloc(&mut self, val: T) -> u32 {
        if let Some(id) = self.free.pop() {
            let idx = id as usize;
            let p = idx >> SLAB_SHIFT;
            let o = idx & SLAB_MASK;
            let page = self.pages[p].get_or_insert_with(alloc_empty_page);
            page[o] = Some(val);
            return id;
        }
        let idx = self.len;
        let p = idx >> SLAB_SHIFT;
        let o = idx & SLAB_MASK;
        if p >= self.pages.len() {
            self.pages.resize_with(p + 1, || None);
        }
        let page = self.pages[p].get_or_insert_with(alloc_empty_page);
        page[o] = Some(val);
        self.len += 1;
        idx as u32
    }

    pub fn sweep(&mut self, start_idx: usize, marks: &[bool]) -> (usize, usize) {
        let mut freed = 0usize;
        let mut live = 0usize;
        let mut highest_live_plus_one = start_idx;
        let page_count = self.pages.len();
        for p in 0..page_count {
            let page_base = p << SLAB_SHIFT;
            if page_base >= self.len {
                self.pages[p] = None;
                continue;
            }
            let Some(page) = self.pages[p].as_mut() else {
                continue;
            };
            let end_o = (self.len - page_base).min(SLAB_PAGE);
            let mut page_live = 0usize;
            for o in 0..end_o {
                let idx = page_base + o;
                if idx < start_idx {
                    if page[o].is_some() {
                        page_live += 1;
                    }
                    continue;
                }
                if page[o].is_some() {
                    if marks.get(idx).copied().unwrap_or(false) {
                        page_live += 1;
                        live += 1;
                        highest_live_plus_one = idx + 1;
                    } else {
                        page[o] = None;
                        freed += 1;
                    }
                }
            }
            if page_live == 0 && page_base >= start_idx {
                self.pages[p] = None;
            }
        }

        self.len = highest_live_plus_one;
        let needed_pages = self.len.div_ceil(SLAB_PAGE);
        self.pages.truncate(needed_pages);
        if self.pages.capacity() > needed_pages * 2 + 16 {
            self.pages.shrink_to_fit();
        }

        self.free.clear();
        for p in (0..self.pages.len()).rev() {
            let page_base = p << SLAB_SHIFT;
            let end_o = (self.len - page_base).min(SLAB_PAGE);
            match self.pages[p].as_deref() {
                Some(page) => {
                    for o in (0..end_o).rev() {
                        let idx = page_base + o;
                        if idx >= start_idx && page[o].is_none() {
                            self.free.push(idx as u32);
                        }
                    }
                }
                None => {
                    for o in (0..end_o).rev() {
                        let idx = page_base + o;
                        if idx >= start_idx {
                            self.free.push(idx as u32);
                        }
                    }
                }
            }
        }
        if self.free.capacity() > self.free.len() * 2 + 256 {
            self.free.shrink_to_fit();
        }
        (live, freed)
    }
}

pub struct SymData {
    pub desc: Option<Arc<[u16]>>,
}

#[derive(Clone, Copy, Default)]
pub struct Intrinsics {
    pub object_proto: ObjId,
    pub object_ctor: ObjId,
    pub function_proto: ObjId,
    pub function_ctor: ObjId,
    pub array_proto: ObjId,
    pub array_ctor: ObjId,
    pub array_iter_proto: ObjId,
    pub string_proto: ObjId,
    pub string_ctor: ObjId,
    pub string_iter_proto: ObjId,
    pub boolean_proto: ObjId,
    pub boolean_ctor: ObjId,
    pub number_proto: ObjId,
    pub number_ctor: ObjId,
    pub bigint_proto: ObjId,
    pub bigint_ctor: ObjId,
    pub symbol_proto: ObjId,
    pub symbol_ctor: ObjId,
    pub regexp_proto: ObjId,
    pub regexp_ctor: ObjId,
    pub regexp_string_iter_proto: ObjId,
    pub date_proto: ObjId,
    pub date_ctor: ObjId,
    pub promise_proto: ObjId,
    pub promise_ctor: ObjId,
    pub map_proto: ObjId,
    pub map_ctor: ObjId,
    pub map_iter_proto: ObjId,
    pub set_proto: ObjId,
    pub set_ctor: ObjId,
    pub set_iter_proto: ObjId,
    pub weakmap_proto: ObjId,
    pub weakmap_ctor: ObjId,
    pub weakset_proto: ObjId,
    pub weakset_ctor: ObjId,
    pub weakref_proto: ObjId,
    pub weakref_ctor: ObjId,
    pub finreg_proto: ObjId,
    pub finreg_ctor: ObjId,
    pub arraybuffer_proto: ObjId,
    pub arraybuffer_ctor: ObjId,
    pub sharedarraybuffer_proto: ObjId,
    pub sharedarraybuffer_ctor: ObjId,
    pub dataview_proto: ObjId,
    pub dataview_ctor: ObjId,
    pub typed_array_proto: ObjId,
    pub typed_array_ctor: ObjId,
    pub typed_protos: [ObjId; 12],
    pub typed_ctors: [ObjId; 12],
    pub iterator_proto: ObjId,
    pub generator_proto: ObjId,
    pub generator_fn_proto: ObjId,
    pub async_iterator_proto: ObjId,
    pub async_generator_proto: ObjId,
    pub error_proto: ObjId,
    pub error_ctor: ObjId,
    pub type_error_proto: ObjId,
    pub type_error_ctor: ObjId,
    pub range_error_proto: ObjId,
    pub range_error_ctor: ObjId,
    pub ref_error_proto: ObjId,
    pub ref_error_ctor: ObjId,
    pub syntax_error_proto: ObjId,
    pub syntax_error_ctor: ObjId,
    pub uri_error_proto: ObjId,
    pub uri_error_ctor: ObjId,
    pub eval_error_proto: ObjId,
    pub eval_error_ctor: ObjId,
    pub agg_error_proto: ObjId,
    pub agg_error_ctor: ObjId,
    pub eval_fn: ObjId,
    pub async_fn_ctor: ObjId,
    pub gen_fn_ctor: ObjId,
    pub async_gen_fn_ctor: ObjId,
}

pub enum Microtask {
    Reaction {
        reaction: PromiseReaction,
        val: Val,
        is_reject: bool,
    },
    Job {
        callback: ObjId,
        args: Vec<Val>,
    },
    ResolveThenable {
        promise: ObjId,
        thenable: ObjId,
        then_fn: ObjId,
    },
}

pub struct CallFrame {
    pub func_obj: ObjId,
    pub chunk: Arc<Chunk>,
    pub ip: usize,
    pub stack_base: usize,
    pub local_base: usize,
    pub env: Option<EnvId>,
    pub env_stack: Vec<Option<EnvId>>,
    pub tries: Vec<ActiveTry>,
    pub this_val: Val,
    pub new_target: Val,
    pub home_object: Option<ObjId>,
    pub generator: Option<ObjId>,
    pub is_async_gen: bool,
}

pub enum FrameOutcome {
    Returned(Val),
    Yielded(Val),
    Awaited(Val),
}

pub struct Vm {
    pub atoms: AtomTable,
    pub strings: PagedSlab<Arc<[u16]>>,
    pub symbols: Vec<SymData>,
    pub symbol_registry: HashMap<Arc<[u16]>, SymId>,
    pub bigints: Vec<Option<Arc<BigInt>>>,
    pub free_bigints: Vec<BigIntId>,
    pub buffers: Vec<Option<AlignedBuffer>>,
    pub free_buffers: Vec<BufId>,
    pub objects: PagedSlab<JsObject>,
    pub envs: PagedSlab<Env>,
    pub global: ObjId,
    pub intrinsics: Intrinsics,
    pub protected: Vec<Val>,
    pub gc_roots: Vec<Val>,
    pub microtasks: VecDeque<Microtask>,
    pub unhandled_rejections: Vec<ObjId>,
    pub rejection_cb: Option<ObjId>,
    pub stop_flag: Option<Arc<AtomicBool>>,
    pub time_limit_secs: Option<f64>,
    pub run_start: Option<Instant>,
    pub frames: Vec<CallFrame>,
    pub stack: Vec<Val>,
    pub locals: Vec<Val>,
    pub native_depth: usize,
    pub native_inhibit: usize,
    pub host_inhibit: usize,
    pub allocs_since_gc: usize,
    pub alloc_bytes_since_gc: usize,
    pub gc_threshold: usize,
    pub active_collection_iters: Vec<ObjId>,
    pub regex_cache: HashMap<(String, String), Arc<CompiledRegex>>,
    pub template_cache: HashMap<(usize, u16), (Weak<Chunk>, ObjId)>,
    pub const_str_cache: HashMap<SharedStr, Arc<[u16]>>,
    pub loop_counts: HashMap<(usize, usize), u32>,
    pub next_shape_seed: u32,
}

impl Vm {
    pub fn new() -> Box<Self> {
        let atoms = AtomTable::new();
        let mut strings = PagedSlab::new();
        for s in IMMORTAL_STRINGS {
            let u: Vec<u16> = s.encode_utf16().collect();
            strings.push_immortal(Arc::from(u));
        }
        let mut objects = PagedSlab::new();
        objects.push_reserved_none();
        let mut symbols = Vec::with_capacity(32);
        symbols.push(SymData { desc: None });
        for name in [
            "Symbol.iterator",
            "Symbol.asyncIterator",
            "Symbol.toStringTag",
            "Symbol.hasInstance",
            "Symbol.toPrimitive",
            "Symbol.species",
            "Symbol.isConcatSpreadable",
            "Symbol.unscopables",
            "Symbol.match",
            "Symbol.matchAll",
            "Symbol.replace",
            "Symbol.search",
            "Symbol.split",
        ] {
            let u: Vec<u16> = name.encode_utf16().collect();
            symbols.push(SymData {
                desc: Some(Arc::from(u)),
            });
        }
        let mut vm = Box::new(Vm {
            atoms,
            strings,
            symbols,
            symbol_registry: HashMap::new(),
            bigints: vec![Some(Arc::new(BigInt::zero()))],
            free_bigints: Vec::new(),
            buffers: Vec::new(),
            free_buffers: Vec::new(),
            objects,
            envs: PagedSlab::new(),
            global: 0,
            intrinsics: Intrinsics::default(),
            protected: Vec::new(),
            gc_roots: Vec::with_capacity(32),
            microtasks: VecDeque::new(),
            unhandled_rejections: Vec::new(),
            rejection_cb: None,
            stop_flag: None,
            time_limit_secs: None,
            run_start: None,
            frames: Vec::with_capacity(64),
            stack: Vec::with_capacity(512),
            locals: Vec::with_capacity(512),
            native_depth: 0,
            native_inhibit: 0,
            host_inhibit: 0,
            allocs_since_gc: 0,
            alloc_bytes_since_gc: 0,
            gc_threshold: 24_576,
            active_collection_iters: Vec::new(),
            regex_cache: HashMap::new(),
            template_cache: HashMap::new(),
            const_str_cache: HashMap::new(),
            loop_counts: HashMap::new(),
            next_shape_seed: 100,
        });
        crate::js::builtins::init_builtins(&mut vm);
        crate::js::builtins_ext::init_builtins_ext(&mut vm);
        vm
    }

    pub fn alloc_str_utf16(&mut self, s: &[u16]) -> Val {
        if s.is_empty() {
            return val_str(STR_EMPTY);
        }
        self.alloc_str_arc(Arc::from(s))
    }

    pub fn alloc_str_utf8(&mut self, s: &str) -> Val {
        if s.is_empty() {
            return val_str(STR_EMPTY);
        }
        let u: Vec<u16> = s.encode_utf16().collect();
        self.alloc_str_arc(Arc::from(u))
    }

    pub fn alloc_str_arc(&mut self, s: Arc<[u16]>) -> Val {
        if s.is_empty() {
            return val_str(STR_EMPTY);
        }
        self.allocs_since_gc += 1;
        self.alloc_bytes_since_gc += s.len() * 2 + 32;
        val_str(self.strings.alloc(s))
    }

    pub fn get_str(&self, id: StrId) -> &[u16] {
        self.strings
            .get(id as usize)
            .map(Arc::as_ref)
            .unwrap_or(&[])
    }

    pub fn get_str_arc(&self, id: StrId) -> Arc<[u16]> {
        self.strings
            .get(id as usize)
            .cloned()
            .unwrap_or_else(|| Arc::from(&[][..]))
    }

    pub fn alloc_sym(&mut self, desc: Option<Arc<[u16]>>) -> Val {
        let id = self.symbols.len() as SymId;
        self.symbols.push(SymData { desc });
        val_sym(id)
    }

    pub fn alloc_bigint(&mut self, b: BigInt) -> Val {
        if b.is_zero() {
            return val_bigint(0);
        }
        self.alloc_bigint_arc(Arc::new(b))
    }

    pub fn alloc_bigint_arc(&mut self, b: Arc<BigInt>) -> Val {
        if b.is_zero() {
            return val_bigint(0);
        }
        self.allocs_since_gc += 1;
        let id = if let Some(id) = self.free_bigints.pop() {
            self.bigints[id as usize] = Some(b);
            id
        } else {
            let id = self.bigints.len() as BigIntId;
            self.bigints.push(Some(b));
            id
        };
        val_bigint(id)
    }

    pub fn get_bigint(&self, id: BigIntId) -> Arc<BigInt> {
        self.bigints
            .get(id as usize)
            .and_then(|b| b.clone())
            .unwrap_or_else(|| Arc::new(BigInt::zero()))
    }

    pub fn alloc_buffer(&mut self, buf: AlignedBuffer) -> BufId {
        self.allocs_since_gc += 1;
        self.alloc_bytes_since_gc += buf.words.len() * 8 + 40;
        if let Some(id) = self.free_buffers.pop() {
            self.buffers[id as usize] = Some(buf);
            id
        } else {
            let id = self.buffers.len() as BufId;
            self.buffers.push(Some(buf));
            id
        }
    }

    pub fn alloc_obj(&mut self, obj: JsObject) -> ObjId {
        self.allocs_since_gc += 1;
        self.alloc_bytes_since_gc += 64;
        self.objects.alloc(obj)
    }

    pub fn alloc_env(&mut self, parent: Option<EnvId>, kind: EnvKind) -> EnvId {
        self.allocs_since_gc += 1;
        let slots_bytes = match &kind {
            EnvKind::Declarative(v) => v.len() * 8,
            EnvKind::With(_) => 0,
        };
        self.alloc_bytes_since_gc += 40 + slots_bytes;
        self.envs.alloc(Env { parent, kind })
    }

    #[inline]
    pub fn obj(&self, id: ObjId) -> &JsObject {
        self.objects.get(id as usize).expect("live object")
    }

    #[inline]
    pub fn obj_mut(&mut self, id: ObjId) -> &mut JsObject {
        self.objects.get_mut(id as usize).expect("live object")
    }

    pub fn ensure_fn_prototype(&mut self, oid: ObjId) {
        let lazy = match &self.obj(oid).kind {
            ObjectKind::BytecodeFn(bf) => bf.lazy_flags & LAZY_PROTO_MASK,
            _ => LAZY_PROTO_NONE,
        };
        if lazy == LAZY_PROTO_NONE {
            return;
        }
        if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(oid).kind {
            bf.lazy_flags &= !LAZY_PROTO_MASK;
        }
        if self.obj(oid).find_own_prop(PropKey::Atom(ATOM_PROTOTYPE)).is_some() {
            return;
        }
        let proto = match lazy {
            LAZY_PROTO_ORDINARY => {
                let p = self.new_ordinary();
                self.obj_mut(p).upsert_own_prop(
                    PropKey::Atom(ATOM_CONSTRUCTOR),
                    PropSlot::Data(val_obj(oid)),
                    PROP_METHOD,
                );
                p
            }
            LAZY_PROTO_GENERATOR => {
                let gp = self.intrinsics.generator_proto;
                let parent = if gp != 0 {
                    Some(gp)
                } else {
                    Some(self.intrinsics.object_proto)
                };
                self.alloc_obj(JsObject::new(parent, ObjectKind::Ordinary))
            }
            LAZY_PROTO_ASYNC_GENERATOR => {
                let gp = self.intrinsics.async_generator_proto;
                let parent = if gp != 0 {
                    Some(gp)
                } else {
                    Some(self.intrinsics.object_proto)
                };
                self.alloc_obj(JsObject::new(parent, ObjectKind::Ordinary))
            }
            _ => return,
        };
        self.obj_mut(oid).upsert_own_prop(
            PropKey::Atom(ATOM_PROTOTYPE),
            PropSlot::Data(val_obj(proto)),
            PROP_WRITABLE,
        );
    }

    pub fn ensure_fn_length(&mut self, oid: ObjId) {
        let len = match &mut self.obj_mut(oid).kind {
            ObjectKind::BytecodeFn(bf) if (bf.lazy_flags & LAZY_FN_LENGTH) != 0 => {
                bf.lazy_flags &= !LAZY_FN_LENGTH;
                bf.chunk.length
            }
            _ => return,
        };
        if self.obj(oid).find_own_prop(PropKey::Atom(ATOM_LENGTH)).is_some() {
            return;
        }
        self.obj_mut(oid).upsert_own_prop(
            PropKey::Atom(ATOM_LENGTH),
            PropSlot::Data(val_num(len as f64)),
            PROP_CONFIGURABLE,
        );
    }

    pub fn ensure_fn_name(&mut self, oid: ObjId) {
        let name_atom = match &mut self.obj_mut(oid).kind {
            ObjectKind::BytecodeFn(bf) if (bf.lazy_flags & LAZY_FN_NAME) != 0 => {
                bf.lazy_flags &= !LAZY_FN_NAME;
                bf.chunk.name.unwrap_or(ATOM_EMPTY)
            }
            _ => return,
        };
        if self.obj(oid).find_own_prop(PropKey::Atom(ATOM_NAME)).is_some() {
            return;
        }
        let name_val = self.alloc_str_arc(self.atoms.get_arc(name_atom));
        self.obj_mut(oid).upsert_own_prop(
            PropKey::Atom(ATOM_NAME),
            PropSlot::Data(name_val),
            PROP_CONFIGURABLE,
        );
    }

    #[inline]
    pub fn ensure_fn_prop(&mut self, oid: ObjId, atom: Atom) {
        if atom == ATOM_PROTOTYPE {
            self.ensure_fn_prototype(oid);
        } else if atom == ATOM_LENGTH {
            self.ensure_fn_length(oid);
        } else if atom == ATOM_NAME {
            self.ensure_fn_name(oid);
        }
    }

    #[inline]
    pub fn ensure_all_fn_props(&mut self, oid: ObjId) {
        let flags = match &self.obj(oid).kind {
            ObjectKind::BytecodeFn(bf) => bf.lazy_flags,
            _ => return,
        };
        if flags == 0 {
            return;
        }
        if (flags & LAZY_FN_LENGTH) != 0 {
            self.ensure_fn_length(oid);
        }
        if (flags & LAZY_FN_NAME) != 0 {
            self.ensure_fn_name(oid);
        }
        if (flags & LAZY_PROTO_MASK) != 0 {
            self.ensure_fn_prototype(oid);
        }
    }

    #[inline]
    pub fn has_lazy_fn_prototype(&self, oid: ObjId) -> bool {
        matches!(&self.obj(oid).kind, ObjectKind::BytecodeFn(bf) if (bf.lazy_flags & LAZY_PROTO_MASK) != LAZY_PROTO_NONE)
    }

    #[inline]
    pub fn has_lazy_fn_length(&self, oid: ObjId) -> bool {
        matches!(&self.obj(oid).kind, ObjectKind::BytecodeFn(bf) if (bf.lazy_flags & LAZY_FN_LENGTH) != 0)
    }

    #[inline]
    pub fn has_lazy_fn_name(&self, oid: ObjId) -> bool {
        matches!(&self.obj(oid).kind, ObjectKind::BytecodeFn(bf) if (bf.lazy_flags & LAZY_FN_NAME) != 0)
    }

    #[inline]
    pub fn has_lazy_fn_prop(&self, oid: ObjId, atom: Atom) -> bool {
        let ObjectKind::BytecodeFn(bf) = &self.obj(oid).kind else {
            return false;
        };
        if atom == ATOM_PROTOTYPE {
            (bf.lazy_flags & LAZY_PROTO_MASK) != LAZY_PROTO_NONE
        } else if atom == ATOM_LENGTH {
            (bf.lazy_flags & LAZY_FN_LENGTH) != 0
        } else if atom == ATOM_NAME {
            (bf.lazy_flags & LAZY_FN_NAME) != 0
        } else {
            false
        }
    }

    pub fn new_ordinary(&mut self) -> ObjId {
        self.alloc_obj(JsObject::new(
            Some(self.intrinsics.object_proto),
            ObjectKind::Ordinary,
        ))
    }

    pub fn new_array(&mut self, elems: Vec<Val>) -> ObjId {
        let len = elems.len() as u32;
        self.alloc_bytes_since_gc += elems.len() * 8;
        let mut o = JsObject::new(
            Some(self.intrinsics.array_proto),
            ObjectKind::Array { len },
        );
        o.set_elements(elems);
        self.alloc_obj(o)
    }

    pub fn new_native_fn(
        &mut self,
        name_str: &str,
        length: u16,
        func: NativeFnPtr,
        is_constructor: bool,
    ) -> ObjId {
        let name = self.atoms.intern_str(name_str);
        let mut o = JsObject::new(
            Some(self.intrinsics.function_proto),
            ObjectKind::NativeFn(Box::new(NativeFn {
                func,
                name,
                is_constructor,
            })),
        );
        let name_val = self.alloc_str_arc(self.atoms.get_arc(name));
        o.upsert_own_prop(
            PropKey::Atom(ATOM_LENGTH),
            PropSlot::Data(val_num(length as f64)),
            PROP_CONFIGURABLE,
        );
        o.upsert_own_prop(
            PropKey::Atom(ATOM_NAME),
            PropSlot::Data(name_val),
            PROP_CONFIGURABLE,
        );
        self.alloc_obj(o)
    }

    pub fn new_builtin_closure(&mut self, cl: BuiltinClosure, len: u16) -> ObjId {
        let mut o = JsObject::new(
            Some(self.intrinsics.function_proto),
            ObjectKind::BuiltinClosure(Box::new(cl)),
        );
        o.upsert_own_prop(
            PropKey::Atom(ATOM_LENGTH),
            PropSlot::Data(val_num(len as f64)),
            PROP_CONFIGURABLE,
        );
        self.alloc_obj(o)
    }

    pub fn make_error(&mut self, kind: ErrKind, msg: &str) -> Val {
        let proto = match kind {
            ErrKind::Error => self.intrinsics.error_proto,
            ErrKind::TypeError => self.intrinsics.type_error_proto,
            ErrKind::RangeError => self.intrinsics.range_error_proto,
            ErrKind::ReferenceError => self.intrinsics.ref_error_proto,
            ErrKind::SyntaxError => self.intrinsics.syntax_error_proto,
            ErrKind::URIError => self.intrinsics.uri_error_proto,
            ErrKind::EvalError => self.intrinsics.eval_error_proto,
            ErrKind::AggregateError => self.intrinsics.agg_error_proto,
        };
        let mut o = JsObject::new(Some(proto), ObjectKind::Error(kind));
        let msg_val = self.alloc_str_utf8(msg);
        o.upsert_own_prop(
            PropKey::Atom(ATOM_MESSAGE),
            PropSlot::Data(msg_val),
            PROP_METHOD,
        );
        let stack = self.capture_stack_trace(kind.name(), msg);
        let stack_val = self.alloc_str_utf8(&stack);
        o.upsert_own_prop(
            PropKey::Atom(ATOM_STACK),
            PropSlot::Data(stack_val),
            PROP_METHOD,
        );
        val_obj(self.alloc_obj(o))
    }

    pub fn err_type(&mut self, msg: &str) -> Val {
        self.make_error(ErrKind::TypeError, msg)
    }

    pub fn err_range(&mut self, msg: &str) -> Val {
        self.make_error(ErrKind::RangeError, msg)
    }

    pub fn err_ref(&mut self, msg: &str) -> Val {
        self.make_error(ErrKind::ReferenceError, msg)
    }

    pub fn err_syntax(&mut self, msg: &str) -> Val {
        self.make_error(ErrKind::SyntaxError, msg)
    }

    pub fn err_uri(&mut self, msg: &str) -> Val {
        self.make_error(ErrKind::URIError, msg)
    }

    pub fn capture_stack_trace(&self, err_name: &str, msg: &str) -> String {
        let mut out = if msg.is_empty() {
            err_name.to_string()
        } else {
            format!("{err_name}: {msg}")
        };
        for f in self.frames.iter().rev().take(20) {
            let fn_name = f
                .chunk
                .name
                .map(|a| self.atoms.to_utf8(a))
                .unwrap_or_default();
            let ip = f.ip.saturating_sub(1);
            let line = Self::lookup_line(&f.chunk, ip);
            out.push('\n');
            if fn_name.is_empty() {
                out.push_str(&format!("    at {}:{}", f.chunk.url(), line));
            } else {
                out.push_str(&format!("    at {} ({}:{})", fn_name, f.chunk.url(), line));
            }
        }
        out
    }

    fn lookup_line(chunk: &Chunk, ip: usize) -> u32 {
        let lines = chunk.lines();
        if lines.is_empty() {
            return chunk.start_line;
        }
        let ip = ip as u32;
        let idx = lines.partition_point(|&(at, _)| at <= ip);
        if idx == 0 {
            chunk.start_line
        } else {
            lines[idx - 1].1
        }
    }

    pub fn check_interrupt(&mut self) -> Result<(), Val> {
        if let Some(stop) = &self.stop_flag {
            if stop.load(Ordering::Acquire) {
                return Err(self.make_error(ErrKind::Error, "vein: worker stopped"));
            }
        }
        if let (Some(limit), Some(start)) = (self.time_limit_secs, self.run_start) {
            if start.elapsed().as_secs_f64() > limit {
                let trace = self.capture_stack_trace("TimeoutError", "script exceeded execution limit");
                eprintln!("vein: stopped a script that did not end\n{trace}");
                return Err(self.make_error(ErrKind::Error, "script exceeded execution limit"));
            }
        }
        Ok(())
    }

    #[inline]
    pub fn is_htmldda(&self, v: Val) -> bool {
        v.as_obj().is_some_and(|oid| self.obj(oid).is_htmldda)
    }

    pub fn to_boolean(&self, v: Val) -> bool {
        if let Some(b) = v.as_bool() {
            return b;
        }
        if v.is_nullish() || self.is_htmldda(v) {
            return false;
        }
        if let Some(n) = v.as_num() {
            return n != 0.0 && !n.is_nan();
        }
        if let Some(id) = v.as_str() {
            return !self.get_str(id).is_empty();
        }
        if let Some(id) = v.as_bigint() {
            return !self.get_bigint(id).is_zero();
        }
        true
    }

    pub fn to_primitive(&mut self, v: Val, prefer_string: Option<bool>) -> Result<Val, Val> {
        let Some(oid) = v.as_obj() else {
            return Ok(v);
        };
        let exotic = self.get_prop_key(v, PropKey::Sym(SYM_TO_PRIMITIVE))?;
        if !exotic.is_nullish() {
            let hint = match prefer_string {
                Some(true) => val_str(STR_STRING),
                Some(false) => val_str(STR_NUMBER),
                None => self.alloc_str_utf8("default"),
            };
            let res = self.call_val(exotic, v, &[hint])?;
            if res.is_obj() {
                return Err(self.err_type("Symbol.toPrimitive must return a primitive"));
            }
            return Ok(res);
        }
        let str_first = match prefer_string {
            Some(true) => true,
            Some(false) => false,
            None => matches!(self.obj(oid).kind, ObjectKind::Date(_)),
        };
        let methods = if str_first {
            [ATOM_TO_STRING, ATOM_VALUE_OF]
        } else {
            [ATOM_VALUE_OF, ATOM_TO_STRING]
        };
        for m in methods {
            let f = self.get_prop_atom(v, m)?;
            if self.is_callable(f) {
                let res = self.call_val(f, v, &[])?;
                if !res.is_obj() {
                    return Ok(res);
                }
            }
        }
        Err(self.err_type("Cannot convert object to primitive value"))
    }

    pub fn to_numeric(&mut self, v: Val) -> Result<Val, Val> {
        let p = self.to_primitive(v, Some(false))?;
        if p.is_bigint() {
            return Ok(p);
        }
        Ok(val_num(self.to_number(p)?))
    }

    pub fn to_number(&mut self, v: Val) -> Result<f64, Val> {
        if let Some(n) = v.as_num() {
            return Ok(n);
        }
        if v.is_undef() {
            return Ok(f64::NAN);
        }
        if v.is_null() {
            return Ok(0.0);
        }
        if let Some(b) = v.as_bool() {
            return Ok(if b { 1.0 } else { 0.0 });
        }
        if let Some(sid) = v.as_str() {
            let s = String::from_utf16_lossy(self.get_str(sid));
            return Ok(parse_js_number(&s));
        }
        if v.is_sym() {
            return Err(self.err_type("Cannot convert a Symbol value to a number"));
        }
        if v.is_bigint() {
            return Err(self.err_type("Cannot convert a BigInt value to a number"));
        }
        let p = self.to_primitive(v, Some(false))?;
        self.to_number(p)
    }

    pub fn to_int32(&mut self, v: Val) -> Result<i32, Val> {
        let n = self.to_number(v)?;
        Ok(f64_to_int32(n))
    }

    pub fn to_uint32(&mut self, v: Val) -> Result<u32, Val> {
        let n = self.to_number(v)?;
        Ok(f64_to_int32(n) as u32)
    }

    pub fn to_length(&mut self, v: Val) -> Result<usize, Val> {
        let n = self.to_number(v)?;
        if n.is_nan() || n <= 0.0 {
            Ok(0)
        } else if n >= 9007199254740991.0 {
            Ok(9007199254740991)
        } else {
            Ok(n.trunc() as usize)
        }
    }

    pub fn to_utf16(&mut self, v: Val) -> Result<Arc<[u16]>, Val> {
        if let Some(sid) = v.as_str() {
            return Ok(self.get_str_arc(sid));
        }
        if v.is_undef() {
            return Ok(self.get_str_arc(STR_UNDEFINED));
        }
        if v.is_null() {
            return Ok(self.get_str_arc(STR_NULL));
        }
        if let Some(b) = v.as_bool() {
            return Ok(self.get_str_arc(if b { STR_TRUE } else { STR_FALSE }));
        }
        if let Some(n) = v.as_num() {
            if n.is_nan() {
                return Ok(self.get_str_arc(STR_NAN));
            }
            if n == 0.0 {
                return Ok(self.get_str_arc(STR_ZERO));
            }
            if n == f64::INFINITY {
                return Ok(self.get_str_arc(STR_INFINITY));
            }
            if n == f64::NEG_INFINITY {
                return Ok(self.get_str_arc(STR_NEG_INFINITY));
            }
            let s = format_js_number(n);
            let u: Vec<u16> = s.encode_utf16().collect();
            return Ok(Arc::from(u));
        }
        if let Some(bid) = v.as_bigint() {
            let s = self.get_bigint(bid).to_string();
            let u: Vec<u16> = s.encode_utf16().collect();
            return Ok(Arc::from(u));
        }
        if v.is_sym() {
            return Err(self.err_type("Cannot convert a Symbol value to a string"));
        }
        let p = self.to_primitive(v, Some(true))?;
        self.to_utf16(p)
    }

    pub fn to_string_val(&mut self, v: Val) -> Result<Val, Val> {
        if v.is_str() {
            return Ok(v);
        }
        if v.is_undef() {
            return Ok(val_str(STR_UNDEFINED));
        }
        if v.is_null() {
            return Ok(val_str(STR_NULL));
        }
        if let Some(b) = v.as_bool() {
            return Ok(val_str(if b { STR_TRUE } else { STR_FALSE }));
        }
        if let Some(n) = v.as_num() {
            if n.is_nan() {
                return Ok(val_str(STR_NAN));
            }
            if n == 0.0 {
                return Ok(val_str(STR_ZERO));
            }
            if n == f64::INFINITY {
                return Ok(val_str(STR_INFINITY));
            }
            if n == f64::NEG_INFINITY {
                return Ok(val_str(STR_NEG_INFINITY));
            }
        }
        let u = self.to_utf16(v)?;
        Ok(self.alloc_str_arc(u))
    }

    pub fn to_rust_string(&mut self, v: Val) -> Result<String, Val> {
        let u = self.to_utf16(v)?;
        Ok(String::from_utf16_lossy(&u))
    }

    pub fn lossy_string(&mut self, v: Val) -> String {
        if let Some(sym) = v.as_sym() {
            let d = self
                .symbols
                .get(sym as usize)
                .and_then(|s| s.desc.as_ref())
                .map(|u| String::from_utf16_lossy(u))
                .unwrap_or_default();
            return format!("Symbol({d})");
        }
        match self.to_rust_string(v) {
            Ok(s) => s,
            Err(_) => "[object Object]".to_string(),
        }
    }

    pub fn to_object(&mut self, v: Val) -> Result<ObjId, Val> {
        if let Some(oid) = v.as_obj() {
            return Ok(oid);
        }
        if v.is_nullish() {
            return Err(self.err_type("Cannot convert undefined or null to object"));
        }
        if let Some(b) = v.as_bool() {
            return Ok(self.alloc_obj(JsObject::new(
                Some(self.intrinsics.boolean_proto),
                ObjectKind::BoolBox(b),
            )));
        }
        if let Some(n) = v.as_num() {
            return Ok(self.alloc_obj(JsObject::new(
                Some(self.intrinsics.number_proto),
                ObjectKind::NumberBox(n),
            )));
        }
        if let Some(sid) = v.as_str() {
            let arc = self.get_str_arc(sid);
            let len = arc.len();
            let mut o = JsObject::new(
                Some(self.intrinsics.string_proto),
                ObjectKind::StringBox(Box::new(arc)),
            );
            o.upsert_own_prop(
                PropKey::Atom(ATOM_LENGTH),
                PropSlot::Data(val_num(len as f64)),
                0,
            );
            return Ok(self.alloc_obj(o));
        }
        if let Some(sym) = v.as_sym() {
            return Ok(self.alloc_obj(JsObject::new(
                Some(self.intrinsics.symbol_proto),
                ObjectKind::SymbolBox(sym),
            )));
        }
        if let Some(bid) = v.as_bigint() {
            return Ok(self.alloc_obj(JsObject::new(
                Some(self.intrinsics.bigint_proto),
                ObjectKind::BigIntBox(bid),
            )));
        }
        Err(self.err_type("Cannot convert value to object"))
    }

    pub fn to_prop_key_or_index(&mut self, key: Val) -> Result<Result<u32, PropKey>, Val> {
        if let Some(n) = key.as_num() {
            if n >= 0.0 && n < (u32::MAX as f64) && n.fract() == 0.0 && !(n == 0.0 && n.is_sign_negative()) {
                return Ok(Ok(n as u32));
            }
            if n == 0.0 {
                return Ok(Ok(0));
            }
        }
        let p = self.to_primitive(key, Some(true))?;
        if let Some(sym) = p.as_sym() {
            return Ok(Err(PropKey::Sym(sym)));
        }
        let u = self.to_utf16(p)?;
        if let Some(idx) = parse_array_index_utf16(&u) {
            return Ok(Ok(idx));
        }
        let atom = self.atoms.intern_arc(u);
        Ok(Err(PropKey::Atom(atom)))
    }

    pub fn to_prop_key(&mut self, key: Val) -> Result<PropKey, Val> {
        let p = self.to_primitive(key, Some(true))?;
        if let Some(sym) = p.as_sym() {
            return Ok(PropKey::Sym(sym));
        }
        let u = self.to_utf16(p)?;
        Ok(PropKey::Atom(self.atoms.intern_arc(u)))
    }

    pub fn prop_key_to_val(&mut self, k: PropKey) -> Val {
        match k {
            PropKey::Atom(a) => self.alloc_str_arc(self.atoms.get_arc(a)),
            PropKey::Sym(s) => val_sym(s),
        }
    }

    pub fn map_key(&self, v: Val) -> MapKey {
        if v.is_undef() {
            MapKey::Undef
        } else if v.is_null() {
            MapKey::Null
        } else if let Some(b) = v.as_bool() {
            MapKey::Bool(b)
        } else if let Some(n) = v.as_num() {
            if n == 0.0 {
                MapKey::NumBits(0.0f64.to_bits())
            } else if n.is_nan() {
                MapKey::NumBits(CANON_NAN)
            } else {
                MapKey::NumBits(n.to_bits())
            }
        } else if let Some(sid) = v.as_str() {
            MapKey::Str(self.get_str_arc(sid))
        } else if let Some(sym) = v.as_sym() {
            MapKey::Sym(sym)
        } else if let Some(bid) = v.as_bigint() {
            MapKey::Big(self.get_bigint(bid))
        } else if let Some(oid) = v.as_obj() {
            MapKey::Obj(oid)
        } else {
            MapKey::Undef
        }
    }

    pub fn strict_eq(&self, a: Val, b: Val) -> bool {
        if let (Some(na), Some(nb)) = (a.as_num(), b.as_num()) {
            return na == nb;
        }
        if a == b {
            return true;
        }
        if let (Some(sa), Some(sb)) = (a.as_str(), b.as_str()) {
            return self.get_str(sa) == self.get_str(sb);
        }
        if let (Some(ba), Some(bb)) = (a.as_bigint(), b.as_bigint()) {
            return self.get_bigint(ba) == self.get_bigint(bb);
        }
        false
    }

    pub fn same_value(&self, a: Val, b: Val) -> bool {
        if let (Some(na), Some(nb)) = (a.as_num(), b.as_num()) {
            if na.is_nan() && nb.is_nan() {
                return true;
            }
            return na.to_bits() == nb.to_bits();
        }
        self.strict_eq(a, b)
    }

    pub fn same_value_zero(&self, a: Val, b: Val) -> bool {
        if let (Some(na), Some(nb)) = (a.as_num(), b.as_num()) {
            if na.is_nan() && nb.is_nan() {
                return true;
            }
            return na == nb;
        }
        self.strict_eq(a, b)
    }

    pub fn abstract_eq(&mut self, a: Val, b: Val) -> Result<bool, Val> {
        if (a.is_num() && b.is_num())
            || (a.is_str() && b.is_str())
            || (a.is_bool() && b.is_bool())
            || (a.is_obj() && b.is_obj())
            || (a.is_sym() && b.is_sym())
            || (a.is_bigint() && b.is_bigint())
            || (a.is_undef() && b.is_undef())
            || (a.is_null() && b.is_null())
        {
            return Ok(self.strict_eq(a, b));
        }
        if a.is_nullish() && b.is_nullish() {
            return Ok(true);
        }
        if (a.is_nullish() && self.is_htmldda(b)) || (self.is_htmldda(a) && b.is_nullish()) {
            return Ok(true);
        }
        if a.is_num() && b.is_str() {
            let nb = self.to_number(b)?;
            return Ok(a.as_num().unwrap() == nb);
        }
        if a.is_str() && b.is_num() {
            let na = self.to_number(a)?;
            return Ok(na == b.as_num().unwrap());
        }
        if let (Some(ba), Some(sb)) = (a.as_bigint(), b.as_str()) {
            let s = String::from_utf16_lossy(self.get_str(sb));
            if let Some(parsed) = parse_js_bigint(s.trim()) {
                return Ok(*self.get_bigint(ba) == parsed);
            }
            return Ok(false);
        }
        if b.is_bigint() && a.is_str() {
            return self.abstract_eq(b, a);
        }
        if let Some(ba) = a.as_bool() {
            return self.abstract_eq(val_num(if ba { 1.0 } else { 0.0 }), b);
        }
        if let Some(bb) = b.as_bool() {
            return self.abstract_eq(a, val_num(if bb { 1.0 } else { 0.0 }));
        }
        if (a.is_str() || a.is_num() || a.is_bigint() || a.is_sym()) && b.is_obj() {
            let pb = self.to_primitive(b, None)?;
            return self.abstract_eq(a, pb);
        }
        if a.is_obj() && (b.is_str() || b.is_num() || b.is_bigint() || b.is_sym()) {
            let pa = self.to_primitive(a, None)?;
            return self.abstract_eq(pa, b);
        }
        if let (Some(na), Some(bb)) = (a.as_num(), b.as_bigint()) {
            if !na.is_finite() || na.fract() != 0.0 {
                return Ok(false);
            }
            return Ok(BigInt::from(na as i128) == *self.get_bigint(bb));
        }
        if a.is_bigint() && b.is_num() {
            return self.abstract_eq(b, a);
        }
        Ok(false)
    }

    pub fn is_callable(&self, v: Val) -> bool {
        let Some(mut oid) = v.as_obj() else {
            return false;
        };
        for _ in 0..32 {
            match &self.obj(oid).kind {
                ObjectKind::BytecodeFn(_)
                | ObjectKind::NativeFn(_)
                | ObjectKind::HostFn(_)
                | ObjectKind::BoundFn(_)
                | ObjectKind::BuiltinClosure(_) => return true,
                ObjectKind::Proxy(p) => match p.target {
                    Some(t) => oid = t,
                    None => return false,
                },
                _ => return false,
            }
        }
        false
    }

    pub fn is_constructor(&self, v: Val) -> bool {
        let Some(mut oid) = v.as_obj() else {
            return false;
        };
        for _ in 0..32 {
            match &self.obj(oid).kind {
                ObjectKind::BytecodeFn(f) => return f.is_constructor,
                ObjectKind::NativeFn(f) => return f.is_constructor,
                ObjectKind::HostFn(_) => return true,
                ObjectKind::BoundFn(f) => return f.is_constructor,
                ObjectKind::Proxy(p) => match p.target {
                    Some(t) => oid = t,
                    None => return false,
                },
                _ => return false,
            }
        }
        false
    }

    pub fn is_array_val(&mut self, v: Val) -> Result<bool, Val> {
        let Some(mut oid) = v.as_obj() else {
            return Ok(false);
        };
        for _ in 0..32 {
            match &self.obj(oid).kind {
                ObjectKind::Array { .. } => return Ok(true),
                ObjectKind::Proxy(p) => match p.target {
                    Some(t) => oid = t,
                    None => return Err(self.err_type("Cannot perform IsArray on a revoked Proxy")),
                },
                _ => return Ok(false),
            }
        }
        Ok(false)
    }

    pub fn get_prototype_of(&mut self, oid: ObjId) -> Result<Option<ObjId>, Val> {
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'getPrototypeOf' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_GET_PROTOTYPE_OF)?;
            if trap.is_nullish() {
                return self.get_prototype_of(t);
            }
            let res = self.call_val(trap, val_obj(h), &[val_obj(t)])?;
            if res.is_null() {
                return Ok(None);
            }
            if let Some(p) = res.as_obj() {
                return Ok(Some(p));
            }
            return Err(self.err_type("'getPrototypeOf' on proxy: trap returned neither object nor null"));
        }
        Ok(self.obj(oid).proto())
    }

    pub fn set_prototype_of(&mut self, oid: ObjId, proto: Option<ObjId>) -> Result<bool, Val> {
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'setPrototypeOf' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_SET_PROTOTYPE_OF)?;
            if trap.is_nullish() {
                return self.set_prototype_of(t, proto);
            }
            let pval = proto.map_or(VAL_NULL, val_obj);
            let res = self.call_val(trap, val_obj(h), &[val_obj(t), pval])?;
            return Ok(self.to_boolean(res));
        }
        if self.obj(oid).proto() == proto {
            return Ok(true);
        }
        if !self.obj(oid).extensible {
            return Ok(false);
        }
        let mut cur = proto;
        while let Some(c) = cur {
            if c == oid {
                return Ok(false);
            }
            if matches!(self.obj(c).kind, ObjectKind::Proxy(_)) {
                break;
            }
            cur = self.obj(c).proto();
        }
        self.obj_mut(oid).set_proto(proto);
        Ok(true)
    }

    pub fn get_typed_elem(&mut self, buf_id: BufId, kind: TypedKind, byte_offset: usize, len: usize, idx: usize) -> Val {
        if idx >= len {
            return VAL_UNDEFINED;
        }
        let Some(Some(buf)) = self.buffers.get(buf_id as usize) else {
            return VAL_UNDEFINED;
        };
        if buf.detached {
            return VAL_UNDEFINED;
        }
        let esz = kind.elem_size();
        let off = byte_offset + idx * esz;
        let bytes = buf.as_bytes();
        if off + esz > bytes.len() {
            return VAL_UNDEFINED;
        }
        let s = &bytes[off..off + esz];
        match kind {
            TypedKind::Int8 => val_num(s[0] as i8 as f64),
            TypedKind::Uint8 | TypedKind::Uint8Clamped => val_num(s[0] as f64),
            TypedKind::Int16 => val_num(i16::from_ne_bytes([s[0], s[1]]) as f64),
            TypedKind::Uint16 => val_num(u16::from_ne_bytes([s[0], s[1]]) as f64),
            TypedKind::Float16 => val_num(f16_to_f64(u16::from_ne_bytes([s[0], s[1]]))),
            TypedKind::Int32 => val_num(i32::from_ne_bytes(s.try_into().unwrap()) as f64),
            TypedKind::Uint32 => val_num(u32::from_ne_bytes(s.try_into().unwrap()) as f64),
            TypedKind::Float32 => val_num(f32::from_ne_bytes(s.try_into().unwrap()) as f64),
            TypedKind::Float64 => val_num(f64::from_ne_bytes(s.try_into().unwrap())),
            TypedKind::BigInt64 => {
                let n = i64::from_ne_bytes(s.try_into().unwrap());
                self.alloc_bigint(BigInt::from(n))
            }
            TypedKind::BigUint64 => {
                let n = u64::from_ne_bytes(s.try_into().unwrap());
                self.alloc_bigint(BigInt::from(n))
            }
        }
    }

    pub fn set_typed_elem(
        &mut self,
        buf_id: BufId,
        kind: TypedKind,
        byte_offset: usize,
        len: usize,
        idx: usize,
        val: Val,
    ) -> Result<(), Val> {
        let converted_big = if matches!(kind, TypedKind::BigInt64 | TypedKind::BigUint64) {
            Some(self.to_bigint_val(val)?)
        } else {
            None
        };
        let converted_num = if converted_big.is_none() {
            self.to_number(val)?
        } else {
            0.0
        };
        if idx >= len {
            return Ok(());
        }
        let Some(Some(buf)) = self.buffers.get_mut(buf_id as usize) else {
            return Ok(());
        };
        if buf.detached {
            return Ok(());
        }
        let esz = kind.elem_size();
        let off = byte_offset + idx * esz;
        let bytes = buf.as_bytes_mut();
        if off + esz > bytes.len() {
            return Ok(());
        }
        let dst = &mut bytes[off..off + esz];
        match kind {
            TypedKind::Int8 => dst[0] = f64_to_int32(converted_num) as u8,
            TypedKind::Uint8 => dst[0] = f64_to_int32(converted_num) as u8,
            TypedKind::Uint8Clamped => {
                let b = if converted_num.is_nan() || converted_num <= 0.0 {
                    0
                } else if converted_num >= 255.0 {
                    255
                } else {
                    let f = converted_num.floor();
                    let diff = converted_num - f;
                    if diff < 0.5 {
                        f as u8
                    } else if diff > 0.5 {
                        (f as u8).saturating_add(1)
                    } else {
                        let i = f as u8;
                        if i & 1 == 1 { i.saturating_add(1) } else { i }
                    }
                };
                dst[0] = b;
            }
            TypedKind::Int16 => dst.copy_from_slice(&(f64_to_int32(converted_num) as i16).to_ne_bytes()),
            TypedKind::Uint16 => dst.copy_from_slice(&(f64_to_int32(converted_num) as u16).to_ne_bytes()),
            TypedKind::Float16 => dst.copy_from_slice(&f64_to_f16(converted_num).to_ne_bytes()),
            TypedKind::Int32 => dst.copy_from_slice(&f64_to_int32(converted_num).to_ne_bytes()),
            TypedKind::Uint32 => dst.copy_from_slice(&(f64_to_int32(converted_num) as u32).to_ne_bytes()),
            TypedKind::Float32 => dst.copy_from_slice(&(converted_num as f32).to_ne_bytes()),
            TypedKind::Float64 => dst.copy_from_slice(&converted_num.to_ne_bytes()),
            TypedKind::BigInt64 => {
                let b = converted_big.unwrap();
                let v = b.to_i64().unwrap_or_else(|| {
                    let m = &*b & BigInt::from(u64::MAX);
                    m.to_u64().unwrap_or(0) as i64
                });
                dst.copy_from_slice(&v.to_ne_bytes());
            }
            TypedKind::BigUint64 => {
                let b = converted_big.unwrap();
                let m = &*b & BigInt::from(u64::MAX);
                let v = m.to_u64().unwrap_or(0);
                dst.copy_from_slice(&v.to_ne_bytes());
            }
        }
        Ok(())
    }

    pub fn to_bigint_val(&mut self, v: Val) -> Result<Arc<BigInt>, Val> {
        let p = self.to_primitive(v, Some(false))?;
        if let Some(bid) = p.as_bigint() {
            return Ok(self.get_bigint(bid));
        }
        if let Some(b) = p.as_bool() {
            return Ok(Arc::new(BigInt::from(if b { 1 } else { 0 })));
        }
        if let Some(sid) = p.as_str() {
            let s = String::from_utf16_lossy(self.get_str(sid));
            if let Some(bi) = parse_js_bigint(s.trim()) {
                return Ok(Arc::new(bi));
            }
            return Err(self.err_syntax(&format!("Cannot convert {s} to a BigInt")));
        }
        Err(self.err_type("Cannot convert value to a BigInt"))
    }

    pub fn get_prop_atom(&mut self, target: Val, atom: Atom) -> Result<Val, Val> {
        if let Some(idx) = parse_array_index_utf16(self.atoms.get(atom)) {
            return self.get_index_with_receiver(target, idx, target);
        }
        self.get_prop_key_with_receiver(target, PropKey::Atom(atom), target)
    }

    pub fn get_prop_key(&mut self, target: Val, key: PropKey) -> Result<Val, Val> {
        if let PropKey::Atom(a) = key {
            if let Some(idx) = parse_array_index_utf16(self.atoms.get(a)) {
                return self.get_index_with_receiver(target, idx, target);
            }
        }
        self.get_prop_key_with_receiver(target, key, target)
    }

    pub fn get_elem(&mut self, target: Val, key: Val) -> Result<Val, Val> {
        if let Some(sid) = target.as_str() {
            if let Some(n) = key.as_num() {
                if n >= 0.0 && n.fract() == 0.0 {
                    let i = n as usize;
                    let s = self.get_str_arc(sid);
                    if i < s.len() {
                        let ch = s[i];
                        return Ok(self.alloc_str_utf16(&[ch]));
                    }
                }
            }
        }
        match self.to_prop_key_or_index(key)? {
            Ok(idx) => self.get_index_with_receiver(target, idx, target),
            Err(pk) => self.get_prop_key_with_receiver(target, pk, target),
        }
    }

    pub fn get_index_with_receiver(&mut self, target: Val, idx: u32, receiver: Val) -> Result<Val, Val> {
        if target.is_nullish() {
            return Err(self.err_type(&format!("Cannot read properties of {} (reading '{idx}')", if target.is_undef() { "undefined" } else { "null" })));
        }
        if let Some(sid) = target.as_str() {
            let s = self.get_str_arc(sid);
            if (idx as usize) < s.len() {
                let ch = s[idx as usize];
                return Ok(self.alloc_str_utf16(&[ch]));
            }
            return self.get_index_on_obj(self.intrinsics.string_proto, idx, receiver);
        }
        let oid = self.to_object(target)?;
        self.get_index_on_obj(oid, idx, receiver)
    }

    fn get_index_on_obj(&mut self, mut oid: ObjId, idx: u32, receiver: Val) -> Result<Val, Val> {
        for _ in 0..64 {
            match &self.obj(oid).kind {
                ObjectKind::Proxy(p) => {
                    let (Some(t), Some(h)) = (p.target, p.handler) else {
                        return Err(self.err_type("Cannot perform 'get' on a revoked Proxy"));
                    };
                    let trap = self.get_prop_atom(val_obj(h), ATOM_GET)?;
                    if trap.is_nullish() {
                        return self.get_index_on_obj(t, idx, receiver);
                    }
                    let ks = self.alloc_str_utf8(&idx.to_string());
                    return self.call_val(trap, val_obj(h), &[val_obj(t), ks, receiver]);
                }
                ObjectKind::TypedArray(ta) => {
                    let (buf, kind, byte_offset, len) = (ta.buf, ta.kind, ta.byte_offset, ta.len);
                    return Ok(self.get_typed_elem(buf, kind, byte_offset, len, idx as usize));
                }
                ObjectKind::StringBox(s) => {
                    if (idx as usize) < s.len() {
                        let ch = s[idx as usize];
                        return Ok(self.alloc_str_utf16(&[ch]));
                    }
                }
                _ => {}
            }
            if let Some(&v) = self.obj(oid).elements().get(idx as usize) {
                if !v.is_empty() {
                    return Ok(v);
                }
            }
            if !self.obj(oid).props.is_empty() {
                if let Some(atom) = self.atoms.lookup_u32(idx) {
                    if let Some(pidx) = self.obj(oid).find_own_prop(PropKey::Atom(atom)) {
                        let slot = self.obj(oid).props[pidx].slot();
                        return match slot {
                            PropSlot::Data(v) => Ok(v),
                            PropSlot::Accessor { get: Some(g), .. } => {
                                self.call_val(val_obj(g), receiver, &[])
                            }
                            PropSlot::Accessor { get: None, .. } => Ok(VAL_UNDEFINED),
                        };
                    }
                }
            }
            match self.obj(oid).proto() {
                Some(p) => oid = p,
                None => return Ok(VAL_UNDEFINED),
            }
        }
        Ok(VAL_UNDEFINED)
    }

    pub fn get_prop_key_with_receiver(
        &mut self,
        target: Val,
        key: PropKey,
        receiver: Val,
    ) -> Result<Val, Val> {
        if target.is_nullish() {
            let kname = match key {
                PropKey::Atom(a) => self.atoms.to_utf8(a),
                PropKey::Sym(s) => format!("Symbol({})", s),
            };
            let kind_str = if target.is_undef() { "undefined" } else { "null" };
            return Err(self.err_type(&format!(
                "Cannot read properties of {kind_str} (reading '{kname}')"
            )));
        }
        if let Some(sid) = target.as_str() {
            if key == PropKey::Atom(ATOM_LENGTH) {
                return Ok(val_num(self.get_str(sid).len() as f64));
            }
            return self.get_prop_on_obj(self.intrinsics.string_proto, key, target);
        }
        let oid = if let Some(o) = target.as_obj() {
            o
        } else if target.is_num() {
            self.intrinsics.number_proto
        } else if target.is_bool() {
            self.intrinsics.boolean_proto
        } else if target.is_sym() {
            self.intrinsics.symbol_proto
        } else if target.is_bigint() {
            self.intrinsics.bigint_proto
        } else {
            return Ok(VAL_UNDEFINED);
        };
        self.get_prop_on_obj(oid, key, receiver)
    }

    pub fn get_prop_on_obj(&mut self, mut oid: ObjId, key: PropKey, receiver: Val) -> Result<Val, Val> {
        for _ in 0..64 {
            match &self.obj(oid).kind {
                ObjectKind::Proxy(p) => {
                    let (Some(t), Some(h)) = (p.target, p.handler) else {
                        return Err(self.err_type("Cannot perform 'get' on a revoked Proxy"));
                    };
                    let trap = self.get_prop_atom(val_obj(h), ATOM_GET)?;
                    if trap.is_nullish() {
                        return self.get_prop_on_obj(t, key, receiver);
                    }
                    let kv = self.prop_key_to_val(key);
                    return self.call_val(trap, val_obj(h), &[val_obj(t), kv, receiver]);
                }
                ObjectKind::Array { len } if key == PropKey::Atom(ATOM_LENGTH) => {
                    return Ok(val_num(*len as f64));
                }
                ObjectKind::TypedArray(ta) if key == PropKey::Atom(ATOM_LENGTH) => {
                    let len = ta.len;
                    let buf = ta.buf;
                    let detached = self.buffers.get(buf as usize).and_then(|b| b.as_ref()).is_none_or(|b| b.detached);
                    return Ok(val_num(if detached { 0.0 } else { len as f64 }));
                }
                ObjectKind::BytecodeFn(bf) if key == PropKey::Atom(ATOM_LENGTH) && (bf.lazy_flags & LAZY_FN_LENGTH) != 0 => {
                    return Ok(val_num(bf.chunk.length as f64));
                }
                ObjectKind::BytecodeFn(bf) if key == PropKey::Atom(ATOM_NAME) && (bf.lazy_flags & LAZY_FN_NAME) != 0 => {
                    let name_atom = bf.chunk.name.unwrap_or(ATOM_EMPTY);
                    return Ok(self.alloc_str_arc(self.atoms.get_arc(name_atom)));
                }
                _ => {}
            }
            if key == PropKey::Atom(ATOM_PROTOTYPE) {
                self.ensure_fn_prototype(oid);
            }
            if let Some(pidx) = self.obj(oid).find_own_prop(key) {
                let slot = self.obj(oid).props[pidx].slot();
                return match slot {
                    PropSlot::Data(v) => Ok(v),
                    PropSlot::Accessor { get: Some(g), .. } => self.call_val(val_obj(g), receiver, &[]),
                    PropSlot::Accessor { get: None, .. } => Ok(VAL_UNDEFINED),
                };
            }
            match self.obj(oid).proto() {
                Some(p) => oid = p,
                None => return Ok(VAL_UNDEFINED),
            }
        }
        Ok(VAL_UNDEFINED)
    }

    pub fn set_prop_atom(&mut self, target: Val, atom: Atom, val: Val, strict: bool) -> Result<bool, Val> {
        if let Some(idx) = parse_array_index_utf16(self.atoms.get(atom)) {
            return self.set_index_with_receiver(target, idx, val, target, strict);
        }
        self.set_prop_key_with_receiver(target, PropKey::Atom(atom), val, target, strict)
    }

    pub fn set_elem(&mut self, target: Val, key: Val, val: Val, strict: bool) -> Result<bool, Val> {
        match self.to_prop_key_or_index(key)? {
            Ok(idx) => self.set_index_with_receiver(target, idx, val, target, strict),
            Err(pk) => self.set_prop_key_with_receiver(target, pk, val, target, strict),
        }
    }

    pub fn set_index_with_receiver(
        &mut self,
        target: Val,
        idx: u32,
        val: Val,
        receiver: Val,
        strict: bool,
    ) -> Result<bool, Val> {
        if target.is_nullish() {
            return Err(self.err_type(&format!(
                "Cannot set properties of {} (setting '{idx}')",
                if target.is_undef() { "undefined" } else { "null" }
            )));
        }
        let Some(oid) = target.as_obj() else {
            if strict {
                return Err(self.err_type("Cannot create property on primitive value"));
            }
            return Ok(false);
        };
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'set' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_SET)?;
            if trap.is_nullish() {
                return self.set_index_with_receiver(val_obj(t), idx, val, receiver, strict);
            }
            let ks = self.alloc_str_utf8(&idx.to_string());
            let ok = self.call_val(trap, val_obj(h), &[val_obj(t), ks, val, receiver])?;
            let b = self.to_boolean(ok);
            if !b && strict {
                return Err(self.err_type("'set' on proxy: trap returned falsish"));
            }
            return Ok(b);
        }
        if let ObjectKind::TypedArray(ta) = &self.obj(oid).kind {
            let (buf, kind, byte_offset, len) = (ta.buf, ta.kind, ta.byte_offset, ta.len);
            self.set_typed_elem(buf, kind, byte_offset, len, idx as usize, val)?;
            return Ok(true);
        }
        if let Some(atom) = self.atoms.lookup_u32(idx) {
            if let Some(pidx) = self.obj(oid).find_own_prop(PropKey::Atom(atom)) {
                let entry = self.obj(oid).props[pidx];
                match entry.slot() {
                    PropSlot::Data(_) => {
                        if (entry.flags & PROP_WRITABLE) == 0 {
                            if strict {
                                return Err(self.err_type("Cannot assign to read only property"));
                            }
                            return Ok(false);
                        }
                        self.obj_mut(oid).props[pidx].set_slot(PropSlot::Data(val));
                        return Ok(true);
                    }
                    PropSlot::Accessor { set: Some(s), .. } => {
                        self.call_val(val_obj(s), receiver, &[val])?;
                        return Ok(true);
                    }
                    PropSlot::Accessor { set: None, .. } => {
                        if strict {
                            return Err(self.err_type("Cannot set property which has only a getter"));
                        }
                        return Ok(false);
                    }
                }
            }
            let mut p = self.obj(oid).proto();
            while let Some(pid) = p {
                if let Some(pidx) = self.obj(pid).find_own_prop(PropKey::Atom(atom)) {
                    if let PropSlot::Accessor { set, .. } = self.obj(pid).props[pidx].slot() {
                        return match set {
                            Some(s) => {
                                self.call_val(val_obj(s), receiver, &[val])?;
                                Ok(true)
                            }
                            None => {
                                if strict {
                                    Err(self.err_type("Cannot set property which has only a getter"))
                                } else {
                                    Ok(false)
                                }
                            }
                        };
                    }
                }
                p = self.obj(pid).proto();
            }
        }
        let Some(recv_oid) = receiver.as_obj() else {
            return Ok(false);
        };
        let recv_prop_idx = if recv_oid != oid && !self.obj(recv_oid).props.is_empty() {
            self.atoms
                .lookup_u32(idx)
                .and_then(|a| self.obj(recv_oid).find_own_prop(PropKey::Atom(a)))
        } else {
            None
        };
        if let Some(pidx) = recv_prop_idx {
            let entry = self.obj(recv_oid).props[pidx];
            if !entry.is_data() || (entry.flags & PROP_WRITABLE) == 0 {
                if strict {
                    return Err(self.err_type("Cannot assign to read only property"));
                }
                return Ok(false);
            }
            self.obj_mut(recv_oid).props[pidx].set_slot(PropSlot::Data(val));
            return Ok(true);
        }
        if !self.obj(recv_oid).extensible
            && self.obj(recv_oid).elements().get(idx as usize).is_none_or(|v| v.is_empty())
        {
            if strict {
                return Err(self.err_type("Cannot add property, object is not extensible"));
            }
            return Ok(false);
        }
        let cur_elems_len = self.obj(recv_oid).elements().len();
        if can_store_dense(idx, cur_elems_len) {
            let o = self.obj_mut(recv_oid);
            let elems = o.elements_mut();
            if (idx as usize) >= elems.len() {
                elems.resize(idx as usize + 1, VAL_EMPTY);
            }
            elems[idx as usize] = val;
            if let ObjectKind::Array { len } = &mut o.kind {
                if idx >= *len {
                    *len = idx + 1;
                }
            }
        } else {
            let atom = self.atoms.intern_u32(idx);
            let o = self.obj_mut(recv_oid);
            o.upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val), PROP_DEFAULT);
            if let ObjectKind::Array { len } = &mut o.kind {
                if idx >= *len {
                    *len = idx + 1;
                }
            }
        }
        Ok(true)
    }

    pub fn set_prop_key_with_receiver(
        &mut self,
        target: Val,
        key: PropKey,
        val: Val,
        receiver: Val,
        strict: bool,
    ) -> Result<bool, Val> {
        if let PropKey::Atom(a) = key {
            if let Some(idx) = parse_array_index_utf16(self.atoms.get(a)) {
                return self.set_index_with_receiver(target, idx, val, receiver, strict);
            }
        }
        if target.is_nullish() {
            let kname = match key {
                PropKey::Atom(a) => self.atoms.to_utf8(a),
                PropKey::Sym(s) => format!("Symbol({s})"),
            };
            return Err(self.err_type(&format!(
                "Cannot set properties of {} (setting '{kname}')",
                if target.is_undef() { "undefined" } else { "null" }
            )));
        }
        let Some(oid) = target.as_obj() else {
            if strict {
                return Err(self.err_type("Cannot create property on primitive value"));
            }
            return Ok(false);
        };
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'set' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_SET)?;
            if trap.is_nullish() {
                return self.set_prop_key_with_receiver(val_obj(t), key, val, receiver, strict);
            }
            let kv = self.prop_key_to_val(key);
            let ok = self.call_val(trap, val_obj(h), &[val_obj(t), kv, val, receiver])?;
            let b = self.to_boolean(ok);
            if !b && strict {
                return Err(self.err_type("'set' on proxy: trap returned falsish"));
            }
            return Ok(b);
        }
        if key == PropKey::Atom(ATOM_LENGTH) && matches!(self.obj(oid).kind, ObjectKind::Array { .. }) {
            let n = self.to_number(val)?;
            let new_len = f64_to_int32(n) as u32;
            if (new_len as f64) != n || n < 0.0 {
                return Err(self.err_range("Invalid array length"));
            }
            if new_len == 0 {
                self.obj_mut(oid).elements = None;
            } else if let Some(elems) = self.obj_mut(oid).elements.as_deref_mut() {
                if (new_len as usize) < elems.len() {
                    elems.truncate(new_len as usize);
                    if elems.capacity() > elems.len() * 2 + 64 {
                        elems.shrink_to_fit();
                    }
                }
            }
            let cand_atoms: Vec<(PropKey, Atom)> = self
                .obj(oid)
                .props
                .iter()
                .filter(|e| (e.flags & PROP_DELETED) == 0)
                .filter_map(|e| match e.key() {
                    PropKey::Atom(a) => Some((PropKey::Atom(a), a)),
                    _ => None,
                })
                .collect();
            let to_delete: Vec<PropKey> = cand_atoms
                .into_iter()
                .filter(|(_, a)| {
                    parse_array_index_utf16(self.atoms.get(*a)).is_some_and(|i| i >= new_len)
                })
                .map(|(k, _)| k)
                .collect();
            for k in to_delete {
                let _ = self.obj_mut(oid).remove_own_prop(k);
            }
            if let ObjectKind::Array { len } = &mut self.obj_mut(oid).kind {
                *len = new_len;
            }
            return Ok(true);
        }
        if key == PropKey::Atom(ATOM_PROTO) && self.obj(oid).find_own_prop(key).is_none() {
            if val.is_null() {
                let _ = self.set_prototype_of(oid, None)?;
                return Ok(true);
            } else if let Some(p) = val.as_obj() {
                let _ = self.set_prototype_of(oid, Some(p))?;
                return Ok(true);
            }
            return Ok(true);
        }
        if key == PropKey::Atom(ATOM_PROTOTYPE) {
            if receiver.as_obj() == Some(oid) && self.has_lazy_fn_prototype(oid) {
                if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(oid).kind {
                    bf.lazy_flags &= !LAZY_PROTO_MASK;
                }
                self.obj_mut(oid).upsert_own_prop(key, PropSlot::Data(val), PROP_WRITABLE);
                return Ok(true);
            }
            self.ensure_fn_prototype(oid);
        } else if (key == PropKey::Atom(ATOM_LENGTH) && self.has_lazy_fn_length(oid))
            || (key == PropKey::Atom(ATOM_NAME) && self.has_lazy_fn_name(oid))
        {
            if strict {
                return Err(self.err_type("Cannot assign to read only property"));
            }
            return Ok(false);
        }
        if let Some(pidx) = self.obj(oid).find_own_prop(key) {
            let entry = self.obj(oid).props[pidx];
            match entry.slot() {
                PropSlot::Data(_) => {
                    if (entry.flags & PROP_WRITABLE) == 0 {
                        if strict {
                            return Err(self.err_type("Cannot assign to read only property"));
                        }
                        return Ok(false);
                    }
                    if receiver.as_obj() == Some(oid) {
                        self.obj_mut(oid).props[pidx].set_slot(PropSlot::Data(val));
                        return Ok(true);
                    }
                }
                PropSlot::Accessor { set: Some(s), .. } => {
                    self.call_val(val_obj(s), receiver, &[val])?;
                    return Ok(true);
                }
                PropSlot::Accessor { set: None, .. } => {
                    if strict {
                        return Err(self.err_type("Cannot set property which has only a getter"));
                    }
                    return Ok(false);
                }
            }
        }
        let mut cur = self.obj(oid).proto();
        for _ in 0..64 {
            let Some(pid) = cur else { break };
            if matches!(self.obj(pid).kind, ObjectKind::Proxy(_)) {
                return self.set_prop_key_with_receiver(val_obj(pid), key, val, receiver, strict);
            }
            if key == PropKey::Atom(ATOM_PROTOTYPE) {
                self.ensure_fn_prototype(pid);
            } else if (key == PropKey::Atom(ATOM_LENGTH) && self.has_lazy_fn_length(pid))
                || (key == PropKey::Atom(ATOM_NAME) && self.has_lazy_fn_name(pid))
            {
                if strict {
                    return Err(self.err_type("Cannot assign to read only property"));
                }
                return Ok(false);
            }
            if let Some(pidx) = self.obj(pid).find_own_prop(key) {
                let entry = self.obj(pid).props[pidx];
                match entry.slot() {
                    PropSlot::Data(_) => {
                        if (entry.flags & PROP_WRITABLE) == 0 {
                            if strict {
                                return Err(self.err_type("Cannot assign to read only property"));
                            }
                            return Ok(false);
                        }
                        break;
                    }
                    PropSlot::Accessor { set: Some(s), .. } => {
                        self.call_val(val_obj(s), receiver, &[val])?;
                        return Ok(true);
                    }
                    PropSlot::Accessor { set: None, .. } => {
                        if strict {
                            return Err(self.err_type("Cannot set property which has only a getter"));
                        }
                        return Ok(false);
                    }
                }
            }
            cur = self.obj(pid).proto();
        }
        let Some(recv_oid) = receiver.as_obj() else {
            if strict {
                return Err(self.err_type("Receiver is not an object"));
            }
            return Ok(false);
        };
        if matches!(self.obj(recv_oid).kind, ObjectKind::Proxy(_)) {
            return self.define_own_data_prop_on_target(recv_oid, key, val, PROP_DEFAULT, strict);
        }
        if key == PropKey::Atom(ATOM_PROTOTYPE) {
            if self.has_lazy_fn_prototype(recv_oid) {
                if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(recv_oid).kind {
                    bf.lazy_flags &= !LAZY_PROTO_MASK;
                }
                self.obj_mut(recv_oid).upsert_own_prop(key, PropSlot::Data(val), PROP_WRITABLE);
                return Ok(true);
            }
        } else if (key == PropKey::Atom(ATOM_LENGTH) && self.has_lazy_fn_length(recv_oid))
            || (key == PropKey::Atom(ATOM_NAME) && self.has_lazy_fn_name(recv_oid))
        {
            if strict {
                return Err(self.err_type("Cannot assign to read only property"));
            }
            return Ok(false);
        }
        if let Some(pidx) = self.obj(recv_oid).find_own_prop(key) {
            let entry = self.obj(recv_oid).props[pidx];
            if !entry.is_data() || (entry.flags & PROP_WRITABLE) == 0 {
                if strict {
                    return Err(self.err_type("Cannot assign to read only property"));
                }
                return Ok(false);
            }
            self.obj_mut(recv_oid).props[pidx].set_slot(PropSlot::Data(val));
            return Ok(true);
        }
        if !self.obj(recv_oid).extensible {
            if strict {
                return Err(self.err_type("Cannot add property, object is not extensible"));
            }
            return Ok(false);
        }
        self.obj_mut(recv_oid)
            .upsert_own_prop(key, PropSlot::Data(val), PROP_DEFAULT);
        Ok(true)
    }

    fn define_own_data_prop_on_target(
        &mut self,
        oid: ObjId,
        key: PropKey,
        val: Val,
        flags: u8,
        strict: bool,
    ) -> Result<bool, Val> {
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'defineProperty' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_DEFINE_PROPERTY)?;
            if trap.is_nullish() {
                return self.define_own_data_prop_on_target(t, key, val, flags, strict);
            }
            let desc = self.new_ordinary();
            self.obj_mut(desc).upsert_own_prop(PropKey::Atom(ATOM_VALUE), PropSlot::Data(val), PROP_DEFAULT);
            self.obj_mut(desc).upsert_own_prop(PropKey::Atom(ATOM_WRITABLE), PropSlot::Data(val_bool((flags & PROP_WRITABLE) != 0)), PROP_DEFAULT);
            self.obj_mut(desc).upsert_own_prop(PropKey::Atom(ATOM_ENUMERABLE), PropSlot::Data(val_bool((flags & PROP_ENUMERABLE) != 0)), PROP_DEFAULT);
            self.obj_mut(desc).upsert_own_prop(PropKey::Atom(ATOM_CONFIGURABLE), PropSlot::Data(val_bool((flags & PROP_CONFIGURABLE) != 0)), PROP_DEFAULT);
            let kv = self.prop_key_to_val(key);
            let res = self.call_val(trap, val_obj(h), &[val_obj(t), kv, val_obj(desc)])?;
            let ok = self.to_boolean(res);
            if !ok && strict {
                return Err(self.err_type("'defineProperty' on proxy: trap returned falsish"));
            }
            return Ok(ok);
        }
        self.obj_mut(oid).upsert_own_prop(key, PropSlot::Data(val), flags);
        Ok(true)
    }

    pub fn has_property(&mut self, mut oid: ObjId, key_val: Val) -> Result<bool, Val> {
        let key_or_idx = self.to_prop_key_or_index(key_val)?;
        for _ in 0..64 {
            if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
                let (Some(t), Some(h)) = (p.target, p.handler) else {
                    return Err(self.err_type("Cannot perform 'has' on a revoked Proxy"));
                };
                let trap = self.get_prop_atom(val_obj(h), ATOM_HAS)?;
                if trap.is_nullish() {
                    return self.has_property(t, key_val);
                }
                let kv = match key_or_idx {
                    Ok(idx) => self.alloc_str_utf8(&idx.to_string()),
                    Err(pk) => self.prop_key_to_val(pk),
                };
                let res = self.call_val(trap, val_obj(h), &[val_obj(t), kv])?;
                return Ok(self.to_boolean(res));
            }
            match key_or_idx {
                Ok(idx) => {
                    match &self.obj(oid).kind {
                        ObjectKind::TypedArray(ta) => {
                            let len = ta.len;
                            let buf = ta.buf;
                            let detached = self.buffers.get(buf as usize).and_then(|b| b.as_ref()).is_none_or(|b| b.detached);
                            return Ok(!detached && (idx as usize) < len);
                        }
                        ObjectKind::StringBox(s) if (idx as usize) < s.len() => return Ok(true),
                        _ => {}
                    }
                    if self.obj(oid).elements().get(idx as usize).is_some_and(|v| !v.is_empty()) {
                        return Ok(true);
                    }
                    if !self.obj(oid).props.is_empty() {
                        if let Some(atom) = self.atoms.lookup_u32(idx) {
                            if self.obj(oid).find_own_prop(PropKey::Atom(atom)).is_some() {
                                return Ok(true);
                            }
                        }
                    }
                }
                Err(pk) => {
                    if pk == PropKey::Atom(ATOM_LENGTH)
                        && matches!(self.obj(oid).kind, ObjectKind::Array { .. } | ObjectKind::StringBox(_))
                    {
                        return Ok(true);
                    }
                    if let PropKey::Atom(a) = pk {
                        if self.has_lazy_fn_prop(oid, a) {
                            return Ok(true);
                        }
                    }
                    if self.obj(oid).find_own_prop(pk).is_some() {
                        return Ok(true);
                    }
                }
            }
            match self.obj(oid).proto() {
                Some(p) => oid = p,
                None => return Ok(false),
            }
        }
        Ok(false)
    }

    pub fn delete_property(&mut self, target: Val, key_val: Val, strict: bool) -> Result<bool, Val> {
        if target.is_nullish() {
            return Err(self.err_type("Cannot convert undefined or null to object"));
        }
        let Some(oid) = target.as_obj() else {
            return Ok(true);
        };
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'deleteProperty' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_DELETE_PROPERTY)?;
            if trap.is_nullish() {
                return self.delete_property(val_obj(t), key_val, strict);
            }
            let pk = self.to_prop_key(key_val)?;
            let kv = self.prop_key_to_val(pk);
            let res = self.call_val(trap, val_obj(h), &[val_obj(t), kv])?;
            let ok = self.to_boolean(res);
            if !ok && strict {
                return Err(self.err_type("'deleteProperty' on proxy: trap returned falsish"));
            }
            return Ok(ok);
        }
        match self.to_prop_key_or_index(key_val)? {
            Ok(idx) => {
                if let ObjectKind::TypedArray(ta) = &self.obj(oid).kind {
                    if (idx as usize) < ta.len {
                        if strict {
                            return Err(self.err_type("Cannot delete TypedArray element"));
                        }
                        return Ok(false);
                    }
                    return Ok(true);
                }
                if let Some(elems) = self.obj_mut(oid).elements.as_deref_mut() {
                    if (idx as usize) < elems.len() {
                        elems[idx as usize] = VAL_EMPTY;
                    }
                }
                if !self.obj(oid).props.is_empty() {
                    if let Some(atom) = self.atoms.lookup_u32(idx) {
                        return match self.obj_mut(oid).remove_own_prop(PropKey::Atom(atom)) {
                            Ok(b) => Ok(b),
                            Err(()) => {
                                if strict {
                                    Err(self.err_type("Cannot delete non-configurable property"))
                                } else {
                                    Ok(false)
                                }
                            }
                        };
                    }
                }
                Ok(true)
            }
            Err(pk) => {
                if pk == PropKey::Atom(ATOM_LENGTH) && matches!(self.obj(oid).kind, ObjectKind::Array { .. }) {
                    if strict {
                        return Err(self.err_type("Cannot delete property 'length' of array"));
                    }
                    return Ok(false);
                }
                if let PropKey::Atom(a) = pk {
                    if a == ATOM_PROTOTYPE && self.has_lazy_fn_prototype(oid) {
                        if strict {
                            return Err(self.err_type("Cannot delete non-configurable property"));
                        }
                        return Ok(false);
                    }
                    if a == ATOM_LENGTH && self.has_lazy_fn_length(oid) {
                        if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(oid).kind {
                            bf.lazy_flags &= !LAZY_FN_LENGTH;
                        }
                        return Ok(true);
                    }
                    if a == ATOM_NAME && self.has_lazy_fn_name(oid) {
                        if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(oid).kind {
                            bf.lazy_flags &= !LAZY_FN_NAME;
                        }
                        return Ok(true);
                    }
                }
                match self.obj_mut(oid).remove_own_prop(pk) {
                    Ok(b) => Ok(b),
                    Err(()) => {
                        if strict {
                            Err(self.err_type("Cannot delete non-configurable property"))
                        } else {
                            Ok(false)
                        }
                    }
                }
            }
        }
    }

    pub fn own_property_keys(&mut self, oid: ObjId) -> Result<Vec<Val>, Val> {
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'ownKeys' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_OWN_KEYS)?;
            if trap.is_nullish() {
                return self.own_property_keys(t);
            }
            let res = self.call_val(trap, val_obj(h), &[val_obj(t)])?;
            let Some(arr_id) = res.as_obj() else {
                return Err(self.err_type("CreateListFromArrayLike called on non-object"));
            };
            let len_v = self.get_prop_atom(val_obj(arr_id), ATOM_LENGTH)?;
            let len = self.to_length(len_v)?;
            let mut keys = Vec::with_capacity(len);
            for i in 0..len {
                let k = self.get_index_with_receiver(val_obj(arr_id), i as u32, val_obj(arr_id))?;
                if !k.is_str() && !k.is_sym() {
                    return Err(self.err_type("'ownKeys' trap elements must be strings or symbols"));
                }
                keys.push(k);
            }
            return Ok(keys);
        }
        let mut indices: Vec<u32> = Vec::new();
        let lazy_fn_flags = match &self.obj(oid).kind {
            ObjectKind::BytecodeFn(bf) => bf.lazy_flags,
            _ => 0,
        };
        match &self.obj(oid).kind {
            ObjectKind::TypedArray(ta) => {
                let len = ta.len;
                let buf = ta.buf;
                let detached = self.buffers.get(buf as usize).and_then(|b| b.as_ref()).is_none_or(|b| b.detached);
                if !detached {
                    for i in 0..len {
                        indices.push(i as u32);
                    }
                }
            }
            ObjectKind::StringBox(s) => {
                for i in 0..s.len() {
                    indices.push(i as u32);
                }
            }
            _ => {}
        }
        for (i, v) in self.obj(oid).elements().iter().enumerate() {
            if !v.is_empty() {
                indices.push(i as u32);
            }
        }
        let mut str_atoms = Vec::new();
        let mut syms = Vec::new();
        let is_arr = matches!(self.obj(oid).kind, ObjectKind::Array { .. });
        let mut has_len_prop = false;
        if (lazy_fn_flags & LAZY_FN_LENGTH) != 0 {
            str_atoms.push(ATOM_LENGTH);
        }
        if (lazy_fn_flags & LAZY_FN_NAME) != 0 {
            str_atoms.push(ATOM_NAME);
        }
        if (lazy_fn_flags & LAZY_PROTO_MASK) != LAZY_PROTO_NONE && (lazy_fn_flags & LAZY_FN_NAME) != 0 {
            str_atoms.push(ATOM_PROTOTYPE);
        }
        for e in &self.obj(oid).props {
            if (e.flags & PROP_DELETED) != 0 {
                continue;
            }
            match e.key() {
                PropKey::Atom(a) => {
                    if a == ATOM_LENGTH {
                        has_len_prop = true;
                    }
                    if let Some(idx) = parse_array_index_utf16(self.atoms.get(a)) {
                        indices.push(idx);
                    } else {
                        str_atoms.push(a);
                    }
                }
                PropKey::Sym(s) => syms.push(s),
            }
        }
        if (lazy_fn_flags & LAZY_PROTO_MASK) != LAZY_PROTO_NONE && (lazy_fn_flags & LAZY_FN_NAME) == 0 {
            str_atoms.push(ATOM_PROTOTYPE);
        }
        indices.sort_unstable();
        indices.dedup();
        let mut out = Vec::with_capacity(indices.len() + str_atoms.len() + syms.len() + 1);
        for i in indices {
            out.push(self.alloc_str_utf8(&i.to_string()));
        }
        if is_arr && !has_len_prop {
            out.push(self.alloc_str_utf8("length"));
        }
        for a in str_atoms {
            out.push(self.alloc_str_arc(self.atoms.get_arc(a)));
        }
        for s in syms {
            out.push(val_sym(s));
        }
        Ok(out)
    }

    pub fn get_own_property_descriptor_obj(&mut self, oid: ObjId, key_val: Val) -> Result<Val, Val> {
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'getOwnPropertyDescriptor' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_GET_OWN_PROPERTY_DESCRIPTOR)?;
            if trap.is_nullish() {
                return self.get_own_property_descriptor_obj(t, key_val);
            }
            let pk = self.to_prop_key(key_val)?;
            let kv = self.prop_key_to_val(pk);
            let res = self.call_val(trap, val_obj(h), &[val_obj(t), kv])?;
            if res.is_undef() || res.is_obj() {
                return Ok(res);
            }
            return Err(self.err_type("'getOwnPropertyDescriptor' trap must return an object or undefined"));
        }
        match self.to_prop_key_or_index(key_val)? {
            Ok(idx) => {
                if let ObjectKind::TypedArray(ta) = &self.obj(oid).kind {
                    let (buf, kind, byte_offset, len) = (ta.buf, ta.kind, ta.byte_offset, ta.len);
                    if (idx as usize) < len {
                        let v = self.get_typed_elem(buf, kind, byte_offset, len, idx as usize);
                        return Ok(val_obj(self.make_data_desc_obj(v, PROP_DEFAULT)));
                    }
                    return Ok(VAL_UNDEFINED);
                }
                if let ObjectKind::StringBox(s) = &self.obj(oid).kind {
                    if (idx as usize) < s.len() {
                        let ch = s[idx as usize];
                        let v = self.alloc_str_utf16(&[ch]);
                        return Ok(val_obj(self.make_data_desc_obj(v, PROP_ENUMERABLE)));
                    }
                }
                if let Some(&v) = self.obj(oid).elements().get(idx as usize) {
                    if !v.is_empty() {
                        return Ok(val_obj(self.make_data_desc_obj(v, PROP_DEFAULT)));
                    }
                }
                if !self.obj(oid).props.is_empty() {
                    if let Some(atom) = self.atoms.lookup_u32(idx) {
                        if let Some(pidx) = self.obj(oid).find_own_prop(PropKey::Atom(atom)) {
                            let e = self.obj(oid).props[pidx];
                            return Ok(val_obj(self.make_entry_desc_obj(e)));
                        }
                    }
                }
                Ok(VAL_UNDEFINED)
            }
            Err(pk) => {
                if pk == PropKey::Atom(ATOM_LENGTH) {
                    if let ObjectKind::Array { len } = self.obj(oid).kind {
                        return Ok(val_obj(self.make_data_desc_obj(val_num(len as f64), PROP_WRITABLE)));
                    }
                }
                if let PropKey::Atom(a) = pk {
                    if a == ATOM_LENGTH {
                        if let ObjectKind::BytecodeFn(bf) = &self.obj(oid).kind {
                            if (bf.lazy_flags & LAZY_FN_LENGTH) != 0 {
                                let len = bf.chunk.length;
                                return Ok(val_obj(self.make_data_desc_obj(val_num(len as f64), PROP_CONFIGURABLE)));
                            }
                        }
                    } else if a == ATOM_NAME {
                        if let ObjectKind::BytecodeFn(bf) = &self.obj(oid).kind {
                            if (bf.lazy_flags & LAZY_FN_NAME) != 0 {
                                let name_atom = bf.chunk.name.unwrap_or(ATOM_EMPTY);
                                let name_val = self.alloc_str_arc(self.atoms.get_arc(name_atom));
                                return Ok(val_obj(self.make_data_desc_obj(name_val, PROP_CONFIGURABLE)));
                            }
                        }
                    } else if a == ATOM_PROTOTYPE {
                        self.ensure_fn_prototype(oid);
                    }
                }
                if let Some(pidx) = self.obj(oid).find_own_prop(pk) {
                    let e = self.obj(oid).props[pidx];
                    return Ok(val_obj(self.make_entry_desc_obj(e)));
                }
                Ok(VAL_UNDEFINED)
            }
        }
    }

    pub fn make_data_desc_obj(&mut self, val: Val, flags: u8) -> ObjId {
        let d = self.new_ordinary();
        let o = self.obj_mut(d);
        o.upsert_own_prop(PropKey::Atom(ATOM_VALUE), PropSlot::Data(val), PROP_DEFAULT);
        o.upsert_own_prop(PropKey::Atom(ATOM_WRITABLE), PropSlot::Data(val_bool((flags & PROP_WRITABLE) != 0)), PROP_DEFAULT);
        o.upsert_own_prop(PropKey::Atom(ATOM_ENUMERABLE), PropSlot::Data(val_bool((flags & PROP_ENUMERABLE) != 0)), PROP_DEFAULT);
        o.upsert_own_prop(PropKey::Atom(ATOM_CONFIGURABLE), PropSlot::Data(val_bool((flags & PROP_CONFIGURABLE) != 0)), PROP_DEFAULT);
        d
    }

    pub fn make_entry_desc_obj(&mut self, e: PropEntry) -> ObjId {
        let d = self.new_ordinary();
        let o = self.obj_mut(d);
        match e.slot() {
            PropSlot::Data(v) => {
                o.upsert_own_prop(PropKey::Atom(ATOM_VALUE), PropSlot::Data(v), PROP_DEFAULT);
                o.upsert_own_prop(PropKey::Atom(ATOM_WRITABLE), PropSlot::Data(val_bool((e.flags & PROP_WRITABLE) != 0)), PROP_DEFAULT);
            }
            PropSlot::Accessor { get, set } => {
                o.upsert_own_prop(PropKey::Atom(ATOM_GET), PropSlot::Data(get.map_or(VAL_UNDEFINED, val_obj)), PROP_DEFAULT);
                o.upsert_own_prop(PropKey::Atom(ATOM_SET), PropSlot::Data(set.map_or(VAL_UNDEFINED, val_obj)), PROP_DEFAULT);
            }
        }
        o.upsert_own_prop(PropKey::Atom(ATOM_ENUMERABLE), PropSlot::Data(val_bool((e.flags & PROP_ENUMERABLE) != 0)), PROP_DEFAULT);
        o.upsert_own_prop(PropKey::Atom(ATOM_CONFIGURABLE), PropSlot::Data(val_bool((e.flags & PROP_CONFIGURABLE) != 0)), PROP_DEFAULT);
        d
    }

    pub fn is_own_enumerable(&mut self, oid: ObjId, key_val: Val) -> Result<bool, Val> {
        if matches!(self.obj(oid).kind, ObjectKind::Proxy(_)) {
            let desc = self.get_own_property_descriptor_obj(oid, key_val)?;
            let Some(did) = desc.as_obj() else { return Ok(false) };
            let en = self.get_prop_atom(val_obj(did), ATOM_ENUMERABLE)?;
            return Ok(self.to_boolean(en));
        }
        match self.to_prop_key_or_index(key_val)? {
            Ok(idx) => {
                if let ObjectKind::TypedArray(ta) = &self.obj(oid).kind {
                    return Ok((idx as usize) < ta.len);
                }
                if let ObjectKind::StringBox(s) = &self.obj(oid).kind {
                    if (idx as usize) < s.len() {
                        return Ok(true);
                    }
                }
                if self.obj(oid).elements().get(idx as usize).is_some_and(|v| !v.is_empty()) {
                    return Ok(true);
                }
                if !self.obj(oid).props.is_empty() {
                    if let Some(atom) = self.atoms.lookup_u32(idx) {
                        return Ok(self
                            .obj(oid)
                            .find_own_prop(PropKey::Atom(atom))
                            .is_some_and(|i| (self.obj(oid).props[i].flags & PROP_ENUMERABLE) != 0));
                    }
                }
                Ok(false)
            }
            Err(pk) => {
                if let PropKey::Atom(a) = pk {
                    if self.has_lazy_fn_prop(oid, a) {
                        return Ok(false);
                    }
                }
                Ok(self
                    .obj(oid)
                    .find_own_prop(pk)
                    .is_some_and(|i| (self.obj(oid).props[i].flags & PROP_ENUMERABLE) != 0))
            }
        }
    }

    pub fn define_property_from_desc(&mut self, oid: ObjId, key_val: Val, desc_val: Val, strict: bool) -> Result<bool, Val> {
        let Some(did) = desc_val.as_obj() else {
            return Err(self.err_type("Property description must be an object"));
        };
        if let ObjectKind::Proxy(p) = &self.obj(oid).kind {
            let (Some(t), Some(h)) = (p.target, p.handler) else {
                return Err(self.err_type("Cannot perform 'defineProperty' on a revoked Proxy"));
            };
            let trap = self.get_prop_atom(val_obj(h), ATOM_DEFINE_PROPERTY)?;
            if trap.is_nullish() {
                return self.define_property_from_desc(t, key_val, desc_val, strict);
            }
            let pk = self.to_prop_key(key_val)?;
            let kv = self.prop_key_to_val(pk);
            let res = self.call_val(trap, val_obj(h), &[val_obj(t), kv, desc_val])?;
            let ok = self.to_boolean(res);
            if !ok && strict {
                return Err(self.err_type("'defineProperty' on proxy: trap returned falsish"));
            }
            return Ok(ok);
        }

        let has_value = self.has_atom_on_obj(did, ATOM_VALUE)?;
        let has_writable = self.has_atom_on_obj(did, ATOM_WRITABLE)?;
        let has_get = self.has_atom_on_obj(did, ATOM_GET)?;
        let has_set = self.has_atom_on_obj(did, ATOM_SET)?;
        let has_enum = self.has_atom_on_obj(did, ATOM_ENUMERABLE)?;
        let has_conf = self.has_atom_on_obj(did, ATOM_CONFIGURABLE)?;

        if (has_get || has_set) && (has_value || has_writable) {
            return Err(self.err_type("Invalid property descriptor. Cannot both specify accessors and a value or writable attribute"));
        }

        let value = if has_value { Some(self.get_prop_atom(desc_val, ATOM_VALUE)?) } else { None };
        let writable = if has_writable {
            let v = self.get_prop_atom(desc_val, ATOM_WRITABLE)?;
            Some(self.to_boolean(v))
        } else {
            None
        };
        let enumerable = if has_enum {
            let v = self.get_prop_atom(desc_val, ATOM_ENUMERABLE)?;
            Some(self.to_boolean(v))
        } else {
            None
        };
        let configurable = if has_conf {
            let v = self.get_prop_atom(desc_val, ATOM_CONFIGURABLE)?;
            Some(self.to_boolean(v))
        } else {
            None
        };
        let getter = if has_get {
            let g = self.get_prop_atom(desc_val, ATOM_GET)?;
            if !g.is_undef() && !self.is_callable(g) {
                return Err(self.err_type("Getter must be a function"));
            }
            Some(g.as_obj())
        } else {
            None
        };
        let setter = if has_set {
            let s = self.get_prop_atom(desc_val, ATOM_SET)?;
            if !s.is_undef() && !self.is_callable(s) {
                return Err(self.err_type("Setter must be a function"));
            }
            Some(s.as_obj())
        } else {
            None
        };

        let pk = match self.to_prop_key_or_index(key_val)? {
            Ok(idx) => {
                let has_own_idx_prop = !self.obj(oid).props.is_empty()
                    && self
                        .atoms
                        .lookup_u32(idx)
                        .is_some_and(|a| self.obj(oid).find_own_prop(PropKey::Atom(a)).is_some());
                let cur_elems_len = self.obj(oid).elements().len();
                if !has_get && !has_set && writable != Some(false) && enumerable != Some(false) && configurable != Some(false)
                    && !has_own_idx_prop
                    && can_store_dense(idx, cur_elems_len)
                {
                    if self.obj(oid).elements().get(idx as usize).is_some_and(|v| !v.is_empty()) {
                        if let Some(v) = value {
                            self.obj_mut(oid).elements_mut()[idx as usize] = v;
                        }
                        return Ok(true);
                    } else if self.obj(oid).extensible && writable == Some(true) && enumerable == Some(true) && configurable == Some(true) {
                        let v = value.unwrap_or(VAL_UNDEFINED);
                        let o = self.obj_mut(oid);
                        let elems = o.elements_mut();
                        if (idx as usize) >= elems.len() {
                            elems.resize(idx as usize + 1, VAL_EMPTY);
                        }
                        elems[idx as usize] = v;
                        if let ObjectKind::Array { len } = &mut o.kind {
                            if idx >= *len {
                                *len = idx + 1;
                            }
                        }
                        return Ok(true);
                    }
                }
                let a = self.atoms.intern_u32(idx);
                if let Some(&existing_v) = self.obj(oid).elements().get(idx as usize) {
                    if !existing_v.is_empty() {
                        self.obj_mut(oid).elements_mut()[idx as usize] = VAL_EMPTY;
                        self.obj_mut(oid).upsert_own_prop(PropKey::Atom(a), PropSlot::Data(existing_v), PROP_DEFAULT);
                    }
                }
                if let ObjectKind::Array { len } = &mut self.obj_mut(oid).kind {
                    if idx >= *len {
                        *len = idx + 1;
                    }
                }
                PropKey::Atom(a)
            }
            Err(pk) => pk,
        };

        if pk == PropKey::Atom(ATOM_LENGTH) && matches!(self.obj(oid).kind, ObjectKind::Array { .. }) {
            if let Some(v) = value {
                self.set_prop_atom(val_obj(oid), ATOM_LENGTH, v, strict)?;
            }
            return Ok(true);
        }

        if let PropKey::Atom(a) = pk {
            self.ensure_fn_prop(oid, a);
        }

        if let Some(pidx) = self.obj(oid).find_own_prop(pk) {
            let cur = self.obj(oid).props[pidx];
            let is_conf = (cur.flags & PROP_CONFIGURABLE) != 0;
            if !is_conf {
                if configurable == Some(true) {
                    return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                }
                if let Some(en) = enumerable {
                    if en != ((cur.flags & PROP_ENUMERABLE) != 0) {
                        return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                    }
                }
                match cur.slot() {
                    PropSlot::Data(cv) => {
                        if has_get || has_set {
                            return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                        }
                        if (cur.flags & PROP_WRITABLE) == 0 {
                            if writable == Some(true) {
                                return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                            }
                            if let Some(nv) = value {
                                if !self.same_value(cv, nv) {
                                    return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                                }
                            }
                        }
                    }
                    PropSlot::Accessor { get: cg, set: cs } => {
                        if has_value || has_writable {
                            return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                        }
                        if let Some(ng) = getter {
                            if ng != cg {
                                return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                            }
                        }
                        if let Some(ns) = setter {
                            if ns != cs {
                                return if strict { Err(self.err_type("Cannot redefine non-configurable property")) } else { Ok(false) };
                            }
                        }
                    }
                }
            }
            let mut new_flags = cur.flags;
            if let Some(en) = enumerable {
                if en { new_flags |= PROP_ENUMERABLE } else { new_flags &= !PROP_ENUMERABLE }
            }
            if let Some(cf) = configurable {
                if cf { new_flags |= PROP_CONFIGURABLE } else { new_flags &= !PROP_CONFIGURABLE }
            }
            let new_slot = if has_get || has_set {
                new_flags &= !PROP_WRITABLE;
                let (cg, cs) = match cur.slot() {
                    PropSlot::Accessor { get, set } => (get, set),
                    PropSlot::Data(_) => (None, None),
                };
                PropSlot::Accessor {
                    get: getter.unwrap_or(cg),
                    set: setter.unwrap_or(cs),
                }
            } else if has_value || has_writable {
                if let Some(wr) = writable {
                    if wr { new_flags |= PROP_WRITABLE } else { new_flags &= !PROP_WRITABLE }
                }
                let cv = match cur.slot() {
                    PropSlot::Data(v) => v,
                    PropSlot::Accessor { .. } => VAL_UNDEFINED,
                };
                PropSlot::Data(value.unwrap_or(cv))
            } else {
                cur.slot()
            };
            self.obj_mut(oid).props[pidx].set_slot(new_slot);
            self.obj_mut(oid).props[pidx].set_attr_flags(new_flags);
            return Ok(true);
        }

        if !self.obj(oid).extensible {
            return if strict {
                Err(self.err_type("Cannot define property, object is not extensible"))
            } else {
                Ok(false)
            };
        }

        let mut flags = 0;
        if writable == Some(true) {
            flags |= PROP_WRITABLE;
        }
        if enumerable == Some(true) {
            flags |= PROP_ENUMERABLE;
        }
        if configurable == Some(true) {
            flags |= PROP_CONFIGURABLE;
        }
        let slot = if has_get || has_set {
            PropSlot::Accessor {
                get: getter.flatten(),
                set: setter.flatten(),
            }
        } else {
            PropSlot::Data(value.unwrap_or(VAL_UNDEFINED))
        };
        self.obj_mut(oid).upsert_own_prop(pk, slot, flags);
        Ok(true)
    }

    pub fn call_val(&mut self, callee: Val, this_val: Val, args: &[Val]) -> Result<Val, Val> {
        let Some(oid) = callee.as_obj() else {
            let s = self.lossy_string(callee);
            return Err(self.err_type(&format!("{s} is not a function")));
        };
        self.native_inhibit += 1;
        let res = self.invoke_obj(oid, this_val, args, VAL_UNDEFINED, false);
        self.native_inhibit -= 1;
        res
    }

    pub fn call_val_safepoint(&mut self, callee: Val, this_val: Val, args: &[Val]) -> Result<Val, Val> {
        let Some(oid) = callee.as_obj() else {
            let s = self.lossy_string(callee);
            return Err(self.err_type(&format!("{s} is not a function")));
        };
        self.invoke_obj(oid, this_val, args, VAL_UNDEFINED, false)
    }

    pub fn call_val_unblocked(&mut self, callee: Val, this_val: Val, args: &[Val]) -> Result<Val, Val> {
        let Some(oid) = callee.as_obj() else {
            let s = self.lossy_string(callee);
            return Err(self.err_type(&format!("{s} is not a function")));
        };
        let dec = self.native_inhibit > 0;
        if dec {
            self.native_inhibit -= 1;
        }
        let res = self.invoke_obj(oid, this_val, args, VAL_UNDEFINED, false);
        if dec {
            self.native_inhibit += 1;
        }
        res
    }

    pub fn construct_val(&mut self, ctor: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
        let Some(oid) = ctor.as_obj() else {
            let s = self.lossy_string(ctor);
            return Err(self.err_type(&format!("{s} is not a constructor")));
        };
        if !self.is_constructor(ctor) {
            let s = self.lossy_string(ctor);
            return Err(self.err_type(&format!("{s} is not a constructor")));
        }
        let nt = if new_target.is_undef() { ctor } else { new_target };
        self.native_inhibit += 1;
        let res = self.invoke_obj(oid, VAL_UNDEFINED, args, nt, true);
        self.native_inhibit -= 1;
        res
    }

    pub fn construct_val_safepoint(&mut self, ctor: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
        let Some(oid) = ctor.as_obj() else {
            let s = self.lossy_string(ctor);
            return Err(self.err_type(&format!("{s} is not a constructor")));
        };
        if !self.is_constructor(ctor) {
            let s = self.lossy_string(ctor);
            return Err(self.err_type(&format!("{s} is not a constructor")));
        }
        let nt = if new_target.is_undef() { ctor } else { new_target };
        self.invoke_obj(oid, VAL_UNDEFINED, args, nt, true)
    }

    pub fn construct_val_unblocked(&mut self, ctor: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
        let Some(oid) = ctor.as_obj() else {
            let s = self.lossy_string(ctor);
            return Err(self.err_type(&format!("{s} is not a constructor")));
        };
        if !self.is_constructor(ctor) {
            let s = self.lossy_string(ctor);
            return Err(self.err_type(&format!("{s} is not a constructor")));
        }
        let nt = if new_target.is_undef() { ctor } else { new_target };
        let dec = self.native_inhibit > 0;
        if dec {
            self.native_inhibit -= 1;
        }
        let res = self.invoke_obj(oid, VAL_UNDEFINED, args, nt, true);
        if dec {
            self.native_inhibit += 1;
        }
        res
    }

    pub fn invoke_obj(
        &mut self,
        oid: ObjId,
        this_val: Val,
        args: &[Val],
        new_target: Val,
        is_construct: bool,
    ) -> Result<Val, Val> {
        if self.frames.len() + self.native_depth > 600 {
            return Err(self.err_range("Maximum call stack size exceeded"));
        }
        self.check_interrupt()?;

        enum Dispatch {
            Proxy(Option<ObjId>, Option<ObjId>),
            Bound(ObjId, Val, Vec<Val>),
            Native(NativeFnPtr, bool),
            Host(super::Native),
            Closure(BuiltinClosure),
            Bytecode {
                chunk: Arc<Chunk>,
                env: Option<EnvId>,
                home_object: Option<ObjId>,
                captured_this: Option<Val>,
                captured_new_target: Val,
                is_constructor: bool,
            },
            NotCallable,
        }

        let dispatch = match &self.obj(oid).kind {
            ObjectKind::Proxy(p) => Dispatch::Proxy(p.target, p.handler),
            ObjectKind::BoundFn(b) => Dispatch::Bound(b.target, b.bound_this, b.bound_args.clone()),
            ObjectKind::NativeFn(nf) => Dispatch::Native(nf.func, nf.is_constructor),
            ObjectKind::HostFn(hf) => Dispatch::Host(hf.callback),
            ObjectKind::BuiltinClosure(cl) => Dispatch::Closure((**cl).clone()),
            ObjectKind::BytecodeFn(bf) => Dispatch::Bytecode {
                chunk: Arc::clone(&bf.chunk),
                env: bf.env(),
                home_object: bf.home_object(),
                captured_this: bf.captured_this(),
                captured_new_target: bf.captured_new_target(),
                is_constructor: bf.is_constructor,
            },
            _ => Dispatch::NotCallable,
        };

        match dispatch {
            Dispatch::Proxy(target, handler) => {
                let (Some(t), Some(h)) = (target, handler) else {
                    return Err(self.err_type(if is_construct {
                        "Cannot perform 'construct' on a revoked Proxy"
                    } else {
                        "Cannot perform 'apply' on a revoked Proxy"
                    }));
                };
                self.native_inhibit += 1;
                let res = if is_construct {
                    let trap = self.get_prop_atom(val_obj(h), ATOM_CONSTRUCT);
                    match trap {
                        Err(e) => Err(e),
                        Ok(trap) if trap.is_nullish() => {
                            self.invoke_obj(t, this_val, args, new_target, true)
                        }
                        Ok(trap) => {
                            let arr = self.new_array(args.to_vec());
                            match self.call_val(trap, val_obj(h), &[val_obj(t), val_obj(arr), new_target]) {
                                Ok(r) if !r.is_obj() => {
                                    Err(self.err_type("'construct' on proxy: trap returned non-object"))
                                }
                                other => other,
                            }
                        }
                    }
                } else {
                    let trap = self.get_prop_atom(val_obj(h), ATOM_APPLY);
                    match trap {
                        Err(e) => Err(e),
                        Ok(trap) if trap.is_nullish() => {
                            self.invoke_obj(t, this_val, args, VAL_UNDEFINED, false)
                        }
                        Ok(trap) => {
                            let arr = self.new_array(args.to_vec());
                            self.call_val(trap, val_obj(h), &[val_obj(t), this_val, val_obj(arr)])
                        }
                    }
                };
                self.native_inhibit -= 1;
                res
            }
            Dispatch::Bound(target, bound_this, bound_args) => {
                let mut combined = Vec::with_capacity(bound_args.len() + args.len());
                combined.extend_from_slice(&bound_args);
                combined.extend_from_slice(args);
                if is_construct {
                    let nt = if new_target.as_obj() == Some(oid) {
                        val_obj(target)
                    } else {
                        new_target
                    };
                    self.invoke_obj(target, VAL_UNDEFINED, &combined, nt, true)
                } else {
                    self.invoke_obj(target, bound_this, &combined, VAL_UNDEFINED, false)
                }
            }
            Dispatch::Native(func, is_ctor) => {
                if is_construct && !is_ctor {
                    return Err(self.err_type("Function is not a constructor"));
                }
                self.native_depth += 1;
                self.native_inhibit += 1;
                let res = func(self, this_val, args, new_target);
                self.native_inhibit -= 1;
                self.native_depth -= 1;
                res
            }
            Dispatch::Host(callback) => {
                self.native_depth += 1;
                self.host_inhibit += 1;
                let fn_obj = val_obj(oid);
                let this_o = if this_val.is_nullish() { val_obj(self.global) } else { this_val };
                let root_mark = self.gc_roots.len();
                self.gc_roots.push(fn_obj);
                self.gc_roots.push(this_o);
                self.gc_roots.extend_from_slice(args);
                let ctx = self as *mut Vm as super::Ctx;
                let mut exc: Val = VAL_NO_EXC;
                let res = unsafe { callback(ctx, fn_obj, this_o, args.len(), args.as_ptr(), &mut exc) };
                self.gc_roots.truncate(root_mark);
                self.host_inhibit -= 1;
                self.native_depth -= 1;
                if exc != VAL_NO_EXC {
                    Err(exc)
                } else if is_construct && !res.is_obj() {
                    let proto = self
                        .get_prop_atom(fn_obj, ATOM_PROTOTYPE)
                        .ok()
                        .and_then(|v| v.as_obj())
                        .unwrap_or(self.intrinsics.object_proto);
                    Ok(val_obj(self.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary))))
                } else {
                    Ok(res)
                }
            }
            Dispatch::Closure(cl) => {
                if matches!(
                    cl,
                    BuiltinClosure::AsyncStep { .. } | BuiltinClosure::AsyncGenAwait { .. }
                ) {
                    self.native_depth += 1;
                    let res = crate::js::builtins_ext::run_builtin_closure(self, cl, this_val, args);
                    self.native_depth -= 1;
                    return res;
                }
                self.native_depth += 1;
                self.native_inhibit += 1;
                let res = crate::js::builtins_ext::run_builtin_closure(self, cl, this_val, args);
                self.native_inhibit -= 1;
                self.native_depth -= 1;
                res
            }
            Dispatch::Bytecode {
                chunk,
                env,
                home_object,
                captured_this,
                captured_new_target,
                is_constructor,
            } => {
                if is_construct && !is_constructor {
                    return Err(self.err_type("Function is not a constructor"));
                }
                if !is_construct && chunk.is_class_ctor() {
                    return Err(self.err_type("Class constructor cannot be invoked without 'new'"));
                }
                let constructed_this = if is_construct {
                    if chunk.is_derived_ctor() {
                        VAL_TDZ
                    } else {
                        self.native_inhibit += 1;
                        let proto_res = self.get_prop_atom(new_target, ATOM_PROTOTYPE);
                        self.native_inhibit -= 1;
                        let proto = proto_res?
                            .as_obj()
                            .unwrap_or(self.intrinsics.object_proto);
                        val_obj(self.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary)))
                    }
                } else if let Some(ct) = captured_this {
                    ct
                } else if chunk.strict() {
                    this_val
                } else if this_val.is_nullish() {
                    val_obj(self.global)
                } else if this_val.is_obj() {
                    this_val
                } else {
                    val_obj(self.to_object(this_val)?)
                };

                let effective_nt = if is_construct {
                    new_target
                } else if chunk.is_arrow() {
                    captured_new_target
                } else {
                    VAL_UNDEFINED
                };

                let root_env = if chunk.root_env_size > 0 {
                    Some(self.alloc_env(
                        env,
                        EnvKind::Declarative(vec![VAL_TDZ; chunk.root_env_size as usize]),
                    ))
                } else {
                    env
                };

                let total_locals = chunk.local_count as usize;
                let pcount = chunk.param_count as usize;

                if chunk.is_generator() || chunk.is_async() {
                    let mut frame_locals = vec![VAL_UNDEFINED; total_locals];
                    let copy_n = pcount.min(total_locals).min(args.len());
                    if copy_n > 0 {
                        frame_locals[..copy_n].copy_from_slice(&args[..copy_n]);
                    }
                    if chunk.uses_arguments() && pcount < total_locals {
                        let arg_obj = self.make_arguments_obj(args, oid, chunk.strict());
                        frame_locals[pcount] = val_obj(arg_obj);
                    }

                    if chunk.is_generator() && chunk.is_async() {
                        let sf = SuspendedFrame {
                            func_obj: oid,
                            chunk,
                            ip: 0,
                            locals: frame_locals,
                            expr_stack: Vec::new(),
                            env: root_env,
                            env_stack: Vec::new(),
                            tries: Vec::new(),
                            this_val: constructed_this,
                            new_target: effective_nt,
                            home_object,
                        };
                        let mut go = JsObject::new(
                            Some(self.intrinsics.async_generator_proto),
                            ObjectKind::AsyncGenerator(Box::new(AsyncGenData {
                                status: GenStatus::SuspendedStart,
                                frame: Some(sf),
                                queue: VecDeque::new(),
                            })),
                        );
                        self.native_inhibit += 1;
                        let p_res = self.get_prop_atom(val_obj(oid), ATOM_PROTOTYPE);
                        self.native_inhibit -= 1;
                        if let Ok(p) = p_res {
                            if let Some(pid) = p.as_obj() {
                                go.set_proto(Some(pid));
                            }
                        }
                        return Ok(val_obj(self.alloc_obj(go)));
                    }

                    if chunk.is_generator() {
                        let sf = SuspendedFrame {
                            func_obj: oid,
                            chunk,
                            ip: 0,
                            locals: frame_locals,
                            expr_stack: Vec::new(),
                            env: root_env,
                            env_stack: Vec::new(),
                            tries: Vec::new(),
                            this_val: constructed_this,
                            new_target: effective_nt,
                            home_object,
                        };
                        let mut go = JsObject::new(
                            Some(self.intrinsics.generator_proto),
                            ObjectKind::Generator(Box::new(GenData {
                                status: GenStatus::SuspendedStart,
                                frame: Some(sf),
                                async_promise: None,
                            })),
                        );
                        self.native_inhibit += 1;
                        let p_res = self.get_prop_atom(val_obj(oid), ATOM_PROTOTYPE);
                        self.native_inhibit -= 1;
                        if let Ok(p) = p_res {
                            if let Some(pid) = p.as_obj() {
                                go.set_proto(Some(pid));
                            }
                        }
                        return Ok(val_obj(self.alloc_obj(go)));
                    }

                    let promise = self.new_pending_promise();
                    let sf = SuspendedFrame {
                        func_obj: oid,
                        chunk,
                        ip: 0,
                        locals: frame_locals,
                        expr_stack: Vec::new(),
                        env: root_env,
                        env_stack: Vec::new(),
                        tries: Vec::new(),
                        this_val: constructed_this,
                        new_target: effective_nt,
                        home_object,
                    };
                    let gen_id = self.alloc_obj(JsObject::new(
                        None,
                        ObjectKind::Generator(Box::new(GenData {
                            status: GenStatus::SuspendedStart,
                            frame: Some(sf),
                            async_promise: Some(promise),
                        })),
                    ));
                    let root_mark = self.gc_roots.len();
                    self.gc_roots.push(val_obj(promise));
                    crate::js::builtins_ext::step_async_function(self, gen_id, ResumeKind::Next, VAL_UNDEFINED);
                    self.gc_roots.truncate(root_mark);
                    return Ok(val_obj(promise));
                }

                let arg_obj_val = if chunk.uses_arguments() && pcount < total_locals {
                    Some(val_obj(self.make_arguments_obj(args, oid, chunk.strict())))
                } else {
                    None
                };
                let local_base = self.locals.len();
                self.locals.resize(local_base + total_locals, VAL_UNDEFINED);
                let copy_n = pcount.min(total_locals).min(args.len());
                if copy_n > 0 {
                    self.locals[local_base..local_base + copy_n].copy_from_slice(&args[..copy_n]);
                }
                if let Some(av) = arg_obj_val {
                    self.locals[local_base + pcount] = av;
                }
                let stack_base = self.stack.len();
                let target_depth = self.frames.len();
                self.frames.push(CallFrame {
                    func_obj: oid,
                    chunk,
                    ip: 0,
                    stack_base,
                    local_base,
                    env: root_env,
                    env_stack: Vec::new(),
                    tries: Vec::new(),
                    this_val: constructed_this,
                    new_target: effective_nt,
                    home_object,
                    generator: None,
                    is_async_gen: false,
                });

                let res = self.run_frames(target_depth);
                match res {
                    Ok(FrameOutcome::Returned(v))
                    | Ok(FrameOutcome::Yielded(v))
                    | Ok(FrameOutcome::Awaited(v)) => Ok(v),
                    Err((e, _)) => Err(e),
                }
            }
            Dispatch::NotCallable => Err(self.err_type("Object is not a function")),
        }
    }

    pub fn make_arguments_obj(&mut self, args: &[Val], callee: ObjId, strict: bool) -> ObjId {
        let mut o = JsObject::new(Some(self.intrinsics.object_proto), ObjectKind::Arguments);
        o.set_elements(args.to_vec());
        o.upsert_own_prop(
            PropKey::Atom(ATOM_LENGTH),
            PropSlot::Data(val_num(args.len() as f64)),
            PROP_METHOD,
        );
        let values_fn = self.get_prop_key(val_obj(self.intrinsics.array_proto), PropKey::Sym(SYM_ITERATOR)).unwrap_or(VAL_UNDEFINED);
        o.upsert_own_prop(
            PropKey::Sym(SYM_ITERATOR),
            PropSlot::Data(values_fn),
            PROP_METHOD,
        );
        if !strict {
            o.upsert_own_prop(
                PropKey::Atom(ATOM_CALLEE),
                PropSlot::Data(val_obj(callee)),
                PROP_METHOD,
            );
        }
        self.alloc_obj(o)
    }

    pub fn new_pending_promise(&mut self) -> ObjId {
        self.alloc_obj(JsObject::new(
            Some(self.intrinsics.promise_proto),
            ObjectKind::Promise(Box::new(PromiseData {
                state: PromiseState::Pending,
                reactions: Vec::new(),
                handled: false,
            })),
        ))
    }

    pub fn resume_suspended_frame(
        &mut self,
        gen_obj: ObjId,
        is_async_gen: bool,
        mut sf: SuspendedFrame,
        kind: ResumeKind,
        arg: Val,
    ) -> Result<FrameOutcome, Val> {
        let local_base = self.locals.len();
        self.locals.extend_from_slice(&sf.locals);
        let stack_base = self.stack.len();
        self.stack.extend_from_slice(&sf.expr_stack);
        for t in &mut sf.tries {
            t.stack_base = stack_base;
        }
        let target_depth = self.frames.len();
        let was_start = sf.ip == 0 && sf.expr_stack.is_empty();
        self.frames.push(CallFrame {
            func_obj: sf.func_obj,
            chunk: sf.chunk,
            ip: sf.ip,
            stack_base,
            local_base,
            env: sf.env,
            env_stack: sf.env_stack,
            tries: sf.tries,
            this_val: sf.this_val,
            new_target: sf.new_target,
            home_object: sf.home_object,
            generator: Some(gen_obj),
            is_async_gen,
        });

        match kind {
            ResumeKind::Next => {
                if !was_start {
                    self.stack.push(arg);
                }
            }
            ResumeKind::Throw => {
                if !self.unwind_exception(arg, target_depth) {
                    return Err(arg);
                }
            }
            ResumeKind::Return => {
                let f = self.frames.pop().unwrap();
                self.stack.truncate(f.stack_base);
                self.locals.truncate(f.local_base);
                return Ok(FrameOutcome::Returned(arg));
            }
        }

        self.run_frames(target_depth).map_err(|(e, _)| e)
    }

    fn save_suspended_top(&mut self) -> SuspendedFrame {
        let f = self.frames.pop().unwrap();
        let expr_stack = self.stack.split_off(f.stack_base);
        let locals = self.locals.split_off(f.local_base);
        SuspendedFrame {
            func_obj: f.func_obj,
            chunk: f.chunk,
            ip: f.ip,
            locals,
            expr_stack,
            env: f.env,
            env_stack: f.env_stack,
            tries: f.tries,
            this_val: f.this_val,
            new_target: f.new_target,
            home_object: f.home_object,
        }
    }

    fn unwind_exception(&mut self, err: Val, target_depth: usize) -> bool {
        while self.frames.len() > target_depth {
            let f = self.frames.last_mut().unwrap();
            while let Some(active) = f.tries.pop() {
                if let Some(catch_ip) = active.entry.catch_ip {
                    let sdepth = active.stack_base + active.entry.stack_depth as usize;
                    let edepth = active.entry.env_depth as usize;
                    while f.env_stack.len() > edepth {
                        f.env = f.env_stack.pop().unwrap();
                    }
                    f.ip = catch_ip as usize;
                    self.stack.truncate(sdepth);
                    self.stack.push(err);
                    return true;
                }
            }
            let popped = self.frames.pop().unwrap();
            self.stack.truncate(popped.stack_base);
            self.locals.truncate(popped.local_base);
        }
        false
    }

    pub fn run_frames(&mut self, target_depth: usize) -> Result<FrameOutcome, (Val, Val)> {
        let mut step_counter: u32 = 0;
        loop {
            step_counter = step_counter.wrapping_add(1);
            if (step_counter & 0x3fff) == 0 {
                if let Err(e) = self.check_interrupt() {
                    let last_this = self.frames.get(target_depth).map_or(VAL_UNDEFINED, |f| f.this_val);
                    while self.frames.len() > target_depth {
                        let popped = self.frames.pop().unwrap();
                        self.stack.truncate(popped.stack_base);
                        self.locals.truncate(popped.local_base);
                    }
                    return Err((e, last_this));
                }
            }
            if (self.alloc_bytes_since_gc >= GC_ALLOC_BYTES_THRESHOLD
                || ((step_counter & 0xff) == 0 && self.allocs_since_gc > self.gc_threshold))
                && self.should_gc()
            {
                self.gc_collect();
            }

            let fidx = self.frames.len() - 1;
            let ip = self.frames[fidx].ip;
            let op = self.frames[fidx].chunk.code[ip].decode();
            self.frames[fidx].ip = ip + 1;

            match op {
                DecodedOp::Return => {
                    let ret = if self.stack.len() > self.frames[fidx].stack_base {
                        self.stack.pop().unwrap()
                    } else {
                        VAL_UNDEFINED
                    };
                    let popped = self.frames.pop().unwrap();
                    self.stack.truncate(popped.stack_base);
                    self.locals.truncate(popped.local_base);
                    let is_ctor_frame = !popped.chunk.is_arrow() && !popped.new_target.is_undef();
                    let final_ret = if is_ctor_frame {
                        if ret.is_obj() {
                            ret
                        } else if popped.chunk.is_derived_ctor() && !ret.is_undef() {
                            let err = self.err_type("Derived constructors may only return object or undefined");
                            if !self.unwind_exception(err, target_depth) {
                                return Err((err, popped.this_val));
                            }
                            continue;
                        } else if popped.this_val.is_tdz() {
                            let err = self.err_ref("Must call super constructor in derived class before returning from derived constructor");
                            if !self.unwind_exception(err, target_depth) {
                                return Err((err, popped.this_val));
                            }
                            continue;
                        } else {
                            popped.this_val
                        }
                    } else {
                        ret
                    };
                    if self.frames.len() == target_depth {
                        return Ok(FrameOutcome::Returned(final_ret));
                    }
                    self.stack.push(final_ret);
                    continue;
                }
                DecodedOp::Yield if self.frames[fidx].generator.is_some() && self.frames.len() == target_depth + 1 => {
                    let val = if self.stack.len() > self.frames[fidx].stack_base {
                        self.stack.pop().unwrap()
                    } else {
                        VAL_UNDEFINED
                    };
                    let gen_id = self.frames[fidx].generator.unwrap();
                    let is_ag = self.frames[fidx].is_async_gen;
                    let sf = self.save_suspended_top();
                    if is_ag {
                        if let ObjectKind::AsyncGenerator(ag) = &mut self.obj_mut(gen_id).kind {
                            ag.status = GenStatus::SuspendedYield;
                            ag.frame = Some(sf);
                        }
                    } else if let ObjectKind::Generator(g) = &mut self.obj_mut(gen_id).kind {
                        g.status = GenStatus::SuspendedYield;
                        g.frame = Some(sf);
                    }
                    return Ok(FrameOutcome::Yielded(val));
                }
                DecodedOp::Await if self.frames[fidx].generator.is_some() && self.frames.len() == target_depth + 1 => {
                    let val = if self.stack.len() > self.frames[fidx].stack_base {
                        self.stack.pop().unwrap()
                    } else {
                        VAL_UNDEFINED
                    };
                    let gen_id = self.frames[fidx].generator.unwrap();
                    let is_ag = self.frames[fidx].is_async_gen;
                    let sf = self.save_suspended_top();
                    if is_ag {
                        if let ObjectKind::AsyncGenerator(ag) = &mut self.obj_mut(gen_id).kind {
                            ag.status = GenStatus::Awaiting;
                            ag.frame = Some(sf);
                        }
                    } else if let ObjectKind::Generator(g) = &mut self.obj_mut(gen_id).kind {
                        g.status = GenStatus::Awaiting;
                        g.frame = Some(sf);
                    }
                    return Ok(FrameOutcome::Awaited(val));
                }
                _ => {}
            }

            let step_err: Result<(), Val> = (|| {
                match op {
                    DecodedOp::ConstUndef => self.stack.push(VAL_UNDEFINED),
                    DecodedOp::ConstNull => self.stack.push(VAL_NULL),
                    DecodedOp::ConstTrue => self.stack.push(VAL_TRUE),
                    DecodedOp::ConstFalse => self.stack.push(VAL_FALSE),
                    DecodedOp::ConstEmpty => self.stack.push(VAL_EMPTY),
                    DecodedOp::ConstTdz => self.stack.push(VAL_TDZ),
                    DecodedOp::ConstNum(i) => {
                        let n = self.frames[fidx].chunk.nums()[i as usize];
                        self.stack.push(val_num(n));
                    }
                    DecodedOp::ConstInt(i) => self.stack.push(val_num(i as f64)),
                    DecodedOp::ConstStr(i) => {
                        let v = if self.frames[fidx].chunk.strs[i as usize].is_empty() {
                            val_str(STR_EMPTY)
                        } else {
                            let s = self.frames[fidx].chunk.strs[i as usize].clone();
                            if let Some(arc) = self.const_str_cache.get(&s).cloned() {
                                self.alloc_str_arc(arc)
                            } else if let Some(b) = s.as_latin1() {
                                if let Some(a) = self.atoms.lookup_latin1(b) {
                                    let arc = self.atoms.get_arc(a);
                                    if self.const_str_cache.len() < 8_192 {
                                        self.const_str_cache.insert(s, arc.clone());
                                    }
                                    self.alloc_str_arc(arc)
                                } else if b.len() <= 9
                                    && let Some(imm) = IMMORTAL_STRINGS
                                        .iter()
                                        .enumerate()
                                        .skip(1)
                                        .find(|&(_, im)| im.as_bytes() == b)
                                        .map(|(idx, _)| val_str(idx as StrId))
                                {
                                    imm
                                } else {
                                    let u: Vec<u16> = b.iter().map(|&x| x as u16).collect();
                                    let arc: Arc<[u16]> = Arc::from(u);
                                    if self.const_str_cache.len() < 8_192 {
                                        self.const_str_cache.insert(s, arc.clone());
                                    }
                                    self.alloc_str_arc(arc)
                                }
                            } else {
                                let u = s.as_utf16().unwrap();
                                let arc = if let Some(a) = self.atoms.lookup_utf16(u) {
                                    self.atoms.get_arc(a)
                                } else {
                                    Arc::from(u)
                                };
                                if self.const_str_cache.len() < 8_192 {
                                    self.const_str_cache.insert(s, arc.clone());
                                }
                                self.alloc_str_arc(arc)
                            }
                        };
                        self.stack.push(v);
                    }
                    DecodedOp::ConstBigInt(i) => {
                        let arc = self.frames[fidx]
                            .chunk
                            .extras
                            .as_ref()
                            .unwrap()
                            .bigints[i as usize]
                            .clone();
                        let v = self.alloc_bigint_arc(arc);
                        self.stack.push(v);
                    }
                    DecodedOp::ConstRegex(i) => {
                        let rc = self.frames[fidx]
                            .chunk
                            .extras
                            .as_ref()
                            .unwrap()
                            .regexes[i as usize]
                            .clone();
                        let v = crate::js::builtins_ext::create_regexp_obj(self, &rc.pattern, &rc.flags)?;
                        self.stack.push(v);
                    }
                    DecodedOp::Pop => {
                        self.stack.pop();
                    }
                    DecodedOp::Dup => {
                        let v = *self.stack.last().unwrap();
                        self.stack.push(v);
                    }
                    DecodedOp::Dup2 => {
                        let len = self.stack.len();
                        let a = self.stack[len - 2];
                        let b = self.stack[len - 1];
                        self.stack.push(a);
                        self.stack.push(b);
                    }
                    DecodedOp::Swap => {
                        let len = self.stack.len();
                        self.stack.swap(len - 2, len - 1);
                    }
                    DecodedOp::Rot3 => {
                        let len = self.stack.len();
                        let top = self.stack[len - 1];
                        self.stack[len - 1] = self.stack[len - 2];
                        self.stack[len - 2] = self.stack[len - 3];
                        self.stack[len - 3] = top;
                    }
                    DecodedOp::GetLocal(slot) => {
                        let base = self.frames[fidx].local_base;
                        let v = self.locals[base + slot as usize];
                        if v.is_tdz() {
                            return Err(self.err_ref("Cannot access lexical declaration before initialization"));
                        }
                        self.stack.push(v);
                    }
                    DecodedOp::SetLocal(slot) => {
                        let base = self.frames[fidx].local_base;
                        if self.locals[base + slot as usize].is_tdz() {
                            return Err(self.err_ref("Cannot access lexical declaration before initialization"));
                        }
                        let v = *self.stack.last().unwrap();
                        self.locals[base + slot as usize] = v;
                    }
                    DecodedOp::InitLocal(slot) => {
                        let base = self.frames[fidx].local_base;
                        let v = self.stack.pop().unwrap();
                        self.locals[base + slot as usize] = v;
                    }
                    DecodedOp::GetEnv(hops, slot) => {
                        let eid = self.walk_decl_env(self.frames[fidx].env, hops);
                        let v = match &self.envs.get(eid as usize).unwrap().kind {
                            EnvKind::Declarative(slots) => slots[slot as usize],
                            EnvKind::With(_) => VAL_UNDEFINED,
                        };
                        if v.is_tdz() {
                            return Err(self.err_ref("Cannot access lexical declaration before initialization"));
                        }
                        self.stack.push(v);
                    }
                    DecodedOp::SetEnv(hops, slot) => {
                        let eid = self.walk_decl_env(self.frames[fidx].env, hops);
                        let v = *self.stack.last().unwrap();
                        match &mut self.envs.get_mut(eid as usize).unwrap().kind {
                            EnvKind::Declarative(slots) => {
                                if slots[slot as usize].is_tdz() {
                                    return Err(self.err_ref("Cannot access lexical declaration before initialization"));
                                }
                                slots[slot as usize] = v;
                            }
                            EnvKind::With(_) => {}
                        }
                    }
                    DecodedOp::InitEnv(hops, slot) => {
                        let eid = self.walk_decl_env(self.frames[fidx].env, hops);
                        let v = self.stack.pop().unwrap();
                        if let EnvKind::Declarative(slots) = &mut self.envs.get_mut(eid as usize).unwrap().kind {
                            slots[slot as usize] = v;
                        }
                    }
                    DecodedOp::PushEnv(size) => {
                        let cur = self.frames[fidx].env;
                        self.frames[fidx].env_stack.push(cur);
                        let next = self.alloc_env(cur, EnvKind::Declarative(vec![VAL_TDZ; size as usize]));
                        self.frames[fidx].env = Some(next);
                    }
                    DecodedOp::PopEnv => {
                        if let Some(prev) = self.frames[fidx].env_stack.pop() {
                            self.frames[fidx].env = prev;
                        } else if let Some(cur) = self.frames[fidx].env {
                            self.frames[fidx].env = self.envs.get(cur as usize).unwrap().parent;
                        }
                    }
                    DecodedOp::CloneEnv(size) => {
                        if let Some(cur) = self.frames[fidx].env {
                            let (parent, cloned) = {
                                let cur_env = self.envs.get(cur as usize).unwrap();
                                match &cur_env.kind {
                                    EnvKind::Declarative(s) => {
                                        let mut v = vec![VAL_TDZ; size as usize];
                                        let n = v.len().min(s.len());
                                        v[..n].copy_from_slice(&s[..n]);
                                        (cur_env.parent, v)
                                    }
                                    EnvKind::With(_) => (Some(cur), vec![VAL_TDZ; size as usize]),
                                }
                            };
                            let next = self.alloc_env(parent, EnvKind::Declarative(cloned));
                            self.frames[fidx].env = Some(next);
                        }
                    }
                    DecodedOp::PushWithEnv => {
                        let v = self.stack.pop().unwrap();
                        let oid = self.to_object(v)?;
                        let cur = self.frames[fidx].env;
                        self.frames[fidx].env_stack.push(cur);
                        let next = self.alloc_env(cur, EnvKind::With(oid));
                        self.frames[fidx].env = Some(next);
                    }
                    DecodedOp::GetGlobal(atom) => {
                        let fast = if !matches!(self.obj(self.global).kind, ObjectKind::Proxy(_))
                            && parse_array_index_utf16(self.atoms.get(atom)).is_none()
                        {
                            self.obj(self.global)
                                .find_own_prop(PropKey::Atom(atom))
                                .and_then(|pidx| match self.obj(self.global).props[pidx].slot() {
                                    PropSlot::Data(v) => Some(v),
                                    _ => None,
                                })
                        } else {
                            None
                        };
                        if let Some(v) = fast {
                            self.stack.push(v);
                        } else {
                            let g = val_obj(self.global);
                            if !self.has_atom_on_obj(self.global, atom)? {
                                let name = self.atoms.to_utf8(atom);
                                return Err(self.err_ref(&format!("{name} is not defined")));
                            }
                            let v = self.get_prop_atom(g, atom)?;
                            self.stack.push(v);
                        }
                    }
                    DecodedOp::GetGlobalTypeof(atom) => {
                        let fast = if !matches!(self.obj(self.global).kind, ObjectKind::Proxy(_))
                            && parse_array_index_utf16(self.atoms.get(atom)).is_none()
                        {
                            self.obj(self.global)
                                .find_own_prop(PropKey::Atom(atom))
                                .and_then(|pidx| match self.obj(self.global).props[pidx].slot() {
                                    PropSlot::Data(v) => Some(v),
                                    _ => None,
                                })
                        } else {
                            None
                        };
                        if let Some(v) = fast {
                            self.stack.push(v);
                        } else {
                            let g = val_obj(self.global);
                            if !self.has_atom_on_obj(self.global, atom)? {
                                self.stack.push(VAL_UNDEFINED);
                            } else {
                                let v = self.get_prop_atom(g, atom)?;
                                self.stack.push(v);
                            }
                        }
                    }
                    DecodedOp::SetGlobal(atom, strict) => {
                        let v = *self.stack.last().unwrap();
                        if strict && !self.has_atom_on_obj(self.global, atom)? {
                            let name = self.atoms.to_utf8(atom);
                            return Err(self.err_ref(&format!("{name} is not defined")));
                        }
                        let g = val_obj(self.global);
                        self.set_prop_atom(g, atom, v, strict)?;
                    }
                    DecodedOp::DeleteGlobal(atom) => {
                        let ks = self.alloc_str_arc(self.atoms.get_arc(atom));
                        let ok = self.delete_property(val_obj(self.global), ks, false)?;
                        self.stack.push(val_bool(ok));
                    }
                    DecodedOp::GetWithOrGlobal(atom) => {
                        if let Some(w_oid) = self.find_with_binding(self.frames[fidx].env, atom)? {
                            let v = self.get_prop_atom(val_obj(w_oid), atom)?;
                            self.stack.push(v);
                        } else {
                            if !self.has_atom_on_obj(self.global, atom)? {
                                let name = self.atoms.to_utf8(atom);
                                return Err(self.err_ref(&format!("{name} is not defined")));
                            }
                            let v = self.get_prop_atom(val_obj(self.global), atom)?;
                            self.stack.push(v);
                        }
                    }
                    DecodedOp::GetWithOrGlobalTypeof(atom) => {
                        if let Some(w_oid) = self.find_with_binding(self.frames[fidx].env, atom)? {
                            let v = self.get_prop_atom(val_obj(w_oid), atom)?;
                            self.stack.push(v);
                        } else if !self.has_atom_on_obj(self.global, atom)? {
                            self.stack.push(VAL_UNDEFINED);
                        } else {
                            let v = self.get_prop_atom(val_obj(self.global), atom)?;
                            self.stack.push(v);
                        }
                    }
                    DecodedOp::SetWithOrGlobal(atom, strict) => {
                        let v = *self.stack.last().unwrap();
                        if let Some(w_oid) = self.find_with_binding(self.frames[fidx].env, atom)? {
                            self.set_prop_atom(val_obj(w_oid), atom, v, strict)?;
                        } else {
                            if strict && !self.has_atom_on_obj(self.global, atom)? {
                                let name = self.atoms.to_utf8(atom);
                                return Err(self.err_ref(&format!("{name} is not defined")));
                            }
                            self.set_prop_atom(val_obj(self.global), atom, v, strict)?;
                        }
                    }
                    DecodedOp::DeleteWithOrGlobal(atom) => {
                        let ks = self.alloc_str_arc(self.atoms.get_arc(atom));
                        if let Some(w_oid) = self.find_with_binding(self.frames[fidx].env, atom)? {
                            let ok = self.delete_property(val_obj(w_oid), ks, false)?;
                            self.stack.push(val_bool(ok));
                        } else {
                            let ok = self.delete_property(val_obj(self.global), ks, false)?;
                            self.stack.push(val_bool(ok));
                        }
                    }
                    DecodedOp::This => {
                        let t = self.frames[fidx].this_val;
                        if t.is_tdz() {
                            return Err(self.err_ref("Must call super constructor in derived class before accessing 'this'"));
                        }
                        self.stack.push(t);
                    }
                    DecodedOp::SetThis => {
                        let v = *self.stack.last().unwrap();
                        self.frames[fidx].this_val = v;
                    }
                    DecodedOp::NewTarget => {
                        self.stack.push(self.frames[fidx].new_target);
                    }
                    DecodedOp::SuperConstructor => {
                        let fn_oid = self.frames[fidx].func_obj;
                        let sup = self.get_prototype_of(fn_oid)?.map_or(VAL_NULL, val_obj);
                        self.stack.push(sup);
                    }
                    DecodedOp::SuperBase => {
                        let base = match self.frames[fidx].home_object {
                            Some(ho) => self.get_prototype_of(ho)?.map_or(VAL_NULL, val_obj),
                            None => VAL_NULL,
                        };
                        self.stack.push(base);
                    }
                    DecodedOp::NewObject => {
                        let o = self.new_ordinary();
                        self.stack.push(val_obj(o));
                    }
                    DecodedOp::NewArray(cap) => {
                        let mut o = JsObject::new(
                            Some(self.intrinsics.array_proto),
                            ObjectKind::Array { len: 0 },
                        );
                        if cap > 0 {
                            o.elements_mut().reserve(cap as usize);
                        }
                        let id = self.alloc_obj(o);
                        self.stack.push(val_obj(id));
                    }
                    DecodedOp::ArrayPush => {
                        let val = self.stack.pop().unwrap();
                        let arr = *self.stack.last().unwrap();
                        if let Some(oid) = arr.as_obj() {
                            let o = self.obj_mut(oid);
                            let elems = o.elements_mut();
                            elems.push(val);
                            let n = elems.len() as u32;
                            if let ObjectKind::Array { len } = &mut o.kind {
                                *len = n;
                            }
                        }
                    }
                    DecodedOp::ArraySpread => {
                        let iterable = self.stack.pop().unwrap();
                        let arr_id = self.stack.last().unwrap().as_obj().unwrap();
                        let items = self.iterate_to_vec(iterable)?;
                        let o = self.obj_mut(arr_id);
                        let elems = o.elements_mut();
                        elems.extend_from_slice(&items);
                        let n = elems.len() as u32;
                        if let ObjectKind::Array { len } = &mut o.kind {
                            *len = n;
                        }
                    }
                    DecodedOp::ObjectSpread => {
                        let src = self.stack.pop().unwrap();
                        let dst_id = self.stack.last().unwrap().as_obj().unwrap();
                        if !src.is_nullish() {
                            let src_oid = self.to_object(src)?;
                            let keys = self.own_property_keys(src_oid)?;
                            for k in keys {
                                if self.is_own_enumerable(src_oid, k)? {
                                    let v = self.get_elem(val_obj(src_oid), k)?;
                                    self.define_own_key_data(dst_id, k, v, PROP_DEFAULT)?;
                                }
                            }
                        }
                    }
                    DecodedOp::InitProp(atom) => {
                        let val = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        if !matches!(self.obj(obj_id).kind, ObjectKind::Proxy(_))
                            && self.obj(obj_id).extensible
                            && parse_array_index_utf16(self.atoms.get(atom)).is_none()
                            && self.obj(obj_id).find_own_prop(PropKey::Atom(atom)).is_none()
                        {
                            self.obj_mut(obj_id).upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val), PROP_DEFAULT);
                        } else {
                            let kv = self.alloc_str_arc(self.atoms.get_arc(atom));
                            self.define_own_key_data(obj_id, kv, val, PROP_DEFAULT)?;
                        }
                    }
                    DecodedOp::InitPropComputed => {
                        let val = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        self.define_own_key_data(obj_id, key, val, PROP_DEFAULT)?;
                    }
                    DecodedOp::SetProto => {
                        let pval = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        if pval.is_null() {
                            self.set_prototype_of(obj_id, None)?;
                        } else if let Some(pid) = pval.as_obj() {
                            self.set_prototype_of(obj_id, Some(pid))?;
                        }
                    }
                    DecodedOp::DefineMethod(atom, enumerable) => {
                        let fn_val = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        if let Some(fid) = fn_val.as_obj() {
                            if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(fid).kind {
                                bf.home_object = obj_id;
                            }
                        }
                        let flags = if enumerable { PROP_DEFAULT } else { PROP_METHOD };
                        let kv = self.alloc_str_arc(self.atoms.get_arc(atom));
                        self.define_own_key_data(obj_id, kv, fn_val, flags)?;
                    }
                    DecodedOp::DefineMethodComputed(enumerable) => {
                        let fn_val = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        if let Some(fid) = fn_val.as_obj() {
                            if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(fid).kind {
                                bf.home_object = obj_id;
                            }
                        }
                        let flags = if enumerable { PROP_DEFAULT } else { PROP_METHOD };
                        self.define_own_key_data(obj_id, key, fn_val, flags)?;
                    }
                    DecodedOp::DefineGetter(atom, enumerable) => {
                        let fn_val = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        self.define_accessor_helper(obj_id, PropKey::Atom(atom), fn_val.as_obj(), true, enumerable);
                    }
                    DecodedOp::DefineSetter(atom, enumerable) => {
                        let fn_val = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        self.define_accessor_helper(obj_id, PropKey::Atom(atom), fn_val.as_obj(), false, enumerable);
                    }
                    DecodedOp::DefineGetterComputed(enumerable) => {
                        let fn_val = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        let pk = self.to_prop_key(key)?;
                        self.define_accessor_helper(obj_id, pk, fn_val.as_obj(), true, enumerable);
                    }
                    DecodedOp::DefineSetterComputed(enumerable) => {
                        let fn_val = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let obj_id = self.stack.last().unwrap().as_obj().unwrap();
                        let pk = self.to_prop_key(key)?;
                        self.define_accessor_helper(obj_id, pk, fn_val.as_obj(), false, enumerable);
                    }
                    DecodedOp::GetProp(atom) => {
                        let target = self.stack.pop().unwrap();
                        let v = self.get_prop_atom_fast(target, atom)?;
                        self.stack.push(v);
                    }
                    DecodedOp::SetProp(atom, strict) => {
                        let val = self.stack.pop().unwrap();
                        let target = self.stack.pop().unwrap();
                        self.set_prop_atom(target, atom, val, strict)?;
                        self.stack.push(val);
                    }
                    DecodedOp::GetElem => {
                        let key = self.stack.pop().unwrap();
                        let target = self.stack.pop().unwrap();
                        let v = self.get_elem(target, key)?;
                        self.stack.push(v);
                    }
                    DecodedOp::SetElem(strict) => {
                        let val = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let target = self.stack.pop().unwrap();
                        self.set_elem(target, key, val, strict)?;
                        self.stack.push(val);
                    }
                    DecodedOp::GetSuperProp(atom) => {
                        let this_v = self.stack.pop().unwrap();
                        let base = self.super_base_of_frame(fidx)?;
                        let v = self.get_prop_key_with_receiver(base, PropKey::Atom(atom), this_v)?;
                        self.stack.push(v);
                    }
                    DecodedOp::SetSuperProp(atom, strict) => {
                        let val = self.stack.pop().unwrap();
                        let this_v = self.stack.pop().unwrap();
                        let base = self.super_base_of_frame(fidx)?;
                        self.set_prop_key_with_receiver(base, PropKey::Atom(atom), val, this_v, strict)?;
                        self.stack.push(val);
                    }
                    DecodedOp::GetSuperElem => {
                        let key = self.stack.pop().unwrap();
                        let this_v = self.stack.pop().unwrap();
                        let base = self.super_base_of_frame(fidx)?;
                        let v = match self.to_prop_key_or_index(key)? {
                            Ok(idx) => self.get_index_with_receiver(base, idx, this_v)?,
                            Err(pk) => self.get_prop_key_with_receiver(base, pk, this_v)?,
                        };
                        self.stack.push(v);
                    }
                    DecodedOp::SetSuperElem(strict) => {
                        let val = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let this_v = self.stack.pop().unwrap();
                        let base = self.super_base_of_frame(fidx)?;
                        match self.to_prop_key_or_index(key)? {
                            Ok(idx) => { self.set_index_with_receiver(base, idx, val, this_v, strict)?; }
                            Err(pk) => { self.set_prop_key_with_receiver(base, pk, val, this_v, strict)?; }
                        }
                        self.stack.push(val);
                    }
                    DecodedOp::DeleteProp(atom, strict) => {
                        let target = self.stack.pop().unwrap();
                        let kv = self.alloc_str_arc(self.atoms.get_arc(atom));
                        let ok = self.delete_property(target, kv, strict)?;
                        self.stack.push(val_bool(ok));
                    }
                    DecodedOp::DeleteElem(strict) => {
                        let key = self.stack.pop().unwrap();
                        let target = self.stack.pop().unwrap();
                        let ok = self.delete_property(target, key, strict)?;
                        self.stack.push(val_bool(ok));
                    }
                    DecodedOp::GetPrivate(pid) => {
                        let target = self.stack.pop().unwrap();
                        let oid = self.to_object(target)?;
                        let slot = self.obj(oid).privates().iter().find(|(id, _)| *id == pid).map(|(_, s)| *s);
                        match slot {
                            Some(PrivateSlot::Field(v)) => self.stack.push(v),
                            Some(PrivateSlot::Method(m)) => self.stack.push(val_obj(m)),
                            Some(PrivateSlot::Accessor { get: Some(g), .. }) => {
                                let v = self.call_val(val_obj(g), target, &[])?;
                                self.stack.push(v);
                            }
                            Some(PrivateSlot::Accessor { get: None, .. }) => {
                                return Err(self.err_type("Private field was defined without a getter"));
                            }
                            None => return Err(self.err_type("Cannot read private member from an object whose class did not declare it")),
                        }
                    }
                    DecodedOp::SetPrivate(pid) => {
                        let val = self.stack.pop().unwrap();
                        let target = self.stack.pop().unwrap();
                        let oid = self.to_object(target)?;
                        let idx = self.obj(oid).privates().iter().position(|(id, _)| *id == pid);
                        match idx {
                            Some(i) => match self.obj(oid).privates()[i].1 {
                                PrivateSlot::Field(_) => {
                                    self.obj_mut(oid).privates_mut()[i].1 = PrivateSlot::Field(val);
                                    self.stack.push(val);
                                }
                                PrivateSlot::Method(_) => return Err(self.err_type("Private method is not writable")),
                                PrivateSlot::Accessor { set: Some(s), .. } => {
                                    self.call_val(val_obj(s), target, &[val])?;
                                    self.stack.push(val);
                                }
                                PrivateSlot::Accessor { set: None, .. } => {
                                    return Err(self.err_type("Private field was defined without a setter"));
                                }
                            },
                            None => return Err(self.err_type("Cannot write private member to an object whose class did not declare it")),
                        }
                    }
                    DecodedOp::DefinePrivateField(pid) => {
                        let val = self.stack.pop().unwrap();
                        let target = *self.stack.last().unwrap();
                        let oid = self.to_object(target)?;
                        let privs = self.obj_mut(oid).privates_mut();
                        if let Some(p) = privs.iter_mut().find(|(id, _)| *id == pid) {
                            p.1 = PrivateSlot::Field(val);
                        } else {
                            privs.push((pid, PrivateSlot::Field(val)));
                        }
                    }
                    DecodedOp::DefinePrivateMethod(pid) => {
                        let fn_val = self.stack.pop().unwrap();
                        let target = *self.stack.last().unwrap();
                        let oid = self.to_object(target)?;
                        if let Some(fid) = fn_val.as_obj() {
                            let privs = self.obj_mut(oid).privates_mut();
                            if !privs.iter().any(|(id, _)| *id == pid) {
                                privs.push((pid, PrivateSlot::Method(fid)));
                            }
                        }
                    }
                    DecodedOp::DefinePrivateAccessor(pid, is_setter) => {
                        let fn_val = self.stack.pop().unwrap();
                        let target = *self.stack.last().unwrap();
                        let oid = self.to_object(target)?;
                        let fid = fn_val.as_obj();
                        let privs = self.obj_mut(oid).privates_mut();
                        if let Some(p) = privs.iter_mut().find(|(id, _)| *id == pid) {
                            if let PrivateSlot::Accessor { get, set } = &mut p.1 {
                                if is_setter { *set = fid; } else { *get = fid; }
                            }
                        } else {
                            let slot = if is_setter {
                                PrivateSlot::Accessor { get: None, set: fid }
                            } else {
                                PrivateSlot::Accessor { get: fid, set: None }
                            };
                            privs.push((pid, slot));
                        }
                    }
                    DecodedOp::HasPrivate(pid) => {
                        let target = self.stack.pop().unwrap();
                        let Some(oid) = target.as_obj() else {
                            return Err(self.err_type("Cannot use 'in' operator to search for private field in non-object"));
                        };
                        let has = self.obj(oid).privates().iter().any(|(id, _)| *id == pid);
                        self.stack.push(val_bool(has));
                    }
                    DecodedOp::Closure(fn_idx) => {
                        let sub = self.frames[fidx].chunk.funcs[fn_idx as usize].clone();
                        let env = if sub.captures_env() { self.frames[fidx].env } else { None };
                        let is_arrow = sub.is_arrow();
                        let captured_this = if is_arrow { Some(self.frames[fidx].this_val) } else { None };
                        let captured_nt = if is_arrow { self.frames[fidx].new_target } else { VAL_UNDEFINED };
                        let home = if is_arrow { self.frames[fidx].home_object } else { None };
                        let fn_proto = if sub.is_generator() && sub.is_async() {
                            self.intrinsics.function_proto
                        } else if sub.is_generator() {
                            self.intrinsics.generator_fn_proto
                        } else {
                            self.intrinsics.function_proto
                        };
                        let is_ctor = sub.is_class_ctor() || (!is_arrow && !sub.is_async() && !sub.is_generator() && !sub.is_method());
                        let lazy_proto = if is_ctor && !sub.is_class_ctor() {
                            LAZY_PROTO_ORDINARY
                        } else if sub.is_generator() {
                            if sub.is_async() {
                                LAZY_PROTO_ASYNC_GENERATOR
                            } else {
                                LAZY_PROTO_GENERATOR
                            }
                        } else {
                            LAZY_PROTO_NONE
                        };
                        let o = JsObject::new(
                            Some(fn_proto),
                            ObjectKind::BytecodeFn(Box::new(BytecodeFn {
                                chunk: sub,
                                captured: BytecodeFn::pack_captured(captured_this, captured_nt),
                                env: env.unwrap_or(u32::MAX),
                                home_object: home.unwrap_or(u32::MAX),
                                is_constructor: is_ctor,
                                lazy_flags: lazy_proto | LAZY_FN_LENGTH | LAZY_FN_NAME,
                            })),
                        );
                        let fid = self.alloc_obj(o);
                        self.stack.push(val_obj(fid));
                    }
                    DecodedOp::BuildClass { has_heritage } => {
                        let ctor_val = self.stack.pop().unwrap();
                        let ctor_id = ctor_val.as_obj().unwrap();
                        let (proto_parent, ctor_parent) = if has_heritage {
                            let sup = self.stack.pop().unwrap();
                            if sup.is_null() {
                                (None, self.intrinsics.function_proto)
                            } else if !self.is_constructor(sup) {
                                return Err(self.err_type("Class extends value is not a constructor or null"));
                            } else {
                                let sup_id = sup.as_obj().unwrap();
                                let sp = self.get_prop_atom(sup, ATOM_PROTOTYPE)?;
                                let pp = if sp.is_null() {
                                    None
                                } else if let Some(sp_id) = sp.as_obj() {
                                    Some(sp_id)
                                } else {
                                    return Err(self.err_type("Class extends value does not have valid prototype property"));
                                };
                                (pp, sup_id)
                            }
                        } else {
                            (Some(self.intrinsics.object_proto), self.intrinsics.function_proto)
                        };
                        self.obj_mut(ctor_id).set_proto(Some(ctor_parent));
                        let proto_id = self.alloc_obj(JsObject::new(proto_parent, ObjectKind::Ordinary));
                        self.obj_mut(proto_id).upsert_own_prop(
                            PropKey::Atom(ATOM_CONSTRUCTOR),
                            PropSlot::Data(ctor_val),
                            PROP_METHOD,
                        );
                        self.obj_mut(ctor_id).upsert_own_prop(
                            PropKey::Atom(ATOM_PROTOTYPE),
                            PropSlot::Data(val_obj(proto_id)),
                            0,
                        );
                        if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(ctor_id).kind {
                            bf.home_object = proto_id;
                            bf.lazy_flags &= !LAZY_PROTO_MASK;
                        }
                        self.stack.push(ctor_val);
                        self.stack.push(val_obj(proto_id));
                    }
                    DecodedOp::SetHomeObject => {
                        let home = self.stack.pop().unwrap();
                        let fn_v = *self.stack.last().unwrap();
                        if let (Some(fid), Some(hid)) = (fn_v.as_obj(), home.as_obj()) {
                            if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(fid).kind {
                                bf.home_object = hid;
                            }
                        }
                    }
                    DecodedOp::SetFunctionName(atom) => {
                        let fn_v = *self.stack.last().unwrap();
                        if let Some(fid) = fn_v.as_obj() {
                            let is_blank = match &self.obj(fid).kind {
                                ObjectKind::BytecodeFn(bf) if (bf.lazy_flags & LAZY_FN_NAME) != 0 => {
                                    bf.chunk.name.is_none_or(|a| a == ATOM_EMPTY)
                                }
                                _ => {
                                    let existing = self.obj(fid).find_own_prop(PropKey::Atom(ATOM_NAME));
                                    existing.is_none_or(|i| {
                                        matches!(self.obj(fid).props[i].slot(), PropSlot::Data(v) if v.as_str() == Some(STR_EMPTY))
                                    })
                                }
                            };
                            if is_blank {
                                if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(fid).kind {
                                    bf.lazy_flags &= !LAZY_FN_NAME;
                                }
                                let nv = self.alloc_str_arc(self.atoms.get_arc(atom));
                                self.obj_mut(fid).upsert_own_prop(PropKey::Atom(ATOM_NAME), PropSlot::Data(nv), PROP_CONFIGURABLE);
                            }
                        }
                    }
                    DecodedOp::SetFunctionNameComputed => {
                        let fn_v = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        if let Some(fid) = fn_v.as_obj() {
                            let pk = self.to_prop_key(key)?;
                            let nv = match pk {
                                PropKey::Atom(a) => self.alloc_str_arc(self.atoms.get_arc(a)),
                                PropKey::Sym(s) => {
                                    let d = self.symbols.get(s as usize).and_then(|d| d.desc.as_ref()).map(|u| format!("[{}]", String::from_utf16_lossy(u))).unwrap_or_default();
                                    self.alloc_str_utf8(&d)
                                }
                            };
                            if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(fid).kind {
                                bf.lazy_flags &= !LAZY_FN_NAME;
                            }
                            self.obj_mut(fid).upsert_own_prop(PropKey::Atom(ATOM_NAME), PropSlot::Data(nv), PROP_CONFIGURABLE);
                        }
                        self.stack.push(fn_v);
                    }
                    DecodedOp::Add => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        if let (Some(na), Some(nb)) = (a.as_num(), b.as_num()) {
                            self.stack.push(val_num(na + nb));
                        } else {
                            let pa = self.to_primitive(a, None)?;
                            let pb = self.to_primitive(b, None)?;
                            if pa.is_str() || pb.is_str() {
                                let sa = self.to_utf16(pa)?;
                                let sb = self.to_utf16(pb)?;
                                let mut combined = Vec::with_capacity(sa.len() + sb.len());
                                combined.extend_from_slice(&sa);
                                combined.extend_from_slice(&sb);
                                let v = self.alloc_str_arc(Arc::from(combined));
                                self.stack.push(v);
                            } else if let (Some(ba), Some(bb)) = (pa.as_bigint(), pb.as_bigint()) {
                                let r = &*self.get_bigint(ba) + &*self.get_bigint(bb);
                                let v = self.alloc_bigint(r);
                                self.stack.push(v);
                            } else if pa.is_bigint() || pb.is_bigint() {
                                return Err(self.err_type("Cannot mix BigInt and other types, use explicit conversions"));
                            } else {
                                let na = self.to_number(pa)?;
                                let nb = self.to_number(pb)?;
                                self.stack.push(val_num(na + nb));
                            }
                        }
                    }
                    DecodedOp::Sub | DecodedOp::Mul | DecodedOp::Div | DecodedOp::Rem | DecodedOp::Pow => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        if let (Some(na), Some(nb)) = (a.as_num(), b.as_num()) {
                            let r = match op {
                                DecodedOp::Sub => na - nb,
                                DecodedOp::Mul => na * nb,
                                DecodedOp::Div => na / nb,
                                DecodedOp::Rem => na % nb,
                                DecodedOp::Pow => js_pow(na, nb),
                                _ => unreachable!(),
                            };
                            self.stack.push(val_num(r));
                        } else {
                            let na = self.to_numeric(a)?;
                            let nb = self.to_numeric(b)?;
                            if let (Some(ba), Some(bb)) = (na.as_bigint(), nb.as_bigint()) {
                                let x = self.get_bigint(ba);
                                let y = self.get_bigint(bb);
                                let r = match op {
                                    DecodedOp::Sub => &*x - &*y,
                                    DecodedOp::Mul => &*x * &*y,
                                    DecodedOp::Div => {
                                        if y.is_zero() {
                                            return Err(self.err_range("Division by zero"));
                                        }
                                        &*x / &*y
                                    }
                                    DecodedOp::Rem => {
                                        if y.is_zero() {
                                            return Err(self.err_range("Division by zero"));
                                        }
                                        &*x % &*y
                                    }
                                    DecodedOp::Pow => {
                                        if y.is_negative() {
                                            return Err(self.err_range("Exponent must be positive"));
                                        }
                                        let exp = y.to_u32().ok_or_else(|| self.err_range("BigInt exponent too large"))?;
                                        x.pow(exp)
                                    }
                                    _ => unreachable!(),
                                };
                                let v = self.alloc_bigint(r);
                                self.stack.push(v);
                            } else if na.is_bigint() || nb.is_bigint() {
                                return Err(self.err_type("Cannot mix BigInt and other types, use explicit conversions"));
                            } else {
                                let fa = na.as_num().unwrap();
                                let fb = nb.as_num().unwrap();
                                let r = match op {
                                    DecodedOp::Sub => fa - fb,
                                    DecodedOp::Mul => fa * fb,
                                    DecodedOp::Div => fa / fb,
                                    DecodedOp::Rem => fa % fb,
                                    DecodedOp::Pow => js_pow(fa, fb),
                                    _ => unreachable!(),
                                };
                                self.stack.push(val_num(r));
                            }
                        }
                    }
                    DecodedOp::Neg => {
                        let a = self.stack.pop().unwrap();
                        if let Some(n) = a.as_num() {
                            self.stack.push(val_num(-n));
                        } else {
                            let na = self.to_numeric(a)?;
                            if let Some(bid) = na.as_bigint() {
                                let v = self.alloc_bigint(-&*self.get_bigint(bid));
                                self.stack.push(v);
                            } else {
                                self.stack.push(val_num(-na.as_num().unwrap()));
                            }
                        }
                    }
                    DecodedOp::Pos => {
                        let a = self.stack.pop().unwrap();
                        let n = self.to_number(a)?;
                        self.stack.push(val_num(n));
                    }
                    DecodedOp::ToNumeric => {
                        let a = self.stack.pop().unwrap();
                        let n = self.to_numeric(a)?;
                        self.stack.push(n);
                    }
                    DecodedOp::Inc | DecodedOp::Dec => {
                        let a = self.stack.pop().unwrap();
                        let d = if matches!(op, DecodedOp::Inc) { 1.0 } else { -1.0 };
                        if let Some(n) = a.as_num() {
                            self.stack.push(val_num(n + d));
                        } else {
                            let na = self.to_numeric(a)?;
                            if let Some(bid) = na.as_bigint() {
                                let step = if matches!(op, DecodedOp::Inc) { 1 } else { -1 };
                                let v = self.alloc_bigint(&*self.get_bigint(bid) + BigInt::from(step));
                                self.stack.push(v);
                            } else {
                                self.stack.push(val_num(na.as_num().unwrap() + d));
                            }
                        }
                    }
                    DecodedOp::BitNot => {
                        let a = self.stack.pop().unwrap();
                        let na = self.to_numeric(a)?;
                        if let Some(bid) = na.as_bigint() {
                            let v = self.alloc_bigint(!&*self.get_bigint(bid));
                            self.stack.push(v);
                        } else {
                            let i = f64_to_int32(na.as_num().unwrap());
                            self.stack.push(val_num((!i) as f64));
                        }
                    }
                    DecodedOp::BitAnd | DecodedOp::BitOr | DecodedOp::BitXor | DecodedOp::Shl | DecodedOp::Shr | DecodedOp::Ushr => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        if let (Some(fa), Some(fb)) = (a.as_num(), b.as_num()) {
                            let ia = f64_to_int32(fa);
                            let ib = f64_to_int32(fb);
                            let r = match op {
                                DecodedOp::BitAnd => (ia & ib) as f64,
                                DecodedOp::BitOr => (ia | ib) as f64,
                                DecodedOp::BitXor => (ia ^ ib) as f64,
                                DecodedOp::Shl => (ia.wrapping_shl((ib as u32) & 31)) as f64,
                                DecodedOp::Shr => (ia.wrapping_shr((ib as u32) & 31)) as f64,
                                DecodedOp::Ushr => ((ia as u32).wrapping_shr((ib as u32) & 31)) as f64,
                                _ => unreachable!(),
                            };
                            self.stack.push(val_num(r));
                        } else {
                            let na = self.to_numeric(a)?;
                            let nb = self.to_numeric(b)?;
                            if let (Some(ba), Some(bb)) = (na.as_bigint(), nb.as_bigint()) {
                                if matches!(op, DecodedOp::Ushr) {
                                    return Err(self.err_type("BigInts have no unsigned right shift, use >> instead"));
                                }
                                let x = self.get_bigint(ba);
                                let y = self.get_bigint(bb);
                                let r = match op {
                                    DecodedOp::BitAnd => &*x & &*y,
                                    DecodedOp::BitOr => &*x | &*y,
                                    DecodedOp::BitXor => &*x ^ &*y,
                                    DecodedOp::Shl => {
                                        let sh = y.to_i64().unwrap_or(0);
                                        if sh >= 0 { &*x << (sh as usize) } else { &*x >> ((-sh) as usize) }
                                    }
                                    DecodedOp::Shr => {
                                        let sh = y.to_i64().unwrap_or(0);
                                        if sh >= 0 { &*x >> (sh as usize) } else { &*x << ((-sh) as usize) }
                                    }
                                    _ => unreachable!(),
                                };
                                let v = self.alloc_bigint(r);
                                self.stack.push(v);
                            } else if na.is_bigint() || nb.is_bigint() {
                                return Err(self.err_type("Cannot mix BigInt and other types"));
                            } else {
                                let ia = f64_to_int32(na.as_num().unwrap());
                                let ib = f64_to_int32(nb.as_num().unwrap());
                                let r = match op {
                                    DecodedOp::BitAnd => (ia & ib) as f64,
                                    DecodedOp::BitOr => (ia | ib) as f64,
                                    DecodedOp::BitXor => (ia ^ ib) as f64,
                                    DecodedOp::Shl => (ia.wrapping_shl((ib as u32) & 31)) as f64,
                                    DecodedOp::Shr => (ia.wrapping_shr((ib as u32) & 31)) as f64,
                                    DecodedOp::Ushr => ((ia as u32).wrapping_shr((ib as u32) & 31)) as f64,
                                    _ => unreachable!(),
                                };
                                self.stack.push(val_num(r));
                            }
                        }
                    }
                    DecodedOp::Not => {
                        let a = self.stack.pop().unwrap();
                        let b = !self.to_boolean(a);
                        self.stack.push(val_bool(b));
                    }
                    DecodedOp::Eq => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        let eq = self.abstract_eq(a, b)?;
                        self.stack.push(val_bool(eq));
                    }
                    DecodedOp::Ne => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        let eq = self.abstract_eq(a, b)?;
                        self.stack.push(val_bool(!eq));
                    }
                    DecodedOp::StrictEq => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        self.stack.push(val_bool(self.strict_eq(a, b)));
                    }
                    DecodedOp::StrictNe => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        self.stack.push(val_bool(!self.strict_eq(a, b)));
                    }
                    DecodedOp::Lt | DecodedOp::Le | DecodedOp::Gt | DecodedOp::Ge => {
                        let b = self.stack.pop().unwrap();
                        let a = self.stack.pop().unwrap();
                        let res = if let (Some(na), Some(nb)) = (a.as_num(), b.as_num()) {
                            match op {
                                DecodedOp::Lt => na < nb,
                                DecodedOp::Le => na <= nb,
                                DecodedOp::Gt => na > nb,
                                DecodedOp::Ge => na >= nb,
                                _ => unreachable!(),
                            }
                        } else {
                            self.compare_vals(a, b, op)?
                        };
                        self.stack.push(val_bool(res));
                    }
                    DecodedOp::In => {
                        let obj = self.stack.pop().unwrap();
                        let key = self.stack.pop().unwrap();
                        let Some(oid) = obj.as_obj() else {
                            return Err(self.err_type("Cannot use 'in' operator to search in non-object"));
                        };
                        let has = self.has_property(oid, key)?;
                        self.stack.push(val_bool(has));
                    }
                    DecodedOp::InstanceOf => {
                        let ctor = self.stack.pop().unwrap();
                        let obj = self.stack.pop().unwrap();
                        let b = self.instance_of(obj, ctor)?;
                        self.stack.push(val_bool(b));
                    }
                    DecodedOp::TypeOf => {
                        let v = self.stack.pop().unwrap();
                        let sid = if v.is_undef() {
                            STR_UNDEFINED
                        } else if v.is_null() {
                            STR_OBJECT
                        } else if v.is_bool() {
                            STR_BOOLEAN
                        } else if v.is_num() {
                            STR_NUMBER
                        } else if v.is_str() {
                            STR_STRING
                        } else if v.is_sym() {
                            STR_SYMBOL
                        } else if v.is_bigint() {
                            STR_BIGINT
                        } else if self.is_htmldda(v) {
                            STR_UNDEFINED
                        } else if self.is_callable(v) {
                            STR_FUNCTION
                        } else {
                            STR_OBJECT
                        };
                        self.stack.push(val_str(sid));
                    }
                    DecodedOp::Jump(target) => {
                        let tgt = target as usize;
                        if tgt < ip && self.stack.len() == self.frames[fidx].stack_base {
                            let chunk_ptr = Arc::as_ptr(&self.frames[fidx].chunk) as usize;
                            let count = self.loop_counts.entry((chunk_ptr, tgt)).or_insert(0);
                            *count = count.saturating_add(1);
                            if *count >= 1024 {
                                let lbase = self.frames[fidx].local_base;
                                let lcount = self.frames[fidx].chunk.local_count as usize;
                                let chunk_clone = self.frames[fidx].chunk.clone();
                                let stop_ref = self.stop_flag.as_deref();
                                let start_inst = self.run_start.unwrap_or_else(Instant::now);
                                let deadline_ns = self.time_limit_secs.map(|s| (s * 1e9) as u64);
                                if let Some(exit_ip) = jit::try_osr_loop(
                                    &chunk_clone,
                                    tgt,
                                    ip,
                                    &mut self.locals[lbase..lbase + lcount],
                                    stop_ref,
                                    deadline_ns,
                                    start_inst,
                                ) {
                                    self.check_interrupt()?;
                                    self.frames[fidx].ip = exit_ip;
                                    return Ok(());
                                }
                            }
                        }
                        self.frames[fidx].ip = tgt;
                    }
                    DecodedOp::JumpIfFalse(target) => {
                        let v = self.stack.pop().unwrap();
                        if !self.to_boolean(v) {
                            self.frames[fidx].ip = target as usize;
                        }
                    }
                    DecodedOp::JumpIfTrue(target) => {
                        let v = self.stack.pop().unwrap();
                        if self.to_boolean(v) {
                            self.frames[fidx].ip = target as usize;
                        }
                    }
                    DecodedOp::JumpIfNullish(target) => {
                        let v = self.stack.pop().unwrap();
                        if v.is_nullish() {
                            self.frames[fidx].ip = target as usize;
                        }
                    }
                    DecodedOp::JumpIfNotNullish(target) => {
                        let v = self.stack.pop().unwrap();
                        if !v.is_nullish() {
                            self.frames[fidx].ip = target as usize;
                        }
                    }
                    DecodedOp::JumpIfUndef(target) => {
                        let v = self.stack.pop().unwrap();
                        if v.is_undef() {
                            self.frames[fidx].ip = target as usize;
                        }
                    }
                    DecodedOp::JumpIfEmpty(target) => {
                        let v = self.stack.pop().unwrap();
                        if v.is_empty() {
                            self.frames[fidx].ip = target as usize;
                        }
                    }
                    DecodedOp::Call(argc) => {
                        let n = argc as usize;
                        let args_start = self.stack.len() - n;
                        let ret = if n <= 8 {
                            let mut buf = [VAL_UNDEFINED; 8];
                            buf[..n].copy_from_slice(&self.stack[args_start..]);
                            self.stack.truncate(args_start);
                            let callee = self.stack.pop().unwrap();
                            self.call_val_safepoint(callee, VAL_UNDEFINED, &buf[..n])?
                        } else {
                            let args: Vec<Val> = self.stack.drain(args_start..).collect();
                            let callee = self.stack.pop().unwrap();
                            self.call_val_safepoint(callee, VAL_UNDEFINED, &args)?
                        };
                        self.stack.push(ret);
                    }
                    DecodedOp::CallElem(argc) => {
                        let n = argc as usize;
                        let args_start = self.stack.len() - n;
                        let ret = if n <= 8 {
                            let mut buf = [VAL_UNDEFINED; 8];
                            buf[..n].copy_from_slice(&self.stack[args_start..]);
                            self.stack.truncate(args_start);
                            let callee = self.stack.pop().unwrap();
                            let recv = self.stack.pop().unwrap();
                            self.call_val_safepoint(callee, recv, &buf[..n])?
                        } else {
                            let args: Vec<Val> = self.stack.drain(args_start..).collect();
                            let callee = self.stack.pop().unwrap();
                            let recv = self.stack.pop().unwrap();
                            self.call_val_safepoint(callee, recv, &args)?
                        };
                        self.stack.push(ret);
                    }
                    DecodedOp::CallSpread => {
                        let arr_v = self.stack.pop().unwrap();
                        let callee = self.stack.pop().unwrap();
                        let args = self.extract_dense_array(arr_v);
                        let ret = self.call_val_safepoint(callee, VAL_UNDEFINED, &args)?;
                        self.stack.push(ret);
                    }
                    DecodedOp::CallMethodSpread(atom) => {
                        let arr_v = self.stack.pop().unwrap();
                        let recv = self.stack.pop().unwrap();
                        let callee = self.get_prop_atom(recv, atom)?;
                        let args = self.extract_dense_array(arr_v);
                        let ret = self.call_val_safepoint(callee, recv, &args)?;
                        self.stack.push(ret);
                    }
                    DecodedOp::CallElemSpread => {
                        let arr_v = self.stack.pop().unwrap();
                        let callee = self.stack.pop().unwrap();
                        let recv = self.stack.pop().unwrap();
                        let args = self.extract_dense_array(arr_v);
                        let ret = self.call_val_safepoint(callee, recv, &args)?;
                        self.stack.push(ret);
                    }
                    DecodedOp::CallSuper(argc) => {
                        let n = argc as usize;
                        let args_start = self.stack.len() - n;
                        let args: Vec<Val> = self.stack.drain(args_start..).collect();
                        let sup_ctor = self.stack.pop().unwrap();
                        let nt = self.frames[fidx].new_target;
                        let new_this = self.construct_val_safepoint(sup_ctor, &args, nt)?;
                        if !self.frames[fidx].this_val.is_tdz() {
                            return Err(self.err_ref("Super constructor may only be called once"));
                        }
                        self.frames[fidx].this_val = new_this;
                        self.stack.push(new_this);
                    }
                    DecodedOp::CallSuperSpread => {
                        let arr_v = self.stack.pop().unwrap();
                        let sup_ctor = self.stack.pop().unwrap();
                        let args = self.extract_dense_array(arr_v);
                        let nt = self.frames[fidx].new_target;
                        let new_this = self.construct_val_safepoint(sup_ctor, &args, nt)?;
                        if !self.frames[fidx].this_val.is_tdz() {
                            return Err(self.err_ref("Super constructor may only be called once"));
                        }
                        self.frames[fidx].this_val = new_this;
                        self.stack.push(new_this);
                    }
                    DecodedOp::CallDirectEval(argc) => {
                        let n = argc as usize;
                        let args_start = self.stack.len() - n;
                        let args: Vec<Val> = self.stack.drain(args_start..).collect();
                        let callee = self.stack.pop().unwrap();
                        if callee.as_obj() == Some(self.intrinsics.eval_fn) {
                            let arg0 = args.first().copied().unwrap_or(VAL_UNDEFINED);
                            let ret = self.run_direct_eval(fidx, arg0)?;
                            self.stack.push(ret);
                        } else {
                            let ret = self.call_val_safepoint(callee, VAL_UNDEFINED, &args)?;
                            self.stack.push(ret);
                        }
                    }
                    DecodedOp::New(argc) => {
                        let n = argc as usize;
                        let args_start = self.stack.len() - n;
                        let inst = if n <= 8 {
                            let mut buf = [VAL_UNDEFINED; 8];
                            buf[..n].copy_from_slice(&self.stack[args_start..]);
                            self.stack.truncate(args_start);
                            let ctor = self.stack.pop().unwrap();
                            self.construct_val_safepoint(ctor, &buf[..n], ctor)?
                        } else {
                            let args: Vec<Val> = self.stack.drain(args_start..).collect();
                            let ctor = self.stack.pop().unwrap();
                            self.construct_val_safepoint(ctor, &args, ctor)?
                        };
                        self.stack.push(inst);
                    }
                    DecodedOp::NewSpread => {
                        let arr_v = self.stack.pop().unwrap();
                        let ctor = self.stack.pop().unwrap();
                        let args = self.extract_dense_array(arr_v);
                        let inst = self.construct_val_safepoint(ctor, &args, ctor)?;
                        self.stack.push(inst);
                    }
                    DecodedOp::Throw => {
                        let e = self.stack.pop().unwrap();
                        return Err(e);
                    }
                    DecodedOp::ThrowTdz(atom) => {
                        let name = self.atoms.to_utf8(atom);
                        return Err(self.err_ref(&format!("Cannot access '{name}' before initialization")));
                    }
                    DecodedOp::ThrowConst(atom) => {
                        let name = self.atoms.to_utf8(atom);
                        return Err(self.err_type(&format!("Assignment to constant variable '{name}'")));
                    }
                    DecodedOp::EnterTry(try_idx) => {
                        let entry = self.frames[fidx]
                            .chunk
                            .extras
                            .as_ref()
                            .unwrap()
                            .tries[try_idx as usize];
                        let sbase = self.frames[fidx].stack_base;
                        self.frames[fidx].tries.push(ActiveTry {
                            entry,
                            stack_base: sbase,
                        });
                    }
                    DecodedOp::LeaveTry => {
                        self.frames[fidx].tries.pop();
                    }
                    DecodedOp::GetIterator => {
                        let iterable = self.stack.pop().unwrap();
                        let method = self.get_prop_key(iterable, PropKey::Sym(SYM_ITERATOR))?;
                        if !self.is_callable(method) {
                            return Err(self.err_type("Value is not iterable"));
                        }
                        let iter_obj = self.call_val(method, iterable, &[])?;
                        if !iter_obj.is_obj() {
                            return Err(self.err_type("Result of the Symbol.iterator method is not an object"));
                        }
                        let next_m = self.get_prop_atom(iter_obj, ATOM_NEXT)?;
                        self.stack.push(iter_obj);
                        self.stack.push(next_m);
                    }
                    DecodedOp::GetAsyncIterator => {
                        let iterable = self.stack.pop().unwrap();
                        let mut method = self.get_prop_key(iterable, PropKey::Sym(SYM_ASYNC_ITERATOR))?;
                        if method.is_nullish() {
                            method = self.get_prop_key(iterable, PropKey::Sym(SYM_ITERATOR))?;
                        }
                        if !self.is_callable(method) {
                            return Err(self.err_type("Value is not async iterable"));
                        }
                        let iter_obj = self.call_val(method, iterable, &[])?;
                        if !iter_obj.is_obj() {
                            return Err(self.err_type("Async iterator must be an object"));
                        }
                        let next_m = self.get_prop_atom(iter_obj, ATOM_NEXT)?;
                        self.stack.push(iter_obj);
                        self.stack.push(next_m);
                    }
                    DecodedOp::IteratorNext => {
                        let len = self.stack.len();
                        let iter_obj = self.stack[len - 2];
                        let next_m = self.stack[len - 1];
                        let res = self.call_val(next_m, iter_obj, &[])?;
                        if !res.is_obj() {
                            return Err(self.err_type("Iterator result is not an object"));
                        }
                        self.stack.push(res);
                    }
                    DecodedOp::IteratorClose => {
                        let _next_m = self.stack.pop().unwrap();
                        let iter_obj = self.stack.pop().unwrap();
                        let ret_m = self.get_prop_atom(iter_obj, ATOM_RETURN)?;
                        if !ret_m.is_nullish() {
                            let _ = self.call_val(ret_m, iter_obj, &[])?;
                        }
                    }
                    DecodedOp::ForInKeys => {
                        let target = self.stack.pop().unwrap();
                        let mut keys_out = Vec::new();
                        if !target.is_nullish() {
                            let mut seen = HashSet::new();
                            let mut cur = Some(self.to_object(target)?);
                            for _ in 0..64 {
                                let Some(oid) = cur else { break };
                                let own = self.own_property_keys(oid)?;
                                for k in own {
                                    if let Some(sid) = k.as_str() {
                                        let arc = self.get_str_arc(sid);
                                        if seen.insert(arc) && self.is_own_enumerable(oid, k)? {
                                            keys_out.push(k);
                                        }
                                    }
                                }
                                cur = self.get_prototype_of(oid)?;
                            }
                        }
                        let arr = self.new_array(keys_out);
                        self.stack.push(val_obj(arr));
                    }
                    DecodedOp::RestObject(excl_idx) => {
                        let dynamic_excls = if excl_idx == u16::MAX {
                            let arr_v = self.stack.pop().unwrap();
                            Some(self.extract_dense_array(arr_v))
                        } else {
                            None
                        };
                        let src = self.stack.pop().unwrap();
                        let dst = self.new_ordinary();
                        if !src.is_nullish() {
                            let src_oid = self.to_object(src)?;
                            let mut excl_keys: HashSet<PropKey> = HashSet::new();
                            if let Some(dyn_list) = dynamic_excls {
                                for dv in dyn_list {
                                    let pk = self.to_prop_key(dv)?;
                                    excl_keys.insert(pk);
                                }
                            } else {
                                for &a in &self.frames[fidx]
                                    .chunk
                                    .extras
                                    .as_ref()
                                    .unwrap()
                                    .rest_exclusions[excl_idx as usize]
                                {
                                    excl_keys.insert(PropKey::Atom(a));
                                }
                            }
                            let keys = self.own_property_keys(src_oid)?;
                            for k in keys {
                                let pk = self.to_prop_key(k)?;
                                if !excl_keys.contains(&pk) && self.is_own_enumerable(src_oid, k)? {
                                    let v = self.get_elem(val_obj(src_oid), k)?;
                                    self.define_own_key_data(dst, k, v, PROP_DEFAULT)?;
                                }
                            }
                        }
                        self.stack.push(val_obj(dst));
                    }
                    DecodedOp::CreateTemplateObject(tpl_idx) => {
                        let chunk_ptr = Arc::as_ptr(&self.frames[fidx].chunk) as usize;
                        if let Some(&(_, cached)) = self
                            .template_cache
                            .get(&(chunk_ptr, tpl_idx))
                            .filter(|(w, _)| w.strong_count() > 0)
                        {
                            self.stack.push(val_obj(cached));
                        } else {
                            let tpl = self.frames[fidx]
                                .chunk
                                .extras
                                .as_ref()
                                .unwrap()
                                .templates[tpl_idx as usize]
                                .clone();
                            let cooked_vals: Vec<Val> = tpl
                                .cooked
                                .iter()
                                .map(|c| match c {
                                    Some(s) => self.alloc_str_arc(s.clone()),
                                    None => VAL_UNDEFINED,
                                })
                                .collect();
                            let raw_vals: Vec<Val> = tpl
                                .raw
                                .iter()
                                .map(|s| self.alloc_str_arc(s.clone()))
                                .collect();
                            let raw_arr = self.new_array(raw_vals);
                            self.obj_mut(raw_arr).extensible = false;
                            let tpl_arr = self.new_array(cooked_vals);
                            self.obj_mut(tpl_arr).upsert_own_prop(
                                PropKey::Atom(ATOM_RAW),
                                PropSlot::Data(val_obj(raw_arr)),
                                0,
                            );
                            self.obj_mut(tpl_arr).extensible = false;
                            let weak = Arc::downgrade(&self.frames[fidx].chunk);
                            self.template_cache.insert((chunk_ptr, tpl_idx), (weak, tpl_arr));
                            self.stack.push(val_obj(tpl_arr));
                        }
                    }
                    DecodedOp::Return | DecodedOp::Yield | DecodedOp::Await => unreachable!(),
                }
                Ok(())
            })();

            if let Err(err) = step_err {
                let last_this = self.frames.get(target_depth).map_or(VAL_UNDEFINED, |f| f.this_val);
                if !self.unwind_exception(err, target_depth) {
                    return Err((err, last_this));
                }
            }
        }
    }
}

impl Vm {
    pub fn walk_decl_env(&self, mut cur: Option<EnvId>, mut hops: u16) -> EnvId {
        while let Some(eid) = cur {
            let e = self.envs.get(eid as usize).unwrap();
            if matches!(e.kind, EnvKind::Declarative(_)) {
                if hops == 0 {
                    return eid;
                }
                hops -= 1;
            }
            cur = e.parent;
        }
        panic!("broken declarative environment chain")
    }

    pub fn has_atom_on_obj(&mut self, mut oid: ObjId, atom: Atom) -> Result<bool, Val> {
        if parse_array_index_utf16(self.atoms.get(atom)).is_none() {
            let pk = PropKey::Atom(atom);
            for _ in 0..64 {
                if matches!(self.obj(oid).kind, ObjectKind::Proxy(_)) {
                    let kv = self.alloc_str_arc(self.atoms.get_arc(atom));
                    return self.has_property(oid, kv);
                }
                if pk == PropKey::Atom(ATOM_LENGTH)
                    && matches!(self.obj(oid).kind, ObjectKind::Array { .. } | ObjectKind::StringBox(_))
                {
                    return Ok(true);
                }
                if self.has_lazy_fn_prop(oid, atom) {
                    return Ok(true);
                }
                if self.obj(oid).find_own_prop(pk).is_some() {
                    return Ok(true);
                }
                match self.obj(oid).proto() {
                    Some(p) => oid = p,
                    None => return Ok(false),
                }
            }
            return Ok(false);
        }
        let kv = self.alloc_str_arc(self.atoms.get_arc(atom));
        self.has_property(oid, kv)
    }

    pub fn find_with_binding(&mut self, mut cur: Option<EnvId>, atom: Atom) -> Result<Option<ObjId>, Val> {
        let kv = self.alloc_str_arc(self.atoms.get_arc(atom));
        while let Some(eid) = cur {
            let (parent, with_oid) = {
                let e = self.envs.get(eid as usize).unwrap();
                let w = match e.kind {
                    EnvKind::With(o) => Some(o),
                    EnvKind::Declarative(_) => None,
                };
                (e.parent, w)
            };
            if let Some(oid) = with_oid {
                if self.has_property(oid, kv)? {
                    let unscopables = self.get_prop_key(val_obj(oid), PropKey::Sym(SYM_UNSCOPABLES))?;
                    let blocked = if unscopables.is_obj() {
                        let b = self.get_prop_atom(unscopables, atom)?;
                        self.to_boolean(b)
                    } else {
                        false
                    };
                    if !blocked {
                        return Ok(Some(oid));
                    }
                }
            }
            cur = parent;
        }
        Ok(None)
    }

    pub fn iterate_to_vec(&mut self, iterable: Val) -> Result<Vec<Val>, Val> {
        if let Some(oid) = iterable.as_obj() {
            if matches!(self.obj(oid).kind, ObjectKind::Array { .. }) && self.obj(oid).props.is_empty() {
                let ObjectKind::Array { len } = self.obj(oid).kind else { unreachable!() };
                let elems = self.obj(oid).elements();
                let mut out = Vec::with_capacity(len as usize);
                for i in 0..(len as usize) {
                    let v = elems.get(i).copied().unwrap_or(VAL_UNDEFINED);
                    out.push(if v.is_empty() { VAL_UNDEFINED } else { v });
                }
                return Ok(out);
            }
        }
        let method = self.get_prop_key(iterable, PropKey::Sym(SYM_ITERATOR))?;
        if !self.is_callable(method) {
            return Err(self.err_type("Spread target is not iterable"));
        }
        let iter_obj = self.call_val(method, iterable, &[])?;
        if !iter_obj.is_obj() {
            return Err(self.err_type("Iterator is not an object"));
        }
        let next_m = self.get_prop_atom(iter_obj, ATOM_NEXT)?;
        let mut out = Vec::new();
        loop {
            let res = self.call_val(next_m, iter_obj, &[])?;
            if !res.is_obj() {
                return Err(self.err_type("Iterator result is not an object"));
            }
            let done = self.get_prop_atom(res, ATOM_DONE)?;
            if self.to_boolean(done) {
                break;
            }
            let val = self.get_prop_atom(res, ATOM_VALUE)?;
            out.push(val);
        }
        Ok(out)
    }

    pub fn define_own_key_data(&mut self, oid: ObjId, key: Val, val: Val, flags: u8) -> Result<(), Val> {
        if matches!(self.obj(oid).kind, ObjectKind::Proxy(_)) {
            let desc = self.make_data_desc_obj(val, flags);
            self.define_property_from_desc(oid, key, val_obj(desc), true)?;
            return Ok(());
        }
        match self.to_prop_key_or_index(key)? {
            Ok(idx) => {
                let has_own_idx_prop = !self.obj(oid).props.is_empty()
                    && self
                        .atoms
                        .lookup_u32(idx)
                        .is_some_and(|a| self.obj(oid).find_own_prop(PropKey::Atom(a)).is_some());
                let cur_elems_len = self.obj(oid).elements().len();
                if flags == PROP_DEFAULT && !has_own_idx_prop && can_store_dense(idx, cur_elems_len) {
                    let o = self.obj_mut(oid);
                    let elems = o.elements_mut();
                    if (idx as usize) >= elems.len() {
                        elems.resize(idx as usize + 1, VAL_EMPTY);
                    }
                    elems[idx as usize] = val;
                    if let ObjectKind::Array { len } = &mut o.kind {
                        if idx >= *len {
                            *len = idx + 1;
                        }
                    }
                } else {
                    let a = self.atoms.intern_u32(idx);
                    let o = self.obj_mut(oid);
                    if let Some(elems) = o.elements.as_deref_mut() {
                        if (idx as usize) < elems.len() {
                            elems[idx as usize] = VAL_EMPTY;
                        }
                    }
                    o.upsert_own_prop(PropKey::Atom(a), PropSlot::Data(val), flags);
                    if let ObjectKind::Array { len } = &mut o.kind {
                        if idx >= *len {
                            *len = idx + 1;
                        }
                    }
                }
            }
            Err(pk) => {
                self.obj_mut(oid).upsert_own_prop(pk, PropSlot::Data(val), flags);
            }
        }
        Ok(())
    }

    pub fn define_accessor_helper(
        &mut self,
        oid: ObjId,
        pk: PropKey,
        fn_oid: Option<ObjId>,
        is_getter: bool,
        enumerable: bool,
    ) {
        if let Some(fid) = fn_oid {
            if let ObjectKind::BytecodeFn(bf) = &mut self.obj_mut(fid).kind {
                bf.home_object = oid;
            }
        }
        let flags = PROP_CONFIGURABLE | if enumerable { PROP_ENUMERABLE } else { 0 };
        if let Some(pidx) = self.obj(oid).find_own_prop(pk) {
            if let PropSlot::Accessor { get, set } = self.obj(oid).props[pidx].slot() {
                let slot = if is_getter {
                    PropSlot::Accessor { get: fn_oid, set }
                } else {
                    PropSlot::Accessor { get, set: fn_oid }
                };
                self.obj_mut(oid).props[pidx].set_slot(slot);
                return;
            }
        }
        let slot = if is_getter {
            PropSlot::Accessor { get: fn_oid, set: None }
        } else {
            PropSlot::Accessor { get: None, set: fn_oid }
        };
        self.obj_mut(oid).upsert_own_prop(pk, slot, flags);
    }

    #[inline]
    pub fn get_prop_atom_fast(&mut self, target: Val, atom: Atom) -> Result<Val, Val> {
        if let Some(oid) = target.as_obj() {
            let o = self.obj(oid);
            if let ObjectKind::BytecodeFn(bf) = &o.kind {
                if atom == ATOM_LENGTH && (bf.lazy_flags & LAZY_FN_LENGTH) != 0 {
                    return Ok(val_num(bf.chunk.length as f64));
                }
                if atom == ATOM_NAME && (bf.lazy_flags & LAZY_FN_NAME) != 0 {
                    let name_atom = bf.chunk.name.unwrap_or(ATOM_EMPTY);
                    return Ok(self.alloc_str_arc(self.atoms.get_arc(name_atom)));
                }
            }
            if matches!(
                o.kind,
                ObjectKind::Ordinary
                    | ObjectKind::BytecodeFn(_)
                    | ObjectKind::NativeFn(_)
                    | ObjectKind::HostFn(_)
            ) && !self
                .atoms
                .get(atom)
                .first()
                .is_some_and(|&c| (b'0' as u16..=b'9' as u16).contains(&c))
            {
                if let Some(pidx) = o.find_own_prop(PropKey::Atom(atom)) {
                    let entry = o.props[pidx];
                    if entry.is_data() {
                        return Ok(entry.raw_val);
                    }
                }
            }
        }
        self.get_prop_atom(target, atom)
    }

    pub fn super_base_of_frame(&mut self, fidx: usize) -> Result<Val, Val> {
        let Some(ho) = self.frames[fidx].home_object else {
            return Err(self.err_type("super property access outside method"));
        };
        match self.get_prototype_of(ho)? {
            Some(p) => Ok(val_obj(p)),
            None => Ok(VAL_NULL),
        }
    }

    pub fn compare_vals(&mut self, a: Val, b: Val, op: DecodedOp) -> Result<bool, Val> {
        let pa = self.to_primitive(a, Some(false))?;
        let pb = self.to_primitive(b, Some(false))?;
        if let (Some(sa), Some(sb)) = (pa.as_str(), pb.as_str()) {
            let ua = self.get_str(sa);
            let ub = self.get_str(sb);
            let res = match op {
                DecodedOp::Lt => ua < ub,
                DecodedOp::Le => ua <= ub,
                DecodedOp::Gt => ua > ub,
                DecodedOp::Ge => ua >= ub,
                _ => false,
            };
            return Ok(res);
        }
        if let (Some(ba), Some(bb)) = (pa.as_bigint(), pb.as_bigint()) {
            let xa = self.get_bigint(ba);
            let xb = self.get_bigint(bb);
            return Ok(match op {
                DecodedOp::Lt => xa < xb,
                DecodedOp::Le => xa <= xb,
                DecodedOp::Gt => xa > xb,
                DecodedOp::Ge => xa >= xb,
                _ => false,
            });
        }
        if let (Some(ba), Ok(nb)) = (pa.as_bigint(), self.to_number(pb)) {
            if nb.is_nan() {
                return Ok(false);
            }
            if nb == f64::INFINITY {
                return Ok(matches!(op, DecodedOp::Lt | DecodedOp::Le));
            }
            if nb == f64::NEG_INFINITY {
                return Ok(matches!(op, DecodedOp::Gt | DecodedOp::Ge));
            }
            let xa = self.get_bigint(ba);
            let fl = BigInt::from(nb.floor() as i128);
            return Ok(match op {
                DecodedOp::Lt => *xa < fl || (*xa == fl && nb.fract() > 0.0),
                DecodedOp::Le => *xa <= fl,
                DecodedOp::Gt => *xa > fl,
                DecodedOp::Ge => *xa > fl || (*xa == fl && nb.fract() == 0.0),
                _ => false,
            });
        }
        if let (Some(bb), Ok(na)) = (pb.as_bigint(), self.to_number(pa)) {
            if na.is_nan() {
                return Ok(false);
            }
            let swapped = match op {
                DecodedOp::Lt => DecodedOp::Gt,
                DecodedOp::Le => DecodedOp::Ge,
                DecodedOp::Gt => DecodedOp::Lt,
                DecodedOp::Ge => DecodedOp::Le,
                _ => op,
            };
            return self.compare_vals(val_bigint(bb), val_num(na), swapped);
        }
        let na = self.to_number(pa)?;
        let nb = self.to_number(pb)?;
        Ok(match op {
            DecodedOp::Lt => na < nb,
            DecodedOp::Le => na <= nb,
            DecodedOp::Gt => na > nb,
            DecodedOp::Ge => na >= nb,
            _ => false,
        })
    }

    pub fn instance_of(&mut self, obj: Val, ctor: Val) -> Result<bool, Val> {
        if !ctor.is_obj() {
            return Err(self.err_type("Right-hand side of 'instanceof' is not an object"));
        }
        let inst_of_handler = self.get_prop_key(ctor, PropKey::Sym(SYM_HAS_INSTANCE))?;
        if !inst_of_handler.is_nullish() {
            if let Some(hid) = inst_of_handler.as_obj() {
                let is_default_fn_has_inst = matches!(&self.obj(hid).kind, ObjectKind::NativeFn(nf) if self.atoms.to_utf8(nf.name) == "[Symbol.hasInstance]");
                if !is_default_fn_has_inst {
                    let res = self.call_val(inst_of_handler, ctor, &[obj])?;
                    return Ok(self.to_boolean(res));
                }
            }
        }
        if !self.is_callable(ctor) {
            return Err(self.err_type("Right-hand side of 'instanceof' is not callable"));
        }
        self.ordinary_has_instance(obj, ctor)
    }

    pub fn ordinary_has_instance(&mut self, obj: Val, ctor: Val) -> Result<bool, Val> {
        if !self.is_callable(ctor) {
            return Ok(false);
        }
        let mut target_ctor = ctor;
        while let Some(cid) = target_ctor.as_obj() {
            if let ObjectKind::BoundFn(b) = &self.obj(cid).kind {
                target_ctor = val_obj(b.target);
            } else {
                break;
            }
        }
        let Some(mut cur_oid) = obj.as_obj() else {
            return Ok(false);
        };
        let proto = self.get_prop_atom(target_ctor, ATOM_PROTOTYPE)?;
        let Some(proto_id) = proto.as_obj() else {
            return Err(self.err_type("Function has non-object prototype in instanceof check"));
        };
        for _ in 0..128 {
            match self.get_prototype_of(cur_oid)? {
                Some(p) if p == proto_id => return Ok(true),
                Some(p) => cur_oid = p,
                None => return Ok(false),
            }
        }
        Ok(false)
    }

    pub fn extract_dense_array(&mut self, arr_v: Val) -> Vec<Val> {
        let Some(oid) = arr_v.as_obj() else {
            return Vec::new();
        };
        let obj = self.obj(oid);
        if let ObjectKind::Array { len } = obj.kind {
            let has_props = !obj.props.is_empty();
            let elems = obj.elements();
            let mut v = Vec::with_capacity(len as usize);
            for i in 0..(len as usize) {
                let item = elems.get(i).copied().unwrap_or(VAL_EMPTY);
                if !item.is_empty() {
                    v.push(item);
                } else if has_props {
                    let pv = self
                        .atoms
                        .lookup_u32(i as u32)
                        .and_then(|a| obj.find_own_prop(PropKey::Atom(a)))
                        .and_then(|pidx| match obj.props[pidx].slot() {
                            PropSlot::Data(d) => Some(d),
                            PropSlot::Accessor { .. } => None,
                        })
                        .unwrap_or(VAL_UNDEFINED);
                    v.push(pv);
                } else {
                    v.push(VAL_UNDEFINED);
                }
            }
            v
        } else {
            Vec::new()
        }
    }

    pub fn run_direct_eval(&mut self, fidx: usize, code_val: Val) -> Result<Val, Val> {
        let Some(sid) = code_val.as_str() else {
            return Ok(code_val);
        };
        let src = String::from_utf16_lossy(self.get_str(sid));
        let strict = self.frames[fidx].chunk.strict();
        let url = self.frames[fidx].chunk.url().to_string();
        self.alloc_bytes_since_gc += src.len() * 4;
        let chunk = compile::compile_eval(&src, &url, &mut self.atoms, strict, true)
            .map_err(|e| self.err_syntax(&e))?;
        drop(src);
        let env = self.frames[fidx].env;
        let this_v = self.frames[fidx].this_val;
        let nt = self.frames[fidx].new_target;
        let ho = self.frames[fidx].home_object;
        let fn_obj = self.alloc_obj(JsObject::new(
            Some(self.intrinsics.function_proto),
            ObjectKind::BytecodeFn(Box::new(BytecodeFn {
                chunk: chunk.clone(),
                captured: BytecodeFn::pack_captured(Some(this_v), nt),
                env: env.unwrap_or(u32::MAX),
                home_object: ho.unwrap_or(u32::MAX),
                is_constructor: false,
                lazy_flags: LAZY_PROTO_NONE,
            })),
        ));
        let eval_env = if chunk.root_env_size > 0 {
            Some(self.alloc_env(env, EnvKind::Declarative(vec![VAL_TDZ; chunk.root_env_size as usize])))
        } else {
            env
        };
        let local_base = self.locals.len();
        self.locals.resize(local_base + chunk.local_count as usize, VAL_UNDEFINED);
        let stack_base = self.stack.len();
        let target_depth = self.frames.len();
        self.frames.push(CallFrame {
            func_obj: fn_obj,
            chunk,
            ip: 0,
            stack_base,
            local_base,
            env: eval_env,
            env_stack: Vec::new(),
            tries: Vec::new(),
            this_val: this_v,
            new_target: nt,
            home_object: ho,
            generator: None,
            is_async_gen: false,
        });
        match self.run_frames(target_depth) {
            Ok(FrameOutcome::Returned(v)) | Ok(FrameOutcome::Yielded(v)) | Ok(FrameOutcome::Awaited(v)) => Ok(v),
            Err((e, _)) => Err(e),
        }
    }

    pub fn eval_top(&mut self, code: &str, url: &str) -> Result<Val, Val> {
        let prev_start = self.run_start;
        if prev_start.is_none() {
            self.run_start = Some(Instant::now());
        }
        self.alloc_bytes_since_gc += code.len() * 4;
        let chunk = match compile::compile_script(code, url, &mut self.atoms, false) {
            Ok(c) => c,
            Err(e) => {
                self.run_start = prev_start;
                return Err(self.err_syntax(&e));
            }
        };
        self.eval_chunk(chunk, prev_start)
    }

    pub fn eval_owned_top(&mut self, code: String, url: &str) -> Result<Val, Val> {
        let prev_start = self.run_start;
        if prev_start.is_none() {
            self.run_start = Some(Instant::now());
        }
        if code.len() > 131_072
            && self.native_inhibit == 0
            && self.host_inhibit == 0
            && (self.allocs_since_gc > 0 || self.alloc_bytes_since_gc > 0)
        {
            self.gc_collect();
            crate::release_memory();
        }
        self.alloc_bytes_since_gc += code.len() * 4;
        let chunk = match compile::compile_script(&code, url, &mut self.atoms, false) {
            Ok(c) => c,
            Err(e) => {
                drop(code);
                self.run_start = prev_start;
                return Err(self.err_syntax(&e));
            }
        };
        drop(code);
        self.eval_chunk(chunk, prev_start)
    }

    fn eval_chunk(&mut self, chunk: Arc<Chunk>, prev_start: Option<Instant>) -> Result<Val, Val> {
        let fn_obj = self.alloc_obj(JsObject::new(
            Some(self.intrinsics.function_proto),
            ObjectKind::BytecodeFn(Box::new(BytecodeFn {
                chunk: chunk.clone(),
                captured: BytecodeFn::pack_captured(Some(val_obj(self.global)), VAL_UNDEFINED),
                env: u32::MAX,
                home_object: u32::MAX,
                is_constructor: false,
                lazy_flags: LAZY_PROTO_NONE,
            })),
        ));
        let root_env = if chunk.root_env_size > 0 {
            Some(self.alloc_env(None, EnvKind::Declarative(vec![VAL_TDZ; chunk.root_env_size as usize])))
        } else {
            None
        };
        let local_base = self.locals.len();
        self.locals.resize(local_base + chunk.local_count as usize, VAL_UNDEFINED);
        let stack_base = self.stack.len();
        let target_depth = self.frames.len();
        self.frames.push(CallFrame {
            func_obj: fn_obj,
            chunk,
            ip: 0,
            stack_base,
            local_base,
            env: root_env,
            env_stack: Vec::new(),
            tries: Vec::new(),
            this_val: val_obj(self.global),
            new_target: VAL_UNDEFINED,
            home_object: None,
            generator: None,
            is_async_gen: false,
        });
        let res = self.run_frames(target_depth);
        let out = match res {
            Ok(FrameOutcome::Returned(v)) | Ok(FrameOutcome::Yielded(v)) | Ok(FrameOutcome::Awaited(v)) => Ok(v),
            Err((e, _)) => Err(e),
        };
        let ret_val = match out {
            Ok(v) | Err(v) => v,
        };
        let root_mark = self.gc_roots.len();
        self.gc_roots.push(ret_val);
        if self.frames.is_empty() && self.native_depth == 0 {
            self.drain_microtasks();
        }
        self.run_start = prev_start;
        if self.should_gc() {
            self.gc_collect();
        }
        self.gc_roots.truncate(root_mark);
        out
    }

    pub fn call_top(&mut self, callee: Val, args: &[Val]) -> Result<Val, Val> {
        let prev_start = self.run_start;
        if prev_start.is_none() {
            self.run_start = Some(Instant::now());
        }
        let res = self.call_val_safepoint(callee, VAL_UNDEFINED, args);
        let ret_val = match res {
            Ok(v) | Err(v) => v,
        };
        let root_mark = self.gc_roots.len();
        self.gc_roots.push(ret_val);
        if self.frames.is_empty() && self.native_depth == 0 {
            self.drain_microtasks();
        }
        self.run_start = prev_start;
        if self.should_gc() {
            self.gc_collect();
        }
        self.gc_roots.truncate(root_mark);
        res
    }

    #[inline]
    pub fn should_gc(&self) -> bool {
        self.native_inhibit == 0
            && self.host_inhibit == 0
            && (self.allocs_since_gc > self.gc_threshold
                || self.alloc_bytes_since_gc >= GC_ALLOC_BYTES_THRESHOLD)
    }

    pub fn drain_microtasks(&mut self) {
        let mut guard = 0usize;
        while let Some(task) = self.microtasks.pop_front() {
            guard += 1;
            if guard > 200_000 {
                break;
            }
            crate::js::builtins_ext::execute_microtask(self, task);
            if self.should_gc() {
                self.gc_collect();
            }
        }
        if !self.unhandled_rejections.is_empty() {
            let pending: Vec<ObjId> = std::mem::take(&mut self.unhandled_rejections);
            let root_mark = self.gc_roots.len();
            for &pid in &pending {
                self.gc_roots.push(val_obj(pid));
            }
            for pid in pending {
                let reason = match &self.obj(pid).kind {
                    ObjectKind::Promise(p) if !p.handled => match p.state {
                        PromiseState::Rejected(r) => Some(r),
                        _ => None,
                    },
                    _ => None,
                };
                if let (Some(r), Some(cb)) = (reason, self.rejection_cb) {
                    let _ = self.call_val(val_obj(cb), VAL_UNDEFINED, &[val_obj(pid), r]);
                    while let Some(task) = self.microtasks.pop_front() {
                        crate::js::builtins_ext::execute_microtask(self, task);
                    }
                }
            }
            self.gc_roots.truncate(root_mark);
        }
    }

    pub fn gc_collect(&mut self) {
        if self.native_inhibit > 0 || self.host_inhibit > 0 {
            return;
        }
        self.allocs_since_gc = 0;
        self.alloc_bytes_since_gc = 0;
        let mut obj_marks = vec![false; self.objects.len()];
        let mut env_marks = vec![false; self.envs.len()];
        let mut str_marks = vec![false; self.strings.len()];
        let mut big_marks = vec![false; self.bigints.len()];
        let mut buf_marks = vec![false; self.buffers.len()];
        for i in 0..IMMORTAL_STR_COUNT.min(str_marks.len()) {
            str_marks[i] = true;
        }
        if !big_marks.is_empty() {
            big_marks[0] = true;
        }

        let mut obj_work: Vec<ObjId> = Vec::with_capacity(1024);
        let mut env_work: Vec<EnvId> = Vec::with_capacity(256);

        let mark_oid = |oid: ObjId, om: &mut [bool], ow: &mut Vec<ObjId>| {
            if oid == 0 {
                return;
            }
            if let Some(m) = om.get_mut(oid as usize) {
                if !*m {
                    *m = true;
                    ow.push(oid);
                }
            }
        };

        let mark_eid = |eid: EnvId, em: &mut [bool], ew: &mut Vec<EnvId>| {
            if let Some(m) = em.get_mut(eid as usize) {
                if !*m {
                    *m = true;
                    ew.push(eid);
                }
            }
        };

        let mark_val = |v: Val,
                        om: &mut [bool],
                        ow: &mut Vec<ObjId>,
                        sm: &mut [bool],
                        bm: &mut [bool]| {
            if let Some(oid) = v.as_obj() {
                if oid != 0 {
                    if let Some(m) = om.get_mut(oid as usize) {
                        if !*m {
                            *m = true;
                            ow.push(oid);
                        }
                    }
                }
            } else if let Some(sid) = v.as_str() {
                if let Some(m) = sm.get_mut(sid as usize) {
                    *m = true;
                }
            } else if let Some(bid) = v.as_bigint() {
                if let Some(m) = bm.get_mut(bid as usize) {
                    *m = true;
                }
            }
        };

        mark_oid(self.global, &mut obj_marks, &mut obj_work);
        let intr = self.intrinsics;
        for id in [
            intr.object_proto, intr.object_ctor, intr.function_proto, intr.function_ctor,
            intr.array_proto, intr.array_ctor, intr.array_iter_proto, intr.string_proto,
            intr.string_ctor, intr.string_iter_proto, intr.boolean_proto, intr.boolean_ctor,
            intr.number_proto, intr.number_ctor, intr.bigint_proto, intr.bigint_ctor,
            intr.symbol_proto, intr.symbol_ctor, intr.regexp_proto, intr.regexp_ctor,
            intr.regexp_string_iter_proto, intr.date_proto, intr.date_ctor, intr.promise_proto,
            intr.promise_ctor, intr.map_proto, intr.map_ctor, intr.map_iter_proto,
            intr.set_proto, intr.set_ctor, intr.set_iter_proto, intr.weakmap_proto,
            intr.weakmap_ctor, intr.weakset_proto, intr.weakset_ctor, intr.weakref_proto,
            intr.weakref_ctor, intr.finreg_proto, intr.finreg_ctor, intr.arraybuffer_proto,
            intr.arraybuffer_ctor, intr.sharedarraybuffer_proto, intr.sharedarraybuffer_ctor,
            intr.dataview_proto, intr.dataview_ctor, intr.typed_array_proto, intr.typed_array_ctor,
            intr.iterator_proto, intr.generator_proto, intr.generator_fn_proto,
            intr.async_iterator_proto, intr.async_generator_proto, intr.error_proto,
            intr.error_ctor, intr.type_error_proto, intr.type_error_ctor, intr.range_error_proto,
            intr.range_error_ctor, intr.ref_error_proto, intr.ref_error_ctor,
            intr.syntax_error_proto, intr.syntax_error_ctor, intr.uri_error_proto,
            intr.uri_error_ctor, intr.eval_error_proto, intr.eval_error_ctor,
            intr.agg_error_proto, intr.agg_error_ctor, intr.eval_fn,
            intr.async_fn_ctor, intr.gen_fn_ctor, intr.async_gen_fn_ctor,
        ] {
            if id != 0 {
                mark_oid(id, &mut obj_marks, &mut obj_work);
            }
        }
        for id in intr.typed_protos.into_iter().chain(intr.typed_ctors) {
            if id != 0 {
                mark_oid(id, &mut obj_marks, &mut obj_work);
            }
        }
        if let Some(cb) = self.rejection_cb {
            mark_oid(cb, &mut obj_marks, &mut obj_work);
        }
        for &id in &self.unhandled_rejections {
            mark_oid(id, &mut obj_marks, &mut obj_work);
        }
        self.template_cache.retain(|_, (weak, _)| weak.strong_count() > 0);
        for &(_, id) in self.template_cache.values() {
            mark_oid(id, &mut obj_marks, &mut obj_work);
        }
        for &v in &self.protected {
            mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
        }
        for &v in &self.gc_roots {
            mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
        }
        for f in &self.frames {
            mark_oid(f.func_obj, &mut obj_marks, &mut obj_work);
            if let Some(eid) = f.env {
                mark_eid(eid, &mut env_marks, &mut env_work);
            }
            for &eid in f.env_stack.iter().flatten() {
                mark_eid(eid, &mut env_marks, &mut env_work);
            }
            mark_val(f.this_val, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
            mark_val(f.new_target, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
            if let Some(ho) = f.home_object {
                mark_oid(ho, &mut obj_marks, &mut obj_work);
            }
            if let Some(g) = f.generator {
                mark_oid(g, &mut obj_marks, &mut obj_work);
            }
        }
        for &v in &self.stack {
            mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
        }
        for &v in &self.locals {
            mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
        }
        for task in &self.microtasks {
            match task {
                Microtask::Reaction { reaction, val, .. } => {
                    mark_val(*val, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                    for id in [reaction.on_fulfilled, reaction.on_rejected, reaction.resolve, reaction.reject].into_iter().flatten() {
                        mark_oid(id, &mut obj_marks, &mut obj_work);
                    }
                }
                Microtask::Job { callback, args } => {
                    mark_oid(*callback, &mut obj_marks, &mut obj_work);
                    for &v in args {
                        mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                    }
                }
                Microtask::ResolveThenable { promise, thenable, then_fn } => {
                    mark_oid(*promise, &mut obj_marks, &mut obj_work);
                    mark_oid(*thenable, &mut obj_marks, &mut obj_work);
                    mark_oid(*then_fn, &mut obj_marks, &mut obj_work);
                }
            }
        }

        let mut weakmaps: Vec<ObjId> = Vec::new();
        let mut weaksets: Vec<ObjId> = Vec::new();
        let mut weakrefs: Vec<ObjId> = Vec::new();
        let mut iterated_collections: HashSet<ObjId> = HashSet::new();
        let mut compactable_collections: Vec<ObjId> = Vec::new();

        loop {
            while !obj_work.is_empty() || !env_work.is_empty() {
                while let Some(oid) = obj_work.pop() {
                    let Some(o) = self.objects.get(oid as usize) else {
                        continue;
                    };
                    if let Some(p) = o.proto() {
                        mark_oid(p, &mut obj_marks, &mut obj_work);
                    }
                    for &v in o.elements() {
                        mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                    }
                    for &e in &o.props {
                        if (e.flags & PROP_DELETED) != 0 {
                            continue;
                        }
                        match e.slot() {
                            PropSlot::Data(v) => {
                                mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                            PropSlot::Accessor { get, set } => {
                                if let Some(g) = get {
                                    mark_oid(g, &mut obj_marks, &mut obj_work);
                                }
                                if let Some(s) = set {
                                    mark_oid(s, &mut obj_marks, &mut obj_work);
                                }
                            }
                        }
                    }
                    for &(_, ps) in o.privates() {
                        match ps {
                            PrivateSlot::Field(v) => {
                                mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                            PrivateSlot::Method(m) => mark_oid(m, &mut obj_marks, &mut obj_work),
                            PrivateSlot::Accessor { get, set } => {
                                if let Some(g) = get {
                                    mark_oid(g, &mut obj_marks, &mut obj_work);
                                }
                                if let Some(s) = set {
                                    mark_oid(s, &mut obj_marks, &mut obj_work);
                                }
                            }
                        }
                    }
                    match &o.kind {
                        ObjectKind::BytecodeFn(bf) => {
                            if let Some(eid) = bf.env() {
                                mark_eid(eid, &mut env_marks, &mut env_work);
                            }
                            if let Some(ho) = bf.home_object() {
                                mark_oid(ho, &mut obj_marks, &mut obj_work);
                            }
                            if let Some(cap) = &bf.captured {
                                mark_val(cap.0, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                mark_val(cap.1, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                        }
                        ObjectKind::BoundFn(b) => {
                            mark_oid(b.target, &mut obj_marks, &mut obj_work);
                            mark_val(b.bound_this, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            for &v in &b.bound_args {
                                mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                        }
                        ObjectKind::BuiltinClosure(cl) => match cl.as_ref() {
                            BuiltinClosure::AsyncStep { gen_obj, .. }
                            | BuiltinClosure::AsyncGenAwait { gen_obj, .. } => {
                                mark_oid(*gen_obj, &mut obj_marks, &mut obj_work);
                            }
                            BuiltinClosure::PromiseResolve { promise, .. }
                            | BuiltinClosure::PromiseReject { promise, .. } => {
                                mark_oid(*promise, &mut obj_marks, &mut obj_work);
                            }
                            BuiltinClosure::PromiseAllElem { values, resolve, .. }
                            | BuiltinClosure::PromiseAllSettledElem { values, resolve, .. } => {
                                mark_oid(*values, &mut obj_marks, &mut obj_work);
                                mark_oid(*resolve, &mut obj_marks, &mut obj_work);
                            }
                            BuiltinClosure::PromiseAnyRejectElem { errors, reject, .. } => {
                                mark_oid(*errors, &mut obj_marks, &mut obj_work);
                                mark_oid(*reject, &mut obj_marks, &mut obj_work);
                            }
                            BuiltinClosure::PromiseFinally { on_finally, .. } => {
                                mark_oid(*on_finally, &mut obj_marks, &mut obj_work);
                            }
                            BuiltinClosure::PromiseFinallyConst { val, .. } => {
                                mark_val(*val, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                            BuiltinClosure::ProxyRevoke { proxy } => {
                                mark_oid(*proxy, &mut obj_marks, &mut obj_work);
                            }
                            BuiltinClosure::IntlBoundFormat { formatter, .. } => {
                                mark_oid(*formatter, &mut obj_marks, &mut obj_work);
                            }
                        },
                        ObjectKind::Promise(pd) => {
                            match pd.state {
                                PromiseState::Fulfilled(v) | PromiseState::Rejected(v) => {
                                    mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                }
                                PromiseState::Pending => {}
                            }
                            for r in &pd.reactions {
                                for id in [r.on_fulfilled, r.on_rejected, r.resolve, r.reject].into_iter().flatten() {
                                    mark_oid(id, &mut obj_marks, &mut obj_work);
                                }
                            }
                        }
                        ObjectKind::Generator(gd) => {
                            if let Some(p) = gd.async_promise {
                                mark_oid(p, &mut obj_marks, &mut obj_work);
                            }
                            if let Some(sf) = &gd.frame {
                                mark_oid(sf.func_obj, &mut obj_marks, &mut obj_work);
                                if let Some(ho) = sf.home_object {
                                    mark_oid(ho, &mut obj_marks, &mut obj_work);
                                }
                                mark_val(sf.this_val, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                mark_val(sf.new_target, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                for &v in sf.locals.iter().chain(sf.expr_stack.iter()) {
                                    mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                }
                                for eid in sf.env.into_iter().chain(sf.env_stack.iter().copied().flatten()) {
                                    mark_eid(eid, &mut env_marks, &mut env_work);
                                }
                            }
                        }
                        ObjectKind::AsyncGenerator(agd) => {
                            for req in &agd.queue {
                                mark_val(req.arg, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                mark_oid(req.promise, &mut obj_marks, &mut obj_work);
                            }
                            if let Some(sf) = &agd.frame {
                                mark_oid(sf.func_obj, &mut obj_marks, &mut obj_work);
                                if let Some(ho) = sf.home_object {
                                    mark_oid(ho, &mut obj_marks, &mut obj_work);
                                }
                                mark_val(sf.this_val, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                mark_val(sf.new_target, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                for &v in sf.locals.iter().chain(sf.expr_stack.iter()) {
                                    mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                }
                                for eid in sf.env.into_iter().chain(sf.env_stack.iter().copied().flatten()) {
                                    mark_eid(eid, &mut env_marks, &mut env_work);
                                }
                            }
                        }
                        ObjectKind::Proxy(p) => {
                            if let Some(t) = p.target {
                                mark_oid(t, &mut obj_marks, &mut obj_work);
                            }
                            if let Some(h) = p.handler {
                                mark_oid(h, &mut obj_marks, &mut obj_work);
                            }
                        }
                        ObjectKind::Map(m) => {
                            if m.entries.len() > 64 && m.live_count * 2 < m.entries.len() {
                                compactable_collections.push(oid);
                            }
                            for entry in m.entries.iter().flatten() {
                                mark_val(entry.1, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                mark_val(entry.2, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                        }
                        ObjectKind::Set(s) => {
                            if s.entries.len() > 64 && s.live_count * 2 < s.entries.len() {
                                compactable_collections.push(oid);
                            }
                            for entry in s.entries.iter().flatten() {
                                mark_val(entry.1, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                        }
                        ObjectKind::MapIter { map, .. } => {
                            iterated_collections.insert(*map);
                            mark_oid(*map, &mut obj_marks, &mut obj_work);
                        }
                        ObjectKind::SetIter { set, .. } => {
                            iterated_collections.insert(*set);
                            mark_oid(*set, &mut obj_marks, &mut obj_work);
                        }
                        ObjectKind::ArrayIter { target, .. } => {
                            mark_oid(*target, &mut obj_marks, &mut obj_work);
                        }
                        ObjectKind::RegExpStringIter(rsi) => {
                            mark_oid(rsi.regexp, &mut obj_marks, &mut obj_work);
                            mark_val(rsi.str_val, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                        }
                        ObjectKind::WeakMap(_) => weakmaps.push(oid),
                        ObjectKind::WeakSet(_) => weaksets.push(oid),
                        ObjectKind::WeakRef(_) => weakrefs.push(oid),
                        ObjectKind::BigIntBox(bid) => {
                            if let Some(m) = big_marks.get_mut(*bid as usize) {
                                *m = true;
                            }
                        }
                        ObjectKind::ArrayBuffer(b) | ObjectKind::SharedArrayBuffer(b) => {
                            if let Some(m) = buf_marks.get_mut(*b as usize) {
                                *m = true;
                            }
                        }
                        ObjectKind::TypedArray(ta) => {
                            if let Some(m) = buf_marks.get_mut(ta.buf as usize) {
                                *m = true;
                            }
                        }
                        ObjectKind::DataView(dv) => {
                            if let Some(m) = buf_marks.get_mut(dv.buf as usize) {
                                *m = true;
                            }
                        }
                        _ => {}
                    }
                }

                while let Some(eid) = env_work.pop() {
                    let Some(e) = self.envs.get(eid as usize) else {
                        continue;
                    };
                    if let Some(p) = e.parent {
                        mark_eid(p, &mut env_marks, &mut env_work);
                    }
                    match &e.kind {
                        EnvKind::Declarative(slots) => {
                            for &v in slots {
                                mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                            }
                        }
                        EnvKind::With(o) => {
                            mark_oid(*o, &mut obj_marks, &mut obj_work);
                        }
                    }
                }
            }

            let mut ephemeron_added = false;
            for &wm_oid in &weakmaps {
                if let Some(o) = self.objects.get(wm_oid as usize) {
                    if let ObjectKind::WeakMap(wm) = &o.kind {
                        for (&k, &v) in wm.iter() {
                            if obj_marks.get(k as usize).copied().unwrap_or(false) {
                                let before = obj_work.len();
                                mark_val(v, &mut obj_marks, &mut obj_work, &mut str_marks, &mut big_marks);
                                if obj_work.len() > before {
                                    ephemeron_added = true;
                                }
                            }
                        }
                    }
                }
            }

            if !ephemeron_added {
                break;
            }
        }

        for wm_oid in weakmaps {
            if let Some(o) = self.objects.get_mut(wm_oid as usize) {
                if let ObjectKind::WeakMap(wm) = &mut o.kind {
                    wm.retain(|&k, _| obj_marks.get(k as usize).copied().unwrap_or(false));
                }
            }
        }
        for ws_oid in weaksets {
            if let Some(o) = self.objects.get_mut(ws_oid as usize) {
                if let ObjectKind::WeakSet(ws) = &mut o.kind {
                    ws.retain(|&k| obj_marks.get(k as usize).copied().unwrap_or(false));
                }
            }
        }
        for wr_oid in weakrefs {
            if let Some(o) = self.objects.get_mut(wr_oid as usize) {
                if let ObjectKind::WeakRef(target) = &mut o.kind {
                    if let Some(k) = *target {
                        if !obj_marks.get(k as usize).copied().unwrap_or(false) {
                            *target = None;
                        }
                    }
                }
            }
        }

        for &cid in &self.active_collection_iters {
            iterated_collections.insert(cid);
        }
        for cid in compactable_collections {
            if !iterated_collections.contains(&cid) {
                if let Some(o) = self.objects.get_mut(cid as usize) {
                    match &mut o.kind {
                        ObjectKind::Map(m) => m.compact(),
                        ObjectKind::Set(s) => s.compact(),
                        _ => {}
                    }
                }
            }
        }

        self.const_str_cache.clear();
        if self.const_str_cache.capacity() > 256 {
            self.const_str_cache.shrink_to_fit();
        }

        self.loop_counts.clear();
        if self.loop_counts.capacity() > 256 {
            self.loop_counts.shrink_to_fit();
        }

        let (live_objs, freed_objs) = self.objects.sweep(1, &obj_marks);
        let (_, freed_envs) = self.envs.sweep(0, &env_marks);
        let (_, freed_strs) = self.strings.sweep(IMMORTAL_STR_COUNT, &str_marks);

        for page in self.objects.pages.iter_mut().flatten() {
            for slot in page.iter_mut().flatten() {
                if slot.props.capacity() > slot.props.len() + 1 {
                    slot.props.shrink_to_fit();
                }
                if let Some(e) = &mut slot.elements {
                    if e.capacity() > e.len() * 2 + 8 {
                        e.shrink_to_fit();
                    }
                }
            }
        }

        let mut freed_bigs = 0usize;
        for i in 1..self.bigints.len() {
            if !big_marks[i] && self.bigints[i].is_some() {
                self.bigints[i] = None;
                freed_bigs += 1;
            }
        }
        while self.bigints.len() > 1 && self.bigints.last().is_some_and(Option::is_none) {
            self.bigints.pop();
        }
        if self.bigints.capacity() > self.bigints.len() * 2 + 64 {
            self.bigints.shrink_to_fit();
        }
        self.free_bigints.clear();
        for i in (1..self.bigints.len()).rev() {
            if self.bigints[i].is_none() {
                self.free_bigints.push(i as BigIntId);
            }
        }
        if self.free_bigints.capacity() > self.free_bigints.len() * 2 + 64 {
            self.free_bigints.shrink_to_fit();
        }

        let mut freed_bufs = 0usize;
        for i in 0..self.buffers.len() {
            if !buf_marks[i] && self.buffers[i].is_some() {
                self.buffers[i] = None;
                freed_bufs += 1;
            }
        }
        while self.buffers.last().is_some_and(Option::is_none) {
            self.buffers.pop();
        }
        if self.buffers.capacity() > self.buffers.len() * 2 + 64 {
            self.buffers.shrink_to_fit();
        }
        self.free_buffers.clear();
        for i in (0..self.buffers.len()).rev() {
            if self.buffers[i].is_none() {
                self.free_buffers.push(i as BufId);
            }
        }
        if self.free_buffers.capacity() > self.free_buffers.len() * 2 + 64 {
            self.free_buffers.shrink_to_fit();
        }

        self.gc_threshold = live_objs.clamp(12_288, 32_768);

        let total_freed = freed_objs + freed_envs + freed_strs + freed_bigs + freed_bufs;
        if total_freed >= 16_384 {
            crate::collect_memory(true);
        } else if total_freed >= 4_096 {
            crate::collect_memory(false);
        }
    }
}

#[inline]
pub fn f64_to_int32(n: f64) -> i32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let int = n.trunc();
    let m = int.rem_euclid(4294967296.0);
    if m >= 2147483648.0 {
        (m - 4294967296.0) as i32
    } else {
        m as i32
    }
}

pub fn js_pow(base: f64, exp: f64) -> f64 {
    if exp.is_nan() {
        return f64::NAN;
    }
    if exp == 0.0 {
        return 1.0;
    }
    if base.is_nan() {
        return f64::NAN;
    }
    if exp.is_infinite() && base.abs() == 1.0 {
        return f64::NAN;
    }
    base.powf(exp)
}

pub fn parse_js_number(s: &str) -> f64 {
    let s = s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '\u{feff}' | '\u{00a0}' | '\u{2028}' | '\u{2029}')
    });
    if s.is_empty() {
        return 0.0;
    }
    if s == "Infinity" || s == "+Infinity" {
        return f64::INFINITY;
    }
    if s == "-Infinity" {
        return f64::NEG_INFINITY;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return parse_radix_f64(hex, 16).unwrap_or(f64::NAN);
    }
    if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        return parse_radix_f64(bin, 2).unwrap_or(f64::NAN);
    }
    if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        return parse_radix_f64(oct, 8).unwrap_or(f64::NAN);
    }
    if s.eq_ignore_ascii_case("inf") || s.eq_ignore_ascii_case("+inf") || s.eq_ignore_ascii_case("-inf") || s.eq_ignore_ascii_case("nan") {
        return f64::NAN;
    }
    s.parse::<f64>().unwrap_or(f64::NAN)
}

pub fn parse_radix_f64(s: &str, radix: u32) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let mut acc = 0.0f64;
    for c in s.chars() {
        let d = c.to_digit(radix)?;
        acc = acc * (radix as f64) + (d as f64);
    }
    Some(acc)
}

pub fn parse_js_bigint(s: &str) -> Option<BigInt> {
    if s.is_empty() {
        return Some(BigInt::zero());
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return BigInt::parse_bytes(hex.as_bytes(), 16);
    }
    if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        return BigInt::parse_bytes(bin.as_bytes(), 2);
    }
    if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        return BigInt::parse_bytes(oct.as_bytes(), 8);
    }
    BigInt::parse_bytes(s.as_bytes(), 10)
}

pub fn format_js_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n == f64::INFINITY {
        return "Infinity".to_string();
    }
    if n == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    let abs = n.abs();
    if abs >= 1e21 || abs < 1e-6 {
        let exp = abs.log10().floor() as i32;
        let s = format!("{:e}", n);
        if let Some((mant, e)) = s.split_once('e') {
            let e_num: i32 = e.parse().unwrap_or(exp);
            let sign_char = if e_num >= 0 { '+' } else { '-' };
            return format!("{mant}e{sign_char}{}", e_num.abs());
        }
    }
    n.to_string()
}

fn f16_to_f64(bits: u16) -> f64 {
    let sign = ((bits >> 15) & 1) as u64;
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x3ff) as u64;
    if exp == 0 {
        if frac == 0 {
            return if sign != 0 { -0.0 } else { 0.0 };
        }
        let v = (frac as f64) * 2.0f64.powi(-24);
        return if sign != 0 { -v } else { v };
    }
    if exp == 31 {
        if frac == 0 {
            return if sign != 0 { f64::NEG_INFINITY } else { f64::INFINITY };
        }
        return f64::NAN;
    }
    let f64_exp = ((exp - 15 + 1023) as u64) << 52;
    let f64_frac = frac << 42;
    f64::from_bits((sign << 63) | f64_exp | f64_frac)
}

fn f64_to_f16(n: f64) -> u16 {
    let f = n as f32;
    let b = f.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let frac = b & 0x7fffff;
    if f.is_nan() {
        return 0x7e00;
    }
    if exp >= 31 {
        return sign | 0x7c00;
    }
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        let m = (frac | 0x800000) >> (1 - exp + 13);
        return sign | (m as u16);
    }
    sign | ((exp as u16) << 10) | ((frac >> 13) as u16)
}
