#![allow(dead_code)]
use crate::js::val::{Atom, Val};
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::marker::PhantomData;
use std::mem::{ManuallyDrop, align_of, size_of};
use std::ops::Deref;
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering, fence};

const SHARED_STR_UTF16_BIT: u32 = 1 << 31;
const SHARED_STR_LEN_MASK: u32 = 0x7fff_ffff;

pub struct SharedStr {
    ptr: NonNull<u8>,
}

unsafe impl Send for SharedStr {}
unsafe impl Sync for SharedStr {}

impl SharedStr {
    #[inline]
    fn layout_for(meta: u32) -> Layout {
        let len = (meta & SHARED_STR_LEN_MASK) as usize;
        let byte_len = if (meta & SHARED_STR_UTF16_BIT) != 0 {
            len.checked_mul(2).expect("SharedStr size overflow")
        } else {
            len
        };
        let total = 8usize
            .checked_add(byte_len)
            .expect("SharedStr size overflow");
        Layout::from_size_align(total, align_of::<AtomicU32>())
            .expect("SharedStr layout overflow")
    }

    fn alloc_raw(meta: u32) -> NonNull<u8> {
        let layout = Self::layout_for(meta);
        let raw = unsafe { alloc(layout) };
        let Some(ptr) = NonNull::new(raw) else {
            handle_alloc_error(layout);
        };
        unsafe {
            ptr.as_ptr().cast::<AtomicU32>().write(AtomicU32::new(1));
            ptr.as_ptr().add(4).cast::<u32>().write(meta);
        }
        ptr
    }

    #[inline(always)]
    fn meta(&self) -> u32 {
        unsafe { self.ptr.as_ptr().add(4).cast::<u32>().read() }
    }

    fn from_latin1_bytes(bytes: &[u8]) -> Self {
        assert!(
            bytes.len() <= SHARED_STR_LEN_MASK as usize,
            "SharedStr length overflow"
        );
        let meta = bytes.len() as u32;
        let ptr = Self::alloc_raw(meta);
        if !bytes.is_empty() {
            unsafe {
                ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr().add(8), bytes.len());
            }
        }
        Self { ptr }
    }

    pub fn from_str(s: &str) -> Self {
        if s.is_ascii() {
            return Self::from_latin1_bytes(s.as_bytes());
        }
        let mut is_latin1 = true;
        let mut len_u16 = 0usize;
        for ch in s.chars() {
            if (ch as u32) > 0xFF {
                is_latin1 = false;
            }
            len_u16 += ch.len_utf16();
        }
        assert!(
            len_u16 <= SHARED_STR_LEN_MASK as usize,
            "SharedStr length overflow"
        );
        if is_latin1 {
            let meta = len_u16 as u32;
            let ptr = Self::alloc_raw(meta);
            unsafe {
                let dst = ptr.as_ptr().add(8);
                for (i, ch) in s.chars().enumerate() {
                    dst.add(i).write(ch as u8);
                }
            }
            Self { ptr }
        } else {
            let meta = SHARED_STR_UTF16_BIT | (len_u16 as u32);
            let ptr = Self::alloc_raw(meta);
            unsafe {
                let dst = ptr.as_ptr().add(8).cast::<u16>();
                let mut i = 0usize;
                for u in s.encode_utf16() {
                    dst.add(i).write(u);
                    i += 1;
                }
                debug_assert_eq!(i, len_u16);
            }
            Self { ptr }
        }
    }

    pub fn from_utf16(s: &[u16]) -> Self {
        assert!(
            s.len() <= SHARED_STR_LEN_MASK as usize,
            "SharedStr length overflow"
        );
        if s.iter().all(|&c| c <= 0xFF) {
            let meta = s.len() as u32;
            let ptr = Self::alloc_raw(meta);
            unsafe {
                let dst = ptr.as_ptr().add(8);
                for (i, &c) in s.iter().enumerate() {
                    dst.add(i).write(c as u8);
                }
            }
            Self { ptr }
        } else {
            let meta = SHARED_STR_UTF16_BIT | (s.len() as u32);
            let ptr = Self::alloc_raw(meta);
            unsafe {
                let dst = ptr.as_ptr().add(8).cast::<u16>();
                ptr::copy_nonoverlapping(s.as_ptr(), dst, s.len());
            }
            Self { ptr }
        }
    }

    #[inline]
    pub fn as_latin1(&self) -> Option<&[u8]> {
        let meta = self.meta();
        if (meta & SHARED_STR_UTF16_BIT) == 0 {
            let len = (meta & SHARED_STR_LEN_MASK) as usize;
            Some(unsafe { std::slice::from_raw_parts(self.ptr.as_ptr().add(8), len) })
        } else {
            None
        }
    }

    #[inline]
    pub fn as_utf16(&self) -> Option<&[u16]> {
        let meta = self.meta();
        if (meta & SHARED_STR_UTF16_BIT) != 0 {
            let len = (meta & SHARED_STR_LEN_MASK) as usize;
            Some(unsafe {
                std::slice::from_raw_parts(self.ptr.as_ptr().add(8).cast::<u16>(), len)
            })
        } else {
            None
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        (self.meta() & SHARED_STR_LEN_MASK) as usize
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        (self.meta() & SHARED_STR_LEN_MASK) == 0
    }

    #[inline]
    fn payload_bytes(&self) -> &[u8] {
        let meta = self.meta();
        let len = (meta & SHARED_STR_LEN_MASK) as usize;
        let byte_len = if (meta & SHARED_STR_UTF16_BIT) != 0 {
            len * 2
        } else {
            len
        };
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr().add(8), byte_len) }
    }

    #[inline]
    pub fn heap_bytes(&self) -> usize {
        let meta = self.meta();
        let len = (meta & SHARED_STR_LEN_MASK) as usize;
        let byte_len = if (meta & SHARED_STR_UTF16_BIT) != 0 {
            len * 2
        } else {
            len
        };
        8 + byte_len
    }

    #[inline]
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }

    #[inline]
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        a.ptr == b.ptr
    }
}

impl Clone for SharedStr {
    #[inline]
    fn clone(&self) -> Self {
        let prev = unsafe { &*self.ptr.as_ptr().cast::<AtomicU32>() }
            .fetch_add(1, Ordering::Relaxed);
        if prev >= i32::MAX as u32 {
            std::process::abort();
        }
        Self { ptr: self.ptr }
    }
}

impl Drop for SharedStr {
    #[inline]
    fn drop(&mut self) {
        let prev = unsafe { &*self.ptr.as_ptr().cast::<AtomicU32>() }
            .fetch_sub(1, Ordering::Release);
        if prev == 1 {
            fence(Ordering::Acquire);
            let meta = self.meta();
            let layout = Self::layout_for(meta);
            unsafe {
                dealloc(self.ptr.as_ptr(), layout);
            }
        }
    }
}

impl PartialEq for SharedStr {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        if self.ptr == other.ptr {
            return true;
        }
        self.meta() == other.meta() && self.payload_bytes() == other.payload_bytes()
    }
}

impl Eq for SharedStr {}

impl Hash for SharedStr {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.meta().hash(state);
        self.payload_bytes().hash(state);
    }
}

