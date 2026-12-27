//! The part of JavaScriptCore's C API that Vein uses. It is the same on macOS, where the library comes with the system, and on Linux.
#![allow(non_snake_case)]
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub type Ctx = *mut c_void;
pub type Val = *const c_void;
pub type Obj = *mut c_void;
type Str = *mut c_void;
pub type Native = unsafe extern "C" fn(Ctx, Obj, Obj, usize, *const Val, *mut Val) -> Val;

#[cfg_attr(target_os = "macos", link(name = "JavaScriptCore", kind = "framework"))]
#[cfg_attr(target_os = "linux", link(name = "javascriptcoregtk-6.0"))]
unsafe extern "C" {
    fn JSGlobalContextCreate(class: *const c_void) -> Ctx;
    fn JSGlobalContextRelease(c: Ctx);
    fn JSContextGetGroup(c: Ctx) -> *const c_void;
    fn JSContextGetGlobalObject(c: Ctx) -> Obj;
    fn JSEvaluateScript(c: Ctx, code: Str, this: Obj, url: Str, line: c_int, exc: *mut Val) -> Val;
    fn JSStringCreateWithCharacters(p: *const u16, n: usize) -> Str;
    fn JSStringCreateWithUTF8CString(s: *const c_char) -> Str;
    fn JSStringGetCharactersPtr(s: Str) -> *const u16;
    fn JSStringGetLength(s: Str) -> usize;
    fn JSStringGetUTF8CString(s: Str, buf: *mut c_char, cap: usize) -> usize;
    fn JSStringRelease(s: Str);
    fn JSValueMakeUndefined(c: Ctx) -> Val;
    fn JSValueMakeNull(c: Ctx) -> Val;
    fn JSValueMakeBoolean(c: Ctx, b: bool) -> Val;
    fn JSValueMakeNumber(c: Ctx, n: f64) -> Val;
    fn JSValueMakeString(c: Ctx, s: Str) -> Val;
    fn JSValueToNumber(c: Ctx, v: Val, exc: *mut Val) -> f64;
    fn JSValueToBoolean(c: Ctx, v: Val) -> bool;
    fn JSValueToStringCopy(c: Ctx, v: Val, exc: *mut Val) -> Str;
    fn JSValueIsNumber(c: Ctx, v: Val) -> bool;
    fn JSValueIsNull(c: Ctx, v: Val) -> bool;
    fn JSValueIsUndefined(c: Ctx, v: Val) -> bool;
    fn JSValueProtect(c: Ctx, v: Val);
    fn JSGarbageCollect(c: Ctx);
    fn JSObjectMake(c: Ctx, class: *const c_void, data: *mut c_void) -> Obj;
    fn JSObjectMakeArray(c: Ctx, n: usize, v: *const Val, exc: *mut Val) -> Obj;
    fn JSObjectMakeFunctionWithCallback(c: Ctx, name: Str, f: Native) -> Obj;
    fn JSObjectSetProperty(c: Ctx, o: Obj, k: Str, v: Val, attrs: c_uint, exc: *mut Val);
    fn JSObjectGetProperty(c: Ctx, o: Obj, k: Str, exc: *mut Val) -> Val;
    fn JSObjectGetPropertyAtIndex(c: Ctx, o: Obj, i: c_uint, exc: *mut Val) -> Val;
    fn JSObjectCallAsFunction(c: Ctx, f: Obj, this: Obj, n: usize, a: *const Val, exc: *mut Val) -> Val;
    fn JSObjectMakeTypedArray(c: Ctx, kind: c_int, n: usize, exc: *mut Val) -> Obj;
    fn JSObjectGetTypedArrayBytesPtr(c: Ctx, o: Obj, exc: *mut Val) -> *mut c_void;
    fn JSObjectGetTypedArrayByteLength(c: Ctx, o: Obj, exc: *mut Val) -> usize;
    fn JSObjectGetTypedArrayByteOffset(c: Ctx, o: Obj, exc: *mut Val) -> usize;
}

