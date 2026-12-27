#![allow(non_snake_case)]

pub mod builtins;
pub mod builtins_ext;
pub mod bytecode;
pub mod compile;
pub mod ext_async;
pub mod ext_collections;
pub mod ext_data;
pub mod jit;
pub mod regex;
pub mod val;
pub mod vm;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};
use val::*;
use vm::{HostFn, JsObject, ObjectKind, TypedArrayData, Vm};

pub type Ctx = *mut Vm;
pub type Val = val::Val;
pub type Obj = val::Obj;
pub type Native = unsafe extern "C" fn(Ctx, Obj, Obj, usize, *const Val, *mut Val) -> Val;

#[derive(Clone, Copy)]
pub struct Js(pub Ctx);

impl Js {
    pub fn new() -> Self {
        Js(Box::into_raw(Vm::new()))
    }

    #[inline]
    fn vm<'a>(self) -> &'a mut Vm {
        unsafe { &mut *self.0 }
    }

    pub unsafe fn release(self) {
        if !self.0.is_null() {
            unsafe { drop(Box::from_raw(self.0)) };
        }
    }

    pub fn global(self) -> Obj {
        val_obj(self.vm().global)
    }

    pub fn tidy(self) {
        self.vm().gc_collect();
        crate::release_memory();
    }

    pub fn undefined(self) -> Val {
        VAL_UNDEFINED
    }

    pub fn null(self) -> Val {
        VAL_NULL
    }

    pub fn bool(self, b: bool) -> Val {
        val_bool(b)
    }

    pub fn num(self, n: f64) -> Val {
        val_num(n)
    }

    pub fn str(self, s: &str) -> Val {
        self.vm().alloc_str_utf8(s)
    }

    pub fn str16(self, s: &[u16]) -> Val {
        self.vm().alloc_str_utf16(s)
    }

    pub fn to_num(self, v: Val) -> f64 {
        self.vm().to_number(v).unwrap_or(f64::NAN)
    }

    pub fn to_bool(self, v: Val) -> bool {
        self.vm().to_boolean(v)
    }

    pub fn is_num(self, v: Val) -> bool {
        v.is_num()
    }

    pub fn is_nullish(self, v: Val) -> bool {
        v.is_nullish()
    }

    pub fn with_utf16<R>(self, v: Val, f: impl FnOnce(&[u16]) -> R) -> R {
        match self.vm().to_utf16(v) {
            Ok(arc) => f(&arc),
            Err(_) => f(&[]),
        }
    }

    pub fn to_string(self, v: Val) -> String {
        self.vm().lossy_string(v)
    }

    pub fn array(self, v: &[Val]) -> Val {
        val_obj(self.vm().new_array(v.to_vec()))
    }

    pub fn object(self) -> Obj {
        val_obj(self.vm().new_ordinary())
    }

    pub fn mark_htmldda(self, o: Obj) {
        if let Some(oid) = o.as_obj() {
            self.vm().obj_mut(oid).is_htmldda = true;
        }
    }

    fn make_typed_bytes(self, kind: TypedKind, raw_bytes: &[u8], elem_len: usize) -> Val {
        let vm = self.vm();
        let buf_id = vm.alloc_buffer(AlignedBuffer::from_slice(raw_bytes));
        let proto_idx = match kind {
            TypedKind::Int8 => 0,
            TypedKind::Uint8 => 1,
            TypedKind::Uint8Clamped => 2,
            TypedKind::Int16 => 3,
            TypedKind::Uint16 => 4,
            TypedKind::Int32 => 5,
            TypedKind::Uint32 => 6,
            TypedKind::Float16 => 7,
            TypedKind::Float32 => 8,
            TypedKind::Float64 => 9,
            TypedKind::BigInt64 => 10,
            TypedKind::BigUint64 => 11,
        };
        let proto = vm.intrinsics.typed_protos[proto_idx];
        let o = JsObject::new(
            Some(proto),
            ObjectKind::TypedArray(Box::new(TypedArrayData {
                buf: buf_id,
                kind,
                byte_offset: 0,
                len: elem_len,
            })),
        );
        val_obj(vm.alloc_obj(o))
    }

