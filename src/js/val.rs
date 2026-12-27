#![allow(dead_code)]
use num_bigint::BigInt;
use std::sync::Arc;

pub type Val = u64;
pub type Obj = u64;
pub type ObjId = u32;
pub type StrId = u32;
pub type SymId = u32;
pub type BigIntId = u32;
pub type EnvId = u32;
pub type BufId = u32;

pub const CANON_NAN: u64 = 0x7ff8_0000_0000_0000;
pub const NON_NUM_MASK: u64 = 0xfff8_0000_0000_0000;
pub const TAG_MASK: u64 = 0xffff_0000_0000_0000;
pub const PAYLOAD_MASK: u64 = 0x0000_ffff_ffff_ffff;

pub const TAG_UNDEFINED: u64 = 0xfff8_0000_0000_0000;
pub const TAG_NULL: u64 = 0xfff9_0000_0000_0000;
pub const TAG_BOOL: u64 = 0xfffa_0000_0000_0000;
pub const TAG_STR: u64 = 0xfffb_0000_0000_0000;
pub const TAG_SYM: u64 = 0xfffc_0000_0000_0000;
pub const TAG_BIGINT: u64 = 0xfffd_0000_0000_0000;
pub const TAG_OBJ: u64 = 0xfffe_0000_0000_0000;
pub const TAG_SPECIAL: u64 = 0xffff_0000_0000_0000;

pub const VAL_UNDEFINED: Val = TAG_UNDEFINED;
pub const VAL_NULL: Val = TAG_NULL;
pub const VAL_FALSE: Val = TAG_BOOL;
pub const VAL_TRUE: Val = TAG_BOOL | 1;
pub const VAL_EMPTY: Val = TAG_SPECIAL;
pub const VAL_TDZ: Val = TAG_SPECIAL | 1;
pub const VAL_NO_EXC: Val = TAG_SPECIAL | 2;

#[inline(always)]
pub fn val_num(n: f64) -> Val {
    if n.is_nan() {
        CANON_NAN
    } else {
        n.to_bits()
    }
}

#[inline(always)]
pub fn val_bool(b: bool) -> Val {
    if b { VAL_TRUE } else { VAL_FALSE }
}

#[inline(always)]
pub fn val_str(id: StrId) -> Val {
    TAG_STR | (id as u64)
}

#[inline(always)]
pub fn val_sym(id: SymId) -> Val {
    TAG_SYM | (id as u64)
}

#[inline(always)]
pub fn val_bigint(id: BigIntId) -> Val {
    TAG_BIGINT | (id as u64)
}

#[inline(always)]
pub fn val_obj(id: ObjId) -> Val {
    TAG_OBJ | (id as u64)
}

pub trait ValExt: Copy {
    fn is_num(self) -> bool;
    fn as_num(self) -> Option<f64>;
    fn is_undef(self) -> bool;
    fn is_null(self) -> bool;
    fn is_nullish(self) -> bool;
    fn is_bool(self) -> bool;
    fn as_bool(self) -> Option<bool>;
    fn is_str(self) -> bool;
    fn as_str(self) -> Option<StrId>;
    fn is_sym(self) -> bool;
    fn as_sym(self) -> Option<SymId>;
    fn is_bigint(self) -> bool;
    fn as_bigint(self) -> Option<BigIntId>;
    fn is_obj(self) -> bool;
    fn as_obj(self) -> Option<ObjId>;
    fn is_empty(self) -> bool;
    fn is_tdz(self) -> bool;
    fn is_primitive(self) -> bool;
}