impl fmt::Debug for SharedStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(b) = self.as_latin1() {
            if b.is_ascii() {
                let s = unsafe { std::str::from_utf8_unchecked(b) };
                return fmt::Debug::fmt(s, f);
            }
            let s: String = b.iter().map(|&c| c as char).collect();
            return fmt::Debug::fmt(&s, f);
        }
        let u = self.as_utf16().unwrap();
        let s = String::from_utf16_lossy(u);
        fmt::Debug::fmt(&s, f)
    }
}

pub struct ThinSlice<T> {
    ptr: *mut u8,
    _marker: PhantomData<T>,
}

unsafe impl<T: Send> Send for ThinSlice<T> {}
unsafe impl<T: Sync> Sync for ThinSlice<T> {}

struct ThinSliceInitGuard<T> {
    ptr: *mut u8,
    data: *mut T,
    layout: Layout,
    initialized: usize,
}

impl<T> Drop for ThinSliceInitGuard<T> {
    fn drop(&mut self) {
        unsafe {
            let slice = ptr::slice_from_raw_parts_mut(self.data, self.initialized);
            ptr::drop_in_place(slice);
            dealloc(self.ptr, self.layout);
        }
    }
}

struct ThinSliceDeallocGuard {
    ptr: *mut u8,
    layout: Layout,
}

impl Drop for ThinSliceDeallocGuard {
    fn drop(&mut self) {
        unsafe {
            dealloc(self.ptr, self.layout);
        }
    }
}

impl<T> ThinSlice<T> {
    #[inline]
    fn layout_for(len: usize) -> (Layout, usize) {
        assert!(size_of::<T>() > 0, "ThinSlice does not support ZST");
        assert!(len <= u32::MAX as usize, "ThinSlice length overflow");
        let align = align_of::<T>().max(align_of::<u32>());
        let data_offset = align;
        let elems_size = len
            .checked_mul(size_of::<T>())
            .expect("ThinSlice size overflow");
        let total_size = data_offset
            .checked_add(elems_size)
            .expect("ThinSlice size overflow");
        let layout = Layout::from_size_align(total_size, align).expect("ThinSlice layout overflow");
        (layout, data_offset)
    }

    #[inline]
    pub const fn empty() -> Self {
        Self {
            ptr: ptr::null_mut(),
            _marker: PhantomData,
        }
    }