    pub fn ints(self, d: &[i32]) -> Val {
        let byte_len = std::mem::size_of_val(d);
        let bytes = if byte_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(d.as_ptr() as *const u8, byte_len) }
        };
        self.make_typed_bytes(TypedKind::Int32, bytes, d.len())
    }

    pub fn bytes(self, d: &[u8]) -> Val {
        self.make_typed_bytes(TypedKind::Uint8, d, d.len())
    }

    pub fn take_bytes_utf8(self, v: Val) -> Option<String> {
        let vm = self.vm();
        let oid = v.as_obj()?;
        let (buf_id, byte_offset, len) = match &vm.obj(oid).kind {
            ObjectKind::TypedArray(ta) if ta.kind == TypedKind::Uint8 => {
                (ta.buf, ta.byte_offset, ta.len)
            }
            _ => return None,
        };
        let buf = vm.buffers.get_mut(buf_id as usize)?.as_mut()?;
        if buf.detached {
            return None;
        }
        let old_byte_len = buf.byte_len;
        let end = byte_offset.checked_add(len)?;
        if end > old_byte_len {
            return None;
        }
        let bytes = &buf.as_bytes()[byte_offset..end];
        let s = match std::str::from_utf8(bytes) {
            Ok(utf8) => utf8.to_owned(),
            Err(_) => String::from_utf8_lossy(bytes).into_owned(),
        };
        if byte_offset == 0 && len == old_byte_len {
            buf.words = Vec::new();
            buf.byte_len = 0;
            buf.detached = true;
        }
        Some(s)
    }

    #[allow(clippy::mut_from_ref)]
    pub unsafe fn view<'a, T>(self, v: Val) -> &'a mut [T] {
        let vm = self.vm();
        let Some(oid) = v.as_obj() else {
            return &mut [];
        };
        let (buf_id, byte_offset, byte_len) = match &vm.obj(oid).kind {
            ObjectKind::TypedArray(ta) => {
                (ta.buf, ta.byte_offset, ta.len * ta.kind.elem_size())
            }
            ObjectKind::ArrayBuffer(buf) | ObjectKind::SharedArrayBuffer(buf) => {
                let bl = vm.buffers.get(*buf as usize).and_then(|b| b.as_ref()).map_or(0, |b| b.byte_len);
                (*buf, 0, bl)
            }
            ObjectKind::DataView(dv) => (dv.buf, dv.byte_offset, dv.byte_len),
            _ => return &mut [],
        };
        let Some(Some(buf)) = vm.buffers.get_mut(buf_id as usize) else {
            return &mut [];
        };
        if buf.detached || byte_len == 0 || size_of::<T>() == 0 {
            return &mut [];
        }
        let total = buf.byte_len;
        if byte_offset + byte_len > total {
            return &mut [];
        }
        let count = byte_len / size_of::<T>();
        if count == 0 {
            return &mut [];
        }
        unsafe {
            let ptr = buf.as_mut_ptr().add(byte_offset) as *mut T;
            std::slice::from_raw_parts_mut(ptr, count)
        }
    }

    pub fn set(self, o: Obj, k: &str, v: Val) {
        let vm = self.vm();
        let atom = vm.atoms.intern_str(k);
        let _ = vm.set_prop_atom(o, atom, v, false);
    }

    pub fn get(self, o: Obj, k: &str) -> Val {
        let vm = self.vm();
        let atom = vm.atoms.intern_str(k);
        vm.get_prop_atom(o, atom).unwrap_or(VAL_UNDEFINED)
    }

    pub fn func(self, o: Obj, k: &str, f: Native) {
        let vm = self.vm();
        let name = vm.atoms.intern_str(k);
        let mut fn_obj = JsObject::new(
            Some(vm.intrinsics.function_proto),
            ObjectKind::HostFn(Box::new(HostFn { callback: f, name })),
        );
        let name_val = vm.alloc_str_arc(vm.atoms.get_arc(name));
        fn_obj.upsert_own_prop(PropKey::Atom(ATOM_NAME), PropSlot::Data(name_val), PROP_CONFIGURABLE);
        fn_obj.upsert_own_prop(PropKey::Atom(ATOM_LENGTH), PropSlot::Data(val_num(0.0)), PROP_CONFIGURABLE);
        let fid = vm.alloc_obj(fn_obj);
        let _ = vm.set_prop_atom(o, name, val_obj(fid), false);
    }

    pub fn on_rejection(self, f: Val) {
        self.vm().rejection_cb = f.as_obj();
    }

    pub fn stop_when(self, stop: Arc<AtomicBool>) {
        let vm = self.vm();
        vm.stop_flag = Some(stop);
        vm.time_limit_secs = None;
    }

    pub fn limit(self, seconds: f64) {
        self.vm().time_limit_secs = Some(seconds);
    }

    pub fn protect(self, v: Val) {
        self.vm().protected.push(v);
    }

    pub fn unprotect(self, v: Val) {
        let vm = self.vm();
        if let Some(pos) = vm.protected.iter().rposition(|&x| x == v) {
            vm.protected.swap_remove(pos);
        }
    }

    pub fn make_syntax_error(self, msg: &str) -> Val {
        self.vm().make_error(vm::ErrKind::SyntaxError, msg)
    }

    pub fn eval(self, code: &str, url: &str) -> Result<Val, Val> {
        self.vm().eval_top(code, url)
    }

    pub fn pre_compile_gc(self) {
        let vm = self.vm();
        let cleared = vm.host_inhibit > 0;
        if cleared {
            vm.host_inhibit -= 1;
        }
        if vm.native_inhibit == 0 && vm.host_inhibit == 0 {
            vm.gc_collect();
            crate::release_memory();
        }
        if cleared {
            vm.host_inhibit += 1;
        }
    }

    pub fn eval_owned_allow_gc(self, code: String, url: &str) -> Result<Val, Val> {
        let vm = self.vm();
        let cleared = vm.host_inhibit > 0;
        if cleared {
            vm.host_inhibit -= 1;
        }
        let res = vm.eval_owned_top(code, url);
        if cleared {
            vm.host_inhibit += 1;
        }
        res
    }

    pub fn call(self, f: Val, args: &[Val]) -> Result<Val, Val> {
        self.vm().call_top(f, args)
    }
}