unsafe extern "C" {
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// A function that JavaScriptCore has but does not promise to keep
fn hidden(name: &std::ffi::CStr) -> Option<*mut c_void> {
    let everywhere = if cfg!(target_os = "macos") { -2isize as *mut c_void } else { null_mut() };
    let p = unsafe { dlsym(everywhere, name.as_ptr()) };
    (!p.is_null()).then_some(p)
}

const INT32: c_int = 2;
const UINT8: c_int = 3;

thread_local! {
    static UTF8_IN_SCRATCH: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
    static UTF8_OUT_SCRATCH: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
    static U16_SCRATCH: std::cell::Cell<Vec<u16>> = const { std::cell::Cell::new(Vec::new()) };
}

/// A JavaScript heap and its global object.
#[derive(Clone, Copy)]
pub struct Js(pub Ctx);

struct Owned(Str);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { JSStringRelease(self.0) }
    }
}

fn widen_bytes(bytes: &[u8]) -> Owned {
    if bytes.len() <= 256 {
        let mut stack = [0u16; 256];
        for (d, &b) in stack[..bytes.len()].iter_mut().zip(bytes) {
            *d = b as u16;
        }
        return Owned(unsafe { JSStringCreateWithCharacters(stack.as_ptr(), bytes.len()) });
    }
    let mut u = U16_SCRATCH.take();
    u.clear();
    u.extend(bytes.iter().map(|&b| b as u16));
    let s = Owned(unsafe { JSStringCreateWithCharacters(u.as_ptr(), u.len()) });
    if u.capacity() <= (4 << 20) {
        U16_SCRATCH.set(u);
    }
    s
}

/// Creates a `JSStringRef` from valid UTF-8 or ASCII bytes without widening to UTF-16 whenever
/// there is no interior NUL (`\0`), letting JSC store ASCII as compact 8-bit `LChar`.
fn utf8_c_str(bytes: &[u8]) -> Option<Owned> {
    if bytes.is_empty() {
        return Some(Owned(unsafe { JSStringCreateWithUTF8CString(c"".as_ptr()) }));
    }
    if bytes.contains(&0) {
        return None;
    }
    if bytes.len() <= 512 {
        let mut stack = [0u8; 513];
        stack[..bytes.len()].copy_from_slice(bytes);
        stack[bytes.len()] = 0;
        return Some(Owned(unsafe { JSStringCreateWithUTF8CString(stack.as_ptr() as *const c_char) }));
    }
    let mut buf = UTF8_OUT_SCRATCH.take();
    buf.clear();
    buf.reserve(bytes.len() + 1);
    buf.extend_from_slice(bytes);
    buf.push(0);
    let s = Owned(unsafe { JSStringCreateWithUTF8CString(buf.as_ptr() as *const c_char) });
    if buf.capacity() <= (8 << 20) {
        UTF8_OUT_SCRATCH.set(buf);
    }
    Some(s)
}

fn js_str(s: &str) -> Owned {
    if let Some(owned) = utf8_c_str(s.as_bytes()) {
        return owned;
    }
    if s.is_ascii() {
        return widen_bytes(s.as_bytes());
    }
    let mut u = U16_SCRATCH.take();
    u.clear();
    u.extend(s.encode_utf16());
    let owned = Owned(unsafe { JSStringCreateWithCharacters(u.as_ptr(), u.len()) });
    if u.capacity() <= (4 << 20) {
        U16_SCRATCH.set(u);
    }
    owned
}

