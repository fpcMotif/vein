//! The part of JavaScriptCore's C API that Vein uses. It is the same on macOS, where the library comes with the system, and on Linux.
#![allow(non_snake_case)]
use std::ffi::{CString, c_char, c_int, c_uint, c_void};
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
    fn JSStringGetCharactersPtr(s: Str) -> *const u16;
    fn JSStringGetLength(s: Str) -> usize;
    fn JSStringCreateWithUTF8CString(p: *const c_char) -> Str;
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

/// A JavaScript heap and its global object.
#[derive(Clone, Copy)]
pub struct Js(pub Ctx);

struct Owned(Str);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { JSStringRelease(self.0) }
    }
}
fn js_str(s: &str) -> Owned {
    if s.len() < 256 && s.is_ascii() && !s.contains('\0') {
        let c = CString::new(s).unwrap();
        return Owned(unsafe { JSStringCreateWithUTF8CString(c.as_ptr()) });
    }
    let u: Vec<u16> = s.encode_utf16().collect();
    Owned(unsafe { JSStringCreateWithCharacters(u.as_ptr(), u.len()) })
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
    /// Gives `f` the text as UTF-16, without a copy.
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
    pub fn to_string(self, v: Val) -> String {
        self.with_utf16(v, String::from_utf16_lossy)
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