pub fn run_cli(args: Vec<String>) -> Result<(), String> {
    if args.is_empty() {
        return Err("run needs a file".into());
    }
    let (eval_flag, target, rest_args) = if args[0] == "-e" || args[0] == "--eval" {
        let code = args.get(1).ok_or("run -e needs code")?.clone();
        (true, code, args[2..].to_vec())
    } else {
        (false, args[0].clone(), args[1..].to_vec())
    };
    let (code, url) = if eval_flag {
        (target, "[eval]".to_string())
    } else {
        let text = std::fs::read_to_string(&target).map_err(|e| format!("{target}: {e}"))?;
        let text = if let Some(stripped) = text.strip_prefix("#!") {
            stripped.split_once('\n').map_or("", |(_, rest)| rest).to_string()
        } else {
            text
        };
        (text, target.clone())
    };

    let js = Js::new();
    let result = install_cli_globals_and_run(js, &code, &url, &rest_args);
    unsafe { js.release() };
    result
}

fn install_cli_globals_and_run(js: Js, code: &str, url: &str, cli_args: &[String]) -> Result<(), String> {
    unsafe extern "C" fn cli_print(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, _: *mut Val) -> Val {
        let js = Js(c);
        let parts: Vec<String> = (0..n).map(|i| js.to_string(unsafe { *a.add(i) })).collect();
        println!("{}", parts.join(" "));
        js.undefined()
    }
    unsafe extern "C" fn cli_eprint(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, _: *mut Val) -> Val {
        let js = Js(c);
        let parts: Vec<String> = (0..n).map(|i| js.to_string(unsafe { *a.add(i) })).collect();
        eprintln!("{}", parts.join(" "));
        js.undefined()
    }
    unsafe extern "C" fn cli_exit(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, _: *mut Val) -> Val {
        let js = Js(c);
        let code = if n > 0 { js.to_num(unsafe { *a }) as i32 } else { 0 };
        std::process::exit(code);
    }
    unsafe extern "C" fn cli_now(c: Ctx, _: Obj, _: Obj, _: usize, _: *const Val, _: *mut Val) -> Val {
        static T0: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
        Js(c).num(T0.elapsed().as_secs_f64() * 1000.0)
    }
    unsafe extern "C" fn cli_read_file(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, exc: *mut Val) -> Val {
        let js = Js(c);
        let path = if n > 0 { js.to_string(unsafe { *a }) } else { String::new() };
        match std::fs::read_to_string(&path) {
            Ok(s) => js.str(&s),
            Err(e) => {
                unsafe { *exc = js.vm().make_error(vm::ErrKind::Error, &format!("{path}: {e}")) };
                js.undefined()
            }
        }
    }

    let g = js.global();
    let console = js.object();
    for k in ["log", "info", "debug", "dir"] {
        js.func(console, k, cli_print);
    }
    for k in ["warn", "error", "trace"] {
        js.func(console, k, cli_eprint);
    }
    js.set(g, "console", console);

    let perf = js.object();
    js.func(perf, "now", cli_now);
    js.set(g, "performance", perf);

    let proc_obj = js.object();
    let mut argv_vals = vec![js.str("vein"), js.str(url)];
    for a in cli_args {
        argv_vals.push(js.str(a));
    }
    js.set(proc_obj, "argv", js.array(&argv_vals));
    let env_obj = js.object();
    for (k, v) in std::env::vars() {
        js.set(env_obj, &k, js.str(&v));
    }
    js.set(proc_obj, "env", env_obj);
    js.set(proc_obj, "platform", js.str(std::env::consts::OS));
    js.set(proc_obj, "arch", js.str(std::env::consts::ARCH));
    js.func(proc_obj, "exit", cli_exit);
    js.set(g, "process", proc_obj);

    let fs_obj = js.object();
    js.func(fs_obj, "readFileSync", cli_read_file);
    js.set(g, "__vein_fs", fs_obj);

    let boot = r#"
        globalThis.queueMicrotask = (fn) => Promise.resolve().then(fn);
        const __timers = [];
        let __tid = 1;
        globalThis.setTimeout = (fn, ms = 0, ...args) => {
            const id = __tid++;
            __timers.push({ id, fn, args, due: performance.now() + Math.max(0, +ms || 0), iv: 0 });
            return id;
        };
        globalThis.setInterval = (fn, ms = 0, ...args) => {
            const id = __tid++;
            const d = Math.max(1, +ms || 1);
            __timers.push({ id, fn, args, due: performance.now() + d, iv: d });
            return id;
        };
        globalThis.clearTimeout = globalThis.clearInterval = (id) => {
            const i = __timers.findIndex((t) => t.id === id);
            if (i >= 0) __timers.splice(i, 1);
        };
        globalThis.__drainTimers = () => {
            if (!__timers.length) return -1;
            __timers.sort((a, b) => a.due - b.due);
            const now = performance.now();
            if (__timers[0].due > now) return __timers[0].due - now;
            const t = __timers.shift();
            if (t.iv > 0) { t.due = now + t.iv; __timers.push(t); }
            t.fn(...t.args);
            return 0;
        };
    "#;
    let _ = js.eval(boot, "vein:cli");

    let run_code = if url.ends_with(".mjs") {
        let m = crate::module::module(code)?;
        if !m.deps.is_empty() {
            return Err("vein run direct ES module imports require bundling or script mode".into());
        }
        format!("{}([], {{}}, () => Promise.reject(new Error('dynamic import unsupported')), {{ url: {:?} }})", m.body, url)
    } else {
        crate::module::script(code).unwrap_or_else(|| code.to_string())
    };

    if let Err(e) = js.eval(&run_code, url) {
        let stack = js.get(e, "stack");
        let msg = if !js.is_nullish(stack) {
            js.to_string(stack)
        } else {
            js.to_string(e)
        };
        return Err(msg);
    }

    let drain_fn = js.get(g, "__drainTimers");
    loop {
        match js.call(drain_fn, &[]) {
            Ok(v) => {
                let wait = js.to_num(v);
                if wait < 0.0 {
                    break;
                }
                if wait > 0.0 {
                    std::thread::sleep(Duration::from_secs_f64((wait / 1000.0).min(0.05)));
                }
            }
            Err(e) => return Err(js.to_string(e)),
        }
    }
    Ok(())
}