impl ValExt for Val {
    #[inline(always)]
    fn is_num(self) -> bool {
        (self & NON_NUM_MASK) != NON_NUM_MASK
    }
    #[inline(always)]
    fn as_num(self) -> Option<f64> {
        self.is_num().then(|| f64::from_bits(self))
    }
    #[inline(always)]
    fn is_undef(self) -> bool {
        self == VAL_UNDEFINED
    }
    #[inline(always)]
    fn is_null(self) -> bool {
        self == VAL_NULL
    }
    #[inline(always)]
    fn is_nullish(self) -> bool {
        self == VAL_UNDEFINED || self == VAL_NULL
    }
    #[inline(always)]
    fn is_bool(self) -> bool {
        (self & TAG_MASK) == TAG_BOOL
    }
    #[inline(always)]
    fn as_bool(self) -> Option<bool> {
        self.is_bool().then_some((self & 1) != 0)
    }
    #[inline(always)]
    fn is_str(self) -> bool {
        (self & TAG_MASK) == TAG_STR
    }
    #[inline(always)]
    fn as_str(self) -> Option<StrId> {
        self.is_str().then_some((self & PAYLOAD_MASK) as StrId)
    }
    #[inline(always)]
    fn is_sym(self) -> bool {
        (self & TAG_MASK) == TAG_SYM
    }
    #[inline(always)]
    fn as_sym(self) -> Option<SymId> {
        self.is_sym().then_some((self & PAYLOAD_MASK) as SymId)
    }
    #[inline(always)]
    fn is_bigint(self) -> bool {
        (self & TAG_MASK) == TAG_BIGINT
    }
    #[inline(always)]
    fn as_bigint(self) -> Option<BigIntId> {
        self.is_bigint().then_some((self & PAYLOAD_MASK) as BigIntId)
    }
    #[inline(always)]
    fn is_obj(self) -> bool {
        (self & TAG_MASK) == TAG_OBJ
    }
    #[inline(always)]
    fn as_obj(self) -> Option<ObjId> {
        self.is_obj().then_some((self & PAYLOAD_MASK) as ObjId)
    }
    #[inline(always)]
    fn is_empty(self) -> bool {
        self == VAL_EMPTY
    }
    #[inline(always)]
    fn is_tdz(self) -> bool {
        self == VAL_TDZ
    }
    #[inline(always)]
    fn is_primitive(self) -> bool {
        !self.is_obj()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Atom(pub u32);

pub const ATOM_EMPTY: Atom = Atom(0);
pub const ATOM_PROTOTYPE: Atom = Atom(1);
pub const ATOM_CONSTRUCTOR: Atom = Atom(2);
pub const ATOM_LENGTH: Atom = Atom(3);
pub const ATOM_NAME: Atom = Atom(4);
pub const ATOM_MESSAGE: Atom = Atom(5);
pub const ATOM_STACK: Atom = Atom(6);
pub const ATOM_CAUSE: Atom = Atom(7);
pub const ATOM_TO_STRING: Atom = Atom(8);
pub const ATOM_VALUE_OF: Atom = Atom(9);
pub const ATOM_THEN: Atom = Atom(10);
pub const ATOM_NEXT: Atom = Atom(11);
pub const ATOM_RETURN: Atom = Atom(12);
pub const ATOM_THROW: Atom = Atom(13);
pub const ATOM_VALUE: Atom = Atom(14);
pub const ATOM_DONE: Atom = Atom(15);
pub const ATOM_PROTO: Atom = Atom(16);
pub const ATOM_CALLEE: Atom = Atom(17);
pub const ATOM_ARGUMENTS: Atom = Atom(18);
pub const ATOM_RAW: Atom = Atom(19);
pub const ATOM_DEFAULT: Atom = Atom(20);
pub const ATOM_SOURCE: Atom = Atom(21);
pub const ATOM_FLAGS: Atom = Atom(22);
pub const ATOM_LAST_INDEX: Atom = Atom(23);
pub const ATOM_INDEX: Atom = Atom(24);
pub const ATOM_INPUT: Atom = Atom(25);
pub const ATOM_GROUPS: Atom = Atom(26);
pub const ATOM_INDICES: Atom = Atom(27);
pub const ATOM_GET: Atom = Atom(28);
pub const ATOM_SET: Atom = Atom(29);
pub const ATOM_WRITABLE: Atom = Atom(30);
pub const ATOM_ENUMERABLE: Atom = Atom(31);
pub const ATOM_CONFIGURABLE: Atom = Atom(32);
pub const ATOM_APPLY: Atom = Atom(33);
pub const ATOM_CONSTRUCT: Atom = Atom(34);
pub const ATOM_HAS: Atom = Atom(35);
pub const ATOM_DELETE_PROPERTY: Atom = Atom(36);
pub const ATOM_OWN_KEYS: Atom = Atom(37);
pub const ATOM_GET_OWN_PROPERTY_DESCRIPTOR: Atom = Atom(38);
pub const ATOM_DEFINE_PROPERTY: Atom = Atom(39);
pub const ATOM_GET_PROTOTYPE_OF: Atom = Atom(40);
pub const ATOM_SET_PROTOTYPE_OF: Atom = Atom(41);
pub const ATOM_IS_EXTENSIBLE: Atom = Atom(42);
pub const ATOM_PREVENT_EXTENSIONS: Atom = Atom(43);
pub const ATOM_SIZE: Atom = Atom(44);
pub const ATOM_BUFFER: Atom = Atom(45);
pub const ATOM_BYTE_LENGTH: Atom = Atom(46);
pub const ATOM_BYTE_OFFSET: Atom = Atom(47);
pub const ATOM_TO_JSON: Atom = Atom(48);
pub const ATOM_FINALLY: Atom = Atom(49);
pub const ATOM_CATCH: Atom = Atom(50);

pub const PREDEFINED_ATOMS: &[&str] = &[
    "",
    "prototype",
    "constructor",
    "length",
    "name",
    "message",
    "stack",
    "cause",
    "toString",
    "valueOf",
    "then",
    "next",
    "return",
    "throw",
    "value",
    "done",
    "__proto__",
    "callee",
    "arguments",
    "raw",
    "default",
    "source",
    "flags",
    "lastIndex",
    "index",
    "input",
    "groups",
    "indices",
    "get",
    "set",
    "writable",
    "enumerable",
    "configurable",
    "apply",
    "construct",
    "has",
    "deleteProperty",
    "ownKeys",
    "getOwnPropertyDescriptor",
    "defineProperty",
    "getPrototypeOf",
    "setPrototypeOf",
    "isExtensible",
    "preventExtensions",
    "size",
    "buffer",
    "byteLength",
    "byteOffset",
    "toJSON",
    "finally",
    "catch",
];

pub const SYM_ITERATOR: SymId = 1;
pub const SYM_ASYNC_ITERATOR: SymId = 2;
pub const SYM_TO_STRING_TAG: SymId = 3;
pub const SYM_HAS_INSTANCE: SymId = 4;
pub const SYM_TO_PRIMITIVE: SymId = 5;
pub const SYM_SPECIES: SymId = 6;
pub const SYM_IS_CONCAT_SPREADABLE: SymId = 7;
pub const SYM_UNSCOPABLES: SymId = 8;
pub const SYM_MATCH: SymId = 9;
pub const SYM_MATCH_ALL: SymId = 10;
pub const SYM_REPLACE: SymId = 11;
pub const SYM_SEARCH: SymId = 12;
pub const SYM_SPLIT: SymId = 13;

pub const STR_EMPTY: StrId = 0;
pub const STR_UNDEFINED: StrId = 1;
pub const STR_NULL: StrId = 2;
pub const STR_TRUE: StrId = 3;
pub const STR_FALSE: StrId = 4;
pub const STR_OBJECT: StrId = 5;
pub const STR_BOOLEAN: StrId = 6;
pub const STR_NUMBER: StrId = 7;
pub const STR_STRING: StrId = 8;
pub const STR_FUNCTION: StrId = 9;
pub const STR_SYMBOL: StrId = 10;
pub const STR_BIGINT: StrId = 11;
pub const STR_NAN: StrId = 12;
pub const STR_INFINITY: StrId = 13;
pub const STR_NEG_INFINITY: StrId = 14;
pub const STR_ZERO: StrId = 15;

pub const IMMORTAL_STRINGS: &[&str] = &[
    "",
    "undefined",
    "null",
    "true",
    "false",
    "object",
    "boolean",
    "number",
    "string",
    "function",
    "symbol",
    "bigint",
    "NaN",
    "Infinity",
    "-Infinity",
    "0",
];
pub const IMMORTAL_STR_COUNT: usize = IMMORTAL_STRINGS.len();

pub struct AtomTable {
    pub strings: Vec<Arc<[u16]>>,
    pub slots: Vec<u32>,
}

impl AtomTable {
    #[inline]
    fn hash_utf16(s: &[u16]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &u in s {
            h ^= u as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h
    }

    pub fn new() -> Self {
        let mut t = AtomTable {
            strings: Vec::with_capacity(256),
            slots: vec![0u32; 256],
        };
        for (i, s) in PREDEFINED_ATOMS.iter().enumerate() {
            let a = t.intern_str(s);
            debug_assert_eq!(a.0 as usize, i);
        }
        t
    }

    fn grow_slots(&mut self) {
        let new_cap = (self.slots.len() * 2).max(256);
        let mask = new_cap - 1;
        let mut new_slots = vec![0u32; new_cap];
        for (idx, s) in self.strings.iter().enumerate() {
            let mut pos = (Self::hash_utf16(s) as usize) & mask;
            while new_slots[pos] != 0 {
                pos = (pos + 1) & mask;
            }
            new_slots[pos] = (idx as u32) + 1;
        }
        self.slots = new_slots;
    }

    pub fn intern_utf16(&mut self, s: &[u16]) -> Atom {
        let h = Self::hash_utf16(s);
        let mask = self.slots.len() - 1;
        let mut pos = (h as usize) & mask;
        loop {
            let entry = self.slots[pos];
            if entry == 0 {
                break;
            }
            let idx = entry - 1;
            if self.strings[idx as usize].as_ref() == s {
                return Atom(idx);
            }
            pos = (pos + 1) & mask;
        }
        if self.strings.len() * 10 >= self.slots.len() * 7 {
            self.grow_slots();
            let mask = self.slots.len() - 1;
            pos = (h as usize) & mask;
            while self.slots[pos] != 0 {
                pos = (pos + 1) & mask;
            }
        }
        let a = Atom(self.strings.len() as u32);
        self.strings.push(Arc::from(s));
        self.slots[pos] = a.0 + 1;
        a
    }

    pub fn intern_arc(&mut self, arc: Arc<[u16]>) -> Atom {
        let h = Self::hash_utf16(arc.as_ref());
        let mask = self.slots.len() - 1;
        let mut pos = (h as usize) & mask;
        loop {
            let entry = self.slots[pos];
            if entry == 0 {
                break;
            }
            let idx = entry - 1;
            if self.strings[idx as usize].as_ref() == arc.as_ref() {
                return Atom(idx);
            }
            pos = (pos + 1) & mask;
        }
        if self.strings.len() * 10 >= self.slots.len() * 7 {
            self.grow_slots();
            let mask = self.slots.len() - 1;
            pos = (h as usize) & mask;
            while self.slots[pos] != 0 {
                pos = (pos + 1) & mask;
            }
        }
        let a = Atom(self.strings.len() as u32);
        self.strings.push(arc);
        self.slots[pos] = a.0 + 1;
        a
    }

    pub fn intern_str(&mut self, s: &str) -> Atom {
        if s.len() <= 64 {
            let mut buf = [0u16; 64];
            let mut n = 0;
            for u in s.encode_utf16() {
                buf[n] = u;
                n += 1;
            }
            return self.intern_utf16(&buf[..n]);
        }
        let u: Vec<u16> = s.encode_utf16().collect();
        self.intern_utf16(&u)
    }

    pub fn get(&self, a: Atom) -> &[u16] {
        &self.strings[a.0 as usize]
    }

    pub fn get_arc(&self, a: Atom) -> Arc<[u16]> {
        self.strings[a.0 as usize].clone()
    }

    pub fn lookup_latin1(&self, bytes: &[u8]) -> Option<Atom> {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        let mask = self.slots.len() - 1;
        let mut pos = (h as usize) & mask;
        loop {
            let entry = self.slots[pos];
            if entry == 0 {
                return None;
            }
            let idx = entry - 1;
            let s = self.strings[idx as usize].as_ref();
            if s.len() == bytes.len() && s.iter().zip(bytes).all(|(&u, &b)| u == b as u16) {
                return Some(Atom(idx));
            }
            pos = (pos + 1) & mask;
        }
    }

    pub fn lookup_utf16(&self, s: &[u16]) -> Option<Atom> {
        let mask = self.slots.len() - 1;
        let mut pos = (Self::hash_utf16(s) as usize) & mask;
        loop {
            let entry = self.slots[pos];
            if entry == 0 {
                return None;
            }
            let idx = entry - 1;
            if self.strings[idx as usize].as_ref() == s {
                return Some(Atom(idx));
            }
            pos = (pos + 1) & mask;
        }
    }

    pub fn lookup_u32(&self, idx: u32) -> Option<Atom> {
        let mut buf = [0u16; 10];
        let mut n = idx;
        let mut pos = 10usize;
        loop {
            pos -= 1;
            buf[pos] = (b'0' + (n % 10) as u8) as u16;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.lookup_utf16(&buf[pos..])
    }

    pub fn intern_u32(&mut self, idx: u32) -> Atom {
        let mut buf = [0u16; 10];
        let mut n = idx;
        let mut pos = 10usize;
        loop {
            pos -= 1;
            buf[pos] = (b'0' + (n % 10) as u8) as u16;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        self.intern_utf16(&buf[pos..])
    }

    pub fn to_utf8(&self, a: Atom) -> String {
        String::from_utf16_lossy(self.get(a))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PropKey {
    Atom(Atom),
    Sym(SymId),
}

pub const PROP_WRITABLE: u8 = 1;
pub const PROP_ENUMERABLE: u8 = 2;
pub const PROP_CONFIGURABLE: u8 = 4;
pub const PROP_DELETED: u8 = 8;
pub const PROP_ACCESSOR: u8 = 16;
pub const PROP_KEY_SYM: u8 = 32;
pub const PROP_DEFAULT: u8 = PROP_WRITABLE | PROP_ENUMERABLE | PROP_CONFIGURABLE;
pub const PROP_METHOD: u8 = PROP_WRITABLE | PROP_CONFIGURABLE;

#[derive(Clone, Copy, Debug)]
pub enum PropSlot {
    Data(Val),
    Accessor { get: Option<ObjId>, set: Option<ObjId> },
}

#[derive(Clone, Copy, Debug)]
pub struct PropEntry {
    pub raw_val: u64,
    pub key_id: u32,
    pub flags: u8,
}

impl PropEntry {
    #[inline(always)]
    pub fn new(key: PropKey, slot: PropSlot, flags: u8) -> Self {
        let (key_id, key_flag) = match key {
            PropKey::Atom(a) => (a.0, 0),
            PropKey::Sym(s) => (s, PROP_KEY_SYM),
        };
        let (raw_val, acc_flag) = match slot {
            PropSlot::Data(v) => (v, 0),
            PropSlot::Accessor { get, set } => {
                let g = get.unwrap_or(0) as u64;
                let s = set.unwrap_or(0) as u64;
                (g | (s << 32), PROP_ACCESSOR)
            }
        };
        PropEntry {
            raw_val,
            key_id,
            flags: (flags & !(PROP_ACCESSOR | PROP_KEY_SYM)) | key_flag | acc_flag,
        }
    }

    #[inline(always)]
    pub fn key(self) -> PropKey {
        if (self.flags & PROP_KEY_SYM) != 0 {
            PropKey::Sym(self.key_id)
        } else {
            PropKey::Atom(Atom(self.key_id))
        }
    }

    #[inline(always)]
    pub fn slot(self) -> PropSlot {
        if (self.flags & PROP_ACCESSOR) != 0 {
            let g = (self.raw_val & 0xffff_ffff) as ObjId;
            let s = (self.raw_val >> 32) as ObjId;
            PropSlot::Accessor {
                get: (g != 0).then_some(g),
                set: (s != 0).then_some(s),
            }
        } else {
            PropSlot::Data(self.raw_val)
        }
    }

    #[inline(always)]
    pub fn set_slot(&mut self, slot: PropSlot) {
        match slot {
            PropSlot::Data(v) => {
                self.raw_val = v;
                self.flags &= !PROP_ACCESSOR;
            }
            PropSlot::Accessor { get, set } => {
                let g = get.unwrap_or(0) as u64;
                let s = set.unwrap_or(0) as u64;
                self.raw_val = g | (s << 32);
                self.flags |= PROP_ACCESSOR;
            }
        }
    }

    #[inline(always)]
    pub fn set_attr_flags(&mut self, flags: u8) {
        self.flags = (self.flags & (PROP_ACCESSOR | PROP_KEY_SYM))
            | (flags & !(PROP_ACCESSOR | PROP_KEY_SYM));
    }

    #[inline(always)]
    pub fn is_data(self) -> bool {
        (self.flags & PROP_ACCESSOR) == 0
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PrivateSlot {
    Field(Val),
    Method(ObjId),
    Accessor { get: Option<ObjId>, set: Option<ObjId> },
}

#[derive(Clone)]
pub struct AlignedBuffer {
    pub words: Vec<u64>,
    pub byte_len: usize,
    pub detached: bool,
}

impl AlignedBuffer {
    pub fn new(byte_len: usize) -> Self {
        let word_len = byte_len.div_ceil(8);
        AlignedBuffer {
            words: if word_len == 0 {
                Vec::new()
            } else {
                vec![0u64; word_len]
            },
            byte_len,
            detached: false,
        }
    }

    pub fn from_slice(bytes: &[u8]) -> Self {
        let mut b = Self::new(bytes.len());
        if !bytes.is_empty() {
            b.as_bytes_mut().copy_from_slice(bytes);
        }
        b
    }

    pub fn as_ptr(&self) -> *const u8 {
        self.words.as_ptr() as *const u8
    }

    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.words.as_mut_ptr() as *mut u8
    }

    pub fn as_bytes(&self) -> &[u8] {
        if self.detached || self.byte_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.as_ptr(), self.byte_len) }
        }
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        if self.detached || self.byte_len == 0 {
            &mut []
        } else {
            let len = self.byte_len;
            unsafe { std::slice::from_raw_parts_mut(self.as_mut_ptr(), len) }
        }
    }

    pub fn detach(&mut self) -> AlignedBuffer {
        let words = std::mem::take(&mut self.words);
        let byte_len = std::mem::replace(&mut self.byte_len, 0);
        self.detached = true;
        AlignedBuffer {
            words,
            byte_len,
            detached: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TypedKind {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float16,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

impl TypedKind {
    pub fn elem_size(self) -> usize {
        match self {
            TypedKind::Int8 | TypedKind::Uint8 | TypedKind::Uint8Clamped => 1,
            TypedKind::Int16 | TypedKind::Uint16 | TypedKind::Float16 => 2,
            TypedKind::Int32 | TypedKind::Uint32 | TypedKind::Float32 => 4,
            TypedKind::Float64 | TypedKind::BigInt64 | TypedKind::BigUint64 => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TypedKind::Int8 => "Int8Array",
            TypedKind::Uint8 => "Uint8Array",
            TypedKind::Uint8Clamped => "Uint8ClampedArray",
            TypedKind::Int16 => "Int16Array",
            TypedKind::Uint16 => "Uint16Array",
            TypedKind::Int32 => "Int32Array",
            TypedKind::Uint32 => "Uint32Array",
            TypedKind::Float16 => "Float16Array",
            TypedKind::Float32 => "Float32Array",
            TypedKind::Float64 => "Float64Array",
            TypedKind::BigInt64 => "BigInt64Array",
            TypedKind::BigUint64 => "BigUint64Array",
        }
    }

    pub fn from_c_kind(kind: i32) -> Self {
        match kind {
            0 => TypedKind::Int8,
            1 => TypedKind::Int16,
            2 => TypedKind::Int32,
            3 => TypedKind::Uint8,
            4 => TypedKind::Uint8Clamped,
            5 => TypedKind::Uint16,
            6 => TypedKind::Uint32,
            7 => TypedKind::Float32,
            8 => TypedKind::Float64,
            9 => TypedKind::BigInt64,
            10 => TypedKind::BigUint64,
            _ => TypedKind::Uint8,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum MapKey {
    Undef,
    Null,
    Bool(bool),
    NumBits(u64),
    Str(Arc<[u16]>),
    Sym(SymId),
    Big(Arc<BigInt>),
    Obj(ObjId),
}

#[inline]
pub fn parse_array_index_utf16(s: &[u16]) -> Option<u32> {
    if s.is_empty() || s.len() > 10 {
        return None;
    }
    if s.len() > 1 && s[0] == b'0' as u16 {
        return None;
    }
    let mut n: u64 = 0;
    for &c in s {
        if !(b'0' as u16..=b'9' as u16).contains(&c) {
            return None;
        }
        n = n * 10 + (c - b'0' as u16) as u64;
    }
    if n < (u32::MAX as u64) {
        Some(n as u32)
    } else {
        None
    }
}