impl Js {
    pub fn new() -> Self {
        Js(unsafe { JSGlobalContextCreate(null()) })
    }
    /// Ends this heap. Nothing from it may be used afterwards.
    pub unsafe fn release(self) {
        unsafe { JSGlobalContextRelease(self.0) }
    }
    pub fn global(self) -> Obj {
        unsafe { JSContextGetGlobalObject(self.0) }
    }
    /// Asks for a collection of garbage soon.
    pub fn tidy(self) {
        unsafe { JSGarbageCollect(self.0) }
    }
    pub fn undefined(self) -> Val {
        unsafe { JSValueMakeUndefined(self.0) }
    }
    pub fn null(self) -> Val {
        unsafe { JSValueMakeNull(self.0) }
    }
    pub fn bool(self, b: bool) -> Val {
        unsafe { JSValueMakeBoolean(self.0, b) }
    }
    pub fn num(self, n: f64) -> Val {
        unsafe { JSValueMakeNumber(self.0, n) }
    }
    pub fn str(self, s: &str) -> Val {
        unsafe { JSValueMakeString(self.0, js_str(s).0) }
    }
    pub fn str16(self, s: &[u16]) -> Val {
        unsafe { JSValueMakeString(self.0, Owned(JSStringCreateWithCharacters(s.as_ptr(), s.len())).0) }
    }
    pub fn ascii_str(self, ascii: &[u8]) -> Val {
        let owned = utf8_c_str(ascii).unwrap_or_else(|| widen_bytes(ascii));
        unsafe { JSValueMakeString(self.0, owned.0) }
    }
    pub fn latin1_str(self, bytes: &[u8]) -> Val {
        if bytes.is_ascii()
            && let Some(owned) = utf8_c_str(bytes)
        {
            return unsafe { JSValueMakeString(self.0, owned.0) };
        }
        unsafe { JSValueMakeString(self.0, widen_bytes(bytes).0) }
    }
    /// Zero-allocation ASCII string builder: `fill` writes up to `cap` non-NUL ASCII bytes directly
    /// into a reused scratch buffer, which is then handed to JSC as an 8-bit `LChar` string.
    pub fn make_ascii_str_with(self, cap: usize, fill: impl FnOnce(&mut [u8]) -> Option<usize>) -> Option<Val> {
        if cap == 0 {
            let _ = fill(&mut [])?;
            let owned = Owned(unsafe { JSStringCreateWithUTF8CString(c"".as_ptr()) });
            return Some(unsafe { JSValueMakeString(self.0, owned.0) });
        }
        if cap <= 512 {
            let mut stack = [0u8; 513];
            let written = fill(&mut stack[..cap])?;
            stack[written] = 0;
            let owned = Owned(unsafe { JSStringCreateWithUTF8CString(stack.as_ptr() as *const c_char) });
            return Some(unsafe { JSValueMakeString(self.0, owned.0) });
        }
        let mut buf = UTF8_OUT_SCRATCH.take();
        if buf.len() < cap + 1 {
            buf.resize(cap + 1, 0);
        }
        let res = fill(&mut buf[..cap]);
        let val = res.map(|written| {
            buf[written] = 0;
            let owned = Owned(unsafe { JSStringCreateWithUTF8CString(buf.as_ptr() as *const c_char) });
            unsafe { JSValueMakeString(self.0, owned.0) }
        });
        if buf.capacity() <= (8 << 20) {
            UTF8_OUT_SCRATCH.set(buf);
        }
        val
    }
    pub fn str_from_utf8_bytes(self, bytes: &[u8]) -> Val {
        if std::str::from_utf8(bytes).is_ok()
            && let Some(owned) = utf8_c_str(bytes)
        {
            return unsafe { JSValueMakeString(self.0, owned.0) };
        }
        self.str(&String::from_utf8_lossy(bytes))
    }
    pub fn to_num(self, v: Val) -> f64 {
        unsafe { JSValueToNumber(self.0, v, null_mut()) }
    }
    pub fn to_bool(self, v: Val) -> bool {
        unsafe { JSValueToBoolean(self.0, v) }
    }
    pub fn is_num(self, v: Val) -> bool {
        unsafe { JSValueIsNumber(self.0, v) }
    }
    pub fn is_nullish(self, v: Val) -> bool {
        unsafe { JSValueIsNull(self.0, v) || JSValueIsUndefined(self.0, v) }
    }
    /// Gives `f` the text as UTF-16, without a copy when JSC already stores UTF-16.
    pub fn with_utf16<R>(self, v: Val, f: impl FnOnce(&[u16]) -> R) -> R {
        unsafe {
            let s = JSValueToStringCopy(self.0, v, null_mut());
            if s.is_null() {
                return f(&[]);
            }
            let s = Owned(s);
            let n = JSStringGetLength(s.0);
            if n == 0 { f(&[]) } else { f(std::slice::from_raw_parts(JSStringGetCharactersPtr(s.0), n)) }
        }
    }
    /// Gives `f` the text encoded as valid UTF-8 (replacing unpaired surrogates with U+FFFD)
    /// using JSC's native C++ 8-bit/SIMD converter into a reused buffer.
    pub fn with_utf8<R>(self, v: Val, f: impl FnOnce(&[u8]) -> R) -> R {
        unsafe {
            let s = JSValueToStringCopy(self.0, v, null_mut());
            if s.is_null() {
                return f(&[]);
            }
            let s = Owned(s);
            let n = JSStringGetLength(s.0);
            if n == 0 {
                return f(&[]);
            }
            let cap = n.saturating_mul(3).saturating_add(1);
            if cap <= 512 {
                let mut stack = [0u8; 512];
                let written = JSStringGetUTF8CString(s.0, stack.as_mut_ptr() as *mut c_char, cap);
                if written > n && std::str::from_utf8(&stack[..written - 1]).is_ok() {
                    return f(&stack[..written - 1]);
                }
                let u16s = std::slice::from_raw_parts(JSStringGetCharactersPtr(s.0), n);
                let fallback = String::from_utf16_lossy(u16s);
                return f(fallback.as_bytes());
            }
            let mut buf = UTF8_IN_SCRATCH.take();
            if buf.len() < cap {
                buf.resize(cap, 0);
            }
            let written = JSStringGetUTF8CString(s.0, buf.as_mut_ptr() as *mut c_char, cap);
            let out = if written > n && std::str::from_utf8(&buf[..written - 1]).is_ok() {
                f(&buf[..written - 1])
            } else {
                let u16s = std::slice::from_raw_parts(JSStringGetCharactersPtr(s.0), n);
                let fallback = String::from_utf16_lossy(u16s);
                f(fallback.as_bytes())
            };
            if buf.capacity() <= (8 << 20) {
                UTF8_IN_SCRATCH.set(buf);
            }
            out
        }
    }
    pub fn to_string(self, v: Val) -> String {
        self.with_utf8(v, |b| String::from_utf8_lossy(b).into_owned())
    }
    pub fn array(self, v: &[Val]) -> Val {
        unsafe { JSObjectMakeArray(self.0, v.len(), v.as_ptr(), null_mut()) }
    }
    pub fn object(self) -> Obj {
        unsafe { JSObjectMake(self.0, null(), null_mut()) }
    }
    fn typed<T: Copy>(self, kind: c_int, d: &[T]) -> Val {
        unsafe {
            let o = JSObjectMakeTypedArray(self.0, kind, d.len(), null_mut());
            if !d.is_empty() {
                std::ptr::copy_nonoverlapping(d.as_ptr(), JSObjectGetTypedArrayBytesPtr(self.0, o, null_mut()) as *mut T, d.len());
            }
            o
        }
    }
    pub fn ints(self, d: &[i32]) -> Val {
        self.typed(INT32, d)
    }
    pub fn bytes(self, d: &[u8]) -> Val {
        self.typed(UINT8, d)
    }
    /// Allocates a JSC `Uint8Array` of `len` bytes and returns `(object, mutable_slice)` for direct zero-copy writes.
    pub fn make_bytes(self, len: usize) -> (Val, &'static mut [u8]) {
        unsafe {
            let o = JSObjectMakeTypedArray(self.0, UINT8, len, null_mut());
            if len == 0 {
                return (o, &mut []);
            }
            let p = JSObjectGetTypedArrayBytesPtr(self.0, o, null_mut()) as *mut u8;
            if p.is_null() {
                return (o, &mut []);
            }
            let off = JSObjectGetTypedArrayByteOffset(self.0, o, null_mut());
            (o, std::slice::from_raw_parts_mut(p.add(off), len))
        }
    }
    /// Encodes `v` directly from JSC's UTF-16 buffer into a newly allocated JSC `Uint8Array` via Blood SIMD (`veinkit::utf16_to_utf8`) with zero intermediate copies.
    pub fn utf8_bytes(self, v: Val) -> Val {
        self.with_utf16(v, |u16s| {
            if u16s.is_empty() {
                return self.make_bytes(0).0;
            }
            let len = crate::veinkit::utf16_utf8_len(u16s);
            let (val, dst) = self.make_bytes(len);
            let written = crate::veinkit::utf16_to_utf8(u16s, dst).unwrap_or(0);
            debug_assert_eq!(written, len);
            val
        })
    }
    /// The memory of a typed array. It is only valid until JavaScript runs again.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn view<'a, T>(self, v: Val) -> &'a mut [T] {
        unsafe {
            let o = v as Obj;
            let n = JSObjectGetTypedArrayByteLength(self.0, o, null_mut()) / size_of::<T>();
            let p = JSObjectGetTypedArrayBytesPtr(self.0, o, null_mut()) as *mut u8;
            if n == 0 || p.is_null() {
                return &mut [];
            }
            std::slice::from_raw_parts_mut(p.add(JSObjectGetTypedArrayByteOffset(self.0, o, null_mut())) as *mut T, n)
        }
    }
    pub fn set(self, o: Obj, k: &str, v: Val) {
        unsafe { JSObjectSetProperty(self.0, o, js_str(k).0, v, 0, null_mut()) }
    }
    pub fn get(self, o: Obj, k: &str) -> Val {
        unsafe { JSObjectGetProperty(self.0, o, js_str(k).0, null_mut()) }
    }
    pub fn get_index(self, o: Obj, i: u32) -> Val {
        unsafe { JSObjectGetPropertyAtIndex(self.0, o, i as c_uint, null_mut()) }
    }
    pub fn func(self, o: Obj, k: &str, f: Native) {
        self.set(o, k, unsafe { JSObjectMakeFunctionWithCallback(self.0, js_str(k).0, f) });
    }
    /// Calls `f` with the promise and the reason when nobody handles a rejection. Apple does not document this function, so it may be missing.
    pub fn on_rejection(self, f: Val) {
        if let Some(p) = hidden(c"JSGlobalContextSetUnhandledRejectionCallback") {
            let set: unsafe extern "C" fn(Ctx, Obj, *mut Val) = unsafe { std::mem::transmute(p) };
            unsafe { set(self.0, f as Obj, null_mut()) }
        }
    }
    /// Lets scripts run for as long as they like, until `stop` is set.
    pub fn stop_when(self, stop: Arc<AtomicBool>) {
        type Asked = unsafe extern "C" fn(Ctx, *mut c_void) -> bool;
        unsafe extern "C" fn asked(_: Ctx, stop: *mut c_void) -> bool {
            unsafe { &*(stop as *const AtomicBool) }.load(Ordering::Acquire)
        }
        if let Some(p) = hidden(c"JSContextGroupSetExecutionTimeLimit") {
            let set: unsafe extern "C" fn(*const c_void, f64, Asked, *mut c_void) = unsafe { std::mem::transmute(p) };
            // The heap may ask until it is gone, so the flag stays for good
            unsafe { set(JSContextGetGroup(self.0), 0.05, asked, Arc::into_raw(stop) as *mut c_void) }
        }
    }
    /// Stops a script that has run for this many seconds without a break, and says where it was.
    pub fn limit(self, seconds: f64) {
        type Asked = unsafe extern "C" fn(Ctx, *mut c_void) -> bool;
        unsafe extern "C" fn stop(c: Ctx, _: *mut c_void) -> bool {
            let mut at = String::new();
            if let Some(p) = hidden(c"JSContextCreateBacktrace") {
                let trace: unsafe extern "C" fn(Ctx, c_uint) -> Str = unsafe { std::mem::transmute(p) };
                let t = Owned(unsafe { trace(c, 12) });
                if !t.0.is_null() {
                    at = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(JSStringGetCharactersPtr(t.0), JSStringGetLength(t.0)) });
                }
            }
            eprintln!("vein: stopped a script that did not end\n{at}");
            true
        }
        if let Some(p) = hidden(c"JSContextGroupSetExecutionTimeLimit") {
            let set: unsafe extern "C" fn(*const c_void, f64, Asked, *mut c_void) = unsafe { std::mem::transmute(p) };
            unsafe { set(JSContextGetGroup(self.0), seconds, stop, null_mut()) }
        }
    }
    pub fn protect(self, v: Val) {
        unsafe { JSValueProtect(self.0, v) }
    }
    pub fn eval(self, code: &str, url: &str) -> Result<Val, Val> {
        let mut e = null();
        let v = unsafe { JSEvaluateScript(self.0, js_str(code).0, null_mut(), js_str(url).0, 1, &mut e) };
        if e.is_null() { Ok(v) } else { Err(e) }
    }
    pub fn call(self, f: Val, args: &[Val]) -> Result<Val, Val> {
        let mut e = null();
        let v = unsafe { JSObjectCallAsFunction(self.0, f as Obj, null_mut(), args.len(), args.as_ptr(), &mut e) };
        if e.is_null() { Ok(v) } else { Err(e) }
    }
}
