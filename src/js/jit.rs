use crate::js::bytecode::Chunk;
use crate::js::val::Val;
use std::sync::atomic::AtomicBool;

#[cfg(not(all(target_arch = "aarch64", target_os = "macos")))]
pub fn try_osr_loop(
    _chunk: &Chunk,
    _header_ip: usize,
    _back_ip: usize,
    _locals: &mut [Val],
    _interrupt: Option<&AtomicBool>,
    _deadline_ns: Option<u64>,
    _start_instant: std::time::Instant,
) -> Option<usize> {
    None
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
pub fn try_osr_loop(
    chunk: &Chunk,
    header_ip: usize,
    back_ip: usize,
    locals: &mut [Val],
    interrupt: Option<&AtomicBool>,
    deadline_ns: Option<u64>,
    start_instant: std::time::Instant,
) -> Option<usize> {
    macos_aarch64::try_osr_loop_impl(
        chunk,
        header_ip,
        back_ip,
        locals,
        interrupt,
        deadline_ns,
        start_instant,
    )
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
mod macos_aarch64 {
    use crate::js::bytecode::{Chunk, DecodedOp};
    use crate::js::val::{Val, ValExt, val_num};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    unsafe extern "C" {
        fn pthread_jit_write_protect_np(enabled: libc::c_int);
        fn sys_icache_invalidate(start: *mut libc::c_void, len: usize);
    }

    type JitLoopFn = unsafe extern "C" fn(*mut f64, *const f64, *const u8, u64) -> i64;

    static ZERO_INTERRUPT: u8 = 0;
    const BURST_ITERS: u64 = 1_000_000;
    const MAX_LOCALS: usize = 32;
    const MAX_STACK: usize = 16;
    const SLAB_DEFAULT_BYTES: usize = 65536;

    const X0: u32 = 0;
    const X4: u32 = 4;
    const X19: u32 = 19;
    const X20: u32 = 20;
    const X21: u32 = 21;
    const X22: u32 = 22;
    const X29: u32 = 29;
    const X30: u32 = 30;
    const SP: u32 = 31;
    const XZR: u32 = 31;

    const W0: u32 = 0;
    const W1: u32 = 1;

    const D0: u32 = 0;
    const D1: u32 = 1;
    const D2: u32 = 2;

    const COND_EQ: u32 = 0b0000;
    const COND_NE: u32 = 0b0001;
    const COND_MI: u32 = 0b0100;
    const COND_PL: u32 = 0b0101;
    const COND_VS: u32 = 0b0110;
    const COND_LS: u32 = 0b1001;
    const COND_GE: u32 = 0b1010;
    const COND_LT: u32 = 0b1011;
    const COND_GT: u32 = 0b1100;

    #[repr(C)]
    struct JitCtx {
        locals: [f64; MAX_LOCALS],
        written: [u8; MAX_LOCALS],
    }

    #[derive(Clone, Copy)]
    struct CompiledLoop {
        fn_addr: usize,
        read_mask: u32,
        written_mask: u32,
        set_mask: u32,
        all_mask: u32,
        max_slot: usize,
        has_locals: bool,
    }

    struct JitCache {
        map: HashMap<(usize, usize, u64), Option<CompiledLoop>>,
        slab_addr: usize,
        slab_cap: usize,
        slab_off: usize,
    }

    impl JitCache {
        fn new() -> Self {
            JitCache {
                map: HashMap::with_capacity(64),
                slab_addr: 0,
                slab_cap: 0,
                slab_off: 0,
            }
        }

        fn alloc_code(&mut self, words: &[u32]) -> Option<usize> {
            let byte_len = words.len().checked_mul(4)?;
            if byte_len == 0 {
                return None;
            }
            let aligned_off = (self.slab_off + 15) & !15;
            if self.slab_addr == 0 || aligned_off + byte_len > self.slab_cap {
                let cap = byte_len.max(SLAB_DEFAULT_BYTES).next_multiple_of(16384);
                let ptr = unsafe {
                    libc::mmap(
                        std::ptr::null_mut(),
                        cap,
                        libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                        libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT,
                        -1,
                        0,
                    )
                };
                if ptr == libc::MAP_FAILED || ptr.is_null() {
                    return None;
                }
                self.slab_addr = ptr as usize;
                self.slab_cap = cap;
                self.slab_off = 0;
            } else {
                self.slab_off = aligned_off;
            }

            let dst = (self.slab_addr + self.slab_off) as *mut u8;
            unsafe {
                pthread_jit_write_protect_np(0);
                std::ptr::copy_nonoverlapping(words.as_ptr() as *const u8, dst, byte_len);
                pthread_jit_write_protect_np(1);
                sys_icache_invalidate(dst as *mut libc::c_void, byte_len);
            }
            self.slab_off += byte_len;
            Some(dst as usize)
        }
    }

    static JIT_CACHE: OnceLock<Mutex<JitCache>> = OnceLock::new();

    extern "C" fn jit_fmod(a: f64, b: f64) -> f64 {
        a % b
    }

    #[inline(always)]
    fn should_stop(
        interrupt: Option<&AtomicBool>,
        deadline_ns: Option<u64>,
        start_instant: std::time::Instant,
    ) -> bool {
        if let Some(flag) = interrupt {
            if flag.load(Ordering::Relaxed) {
                return true;
            }
        }
        if let Some(limit_ns) = deadline_ns {
            if start_instant.elapsed().as_nanos() >= limit_ns as u128 {
                return true;
            }
        }
        false
    }

    pub fn try_osr_loop_impl(
        chunk: &Chunk,
        header_ip: usize,
        back_ip: usize,
        locals: &mut [Val],
        interrupt: Option<&AtomicBool>,
        deadline_ns: Option<u64>,
        start_instant: std::time::Instant,
    ) -> Option<usize> {
        if header_ip >= back_ip || back_ip >= chunk.code.len() || chunk.has_with() {
            return None;
        }
        match chunk.code[back_ip].decode() {
            DecodedOp::Jump(t) if t >= 0 && (t as usize) == header_ip => {}
            _ => return None,
        }

        if should_stop(interrupt, deadline_ns, start_instant) {
            return None;
        }

        let fp = fingerprint_loop(chunk, header_ip, back_ip)?;
        let key = (chunk as *const Chunk as usize, header_ip, fp);

        let cache_mutex = JIT_CACHE.get_or_init(|| Mutex::new(JitCache::new()));
        let compiled = {
            let mut guard = cache_mutex.lock().ok()?;
            if let Some(&cached) = guard.map.get(&key) {
                cached?
            } else {
                let built = build_loop(chunk, header_ip, back_ip, &mut guard);
                guard.map.insert(key, built);
                built?
            }
        };

        if compiled.has_locals && compiled.max_slot >= locals.len() {
            return None;
        }

        let mut rmask = compiled.read_mask;
        while rmask != 0 {
            let slot = rmask.trailing_zeros() as usize;
            if !locals[slot].is_num() {
                return None;
            }
            rmask &= rmask - 1;
        }

        let mut smask = compiled.set_mask;
        while smask != 0 {
            let slot = smask.trailing_zeros() as usize;
            if locals[slot].is_tdz() {
                return None;
            }
            smask &= smask - 1;
        }

        let mut ctx = JitCtx {
            locals: [0.0; MAX_LOCALS],
            written: [0; MAX_LOCALS],
        };

        let mut amask = compiled.all_mask;
        while amask != 0 {
            let slot = amask.trailing_zeros() as usize;
            ctx.locals[slot] = f64::from_bits(locals[slot]);
            amask &= amask - 1;
        }

        let jit_fn: JitLoopFn =
            unsafe { std::mem::transmute::<*const (), JitLoopFn>(compiled.fn_addr as *const ()) };
        let consts_ptr = chunk.nums().as_ptr();
        let int_ptr: *const u8 = match interrupt {
            Some(flag) => flag as *const AtomicBool as *const u8,
            None => &ZERO_INTERRUPT as *const u8,
        };

        let next_ip = loop {
            let ret = unsafe {
                jit_fn(
                    ctx.locals.as_mut_ptr(),
                    consts_ptr,
                    int_ptr,
                    BURST_ITERS,
                )
            };
            let ret_ip = ret as usize;
            if ret_ip != header_ip {
                break ret_ip;
            }
            if should_stop(interrupt, deadline_ns, start_instant) {
                break header_ip;
            }
        };

        let mut wmask = compiled.written_mask;
        while wmask != 0 {
            let slot = wmask.trailing_zeros() as usize;
            if (compiled.read_mask & (1u32 << slot)) != 0
                || locals[slot].is_num()
                || ctx.written[slot] != 0
            {
                locals[slot] = val_num(ctx.locals[slot]);
            }
            wmask &= wmask - 1;
        }

        Some(next_ip)
    }

    #[inline]
    fn mix_hash(mut h: u64, v: u64) -> u64 {
        h ^= v;
        h = h.wrapping_mul(0x1000_0000_01b3);
        h
    }

    fn fingerprint_loop(chunk: &Chunk, header_ip: usize, back_ip: usize) -> Option<u64> {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        h = mix_hash(h, chunk.code.len() as u64);
        h = mix_hash(h, back_ip as u64);
        for &raw in &chunk.code[header_ip..=back_ip] {
            let (tag, payload): (u64, u64) = match raw.decode() {
                DecodedOp::ConstNum(idx) => {
                    let v = *chunk.nums().get(idx as usize)?;
                    (1, v.to_bits() ^ ((idx as u64) << 32))
                }
                DecodedOp::ConstInt(v) => (2, v as i64 as u64),
                DecodedOp::ConstTrue => (3, 1),
                DecodedOp::ConstFalse => (4, 0),
                DecodedOp::GetLocal(s) => (5, s as u64),
                DecodedOp::SetLocal(s) => (6, s as u64),
                DecodedOp::InitLocal(s) => (7, s as u64),
                DecodedOp::Pop => (8, 0),
                DecodedOp::Dup => (9, 0),
                DecodedOp::Dup2 => (10, 0),
                DecodedOp::Swap => (11, 0),
                DecodedOp::Add => (12, 0),
                DecodedOp::Sub => (13, 0),
                DecodedOp::Mul => (14, 0),
                DecodedOp::Div => (15, 0),
                DecodedOp::Rem => (16, 0),
                DecodedOp::Neg => (17, 0),
                DecodedOp::Pos => (18, 0),
                DecodedOp::ToNumeric => (19, 0),
                DecodedOp::Inc => (20, 0),
                DecodedOp::Dec => (21, 0),
                DecodedOp::BitAnd => (22, 0),
                DecodedOp::BitOr => (23, 0),
                DecodedOp::BitXor => (24, 0),
                DecodedOp::BitNot => (25, 0),
                DecodedOp::Shl => (26, 0),
                DecodedOp::Shr => (27, 0),
                DecodedOp::Ushr => (28, 0),
                DecodedOp::Not => (29, 0),
                DecodedOp::Lt => (30, 0),
                DecodedOp::Le => (31, 0),
                DecodedOp::Gt => (32, 0),
                DecodedOp::Ge => (33, 0),
                DecodedOp::StrictEq => (34, 0),
                DecodedOp::StrictNe => (35, 0),
                DecodedOp::Eq => (36, 0),
                DecodedOp::Ne => (37, 0),
                DecodedOp::Jump(t) => (38, t as i64 as u64),
                DecodedOp::JumpIfFalse(t) => (39, t as i64 as u64),
                DecodedOp::JumpIfTrue(t) => (40, t as i64 as u64),
                _ => (255, 0),
            };
            h = mix_hash(h, tag);
            h = mix_hash(h, payload);
        }
        Some(h)
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ValType {
        Num,
        Bool,
    }

    struct VerifiedLoop {
        set_pops: bool,
        init_pops: bool,
        entry_stacks: Vec<Option<Vec<ValType>>>,
        is_branch_target: Vec<bool>,
        read_mask: u32,
        written_mask: u32,
        set_mask: u32,
        local_freq: [u32; MAX_LOCALS],
        const_freq: HashMap<u64, u32>,
    }

    fn merge_stack(
        entry_stacks: &mut [Option<Vec<ValType>>],
        worklist: &mut Vec<usize>,
        header_ip: usize,
        target_ip: usize,
        stack: Vec<ValType>,
    ) -> bool {
        let idx = target_ip - header_ip;
        match &entry_stacks[idx] {
            None => {
                entry_stacks[idx] = Some(stack);
                worklist.push(target_ip);
                true
            }
            Some(existing) => *existing == stack,
        }
    }

    fn verify_with_mode(
        chunk: &Chunk,
        header_ip: usize,
        back_ip: usize,
        set_pops: bool,
        init_pops: bool,
    ) -> Option<VerifiedLoop> {
        let len = back_ip - header_ip + 1;
        let mut entry_stacks: Vec<Option<Vec<ValType>>> = vec![None; len];
        let mut is_branch_target = vec![false; len];
        is_branch_target[0] = true;

        let mut worklist = Vec::with_capacity(len);
        entry_stacks[0] = Some(Vec::new());
        worklist.push(header_ip);

        let mut reached_back = false;
        while let Some(ip) = worklist.pop() {
            let mut stack = entry_stacks[ip - header_ip].as_ref()?.clone();
            match chunk.code[ip].decode() {
                DecodedOp::ConstNum(idx) => {
                    if (idx as usize) >= chunk.nums().len() || stack.len() >= MAX_STACK {
                        return None;
                    }
                    stack.push(ValType::Num);
                }
                DecodedOp::ConstInt(_) => {
                    if stack.len() >= MAX_STACK {
                        return None;
                    }
                    stack.push(ValType::Num);
                }
                DecodedOp::ConstTrue | DecodedOp::ConstFalse => {
                    if stack.len() >= MAX_STACK {
                        return None;
                    }
                    stack.push(ValType::Bool);
                }
                DecodedOp::GetLocal(slot) => {
                    let s = slot as usize;
                    if s >= MAX_LOCALS || stack.len() >= MAX_STACK {
                        return None;
                    }
                    stack.push(ValType::Num);
                }
                DecodedOp::SetLocal(slot) => {
                    let s = slot as usize;
                    if s >= MAX_LOCALS || *stack.last()? != ValType::Num {
                        return None;
                    }
                    if set_pops {
                        stack.pop();
                    }
                }
                DecodedOp::InitLocal(slot) => {
                    let s = slot as usize;
                    if s >= MAX_LOCALS || *stack.last()? != ValType::Num {
                        return None;
                    }
                    if init_pops {
                        stack.pop();
                    }
                }
                DecodedOp::Pop => {
                    stack.pop()?;
                }
                DecodedOp::Dup => {
                    let top = *stack.last()?;
                    if stack.len() >= MAX_STACK {
                        return None;
                    }
                    stack.push(top);
                }
                DecodedOp::Dup2 => {
                    if stack.len() < 2 || stack.len() + 2 > MAX_STACK {
                        return None;
                    }
                    let a = stack[stack.len() - 2];
                    let b = stack[stack.len() - 1];
                    stack.push(a);
                    stack.push(b);
                }
                DecodedOp::Swap => {
                    if stack.len() < 2 {
                        return None;
                    }
                    let n = stack.len();
                    stack.swap(n - 2, n - 1);
                }
                DecodedOp::Add
                | DecodedOp::Sub
                | DecodedOp::Mul
                | DecodedOp::Div
                | DecodedOp::Rem
                | DecodedOp::BitAnd
                | DecodedOp::BitOr
                | DecodedOp::BitXor
                | DecodedOp::Shl
                | DecodedOp::Shr
                | DecodedOp::Ushr => {
                    stack.pop()?;
                    stack.pop()?;
                    stack.push(ValType::Num);
                }
                DecodedOp::Neg | DecodedOp::Pos | DecodedOp::ToNumeric | DecodedOp::Inc | DecodedOp::Dec | DecodedOp::BitNot => {
                    let last = stack.last_mut()?;
                    *last = ValType::Num;
                }
                DecodedOp::Not => {
                    let last = stack.last_mut()?;
                    *last = ValType::Bool;
                }
                DecodedOp::Lt
                | DecodedOp::Le
                | DecodedOp::Gt
                | DecodedOp::Ge
                | DecodedOp::Eq
                | DecodedOp::Ne
                | DecodedOp::StrictEq
                | DecodedOp::StrictNe => {
                    stack.pop()?;
                    stack.pop()?;
                    stack.push(ValType::Bool);
                }
                DecodedOp::Jump(t) => {
                    if t < 0 {
                        return None;
                    }
                    let target = t as usize;
                    if target >= chunk.code.len() || target < header_ip {
                        return None;
                    }
                    if target <= back_ip {
                        is_branch_target[target - header_ip] = true;
                    }
                    if ip == back_ip {
                        if target != header_ip || !stack.is_empty() {
                            return None;
                        }
                        reached_back = true;
                        continue;
                    }
                    if target > back_ip {
                        if !stack.is_empty() {
                            return None;
                        }
                    } else {
                        if target <= ip && !stack.is_empty() {
                            return None;
                        }
                        if !merge_stack(&mut entry_stacks, &mut worklist, header_ip, target, stack)
                        {
                            return None;
                        }
                    }
                    continue;
                }
                DecodedOp::JumpIfFalse(t) | DecodedOp::JumpIfTrue(t) => {
                    if ip == back_ip || t < 0 {
                        return None;
                    }
                    stack.pop()?;
                    let target = t as usize;
                    if target >= chunk.code.len() || target < header_ip {
                        return None;
                    }
                    if target <= back_ip {
                        is_branch_target[target - header_ip] = true;
                    }
                    if target > back_ip {
                        if !stack.is_empty() {
                            return None;
                        }
                    } else {
                        if target <= ip && !stack.is_empty() {
                            return None;
                        }
                        if !merge_stack(
                            &mut entry_stacks,
                            &mut worklist,
                            header_ip,
                            target,
                            stack.clone(),
                        ) {
                            return None;
                        }
                    }
                    if !merge_stack(&mut entry_stacks, &mut worklist, header_ip, ip + 1, stack) {
                        return None;
                    }
                    continue;
                }
                _ => return None,
            }

            if ip >= back_ip {
                return None;
            }
            if !merge_stack(&mut entry_stacks, &mut worklist, header_ip, ip + 1, stack) {
                return None;
            }
        }

        if !reached_back {
            return None;
        }

        let mut read_mask = 0u32;
        let mut written_mask = 0u32;
        let mut set_mask = 0u32;
        let mut local_freq = [0u32; MAX_LOCALS];
        let mut const_freq: HashMap<u64, u32> = HashMap::new();

        for ip in header_ip..=back_ip {
            if entry_stacks[ip - header_ip].is_none() {
                continue;
            }
            match chunk.code[ip].decode() {
                DecodedOp::GetLocal(slot) => {
                    let s = slot as usize;
                    read_mask |= 1u32 << s;
                    local_freq[s] = local_freq[s].saturating_add(2);
                }
                DecodedOp::SetLocal(slot) => {
                    let s = slot as usize;
                    written_mask |= 1u32 << s;
                    set_mask |= 1u32 << s;
                    local_freq[s] = local_freq[s].saturating_add(2);
                }
                DecodedOp::InitLocal(slot) => {
                    let s = slot as usize;
                    written_mask |= 1u32 << s;
                    local_freq[s] = local_freq[s].saturating_add(2);
                }
                DecodedOp::ConstNum(idx) => {
                    let bits = chunk.nums()[idx as usize].to_bits();
                    if bits != 0 && bits != 1.0_f64.to_bits() {
                        *const_freq.entry(bits).or_insert(0) += 1;
                    }
                }
                DecodedOp::ConstInt(v) => {
                    let bits = (v as f64).to_bits();
                    if bits != 0 && bits != 1.0_f64.to_bits() {
                        *const_freq.entry(bits).or_insert(0) += 1;
                    }
                }
                DecodedOp::Rem => {
                    if let Some(inv_bits) = const_pos_recip_bits(chunk, header_ip, ip, &is_branch_target) {
                        if inv_bits != 0 && inv_bits != 1.0_f64.to_bits() {
                            *const_freq.entry(inv_bits).or_insert(0) += 2;
                        }
                    }
                }
                _ => {}
            }
        }

        Some(VerifiedLoop {
            set_pops,
            init_pops,
            entry_stacks,
            is_branch_target,
            read_mask,
            written_mask,
            set_mask,
            local_freq,
            const_freq,
        })
    }

    fn verify_loop(chunk: &Chunk, header_ip: usize, back_ip: usize) -> Option<VerifiedLoop> {
        for &(set_pops, init_pops) in &[(true, true), (false, true), (false, false)] {
            if let Some(v) = verify_with_mode(chunk, header_ip, back_ip, set_pops, init_pops) {
                return Some(v);
            }
        }
        None
    }

    fn const_pos_recip_bits(
        chunk: &Chunk,
        header_ip: usize,
        rem_ip: usize,
        is_branch_target: &[bool],
    ) -> Option<u64> {
        if rem_ip <= header_ip || is_branch_target[rem_ip - header_ip] {
            return None;
        }
        let b = match chunk.code[rem_ip - 1].decode() {
            DecodedOp::ConstInt(v) => v as f64,
            DecodedOp::ConstNum(idx) => *chunk.nums().get(idx as usize)?,
            _ => return None,
        };
        if !(b.is_finite() && b > 0.0) {
            return None;
        }
        let inv = 1.0_f64 / b;
        if !(inv.is_finite() && inv > 0.0) {
            return None;
        }
        Some(inv.to_bits().wrapping_add(1))
    }

    #[derive(Clone, Copy)]
    struct Label(usize);

    #[derive(Clone, Copy)]
    enum PatchKind {
        B26,
        BCond19,
        CbnzW19,
    }

    struct Patch {
        word_idx: usize,
        label: Label,
        kind: PatchKind,
    }

    struct Asm {
        code: Vec<u32>,
        labels: Vec<Option<usize>>,
        patches: Vec<Patch>,
    }

    impl Asm {
        fn new() -> Self {
            Asm {
                code: Vec::with_capacity(256),
                labels: Vec::with_capacity(64),
                patches: Vec::with_capacity(64),
            }
        }

        fn new_label(&mut self) -> Label {
            let id = self.labels.len();
            self.labels.push(None);
            Label(id)
        }

        fn bind(&mut self, label: Label) {
            self.labels[label.0] = Some(self.code.len());
        }

        #[inline(always)]
        fn emit(&mut self, inst: u32) {
            self.code.push(inst);
        }

        fn stp_pre_x(&mut self, rt1: u32, rt2: u32, rn: u32, byte_offset: i32) {
            let imm7 = ((byte_offset / 8) as u32) & 0x7f;
            self.emit(0xa980_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
        }

        fn ldp_post_x(&mut self, rt1: u32, rt2: u32, rn: u32, byte_offset: i32) {
            let imm7 = ((byte_offset / 8) as u32) & 0x7f;
            self.emit(0xa8c0_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
        }

        fn stp_off_x(&mut self, rt1: u32, rt2: u32, rn: u32, byte_offset: i32) {
            let imm7 = ((byte_offset / 8) as u32) & 0x7f;
            self.emit(0xa900_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
        }

        fn ldp_off_x(&mut self, rt1: u32, rt2: u32, rn: u32, byte_offset: i32) {
            let imm7 = ((byte_offset / 8) as u32) & 0x7f;
            self.emit(0xa940_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
        }

        fn stp_off_d(&mut self, rt1: u32, rt2: u32, rn: u32, byte_offset: i32) {
            let imm7 = ((byte_offset / 8) as u32) & 0x7f;
            self.emit(0x6d00_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
        }

        fn ldp_off_d(&mut self, rt1: u32, rt2: u32, rn: u32, byte_offset: i32) {
            let imm7 = ((byte_offset / 8) as u32) & 0x7f;
            self.emit(0x6d40_0000 | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt1);
        }

        fn sub_sp(&mut self, uimm12: u32) {
            self.emit(0xd100_0000 | ((uimm12 & 0xfff) << 10) | (SP << 5) | SP);
        }

        fn add_sp(&mut self, uimm12: u32) {
            self.emit(0x9100_0000 | ((uimm12 & 0xfff) << 10) | (SP << 5) | SP);
        }

        fn mov_x(&mut self, xd: u32, xn: u32) {
            self.emit(0xaa00_03e0 | (xn << 16) | xd);
        }

        fn mov_fp_sp(&mut self) {
            self.emit(0x9100_03fd);
        }

        fn movz_x(&mut self, xd: u32, imm16: u16, hw: u32) {
            self.emit(0xd280_0000 | ((hw & 3) << 21) | ((imm16 as u32) << 5) | xd);
        }

        fn movk_x(&mut self, xd: u32, imm16: u16, hw: u32) {
            self.emit(0xf280_0000 | ((hw & 3) << 21) | ((imm16 as u32) << 5) | xd);
        }

        fn mov_u64(&mut self, xd: u32, val: u64) {
            if val == 0 {
                self.movz_x(xd, 0, 0);
                return;
            }
            let mut first = true;
            for hw in 0..4u32 {
                let chunk = ((val >> (hw * 16)) & 0xffff) as u16;
                if chunk != 0 {
                    if first {
                        self.movz_x(xd, chunk, hw);
                        first = false;
                    } else {
                        self.movk_x(xd, chunk, hw);
                    }
                }
            }
        }

        fn fmov_d_from_x(&mut self, dd: u32, xn: u32) {
            self.emit(0x9e67_0000 | (xn << 5) | dd);
        }

        fn fmov_x_from_d(&mut self, xd: u32, dn: u32) {
            self.emit(0x9e66_0000 | (dn << 5) | xd);
        }

        fn fmov_zero(&mut self, dd: u32) {
            self.fmov_d_from_x(dd, XZR);
        }

        fn fmov_one(&mut self, dd: u32) {
            self.emit(0x1e6e_1000 | dd);
        }

        fn fmov_d(&mut self, dd: u32, dn: u32) {
            if dd != dn {
                self.emit(0x1e60_4000 | (dn << 5) | dd);
            }
        }

        fn ldr_d(&mut self, dd: u32, xn: u32, elem_idx: u32) {
            self.emit(0xfd40_0000 | ((elem_idx & 0xfff) << 10) | (xn << 5) | dd);
        }

        fn str_d(&mut self, dd: u32, xn: u32, elem_idx: u32) {
            self.emit(0xfd00_0000 | ((elem_idx & 0xfff) << 10) | (xn << 5) | dd);
        }

        fn ldrb(&mut self, wd: u32, xn: u32, byte_off: u32) {
            self.emit(0x3940_0000 | ((byte_off & 0xfff) << 10) | (xn << 5) | wd);
        }

        fn strb(&mut self, wd: u32, xn: u32, byte_off: u32) {
            self.emit(0x3900_0000 | ((byte_off & 0xfff) << 10) | (xn << 5) | wd);
        }

        fn fadd(&mut self, dd: u32, dn: u32, dm: u32) {
            self.emit(0x1e60_2800 | (dm << 16) | (dn << 5) | dd);
        }

        fn fsub(&mut self, dd: u32, dn: u32, dm: u32) {
            self.emit(0x1e60_3800 | (dm << 16) | (dn << 5) | dd);
        }

        fn fmul(&mut self, dd: u32, dn: u32, dm: u32) {
            self.emit(0x1e60_0800 | (dm << 16) | (dn << 5) | dd);
        }

        fn fdiv(&mut self, dd: u32, dn: u32, dm: u32) {
            self.emit(0x1e60_1800 | (dm << 16) | (dn << 5) | dd);
        }

        fn fneg(&mut self, dd: u32, dn: u32) {
            self.emit(0x1e61_4000 | (dn << 5) | dd);
        }

        fn fabs(&mut self, dd: u32, dn: u32) {
            self.emit(0x1e60_c000 | (dn << 5) | dd);
        }

        fn frintz(&mut self, dd: u32, dn: u32) {
            self.emit(0x1e65_c000 | (dn << 5) | dd);
        }

        fn fmsub(&mut self, dd: u32, dn: u32, dm: u32, da: u32) {
            self.emit(0x1f40_8000 | (dm << 16) | (da << 10) | (dn << 5) | dd);
        }

        fn fcmp(&mut self, dn: u32, dm: u32) {
            self.emit(0x1e60_2000 | (dm << 16) | (dn << 5));
        }

        fn fcmp_zero(&mut self, dn: u32) {
            self.emit(0x1e60_2008 | (dn << 5));
        }

        fn fjcvtzs(&mut self, wd: u32, dn: u32) {
            self.emit(0x1e7e_0000 | (dn << 5) | wd);
        }

        fn scvtf_w(&mut self, dd: u32, wn: u32) {
            self.emit(0x1e62_0000 | (wn << 5) | dd);
        }

        fn ucvtf_w(&mut self, dd: u32, wn: u32) {
            self.emit(0x1e63_0000 | (wn << 5) | dd);
        }

        fn and_w(&mut self, wd: u32, wn: u32, wm: u32) {
            self.emit(0x0a00_0000 | (wm << 16) | (wn << 5) | wd);
        }

        fn orr_w(&mut self, wd: u32, wn: u32, wm: u32) {
            self.emit(0x2a00_0000 | (wm << 16) | (wn << 5) | wd);
        }

        fn eor_w(&mut self, wd: u32, wn: u32, wm: u32) {
            self.emit(0x4a00_0000 | (wm << 16) | (wn << 5) | wd);
        }

        fn mvn_w(&mut self, wd: u32, wm: u32) {
            self.emit(0x2a20_03e0 | (wm << 16) | wd);
        }

        fn lslv_w(&mut self, wd: u32, wn: u32, wm: u32) {
            self.emit(0x1ac0_2000 | (wm << 16) | (wn << 5) | wd);
        }

        fn lsrv_w(&mut self, wd: u32, wn: u32, wm: u32) {
            self.emit(0x1ac0_2400 | (wm << 16) | (wn << 5) | wd);
        }

        fn asrv_w(&mut self, wd: u32, wn: u32, wm: u32) {
            self.emit(0x1ac0_2800 | (wm << 16) | (wn << 5) | wd);
        }

        fn cset(&mut self, wd: u32, cond: u32) {
            self.emit(0x1a9f_07e0 | (((cond ^ 1) & 0xf) << 12) | wd);
        }

        fn subs_imm(&mut self, xd: u32, xn: u32, uimm12: u32) {
            self.emit(0xf100_0000 | ((uimm12 & 0xfff) << 10) | (xn << 5) | xd);
        }

        fn cmp_zero_x(&mut self, xn: u32) {
            self.emit(0xf100_001f | (xn << 5));
        }

        fn b(&mut self, label: Label) {
            let word_idx = self.code.len();
            self.emit(0x1400_0000);
            self.patches.push(Patch {
                word_idx,
                label,
                kind: PatchKind::B26,
            });
        }

        fn b_cond(&mut self, cond: u32, label: Label) {
            let word_idx = self.code.len();
            self.emit(0x5400_0000 | (cond & 0xf));
            self.patches.push(Patch {
                word_idx,
                label,
                kind: PatchKind::BCond19,
            });
        }

        fn cbnz_w(&mut self, wt: u32, label: Label) {
            let word_idx = self.code.len();
            self.emit(0x3500_0000 | wt);
            self.patches.push(Patch {
                word_idx,
                label,
                kind: PatchKind::CbnzW19,
            });
        }

        fn blr(&mut self, xn: u32) {
            self.emit(0xd63f_0000 | (xn << 5));
        }

        fn ret(&mut self) {
            self.emit(0xd65f_03c0);
        }

        fn finalize(mut self) -> Option<Vec<u32>> {
            for p in &self.patches {
                let target_word = self.labels[p.label.0]?;
                let offset = (target_word as isize) - (p.word_idx as isize);
                match p.kind {
                    PatchKind::B26 => {
                        if !(-0x200_0000..0x200_0000).contains(&offset) {
                            return None;
                        }
                        self.code[p.word_idx] |= (offset as i32 as u32) & 0x03ff_ffff;
                    }
                    PatchKind::BCond19 | PatchKind::CbnzW19 => {
                        if !(-0x4_0000..0x4_0000).contains(&offset) {
                            return None;
                        }
                        self.code[p.word_idx] |= ((offset as i32 as u32) & 0x7_ffff) << 5;
                    }
                }
            }
            Some(self.code)
        }
    }

    struct RemStub {
        slow_label: Label,
        done_label: Label,
        ra: u32,
        rb: u32,
        live_below: usize,
    }

    #[inline(always)]
    fn sreg(depth: usize) -> u32 {
        16 + depth as u32
    }

    fn cmp_cond_for_op(op: DecodedOp) -> Option<u32> {
        match op {
            DecodedOp::Lt => Some(COND_MI),
            DecodedOp::Le => Some(COND_LS),
            DecodedOp::Gt => Some(COND_GT),
            DecodedOp::Ge => Some(COND_GE),
            DecodedOp::Eq | DecodedOp::StrictEq => Some(COND_EQ),
            DecodedOp::Ne | DecodedOp::StrictNe => Some(COND_NE),
            _ => None,
        }
    }

    fn load_f64_const(
        asm: &mut Asm,
        dst: u32,
        bits: u64,
        pinned_consts: &[(u64, u32)],
        const_table_idx: Option<u16>,
    ) {
        if bits == 0 {
            asm.fmov_zero(dst);
            return;
        }
        if bits == 1.0_f64.to_bits() {
            asm.fmov_one(dst);
            return;
        }
        for &(pbits, preg) in pinned_consts {
            if pbits == bits {
                asm.fmov_d(dst, preg);
                return;
            }
        }
        if let Some(idx) = const_table_idx {
            if (idx as u32) < 4096 {
                asm.ldr_d(dst, X20, idx as u32);
                return;
            }
        }
        asm.mov_u64(X0, bits);
        asm.fmov_d_from_x(dst, X0);
    }

    fn resolve_target_label(
        asm: &mut Asm,
        ip: usize,
        target: usize,
        header_ip: usize,
        back_ip: usize,
        inst_labels: &[Label],
        back_edge_labels: &mut HashMap<usize, Label>,
        exit_labels: &mut HashMap<usize, Label>,
    ) -> Label {
        if target > back_ip {
            *exit_labels.entry(target).or_insert_with(|| asm.new_label())
        } else if target <= ip {
            *back_edge_labels
                .entry(target)
                .or_insert_with(|| asm.new_label())
        } else {
            inst_labels[target - header_ip]
        }
    }

    fn build_loop(
        chunk: &Chunk,
        header_ip: usize,
        back_ip: usize,
        cache: &mut JitCache,
    ) -> Option<CompiledLoop> {
        let verified = verify_loop(chunk, header_ip, back_ip)?;

        let mut candidates: Vec<(usize, u32)> = Vec::new();
        for slot in 0..MAX_LOCALS {
            if (verified.read_mask & (1u32 << slot)) != 0 {
                candidates.push((slot, verified.local_freq[slot]));
            }
        }
        candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut pin_for_local = [None::<u32>; MAX_LOCALS];
        let mut pinned_locals: Vec<(usize, u32)> = Vec::with_capacity(8);
        for (idx, &(slot, _)) in candidates.iter().take(8).enumerate() {
            let reg = 8 + idx as u32;
            pin_for_local[slot] = Some(reg);
            pinned_locals.push((slot, reg));
        }

        let mut const_candidates: Vec<(u64, u32)> = verified.const_freq.into_iter().collect();
        const_candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut pinned_consts: Vec<(u64, u32)> = Vec::with_capacity(4);
        for (idx, &(bits, freq)) in const_candidates.iter().take(4).enumerate() {
            if freq >= 1 {
                pinned_consts.push((bits, 4 + idx as u32));
            }
        }

        let len = back_ip - header_ip + 1;
        let mut asm = Asm::new();
        let mut inst_labels = Vec::with_capacity(len);
        for _ in 0..len {
            inst_labels.push(asm.new_label());
        }
        let epilogue_label = asm.new_label();
        let mut back_edge_labels: HashMap<usize, Label> = HashMap::new();
        let mut exit_labels: HashMap<usize, Label> = HashMap::new();
        let mut rem_stubs: Vec<RemStub> = Vec::new();

        asm.stp_pre_x(X29, X30, SP, -112);
        asm.mov_fp_sp();
        asm.stp_off_x(X19, X20, SP, 16);
        asm.stp_off_x(X21, X22, SP, 32);
        asm.stp_off_d(8, 9, SP, 48);
        asm.stp_off_d(10, 11, SP, 64);
        asm.stp_off_d(12, 13, SP, 80);
        asm.stp_off_d(14, 15, SP, 96);

        asm.mov_x(X19, 0);
        asm.mov_x(X20, 1);
        asm.mov_x(X21, 2);
        asm.mov_x(X22, 3);

        for &(slot, reg) in &pinned_locals {
            asm.ldr_d(reg, X19, slot as u32);
        }
        for &(bits, reg) in &pinned_consts {
            asm.mov_u64(X0, bits);
            asm.fmov_d_from_x(reg, X0);
        }

        let mut ip = header_ip;
        while ip <= back_ip {
            let rel = ip - header_ip;
            let Some(entry_stack) = verified.entry_stacks[rel].as_ref() else {
                ip += 1;
                continue;
            };
            asm.bind(inst_labels[rel]);
            let mut stack = entry_stack.clone();
            let op = chunk.code[ip].decode();

            match op {
                DecodedOp::ConstNum(idx) => {
                    let dst = sreg(stack.len());
                    let bits = chunk.nums()[idx as usize].to_bits();
                    load_f64_const(&mut asm, dst, bits, &pinned_consts, Some(idx));
                }
                DecodedOp::ConstInt(v) => {
                    let dst = sreg(stack.len());
                    let bits = (v as f64).to_bits();
                    load_f64_const(&mut asm, dst, bits, &pinned_consts, None);
                }
                DecodedOp::ConstTrue => {
                    let dst = sreg(stack.len());
                    asm.fmov_one(dst);
                }
                DecodedOp::ConstFalse => {
                    let dst = sreg(stack.len());
                    asm.fmov_zero(dst);
                }
                DecodedOp::GetLocal(slot) => {
                    let s = slot as usize;
                    let dst = sreg(stack.len());
                    if let Some(preg) = pin_for_local[s] {
                        asm.fmov_d(dst, preg);
                    } else {
                        asm.ldr_d(dst, X19, s as u32);
                    }
                }
                DecodedOp::SetLocal(slot) | DecodedOp::InitLocal(slot) => {
                    let s = slot as usize;
                    let src = sreg(stack.len() - 1);
                    if let Some(preg) = pin_for_local[s] {
                        asm.fmov_d(preg, src);
                    } else {
                        asm.str_d(src, X19, s as u32);
                        if (verified.read_mask & (1u32 << s)) == 0 {
                            asm.movz_x(X0, 1, 0);
                            asm.strb(W0, X19, 256 + s as u32);
                        }
                    }
                    let _ = verified.set_pops;
                    let _ = verified.init_pops;
                }
                DecodedOp::Pop => {}
                DecodedOp::Dup => {
                    let depth = stack.len();
                    asm.fmov_d(sreg(depth), sreg(depth - 1));
                }
                DecodedOp::Dup2 => {
                    let depth = stack.len();
                    asm.fmov_d(sreg(depth), sreg(depth - 2));
                    asm.fmov_d(sreg(depth + 1), sreg(depth - 1));
                }
                DecodedOp::Swap => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fmov_d(D0, ra);
                    asm.fmov_d(ra, rb);
                    asm.fmov_d(rb, D0);
                }
                DecodedOp::Add => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fadd(ra, ra, rb);
                }
                DecodedOp::Sub => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fsub(ra, ra, rb);
                }
                DecodedOp::Mul => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fmul(ra, ra, rb);
                }
                DecodedOp::Div => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fdiv(ra, ra, rb);
                }
                DecodedOp::Rem => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    let slow_label = asm.new_label();
                    let done_label = asm.new_label();
                    if let Some(inv_bits) =
                        const_pos_recip_bits(chunk, header_ip, ip, &verified.is_branch_target)
                    {
                        load_f64_const(&mut asm, D1, inv_bits, &pinned_consts, None);
                        asm.fmul(D0, ra, D1);
                        asm.frintz(D0, D0);
                        asm.fmsub(D2, D0, rb, ra);
                        asm.fmov_x_from_d(X0, ra);
                        asm.cmp_zero_x(X0);
                        asm.b_cond(COND_LT, slow_label);
                        asm.fcmp_zero(D2);
                        asm.b_cond(COND_LT, slow_label);
                        asm.fcmp(D2, rb);
                        asm.b_cond(COND_PL, slow_label);
                    } else {
                        asm.fdiv(D0, ra, rb);
                        asm.frintz(D0, D0);
                        asm.fmsub(D2, D0, rb, ra);
                        asm.fmov_x_from_d(X0, ra);
                        asm.cmp_zero_x(X0);
                        asm.b_cond(COND_LT, slow_label);
                        asm.fcmp_zero(D2);
                        asm.b_cond(COND_LT, slow_label);
                        asm.fabs(D1, rb);
                        asm.fcmp(D2, D1);
                        asm.b_cond(COND_PL, slow_label);
                    }
                    asm.fmov_d(ra, D2);
                    asm.bind(done_label);
                    rem_stubs.push(RemStub {
                        slow_label,
                        done_label,
                        ra,
                        rb,
                        live_below: depth - 2,
                    });
                }
                DecodedOp::Neg => {
                    let r = sreg(stack.len() - 1);
                    asm.fneg(r, r);
                }
                DecodedOp::Pos | DecodedOp::ToNumeric => {}
                DecodedOp::Inc => {
                    let r = sreg(stack.len() - 1);
                    asm.fmov_one(D0);
                    asm.fadd(r, r, D0);
                }
                DecodedOp::Dec => {
                    let r = sreg(stack.len() - 1);
                    asm.fmov_one(D0);
                    asm.fsub(r, r, D0);
                }
                DecodedOp::BitAnd => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fjcvtzs(W0, ra);
                    asm.fjcvtzs(W1, rb);
                    asm.and_w(W0, W0, W1);
                    asm.scvtf_w(ra, W0);
                }
                DecodedOp::BitOr => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fjcvtzs(W0, ra);
                    asm.fjcvtzs(W1, rb);
                    asm.orr_w(W0, W0, W1);
                    asm.scvtf_w(ra, W0);
                }
                DecodedOp::BitXor => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fjcvtzs(W0, ra);
                    asm.fjcvtzs(W1, rb);
                    asm.eor_w(W0, W0, W1);
                    asm.scvtf_w(ra, W0);
                }
                DecodedOp::BitNot => {
                    let r = sreg(stack.len() - 1);
                    asm.fjcvtzs(W0, r);
                    asm.mvn_w(W0, W0);
                    asm.scvtf_w(r, W0);
                }
                DecodedOp::Shl => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fjcvtzs(W0, ra);
                    asm.fjcvtzs(W1, rb);
                    asm.lslv_w(W0, W0, W1);
                    asm.scvtf_w(ra, W0);
                }
                DecodedOp::Shr => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fjcvtzs(W0, ra);
                    asm.fjcvtzs(W1, rb);
                    asm.asrv_w(W0, W0, W1);
                    asm.scvtf_w(ra, W0);
                }
                DecodedOp::Ushr => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    asm.fjcvtzs(W0, ra);
                    asm.fjcvtzs(W1, rb);
                    asm.lsrv_w(W0, W0, W1);
                    asm.ucvtf_w(ra, W0);
                }
                DecodedOp::Not => {
                    let depth = stack.len();
                    let r = sreg(depth - 1);
                    let ty = stack.pop()?;
                    asm.fcmp_zero(r);
                    if ty == ValType::Bool {
                        asm.cset(W0, COND_EQ);
                    } else {
                        asm.cset(W0, COND_EQ);
                        asm.cset(W1, COND_VS);
                        asm.orr_w(W0, W0, W1);
                    }
                    asm.scvtf_w(r, W0);
                }
                DecodedOp::Lt
                | DecodedOp::Le
                | DecodedOp::Gt
                | DecodedOp::Ge
                | DecodedOp::Eq
                | DecodedOp::Ne
                | DecodedOp::StrictEq
                | DecodedOp::StrictNe => {
                    let depth = stack.len();
                    let ra = sreg(depth - 2);
                    let rb = sreg(depth - 1);
                    let ta = stack[depth - 2];
                    let tb = stack[depth - 1];

                    if matches!(op, DecodedOp::StrictEq | DecodedOp::StrictNe) && ta != tb {
                        if matches!(op, DecodedOp::StrictEq) {
                            asm.fmov_zero(ra);
                        } else {
                            asm.fmov_one(ra);
                        }
                    } else {
                        let cond = cmp_cond_for_op(op)?;
                        let fused = if ip + 1 < back_ip && !verified.is_branch_target[rel + 1] {
                            match chunk.code[ip + 1].decode() {
                                DecodedOp::JumpIfFalse(t) => Some((false, t as usize)),
                                DecodedOp::JumpIfTrue(t) => Some((true, t as usize)),
                                _ => None,
                            }
                        } else {
                            None
                        };

                        if let Some((jump_if_true, target)) = fused {
                            asm.fcmp(ra, rb);
                            let bcond = if jump_if_true { cond } else { cond ^ 1 };
                            let lbl = resolve_target_label(
                                &mut asm,
                                ip + 1,
                                target,
                                header_ip,
                                back_ip,
                                &inst_labels,
                                &mut back_edge_labels,
                                &mut exit_labels,
                            );
                            asm.b_cond(bcond, lbl);
                            ip += 2;
                            continue;
                        }

                        asm.fcmp(ra, rb);
                        asm.cset(W0, cond);
                        asm.scvtf_w(ra, W0);
                    }
                }
                DecodedOp::JumpIfFalse(t) | DecodedOp::JumpIfTrue(t) => {
                    let jump_if_true = matches!(op, DecodedOp::JumpIfTrue(_));
                    let depth = stack.len();
                    let r = sreg(depth - 1);
                    let ty = stack[depth - 1];
                    let target = t as usize;
                    let lbl = resolve_target_label(
                        &mut asm,
                        ip,
                        target,
                        header_ip,
                        back_ip,
                        &inst_labels,
                        &mut back_edge_labels,
                        &mut exit_labels,
                    );
                    asm.fcmp_zero(r);
                    if ty == ValType::Bool {
                        asm.b_cond(if jump_if_true { COND_NE } else { COND_EQ }, lbl);
                    } else if jump_if_true {
                        asm.b_cond(COND_MI, lbl);
                        asm.b_cond(COND_GT, lbl);
                    } else {
                        asm.b_cond(COND_EQ, lbl);
                        asm.b_cond(COND_VS, lbl);
                    }
                }
                DecodedOp::Jump(t) => {
                    let target = t as usize;
                    if ip == back_ip && target == header_ip {
                        let back_lbl = *back_edge_labels
                            .entry(header_ip)
                            .or_insert_with(|| asm.new_label());
                        asm.bind(back_lbl);
                        let hdr_exit = *exit_labels
                            .entry(header_ip)
                            .or_insert_with(|| asm.new_label());
                        asm.ldrb(W0, X21, 0);
                        asm.cbnz_w(W0, hdr_exit);
                        asm.subs_imm(X22, X22, 1);
                        asm.b_cond(COND_NE, inst_labels[0]);
                        asm.b(hdr_exit);
                        back_edge_labels.remove(&header_ip);
                    } else {
                        let lbl = resolve_target_label(
                            &mut asm,
                            ip,
                            target,
                            header_ip,
                            back_ip,
                            &inst_labels,
                            &mut back_edge_labels,
                            &mut exit_labels,
                        );
                        asm.b(lbl);
                    }
                }
                _ => return None,
            }

            ip += 1;
        }

        let mut remaining_backs: Vec<(usize, Label)> = back_edge_labels.into_iter().collect();
        remaining_backs.sort_by_key(|&(t, _)| t);
        for (target, back_lbl) in remaining_backs {
            asm.bind(back_lbl);
            let exit_lbl = *exit_labels
                .entry(target)
                .or_insert_with(|| asm.new_label());
            asm.ldrb(W0, X21, 0);
            asm.cbnz_w(W0, exit_lbl);
            asm.subs_imm(X22, X22, 1);
            asm.b_cond(COND_NE, inst_labels[target - header_ip]);
            asm.b(exit_lbl);
        }

        let mut exits: Vec<(usize, Label)> = exit_labels.into_iter().collect();
        exits.sort_by_key(|&(t, _)| t);
        for (exit_ip, exit_lbl) in exits {
            asm.bind(exit_lbl);
            for &(slot, reg) in &pinned_locals {
                if (verified.written_mask & (1u32 << slot)) != 0 {
                    asm.str_d(reg, X19, slot as u32);
                }
            }
            asm.mov_u64(X0, exit_ip as u64);
            asm.b(epilogue_label);
        }

        let fmod_addr = jit_fmod as *const () as usize as u64;
        for stub in rem_stubs {
            asm.bind(stub.slow_label);
            let save_bytes = ((stub.live_below * 8 + 15) & !15) as u32;
            if save_bytes > 0 {
                asm.sub_sp(save_bytes);
                for k in 0..stub.live_below {
                    asm.str_d(sreg(k), SP, k as u32);
                }
            }
            asm.fmov_d(D0, stub.ra);
            asm.fmov_d(D1, stub.rb);
            asm.mov_u64(X4, fmod_addr);
            asm.blr(X4);
            asm.fmov_d(stub.ra, D0);
            if save_bytes > 0 {
                for k in 0..stub.live_below {
                    asm.ldr_d(sreg(k), SP, k as u32);
                }
                asm.add_sp(save_bytes);
            }
            for &(bits, reg) in &pinned_consts {
                asm.mov_u64(X0, bits);
                asm.fmov_d_from_x(reg, X0);
            }
            asm.b(stub.done_label);
        }

        asm.bind(epilogue_label);
        asm.ldp_off_d(14, 15, SP, 96);
        asm.ldp_off_d(12, 13, SP, 80);
        asm.ldp_off_d(10, 11, SP, 64);
        asm.ldp_off_d(8, 9, SP, 48);
        asm.ldp_off_x(X21, X22, SP, 32);
        asm.ldp_off_x(X19, X20, SP, 16);
        asm.ldp_post_x(X29, X30, SP, 112);
        asm.ret();

        let words = asm.finalize()?;
        let fn_addr = cache.alloc_code(&words)?;

        let all_mask = verified.read_mask | verified.written_mask;
        let has_locals = all_mask != 0;
        let max_slot = if has_locals {
            31 - all_mask.leading_zeros() as usize
        } else {
            0
        };

        Some(CompiledLoop {
            fn_addr,
            read_mask: verified.read_mask,
            written_mask: verified.written_mask,
            set_mask: verified.set_mask,
            all_mask,
            max_slot,
            has_locals,
        })
    }
}