    pub fn from_vec(mut v: Vec<T>) -> Self {
        let len = v.len();
        if len == 0 {
            return Self::empty();
        }
        let (layout, data_offset) = Self::layout_for(len);
        let ptr = unsafe { alloc(layout) };
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        unsafe {
            ptr.cast::<u32>().write(len as u32);
            let dst = ptr.add(data_offset).cast::<T>();
            ptr::copy_nonoverlapping(v.as_ptr(), dst, len);
            v.set_len(0);
        }
        Self {
            ptr,
            _marker: PhantomData,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        if self.ptr.is_null() {
            0
        } else {
            unsafe { self.ptr.cast::<u32>().read() as usize }
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ptr.is_null()
    }

    #[inline]
    pub fn as_slice(&self) -> &[T] {
        if self.ptr.is_null() {
            &[]
        } else {
            let len = unsafe { self.ptr.cast::<u32>().read() as usize };
            let data_offset = align_of::<T>().max(align_of::<u32>());
            unsafe {
                let data = self.ptr.add(data_offset).cast::<T>();
                std::slice::from_raw_parts(data, len)
            }
        }
    }
}

impl<T> Default for ThinSlice<T> {
    #[inline]
    fn default() -> Self {
        Self::empty()
    }
}

impl<T> Deref for ThinSlice<T> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T> AsRef<[T]> for ThinSlice<T> {
    #[inline]
    fn as_ref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<'a, T> IntoIterator for &'a ThinSlice<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl<T> From<Vec<T>> for ThinSlice<T> {
    #[inline]
    fn from(v: Vec<T>) -> Self {
        Self::from_vec(v)
    }
}

impl<T> From<Box<[T]>> for ThinSlice<T> {
    #[inline]
    fn from(b: Box<[T]>) -> Self {
        Self::from_vec(b.into_vec())
    }
}

impl<T, const N: usize> From<[T; N]> for ThinSlice<T> {
    fn from(arr: [T; N]) -> Self {
        if N == 0 {
            return Self::empty();
        }
        let (layout, data_offset) = Self::layout_for(N);
        let ptr = unsafe { alloc(layout) };
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        let arr = ManuallyDrop::new(arr);
        unsafe {
            ptr.cast::<u32>().write(N as u32);
            let dst = ptr.add(data_offset).cast::<T>();
            ptr::copy_nonoverlapping(arr.as_ptr(), dst, N);
        }
        Self {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<T: Clone> Clone for ThinSlice<T> {
    fn clone(&self) -> Self {
        let slice = self.as_slice();
        let len = slice.len();
        if len == 0 {
            return Self::empty();
        }
        let (layout, data_offset) = Self::layout_for(len);
        let ptr = unsafe { alloc(layout) };
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        let data = unsafe { ptr.add(data_offset).cast::<T>() };
        let mut guard = ThinSliceInitGuard {
            ptr,
            data,
            layout,
            initialized: 0,
        };
        for item in slice {
            let cloned = item.clone();
            unsafe {
                guard.data.add(guard.initialized).write(cloned);
            }
            guard.initialized += 1;
        }
        unsafe {
            guard.ptr.cast::<u32>().write(len as u32);
        }
        std::mem::forget(guard);
        Self {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for ThinSlice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl<T> Drop for ThinSlice<T> {
    fn drop(&mut self) {
        if self.ptr.is_null() {
            return;
        }
        let len = unsafe { self.ptr.cast::<u32>().read() as usize };
        let (layout, data_offset) = Self::layout_for(len);
        let _dealloc = ThinSliceDeallocGuard {
            ptr: self.ptr,
            layout,
        };
        unsafe {
            let data = self.ptr.add(data_offset).cast::<T>();
            let slice = ptr::slice_from_raw_parts_mut(data, len);
            ptr::drop_in_place(slice);
        }
    }
}

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Op(pub u32);

pub const OP_CONST_UNDEF: u8 = 0;
pub const OP_CONST_NULL: u8 = 1;
pub const OP_CONST_TRUE: u8 = 2;
pub const OP_CONST_FALSE: u8 = 3;
pub const OP_CONST_NUM: u8 = 4;
pub const OP_CONST_INT: u8 = 5;
pub const OP_CONST_STR: u8 = 6;
pub const OP_CONST_BIGINT: u8 = 7;
pub const OP_CONST_REGEX: u8 = 8;
pub const OP_CONST_EMPTY: u8 = 9;
pub const OP_CONST_TDZ: u8 = 10;

pub const OP_POP: u8 = 11;
pub const OP_DUP: u8 = 12;
pub const OP_DUP2: u8 = 13;
pub const OP_SWAP: u8 = 14;
pub const OP_ROT3: u8 = 15;

pub const OP_GET_LOCAL: u8 = 16;
pub const OP_SET_LOCAL: u8 = 17;
pub const OP_INIT_LOCAL: u8 = 18;
pub const OP_GET_ENV: u8 = 19;
pub const OP_SET_ENV: u8 = 20;
pub const OP_INIT_ENV: u8 = 21;
pub const OP_GET_GLOBAL: u8 = 22;
pub const OP_GET_GLOBAL_TYPEOF: u8 = 23;
pub const OP_SET_GLOBAL: u8 = 24;
pub const OP_DELETE_GLOBAL: u8 = 25;
pub const OP_GET_WITH_OR_GLOBAL: u8 = 26;
pub const OP_GET_WITH_OR_GLOBAL_TYPEOF: u8 = 27;
pub const OP_SET_WITH_OR_GLOBAL: u8 = 28;
pub const OP_DELETE_WITH_OR_GLOBAL: u8 = 29;

pub const OP_PUSH_ENV: u8 = 30;
pub const OP_POP_ENV: u8 = 31;
pub const OP_CLONE_ENV: u8 = 32;
pub const OP_PUSH_WITH_ENV: u8 = 33;

pub const OP_THIS: u8 = 34;
pub const OP_NEW_TARGET: u8 = 35;
pub const OP_SUPER_CONSTRUCTOR: u8 = 36;
pub const OP_SUPER_BASE: u8 = 37;
pub const OP_SET_THIS: u8 = 38;

pub const OP_NEW_OBJECT: u8 = 39;
pub const OP_NEW_ARRAY: u8 = 40;
pub const OP_ARRAY_PUSH: u8 = 41;
pub const OP_ARRAY_SPREAD: u8 = 42;
pub const OP_OBJECT_SPREAD: u8 = 43;
pub const OP_INIT_PROP: u8 = 44;
pub const OP_INIT_PROP_COMPUTED: u8 = 45;
pub const OP_DEFINE_METHOD: u8 = 46;
pub const OP_DEFINE_METHOD_COMPUTED: u8 = 47;
pub const OP_DEFINE_GETTER: u8 = 48;
pub const OP_DEFINE_SETTER: u8 = 49;
pub const OP_DEFINE_GETTER_COMPUTED: u8 = 50;
pub const OP_DEFINE_SETTER_COMPUTED: u8 = 51;
pub const OP_SET_PROTO: u8 = 52;

pub const OP_GET_PROP: u8 = 53;
pub const OP_SET_PROP: u8 = 54;
pub const OP_GET_ELEM: u8 = 55;
pub const OP_SET_ELEM: u8 = 56;
pub const OP_GET_SUPER_PROP: u8 = 57;
pub const OP_SET_SUPER_PROP: u8 = 58;
pub const OP_GET_SUPER_ELEM: u8 = 59;
pub const OP_SET_SUPER_ELEM: u8 = 60;
pub const OP_DELETE_PROP: u8 = 61;
pub const OP_DELETE_ELEM: u8 = 62;

pub const OP_GET_PRIVATE: u8 = 63;
pub const OP_SET_PRIVATE: u8 = 64;
pub const OP_DEFINE_PRIVATE_FIELD: u8 = 65;
pub const OP_DEFINE_PRIVATE_METHOD: u8 = 66;
pub const OP_DEFINE_PRIVATE_ACCESSOR: u8 = 67;
pub const OP_HAS_PRIVATE: u8 = 68;

pub const OP_CLOSURE: u8 = 69;
pub const OP_BUILD_CLASS: u8 = 70;
pub const OP_SET_HOME_OBJECT: u8 = 71;
pub const OP_SET_FUNCTION_NAME: u8 = 72;
pub const OP_SET_FUNCTION_NAME_COMPUTED: u8 = 73;

pub const OP_ADD: u8 = 74;
pub const OP_SUB: u8 = 75;
pub const OP_MUL: u8 = 76;
pub const OP_DIV: u8 = 77;
pub const OP_REM: u8 = 78;
pub const OP_POW: u8 = 79;
pub const OP_NEG: u8 = 80;
pub const OP_POS: u8 = 81;
pub const OP_BIT_NOT: u8 = 82;
pub const OP_BIT_AND: u8 = 83;
pub const OP_BIT_OR: u8 = 84;
pub const OP_BIT_XOR: u8 = 85;
pub const OP_SHL: u8 = 86;
pub const OP_SHR: u8 = 87;
pub const OP_USHR: u8 = 88;
pub const OP_NOT: u8 = 89;
pub const OP_TO_NUMERIC: u8 = 90;
pub const OP_INC: u8 = 91;
pub const OP_DEC: u8 = 92;

pub const OP_EQ: u8 = 93;
pub const OP_NE: u8 = 94;
pub const OP_STRICT_EQ: u8 = 95;
pub const OP_STRICT_NE: u8 = 96;
pub const OP_LT: u8 = 97;
pub const OP_LE: u8 = 98;
pub const OP_GT: u8 = 99;
pub const OP_GE: u8 = 100;
pub const OP_IN: u8 = 101;
pub const OP_INSTANCE_OF: u8 = 102;
pub const OP_TYPE_OF: u8 = 103;

pub const OP_JUMP: u8 = 104;
pub const OP_JUMP_IF_FALSE: u8 = 105;
pub const OP_JUMP_IF_TRUE: u8 = 106;
pub const OP_JUMP_IF_NULLISH: u8 = 107;
pub const OP_JUMP_IF_NOT_NULLISH: u8 = 108;
pub const OP_JUMP_IF_UNDEF: u8 = 109;
pub const OP_JUMP_IF_EMPTY: u8 = 110;

pub const OP_CALL: u8 = 111;
pub const OP_CALL_ELEM: u8 = 112;
pub const OP_CALL_SPREAD: u8 = 113;
pub const OP_CALL_METHOD_SPREAD: u8 = 114;
pub const OP_CALL_ELEM_SPREAD: u8 = 115;
pub const OP_CALL_SUPER: u8 = 116;
pub const OP_CALL_SUPER_SPREAD: u8 = 117;
pub const OP_CALL_DIRECT_EVAL: u8 = 118;
pub const OP_NEW: u8 = 119;
pub const OP_NEW_SPREAD: u8 = 120;

pub const OP_RETURN: u8 = 121;
pub const OP_THROW: u8 = 122;
pub const OP_THROW_TDZ: u8 = 123;
pub const OP_THROW_CONST: u8 = 124;

pub const OP_ENTER_TRY: u8 = 125;
pub const OP_LEAVE_TRY: u8 = 126;

pub const OP_GET_ITERATOR: u8 = 127;
pub const OP_GET_ASYNC_ITERATOR: u8 = 128;
pub const OP_ITERATOR_NEXT: u8 = 129;
pub const OP_ITERATOR_CLOSE: u8 = 130;
pub const OP_FOR_IN_KEYS: u8 = 131;
pub const OP_REST_OBJECT: u8 = 132;

pub const OP_YIELD: u8 = 133;
pub const OP_AWAIT: u8 = 134;

pub const OP_CREATE_TEMPLATE_OBJECT: u8 = 135;

#[derive(Clone, Copy, Debug)]
pub enum DecodedOp {
    ConstUndef,
    ConstNull,
    ConstTrue,
    ConstFalse,
    ConstNum(u16),
    ConstInt(i32),
    ConstStr(u16),
    ConstBigInt(u16),
    ConstRegex(u16),
    ConstEmpty,
    ConstTdz,

    Pop,
    Dup,
    Dup2,
    Swap,
    Rot3,

    GetLocal(u16),
    SetLocal(u16),
    InitLocal(u16),
    GetEnv(u16, u16),
    SetEnv(u16, u16),
    InitEnv(u16, u16),
    GetGlobal(Atom),
    GetGlobalTypeof(Atom),
    SetGlobal(Atom, bool),
    DeleteGlobal(Atom),
    GetWithOrGlobal(Atom),
    GetWithOrGlobalTypeof(Atom),
    SetWithOrGlobal(Atom, bool),
    DeleteWithOrGlobal(Atom),

    PushEnv(u16),
    PopEnv,
    CloneEnv(u16),
    PushWithEnv,

    This,
    NewTarget,
    SuperConstructor,
    SuperBase,
    SetThis,

    NewObject,
    NewArray(u16),
    ArrayPush,
    ArraySpread,
    ObjectSpread,
    InitProp(Atom),
    InitPropComputed,
    DefineMethod(Atom, bool),
    DefineMethodComputed(bool),
    DefineGetter(Atom, bool),
    DefineSetter(Atom, bool),
    DefineGetterComputed(bool),
    DefineSetterComputed(bool),
    SetProto,

    GetProp(Atom),
    SetProp(Atom, bool),
    GetElem,
    SetElem(bool),
    GetSuperProp(Atom),
    SetSuperProp(Atom, bool),
    GetSuperElem,
    SetSuperElem(bool),
    DeleteProp(Atom, bool),
    DeleteElem(bool),

    GetPrivate(u32),
    SetPrivate(u32),
    DefinePrivateField(u32),
    DefinePrivateMethod(u32),
    DefinePrivateAccessor(u32, bool),
    HasPrivate(u32),

    Closure(u16),
    BuildClass { has_heritage: bool },
    SetHomeObject,
    SetFunctionName(Atom),
    SetFunctionNameComputed,

    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Neg,
    Pos,
    BitNot,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
    Not,
    ToNumeric,
    Inc,
    Dec,

    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    InstanceOf,
    TypeOf,

    Jump(i32),
    JumpIfFalse(i32),
    JumpIfTrue(i32),
    JumpIfNullish(i32),
    JumpIfNotNullish(i32),
    JumpIfUndef(i32),
    JumpIfEmpty(i32),

    Call(u16),
    CallElem(u16),
    CallSpread,
    CallMethodSpread(Atom),
    CallElemSpread,
    CallSuper(u16),
    CallSuperSpread,
    CallDirectEval(u16),
    New(u16),
    NewSpread,

    Return,
    Throw,
    ThrowTdz(Atom),
    ThrowConst(Atom),

    EnterTry(u16),
    LeaveTry,

    GetIterator,
    GetAsyncIterator,
    IteratorNext,
    IteratorClose,
    ForInKeys,
    RestObject(u16),

    Yield,
    Await,

    CreateTemplateObject(u16),
}

#[inline(always)]
const fn pack_op(tag: u8, arg24: u32) -> Op {
    Op(((tag as u32) << 24) | (arg24 & 0x00ff_ffff))
}

#[inline(always)]
fn pack_i24(v: i32) -> u32 {
    assert!((-8_388_608..=8_388_607).contains(&v), "ConstInt out of 24-bit range");
    (v as u32) & 0x00ff_ffff
}

#[inline(always)]
fn pack_u8_u16(hops: u16, slot: u16) -> u32 {
    assert!(hops < 256, "env depth overflow");
    ((hops as u32) << 16) | (slot as u32)
}

#[inline(always)]
fn pack_u24(v: u32) -> u32 {
    assert!(v <= 0x00ff_ffff, "24-bit operand overflow");
    v
}

#[inline(always)]
fn pack_u23_bool(v: u32, flag: bool) -> u32 {
    assert!(v <= 0x007f_ffff, "23-bit operand overflow");
    ((flag as u32) << 23) | v
}

#[inline(always)]
fn pack_jump(t: i32) -> u32 {
    assert!((0..=0x00ff_ffff).contains(&t), "jump target overflow");
    t as u32
}

impl Op {
    #[inline(always)]
    pub const fn tag(self) -> u8 {
        (self.0 >> 24) as u8
    }

    #[inline(always)]
    pub const fn arg24(self) -> u32 {
        self.0 & 0x00ff_ffff
    }

    #[inline(always)]
    pub fn with_jump_target(self, target: u32) -> Op {
        assert!(target <= 0x00ff_ffff, "jump target overflow");
        debug_assert!(matches!(
            self.tag(),
            OP_JUMP
                | OP_JUMP_IF_FALSE
                | OP_JUMP_IF_TRUE
                | OP_JUMP_IF_NULLISH
                | OP_JUMP_IF_NOT_NULLISH
                | OP_JUMP_IF_UNDEF
                | OP_JUMP_IF_EMPTY
        ));
        Op((self.0 & 0xff00_0000) | target)
    }

    #[inline(always)]
    pub fn encode(op: DecodedOp) -> Op {
        match op {
            DecodedOp::ConstUndef => pack_op(OP_CONST_UNDEF, 0),
            DecodedOp::ConstNull => pack_op(OP_CONST_NULL, 0),
            DecodedOp::ConstTrue => pack_op(OP_CONST_TRUE, 0),
            DecodedOp::ConstFalse => pack_op(OP_CONST_FALSE, 0),
            DecodedOp::ConstNum(i) => pack_op(OP_CONST_NUM, i as u32),
            DecodedOp::ConstInt(v) => pack_op(OP_CONST_INT, pack_i24(v)),
            DecodedOp::ConstStr(i) => pack_op(OP_CONST_STR, i as u32),
            DecodedOp::ConstBigInt(i) => pack_op(OP_CONST_BIGINT, i as u32),
            DecodedOp::ConstRegex(i) => pack_op(OP_CONST_REGEX, i as u32),
            DecodedOp::ConstEmpty => pack_op(OP_CONST_EMPTY, 0),
            DecodedOp::ConstTdz => pack_op(OP_CONST_TDZ, 0),

            DecodedOp::Pop => pack_op(OP_POP, 0),
            DecodedOp::Dup => pack_op(OP_DUP, 0),
            DecodedOp::Dup2 => pack_op(OP_DUP2, 0),
            DecodedOp::Swap => pack_op(OP_SWAP, 0),
            DecodedOp::Rot3 => pack_op(OP_ROT3, 0),

            DecodedOp::GetLocal(s) => pack_op(OP_GET_LOCAL, s as u32),
            DecodedOp::SetLocal(s) => pack_op(OP_SET_LOCAL, s as u32),
            DecodedOp::InitLocal(s) => pack_op(OP_INIT_LOCAL, s as u32),
            DecodedOp::GetEnv(h, s) => pack_op(OP_GET_ENV, pack_u8_u16(h, s)),
            DecodedOp::SetEnv(h, s) => pack_op(OP_SET_ENV, pack_u8_u16(h, s)),
            DecodedOp::InitEnv(h, s) => pack_op(OP_INIT_ENV, pack_u8_u16(h, s)),
            DecodedOp::GetGlobal(a) => pack_op(OP_GET_GLOBAL, pack_u24(a.0)),
            DecodedOp::GetGlobalTypeof(a) => pack_op(OP_GET_GLOBAL_TYPEOF, pack_u24(a.0)),
            DecodedOp::SetGlobal(a, b) => pack_op(OP_SET_GLOBAL, pack_u23_bool(a.0, b)),
            DecodedOp::DeleteGlobal(a) => pack_op(OP_DELETE_GLOBAL, pack_u24(a.0)),
            DecodedOp::GetWithOrGlobal(a) => pack_op(OP_GET_WITH_OR_GLOBAL, pack_u24(a.0)),
            DecodedOp::GetWithOrGlobalTypeof(a) => pack_op(OP_GET_WITH_OR_GLOBAL_TYPEOF, pack_u24(a.0)),
            DecodedOp::SetWithOrGlobal(a, b) => pack_op(OP_SET_WITH_OR_GLOBAL, pack_u23_bool(a.0, b)),
            DecodedOp::DeleteWithOrGlobal(a) => pack_op(OP_DELETE_WITH_OR_GLOBAL, pack_u24(a.0)),

            DecodedOp::PushEnv(s) => pack_op(OP_PUSH_ENV, s as u32),
            DecodedOp::PopEnv => pack_op(OP_POP_ENV, 0),
            DecodedOp::CloneEnv(s) => pack_op(OP_CLONE_ENV, s as u32),
            DecodedOp::PushWithEnv => pack_op(OP_PUSH_WITH_ENV, 0),

            DecodedOp::This => pack_op(OP_THIS, 0),
            DecodedOp::NewTarget => pack_op(OP_NEW_TARGET, 0),
            DecodedOp::SuperConstructor => pack_op(OP_SUPER_CONSTRUCTOR, 0),
            DecodedOp::SuperBase => pack_op(OP_SUPER_BASE, 0),
            DecodedOp::SetThis => pack_op(OP_SET_THIS, 0),

            DecodedOp::NewObject => pack_op(OP_NEW_OBJECT, 0),
            DecodedOp::NewArray(n) => pack_op(OP_NEW_ARRAY, n as u32),
            DecodedOp::ArrayPush => pack_op(OP_ARRAY_PUSH, 0),
            DecodedOp::ArraySpread => pack_op(OP_ARRAY_SPREAD, 0),
            DecodedOp::ObjectSpread => pack_op(OP_OBJECT_SPREAD, 0),
            DecodedOp::InitProp(a) => pack_op(OP_INIT_PROP, pack_u24(a.0)),
            DecodedOp::InitPropComputed => pack_op(OP_INIT_PROP_COMPUTED, 0),
            DecodedOp::DefineMethod(a, b) => pack_op(OP_DEFINE_METHOD, pack_u23_bool(a.0, b)),
            DecodedOp::DefineMethodComputed(b) => pack_op(OP_DEFINE_METHOD_COMPUTED, b as u32),
            DecodedOp::DefineGetter(a, b) => pack_op(OP_DEFINE_GETTER, pack_u23_bool(a.0, b)),
            DecodedOp::DefineSetter(a, b) => pack_op(OP_DEFINE_SETTER, pack_u23_bool(a.0, b)),
            DecodedOp::DefineGetterComputed(b) => pack_op(OP_DEFINE_GETTER_COMPUTED, b as u32),
            DecodedOp::DefineSetterComputed(b) => pack_op(OP_DEFINE_SETTER_COMPUTED, b as u32),
            DecodedOp::SetProto => pack_op(OP_SET_PROTO, 0),

            DecodedOp::GetProp(a) => pack_op(OP_GET_PROP, pack_u24(a.0)),
            DecodedOp::SetProp(a, b) => pack_op(OP_SET_PROP, pack_u23_bool(a.0, b)),
            DecodedOp::GetElem => pack_op(OP_GET_ELEM, 0),
            DecodedOp::SetElem(b) => pack_op(OP_SET_ELEM, b as u32),
            DecodedOp::GetSuperProp(a) => pack_op(OP_GET_SUPER_PROP, pack_u24(a.0)),
            DecodedOp::SetSuperProp(a, b) => pack_op(OP_SET_SUPER_PROP, pack_u23_bool(a.0, b)),
            DecodedOp::GetSuperElem => pack_op(OP_GET_SUPER_ELEM, 0),
            DecodedOp::SetSuperElem(b) => pack_op(OP_SET_SUPER_ELEM, b as u32),
            DecodedOp::DeleteProp(a, b) => pack_op(OP_DELETE_PROP, pack_u23_bool(a.0, b)),
            DecodedOp::DeleteElem(b) => pack_op(OP_DELETE_ELEM, b as u32),

            DecodedOp::GetPrivate(id) => pack_op(OP_GET_PRIVATE, pack_u24(id)),
            DecodedOp::SetPrivate(id) => pack_op(OP_SET_PRIVATE, pack_u24(id)),
            DecodedOp::DefinePrivateField(id) => pack_op(OP_DEFINE_PRIVATE_FIELD, pack_u24(id)),
            DecodedOp::DefinePrivateMethod(id) => pack_op(OP_DEFINE_PRIVATE_METHOD, pack_u24(id)),
            DecodedOp::DefinePrivateAccessor(id, b) => {
                pack_op(OP_DEFINE_PRIVATE_ACCESSOR, pack_u23_bool(id, b))
            }
            DecodedOp::HasPrivate(id) => pack_op(OP_HAS_PRIVATE, pack_u24(id)),

            DecodedOp::Closure(i) => pack_op(OP_CLOSURE, i as u32),
            DecodedOp::BuildClass { has_heritage } => pack_op(OP_BUILD_CLASS, has_heritage as u32),
            DecodedOp::SetHomeObject => pack_op(OP_SET_HOME_OBJECT, 0),
            DecodedOp::SetFunctionName(a) => pack_op(OP_SET_FUNCTION_NAME, pack_u24(a.0)),
            DecodedOp::SetFunctionNameComputed => pack_op(OP_SET_FUNCTION_NAME_COMPUTED, 0),

            DecodedOp::Add => pack_op(OP_ADD, 0),
            DecodedOp::Sub => pack_op(OP_SUB, 0),
            DecodedOp::Mul => pack_op(OP_MUL, 0),
            DecodedOp::Div => pack_op(OP_DIV, 0),
            DecodedOp::Rem => pack_op(OP_REM, 0),
            DecodedOp::Pow => pack_op(OP_POW, 0),
            DecodedOp::Neg => pack_op(OP_NEG, 0),
            DecodedOp::Pos => pack_op(OP_POS, 0),
            DecodedOp::BitNot => pack_op(OP_BIT_NOT, 0),
            DecodedOp::BitAnd => pack_op(OP_BIT_AND, 0),
            DecodedOp::BitOr => pack_op(OP_BIT_OR, 0),
            DecodedOp::BitXor => pack_op(OP_BIT_XOR, 0),
            DecodedOp::Shl => pack_op(OP_SHL, 0),
            DecodedOp::Shr => pack_op(OP_SHR, 0),
            DecodedOp::Ushr => pack_op(OP_USHR, 0),
            DecodedOp::Not => pack_op(OP_NOT, 0),
            DecodedOp::ToNumeric => pack_op(OP_TO_NUMERIC, 0),
            DecodedOp::Inc => pack_op(OP_INC, 0),
            DecodedOp::Dec => pack_op(OP_DEC, 0),

            DecodedOp::Eq => pack_op(OP_EQ, 0),
            DecodedOp::Ne => pack_op(OP_NE, 0),
            DecodedOp::StrictEq => pack_op(OP_STRICT_EQ, 0),
            DecodedOp::StrictNe => pack_op(OP_STRICT_NE, 0),
            DecodedOp::Lt => pack_op(OP_LT, 0),
            DecodedOp::Le => pack_op(OP_LE, 0),
            DecodedOp::Gt => pack_op(OP_GT, 0),
            DecodedOp::Ge => pack_op(OP_GE, 0),
            DecodedOp::In => pack_op(OP_IN, 0),
            DecodedOp::InstanceOf => pack_op(OP_INSTANCE_OF, 0),
            DecodedOp::TypeOf => pack_op(OP_TYPE_OF, 0),

            DecodedOp::Jump(t) => pack_op(OP_JUMP, pack_jump(t)),
            DecodedOp::JumpIfFalse(t) => pack_op(OP_JUMP_IF_FALSE, pack_jump(t)),
            DecodedOp::JumpIfTrue(t) => pack_op(OP_JUMP_IF_TRUE, pack_jump(t)),
            DecodedOp::JumpIfNullish(t) => pack_op(OP_JUMP_IF_NULLISH, pack_jump(t)),
            DecodedOp::JumpIfNotNullish(t) => pack_op(OP_JUMP_IF_NOT_NULLISH, pack_jump(t)),
            DecodedOp::JumpIfUndef(t) => pack_op(OP_JUMP_IF_UNDEF, pack_jump(t)),
            DecodedOp::JumpIfEmpty(t) => pack_op(OP_JUMP_IF_EMPTY, pack_jump(t)),

            DecodedOp::Call(n) => pack_op(OP_CALL, n as u32),
            DecodedOp::CallElem(n) => pack_op(OP_CALL_ELEM, n as u32),
            DecodedOp::CallSpread => pack_op(OP_CALL_SPREAD, 0),
            DecodedOp::CallMethodSpread(a) => pack_op(OP_CALL_METHOD_SPREAD, pack_u24(a.0)),
            DecodedOp::CallElemSpread => pack_op(OP_CALL_ELEM_SPREAD, 0),
            DecodedOp::CallSuper(n) => pack_op(OP_CALL_SUPER, n as u32),
            DecodedOp::CallSuperSpread => pack_op(OP_CALL_SUPER_SPREAD, 0),
            DecodedOp::CallDirectEval(n) => pack_op(OP_CALL_DIRECT_EVAL, n as u32),
            DecodedOp::New(n) => pack_op(OP_NEW, n as u32),
            DecodedOp::NewSpread => pack_op(OP_NEW_SPREAD, 0),

            DecodedOp::Return => pack_op(OP_RETURN, 0),
            DecodedOp::Throw => pack_op(OP_THROW, 0),
            DecodedOp::ThrowTdz(a) => pack_op(OP_THROW_TDZ, pack_u24(a.0)),
            DecodedOp::ThrowConst(a) => pack_op(OP_THROW_CONST, pack_u24(a.0)),

            DecodedOp::EnterTry(i) => pack_op(OP_ENTER_TRY, i as u32),
            DecodedOp::LeaveTry => pack_op(OP_LEAVE_TRY, 0),

            DecodedOp::GetIterator => pack_op(OP_GET_ITERATOR, 0),
            DecodedOp::GetAsyncIterator => pack_op(OP_GET_ASYNC_ITERATOR, 0),
            DecodedOp::IteratorNext => pack_op(OP_ITERATOR_NEXT, 0),
            DecodedOp::IteratorClose => pack_op(OP_ITERATOR_CLOSE, 0),
            DecodedOp::ForInKeys => pack_op(OP_FOR_IN_KEYS, 0),
            DecodedOp::RestObject(i) => pack_op(OP_REST_OBJECT, i as u32),

            DecodedOp::Yield => pack_op(OP_YIELD, 0),
            DecodedOp::Await => pack_op(OP_AWAIT, 0),

            DecodedOp::CreateTemplateObject(i) => pack_op(OP_CREATE_TEMPLATE_OBJECT, i as u32),
        }
    }

    #[inline(always)]
    pub fn decode(self) -> DecodedOp {
        let arg = self.arg24();
        match self.tag() {
            OP_CONST_UNDEF => DecodedOp::ConstUndef,
            OP_CONST_NULL => DecodedOp::ConstNull,
            OP_CONST_TRUE => DecodedOp::ConstTrue,
            OP_CONST_FALSE => DecodedOp::ConstFalse,
            OP_CONST_NUM => DecodedOp::ConstNum(arg as u16),
            OP_CONST_INT => DecodedOp::ConstInt(((self.0 << 8) as i32) >> 8),
            OP_CONST_STR => DecodedOp::ConstStr(arg as u16),
            OP_CONST_BIGINT => DecodedOp::ConstBigInt(arg as u16),
            OP_CONST_REGEX => DecodedOp::ConstRegex(arg as u16),
            OP_CONST_EMPTY => DecodedOp::ConstEmpty,
            OP_CONST_TDZ => DecodedOp::ConstTdz,

            OP_POP => DecodedOp::Pop,
            OP_DUP => DecodedOp::Dup,
            OP_DUP2 => DecodedOp::Dup2,
            OP_SWAP => DecodedOp::Swap,
            OP_ROT3 => DecodedOp::Rot3,

            OP_GET_LOCAL => DecodedOp::GetLocal(arg as u16),
            OP_SET_LOCAL => DecodedOp::SetLocal(arg as u16),
            OP_INIT_LOCAL => DecodedOp::InitLocal(arg as u16),
            OP_GET_ENV => DecodedOp::GetEnv((arg >> 16) as u16, arg as u16),
            OP_SET_ENV => DecodedOp::SetEnv((arg >> 16) as u16, arg as u16),
            OP_INIT_ENV => DecodedOp::InitEnv((arg >> 16) as u16, arg as u16),
            OP_GET_GLOBAL => DecodedOp::GetGlobal(Atom(arg)),
            OP_GET_GLOBAL_TYPEOF => DecodedOp::GetGlobalTypeof(Atom(arg)),
            OP_SET_GLOBAL => DecodedOp::SetGlobal(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0),
            OP_DELETE_GLOBAL => DecodedOp::DeleteGlobal(Atom(arg)),
            OP_GET_WITH_OR_GLOBAL => DecodedOp::GetWithOrGlobal(Atom(arg)),
            OP_GET_WITH_OR_GLOBAL_TYPEOF => DecodedOp::GetWithOrGlobalTypeof(Atom(arg)),
            OP_SET_WITH_OR_GLOBAL => {
                DecodedOp::SetWithOrGlobal(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0)
            }
            OP_DELETE_WITH_OR_GLOBAL => DecodedOp::DeleteWithOrGlobal(Atom(arg)),

            OP_PUSH_ENV => DecodedOp::PushEnv(arg as u16),
            OP_POP_ENV => DecodedOp::PopEnv,
            OP_CLONE_ENV => DecodedOp::CloneEnv(arg as u16),
            OP_PUSH_WITH_ENV => DecodedOp::PushWithEnv,

            OP_THIS => DecodedOp::This,
            OP_NEW_TARGET => DecodedOp::NewTarget,
            OP_SUPER_CONSTRUCTOR => DecodedOp::SuperConstructor,
            OP_SUPER_BASE => DecodedOp::SuperBase,
            OP_SET_THIS => DecodedOp::SetThis,

            OP_NEW_OBJECT => DecodedOp::NewObject,
            OP_NEW_ARRAY => DecodedOp::NewArray(arg as u16),
            OP_ARRAY_PUSH => DecodedOp::ArrayPush,
            OP_ARRAY_SPREAD => DecodedOp::ArraySpread,
            OP_OBJECT_SPREAD => DecodedOp::ObjectSpread,
            OP_INIT_PROP => DecodedOp::InitProp(Atom(arg)),
            OP_INIT_PROP_COMPUTED => DecodedOp::InitPropComputed,
            OP_DEFINE_METHOD => {
                DecodedOp::DefineMethod(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0)
            }
            OP_DEFINE_METHOD_COMPUTED => DecodedOp::DefineMethodComputed(arg != 0),
            OP_DEFINE_GETTER => {
                DecodedOp::DefineGetter(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0)
            }
            OP_DEFINE_SETTER => {
                DecodedOp::DefineSetter(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0)
            }
            OP_DEFINE_GETTER_COMPUTED => DecodedOp::DefineGetterComputed(arg != 0),
            OP_DEFINE_SETTER_COMPUTED => DecodedOp::DefineSetterComputed(arg != 0),
            OP_SET_PROTO => DecodedOp::SetProto,

            OP_GET_PROP => DecodedOp::GetProp(Atom(arg)),
            OP_SET_PROP => DecodedOp::SetProp(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0),
            OP_GET_ELEM => DecodedOp::GetElem,
            OP_SET_ELEM => DecodedOp::SetElem(arg != 0),
            OP_GET_SUPER_PROP => DecodedOp::GetSuperProp(Atom(arg)),
            OP_SET_SUPER_PROP => {
                DecodedOp::SetSuperProp(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0)
            }
            OP_GET_SUPER_ELEM => DecodedOp::GetSuperElem,
            OP_SET_SUPER_ELEM => DecodedOp::SetSuperElem(arg != 0),
            OP_DELETE_PROP => DecodedOp::DeleteProp(Atom(arg & 0x7f_ffff), (arg & 0x80_0000) != 0),
            OP_DELETE_ELEM => DecodedOp::DeleteElem(arg != 0),

            OP_GET_PRIVATE => DecodedOp::GetPrivate(arg),
            OP_SET_PRIVATE => DecodedOp::SetPrivate(arg),
            OP_DEFINE_PRIVATE_FIELD => DecodedOp::DefinePrivateField(arg),
            OP_DEFINE_PRIVATE_METHOD => DecodedOp::DefinePrivateMethod(arg),
            OP_DEFINE_PRIVATE_ACCESSOR => {
                DecodedOp::DefinePrivateAccessor(arg & 0x7f_ffff, (arg & 0x80_0000) != 0)
            }
            OP_HAS_PRIVATE => DecodedOp::HasPrivate(arg),

            OP_CLOSURE => DecodedOp::Closure(arg as u16),
            OP_BUILD_CLASS => DecodedOp::BuildClass {
                has_heritage: arg != 0,
            },
            OP_SET_HOME_OBJECT => DecodedOp::SetHomeObject,
            OP_SET_FUNCTION_NAME => DecodedOp::SetFunctionName(Atom(arg)),
            OP_SET_FUNCTION_NAME_COMPUTED => DecodedOp::SetFunctionNameComputed,

            OP_ADD => DecodedOp::Add,
            OP_SUB => DecodedOp::Sub,
            OP_MUL => DecodedOp::Mul,
            OP_DIV => DecodedOp::Div,
            OP_REM => DecodedOp::Rem,
            OP_POW => DecodedOp::Pow,
            OP_NEG => DecodedOp::Neg,
            OP_POS => DecodedOp::Pos,
            OP_BIT_NOT => DecodedOp::BitNot,
            OP_BIT_AND => DecodedOp::BitAnd,
            OP_BIT_OR => DecodedOp::BitOr,
            OP_BIT_XOR => DecodedOp::BitXor,
            OP_SHL => DecodedOp::Shl,
            OP_SHR => DecodedOp::Shr,
            OP_USHR => DecodedOp::Ushr,
            OP_NOT => DecodedOp::Not,
            OP_TO_NUMERIC => DecodedOp::ToNumeric,
            OP_INC => DecodedOp::Inc,
            OP_DEC => DecodedOp::Dec,

            OP_EQ => DecodedOp::Eq,
            OP_NE => DecodedOp::Ne,
            OP_STRICT_EQ => DecodedOp::StrictEq,
            OP_STRICT_NE => DecodedOp::StrictNe,
            OP_LT => DecodedOp::Lt,
            OP_LE => DecodedOp::Le,
            OP_GT => DecodedOp::Gt,
            OP_GE => DecodedOp::Ge,
            OP_IN => DecodedOp::In,
            OP_INSTANCE_OF => DecodedOp::InstanceOf,
            OP_TYPE_OF => DecodedOp::TypeOf,

            OP_JUMP => DecodedOp::Jump(arg as i32),
            OP_JUMP_IF_FALSE => DecodedOp::JumpIfFalse(arg as i32),
            OP_JUMP_IF_TRUE => DecodedOp::JumpIfTrue(arg as i32),
            OP_JUMP_IF_NULLISH => DecodedOp::JumpIfNullish(arg as i32),
            OP_JUMP_IF_NOT_NULLISH => DecodedOp::JumpIfNotNullish(arg as i32),
            OP_JUMP_IF_UNDEF => DecodedOp::JumpIfUndef(arg as i32),
            OP_JUMP_IF_EMPTY => DecodedOp::JumpIfEmpty(arg as i32),

            OP_CALL => DecodedOp::Call(arg as u16),
            OP_CALL_ELEM => DecodedOp::CallElem(arg as u16),
            OP_CALL_SPREAD => DecodedOp::CallSpread,
            OP_CALL_METHOD_SPREAD => DecodedOp::CallMethodSpread(Atom(arg)),
            OP_CALL_ELEM_SPREAD => DecodedOp::CallElemSpread,
            OP_CALL_SUPER => DecodedOp::CallSuper(arg as u16),
            OP_CALL_SUPER_SPREAD => DecodedOp::CallSuperSpread,
            OP_CALL_DIRECT_EVAL => DecodedOp::CallDirectEval(arg as u16),
            OP_NEW => DecodedOp::New(arg as u16),
            OP_NEW_SPREAD => DecodedOp::NewSpread,

            OP_RETURN => DecodedOp::Return,
            OP_THROW => DecodedOp::Throw,
            OP_THROW_TDZ => DecodedOp::ThrowTdz(Atom(arg)),
            OP_THROW_CONST => DecodedOp::ThrowConst(Atom(arg)),

            OP_ENTER_TRY => DecodedOp::EnterTry(arg as u16),
            OP_LEAVE_TRY => DecodedOp::LeaveTry,

            OP_GET_ITERATOR => DecodedOp::GetIterator,
            OP_GET_ASYNC_ITERATOR => DecodedOp::GetAsyncIterator,
            OP_ITERATOR_NEXT => DecodedOp::IteratorNext,
            OP_ITERATOR_CLOSE => DecodedOp::IteratorClose,
            OP_FOR_IN_KEYS => DecodedOp::ForInKeys,
            OP_REST_OBJECT => DecodedOp::RestObject(arg as u16),

            OP_YIELD => DecodedOp::Yield,
            OP_AWAIT => DecodedOp::Await,

            OP_CREATE_TEMPLATE_OBJECT => DecodedOp::CreateTemplateObject(arg as u16),
            _ => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TryEntry {
    pub catch_ip: Option<u32>,
    pub finally_ip: Option<u32>,
    pub stack_depth: u16,
    pub env_depth: u16,
}

#[derive(Clone, Debug)]
pub struct RegexConst {
    pub pattern: String,
    pub flags: String,
}

#[derive(Clone, Debug)]
pub struct TemplateConst {
    pub cooked: Vec<Option<Arc<[u16]>>>,
    pub raw: Vec<Arc<[u16]>>,
}

pub enum SourceText {
    Plain(Box<str>),
    Deflated { bytes: Box<[u8]>, orig_len: u32 },
}

impl SourceText {
    #[inline]
    pub fn byte_len(&self) -> usize {
        match self {
            SourceText::Plain(s) => s.len(),
            SourceText::Deflated { bytes, .. } => bytes.len(),
        }
    }
}

pub struct ScriptSource {
    pub url: Box<str>,
    pub source: SourceText,
}

impl ScriptSource {
    pub fn new(url: &str, code: &str) -> Arc<Self> {
        let source = if code.len() > 1024 && code.len() <= u32::MAX as usize {
            let mut enc = flate2::write::DeflateEncoder::new(
                Vec::with_capacity(code.len() / 3),
                flate2::Compression::new(5),
            );
            let finished = enc
                .write_all(code.as_bytes())
                .ok()
                .and_then(|()| enc.finish().ok());
            match finished {
                Some(out) if out.len() < code.len() * 3 / 4 => SourceText::Deflated {
                    bytes: out.into_boxed_slice(),
                    orig_len: code.len() as u32,
                },
                _ => SourceText::Plain(Box::from(code)),
            }
        } else {
            SourceText::Plain(Box::from(code))
        };
        Arc::new(Self {
            url: Box::from(url),
            source,
        })
    }
}

pub const CHUNK_STRICT: u16 = 1 << 0;
pub const CHUNK_ARROW: u16 = 1 << 1;
pub const CHUNK_ASYNC: u16 = 1 << 2;
pub const CHUNK_GENERATOR: u16 = 1 << 3;
pub const CHUNK_DERIVED_CTOR: u16 = 1 << 4;
pub const CHUNK_CLASS_CTOR: u16 = 1 << 5;
pub const CHUNK_METHOD: u16 = 1 << 6;
pub const CHUNK_USES_ARGUMENTS: u16 = 1 << 7;
pub const CHUNK_HAS_WITH: u16 = 1 << 8;
pub const CHUNK_CAPTURES_ENV: u16 = 1 << 9;

pub struct ChunkExtras {
    pub lines: ThinSlice<(u32, u32)>,
    pub nums: ThinSlice<f64>,
    pub bigints: ThinSlice<Arc<num_bigint::BigInt>>,
    pub regexes: ThinSlice<RegexConst>,
    pub templates: ThinSlice<TemplateConst>,
    pub tries: ThinSlice<TryEntry>,
    pub rest_exclusions: ThinSlice<ThinSlice<Atom>>,
}

pub struct Chunk {
    pub script: Arc<ScriptSource>,
    pub code: ThinSlice<Op>,
    pub strs: ThinSlice<SharedStr>,
    pub funcs: ThinSlice<Arc<Chunk>>,
    pub extras: Option<Box<ChunkExtras>>,
    pub name: Option<Atom>,
    pub source_start: u32,
    pub source_end: u32,
    pub start_line: u32,
    pub param_count: u16,
    pub length: u16,
    pub local_count: u16,
    pub root_env_size: u16,
    pub flags: u16,
}

impl Chunk {
    #[inline]
    pub fn url(&self) -> &str {
        &self.script.url
    }

    #[inline]
    pub fn source_slice(&self) -> Cow<'_, str> {
        let start = self.source_start as usize;
        let end = self.source_end as usize;
        match &self.script.source {
            SourceText::Plain(s) => Cow::Borrowed(s.get(start..end).unwrap_or("")),
            SourceText::Deflated { bytes, orig_len } => {
                let orig = *orig_len as usize;
                if start >= end || end > orig {
                    return Cow::Borrowed("");
                }
                let mut dec = flate2::read::DeflateDecoder::new(&bytes[..]);
                let mut inflated = String::with_capacity(orig);
                if dec.read_to_string(&mut inflated).is_ok() {
                    if let Some(slice) = inflated.get(start..end) {
                        return Cow::Owned(slice.to_owned());
                    }
                }
                Cow::Borrowed("")
            }
        }
    }

    #[inline]
    pub fn nums(&self) -> &[f64] {
        self.extras.as_deref().map_or(&[], |e| e.nums.as_slice())
    }

    #[inline]
    pub fn lines(&self) -> &[(u32, u32)] {
        self.extras.as_deref().map_or(&[], |e| e.lines.as_slice())
    }

    #[inline(always)]
    pub fn strict(&self) -> bool {
        (self.flags & CHUNK_STRICT) != 0
    }

    #[inline(always)]
    pub fn is_arrow(&self) -> bool {
        (self.flags & CHUNK_ARROW) != 0
    }

    #[inline(always)]
    pub fn is_async(&self) -> bool {
        (self.flags & CHUNK_ASYNC) != 0
    }

    #[inline(always)]
    pub fn is_generator(&self) -> bool {
        (self.flags & CHUNK_GENERATOR) != 0
    }

    #[inline(always)]
    pub fn is_derived_ctor(&self) -> bool {
        (self.flags & CHUNK_DERIVED_CTOR) != 0
    }

    #[inline(always)]
    pub fn is_class_ctor(&self) -> bool {
        (self.flags & CHUNK_CLASS_CTOR) != 0
    }

    #[inline(always)]
    pub fn is_method(&self) -> bool {
        (self.flags & CHUNK_METHOD) != 0
    }

    #[inline(always)]
    pub fn uses_arguments(&self) -> bool {
        (self.flags & CHUNK_USES_ARGUMENTS) != 0
    }

    #[inline(always)]
    pub fn has_with(&self) -> bool {
        (self.flags & CHUNK_HAS_WITH) != 0
    }

    #[inline(always)]
    pub fn captures_env(&self) -> bool {
        (self.flags & CHUNK_CAPTURES_ENV) != 0
    }
}

const _: () = assert!(std::mem::size_of::<Op>() == 4);
const _: () = assert!(std::mem::size_of::<ThinSlice<Op>>() == 8);
const _: () = assert!(
    std::mem::size_of::<AtomicU32>() == 4 && std::mem::align_of::<AtomicU32>() == 4
);
const _: () = assert!(std::mem::size_of::<SharedStr>() == 8);
const _: () = assert!(std::mem::size_of::<ChunkExtras>() <= 64);
const _: () = assert!(std::mem::size_of::<Chunk>() <= 72);

pub type JitEntryFn = unsafe extern "C" fn(*mut Val, *const f64) -> u64;
