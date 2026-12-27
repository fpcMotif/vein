use crate::js::regex::CompiledRegex;
use crate::js::val::*;
use crate::js::vm::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    static CAP_CAPTURE: Cell<(Val, Val)> = const { Cell::new((VAL_UNDEFINED, VAL_UNDEFINED)) };
}

pub fn init(vm: &mut Vm) {
    init_regexp(vm);
    init_generators(vm);
    init_promise(vm);
}

fn def_method(vm: &mut Vm, target: ObjId, name: &str, len: u16, func: NativeFnPtr) -> ObjId {
    let fid = vm.new_native_fn(name, len, func, false);
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target).upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val_obj(fid)), PROP_METHOD);
    fid
}

fn def_sym_method(vm: &mut Vm, target: ObjId, sym: SymId, fn_name: &str, len: u16, func: NativeFnPtr) -> ObjId {
    let fid = vm.new_native_fn(fn_name, len, func, false);
    vm.obj_mut(target).upsert_own_prop(PropKey::Sym(sym), PropSlot::Data(val_obj(fid)), PROP_METHOD);
    fid
}

fn def_prop(vm: &mut Vm, target: ObjId, name: &str, val: Val, flags: u8) {
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target).upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val), flags);
}

fn def_sym_prop(vm: &mut Vm, target: ObjId, sym: SymId, val: Val, flags: u8) {
    vm.obj_mut(target).upsert_own_prop(PropKey::Sym(sym), PropSlot::Data(val), flags);
}

fn def_getter(vm: &mut Vm, target: ObjId, key: PropKey, getter_name: &str, get_fn: NativeFnPtr, flags: u8) {
    let gid = vm.new_native_fn(getter_name, 0, get_fn, false);
    vm.obj_mut(target).upsert_own_prop(key, PropSlot::Accessor { get: Some(gid), set: None }, flags);
}

fn link_ctor_proto(vm: &mut Vm, ctor: ObjId, proto: ObjId) {
    vm.obj_mut(ctor).upsert_own_prop(PropKey::Atom(ATOM_PROTOTYPE), PropSlot::Data(val_obj(proto)), 0);
    vm.obj_mut(proto).upsert_own_prop(PropKey::Atom(ATOM_CONSTRUCTOR), PropSlot::Data(val_obj(ctor)), PROP_METHOD);
}

#[inline]
fn arg_at(args: &[Val], i: usize) -> Val {
    args.get(i).copied().unwrap_or(VAL_UNDEFINED)
}

fn subclass_proto(vm: &mut Vm, new_target: Val, default_ctor: ObjId, default_proto: ObjId) -> Result<ObjId, Val> {
    if !new_target.is_undef() && new_target.as_obj() != Some(default_ctor) {
        let p = vm.get_prop_atom(new_target, ATOM_PROTOTYPE)?;
        Ok(p.as_obj().unwrap_or(default_proto))
    } else {
        Ok(default_proto)
    }
}

fn species_constructor(vm: &mut Vm, obj_val: Val, default_ctor: ObjId) -> Result<Val, Val> {
    let c = vm.get_prop_atom(obj_val, ATOM_CONSTRUCTOR)?;
    if c.is_undef() {
        return Ok(val_obj(default_ctor));
    }
    if !c.is_obj() {
        return Err(vm.err_type("Object constructor is not an object"));
    }
    let s = vm.get_prop_key(c, PropKey::Sym(SYM_SPECIES))?;
    if s.is_nullish() {
        return Ok(val_obj(default_ctor));
    }
    if vm.is_constructor(s) {
        Ok(s)
    } else {
        Err(vm.err_type("Species property is not a constructor"))
    }
}

fn make_iter_result(vm: &mut Vm, value: Val, done: bool) -> Val {
    let o = vm.new_ordinary();
    vm.obj_mut(o).upsert_own_prop(PropKey::Atom(ATOM_VALUE), PropSlot::Data(value), PROP_DEFAULT);
    vm.obj_mut(o).upsert_own_prop(PropKey::Atom(ATOM_DONE), PropSlot::Data(val_bool(done)), PROP_DEFAULT);
    val_obj(o)
}

fn iterator_close_ignore(vm: &mut Vm, iter_obj: Val) {
    if let Ok(ret_m) = vm.get_prop_atom(iter_obj, ATOM_RETURN) {
        if !ret_m.is_nullish() {
            let _ = vm.call_val(ret_m, iter_obj, &[]);
        }
    }
}

fn to_integer_or_infinity(vm: &mut Vm, v: Val) -> Result<f64, Val> {
    let n = vm.to_number(v)?;
    if n.is_nan() || n == 0.0 {
        Ok(0.0)
    } else if !n.is_finite() {
        Ok(n)
    } else {
        Ok(n.trunc())
    }
}

fn return_this(_vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(this_val)
}

fn init_regexp(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let iterator_proto = vm.intrinsics.iterator_proto;

    let regexp_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.regexp_proto = regexp_proto;

    let regexp_ctor = vm.new_native_fn("RegExp", 2, regexp_ctor_fn, true);
    vm.intrinsics.regexp_ctor = regexp_ctor;
    link_ctor_proto(vm, regexp_ctor, regexp_proto);

    def_getter(vm, regexp_ctor, PropKey::Sym(SYM_SPECIES), "get [Symbol.species]", return_this, PROP_CONFIGURABLE);
    def_getter(vm, regexp_proto, PropKey::Atom(ATOM_SOURCE), "get source", regexp_get_source, PROP_CONFIGURABLE);
    def_getter(vm, regexp_proto, PropKey::Atom(ATOM_FLAGS), "get flags", regexp_get_flags, PROP_CONFIGURABLE);

    for (prop_name, getter_name, func) in [
        ("global", "get global", regexp_get_global as NativeFnPtr),
        ("ignoreCase", "get ignoreCase", regexp_get_ignore_case),
        ("multiline", "get multiline", regexp_get_multiline),
        ("dotAll", "get dotAll", regexp_get_dot_all),
        ("unicode", "get unicode", regexp_get_unicode),
        ("unicodeSets", "get unicodeSets", regexp_get_unicode_sets),
        ("sticky", "get sticky", regexp_get_sticky),
        ("hasIndices", "get hasIndices", regexp_get_has_indices),
    ] {
        let atom = vm.atoms.intern_str(prop_name);
        def_getter(vm, regexp_proto, PropKey::Atom(atom), getter_name, func, PROP_CONFIGURABLE);
    }

    def_method(vm, regexp_proto, "exec", 1, regexp_proto_exec);
    def_method(vm, regexp_proto, "test", 1, regexp_proto_test);
    def_method(vm, regexp_proto, "toString", 0, regexp_proto_to_string);

    def_sym_method(vm, regexp_proto, SYM_MATCH, "[Symbol.match]", 1, regexp_proto_match);
    def_sym_method(vm, regexp_proto, SYM_MATCH_ALL, "[Symbol.matchAll]", 1, regexp_proto_match_all);
    def_sym_method(vm, regexp_proto, SYM_REPLACE, "[Symbol.replace]", 2, regexp_proto_replace);
    def_sym_method(vm, regexp_proto, SYM_SEARCH, "[Symbol.search]", 1, regexp_proto_search);
    def_sym_method(vm, regexp_proto, SYM_SPLIT, "[Symbol.split]", 2, regexp_proto_split);

    let iter_proto = vm.alloc_obj(JsObject::new(Some(iterator_proto), ObjectKind::Ordinary));
    vm.intrinsics.regexp_string_iter_proto = iter_proto;
    def_method(vm, iter_proto, "next", 0, regexp_string_iter_next);
    let iter_tag = vm.alloc_str_utf8("RegExp String Iterator");
    def_sym_prop(vm, iter_proto, SYM_TO_STRING_TAG, iter_tag, PROP_CONFIGURABLE);

    def_prop(vm, vm.global, "RegExp", val_obj(regexp_ctor), PROP_METHOD);
}

fn compile_cached(vm: &mut Vm, pattern: &str, flags: &str) -> Result<Arc<CompiledRegex>, Val> {
    let key = (pattern.to_string(), flags.to_string());
    if let Some(c) = vm.regex_cache.get(&key) {
        return Ok(c.clone());
    }
    let compiled = Arc::new(CompiledRegex::compile(pattern, flags).map_err(|e| vm.err_syntax(&e))?);
    if vm.regex_cache.len() >= 512 {
        let mut keep = true;
        vm.regex_cache.retain(|_, _| {
            keep = !keep;
            keep
        });
    }
    vm.regex_cache.insert(key, compiled.clone());
    Ok(compiled)
}

fn alloc_regexp_with_proto(vm: &mut Vm, proto: ObjId, pattern: &str, flags: &str) -> Result<Val, Val> {
    let compiled = compile_cached(vm, pattern, flags)?;
    let mut o = JsObject::new(Some(proto), ObjectKind::RegExp(Box::new(RegExpData { compiled })));
    o.upsert_own_prop(PropKey::Atom(ATOM_LAST_INDEX), PropSlot::Data(val_num(0.0)), PROP_WRITABLE);
    Ok(val_obj(vm.alloc_obj(o)))
}

pub fn create_regexp_obj(vm: &mut Vm, pattern: &str, flags: &str) -> Result<Val, Val> {
    alloc_regexp_with_proto(vm, vm.intrinsics.regexp_proto, pattern, flags)
}

fn is_regexp_val(vm: &mut Vm, v: Val) -> Result<bool, Val> {
    let Some(oid) = v.as_obj() else {
        return Ok(false);
    };
    let matcher = vm.get_prop_key(v, PropKey::Sym(SYM_MATCH))?;
    if !matcher.is_undef() {
        return Ok(vm.to_boolean(matcher));
    }
    Ok(matches!(vm.obj(oid).kind, ObjectKind::RegExp(_)))
}

fn regexp_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let pat = arg_at(args, 0);
    let flg = arg_at(args, 1);
    let pat_is_rx = is_regexp_val(vm, pat)?;

    if new_target.is_undef() && pat_is_rx && flg.is_undef() {
        let pat_ctor = vm.get_prop_atom(pat, ATOM_CONSTRUCTOR)?;
        if pat_ctor.as_obj() == Some(vm.intrinsics.regexp_ctor) {
            return Ok(pat);
        }
    }

    let direct_rx = pat.as_obj().and_then(|oid| match &vm.obj(oid).kind {
        ObjectKind::RegExp(rd) => Some((rd.compiled.pattern.clone(), rd.compiled.flags.clone())),
        _ => None,
    });

    let (p_str, f_str) = if let Some((raw_p, raw_f)) = direct_rx {
        let p = if raw_p == "(?:)" { String::new() } else { raw_p };
        let f = if flg.is_undef() { raw_f } else { vm.to_rust_string(flg)? };
        (p, f)
    } else if pat_is_rx {
        let p_val = vm.get_prop_atom(pat, ATOM_SOURCE)?;
        let f_val = if flg.is_undef() { vm.get_prop_atom(pat, ATOM_FLAGS)? } else { flg };
        let p = if p_val.is_undef() { String::new() } else { vm.to_rust_string(p_val)? };
        let f = if f_val.is_undef() { String::new() } else { vm.to_rust_string(f_val)? };
        (p, f)
    } else {
        let p = if pat.is_undef() { String::new() } else { vm.to_rust_string(pat)? };
        let f = if flg.is_undef() { String::new() } else { vm.to_rust_string(flg)? };
        (p, f)
    };

    let proto = subclass_proto(vm, new_target, vm.intrinsics.regexp_ctor, vm.intrinsics.regexp_proto)?;
    alloc_regexp_with_proto(vm, proto, &p_str, &f_str)
}

fn escape_regexp_source(pat: &str) -> String {
    if pat.is_empty() {
        return "(?:)".to_string();
    }
    let mut out = String::with_capacity(pat.len() + 4);
    let mut chars = pat.chars();
    let mut in_class = 0usize;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                out.push('\\');
                if let Some(next) = chars.next() {
                    match next {
                        '\n' => out.push('n'),
                        '\r' => out.push('r'),
                        '\u{2028}' => out.push_str("u2028"),
                        '\u{2029}' => out.push_str("u2029"),
                        _ => out.push(next),
                    }
                }
            }
            '[' => {
                in_class += 1;
                out.push('[');
            }
            ']' => {
                in_class = in_class.saturating_sub(1);
                out.push(']');
            }
            '/' if in_class == 0 => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(ch),
        }
    }
    out
}

fn regexp_flag_getter(vm: &mut Vm, this_val: Val, pick: fn(&CompiledRegex) -> bool) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("RegExp getter called on non-object"));
    };
    if let ObjectKind::RegExp(rd) = &vm.obj(oid).kind {
        return Ok(val_bool(pick(&rd.compiled)));
    }
    if oid == vm.intrinsics.regexp_proto {
        return Ok(VAL_UNDEFINED);
    }
    Err(vm.err_type("RegExp getter called on incompatible receiver"))
}

fn regexp_get_source(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("RegExp.prototype.source getter called on non-object"));
    };
    if let ObjectKind::RegExp(rd) = &vm.obj(oid).kind {
        let escaped = escape_regexp_source(&rd.compiled.pattern);
        return Ok(vm.alloc_str_utf8(&escaped));
    }
    if oid == vm.intrinsics.regexp_proto {
        return Ok(vm.alloc_str_utf8("(?:)"));
    }
    Err(vm.err_type("RegExp.prototype.source getter called on incompatible receiver"))
}

fn regexp_get_flags(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("RegExp.prototype.flags getter called on non-object"));
    };
    if vm.obj(oid).proto() == Some(vm.intrinsics.regexp_proto) && vm.obj(oid).props.len() == 1 {
        if let ObjectKind::RegExp(rd) = &vm.obj(oid).kind {
            let f = rd.compiled.flags.clone();
            return Ok(vm.alloc_str_utf8(&f));
        }
    }
    let mut out = String::with_capacity(8);
    for (prop, ch) in [
        ("hasIndices", 'd'),
        ("global", 'g'),
        ("ignoreCase", 'i'),
        ("multiline", 'm'),
        ("dotAll", 's'),
        ("unicode", 'u'),
        ("unicodeSets", 'v'),
        ("sticky", 'y'),
    ] {
        let atom = vm.atoms.intern_str(prop);
        let v = vm.get_prop_atom(this_val, atom)?;
        if vm.to_boolean(v) {
            out.push(ch);
        }
    }
    Ok(vm.alloc_str_utf8(&out))
}

fn regexp_get_global(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.global)
}
fn regexp_get_ignore_case(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.ignore_case)
}
fn regexp_get_multiline(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.multiline)
}
fn regexp_get_dot_all(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.dot_all)
}
fn regexp_get_unicode(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.unicode)
}
fn regexp_get_unicode_sets(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.unicode_sets)
}
fn regexp_get_sticky(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.sticky)
}
fn regexp_get_has_indices(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_flag_getter(vm, this_val, |c| c.has_indices)
}

fn regexp_builtin_exec(vm: &mut Vm, rx_val: Val, str_arg: Val) -> Result<Val, Val> {
    let Some(oid) = rx_val.as_obj() else {
        return Err(vm.err_type("RegExp.prototype.exec called on non-object"));
    };
    let compiled = match &vm.obj(oid).kind {
        ObjectKind::RegExp(rd) => rd.compiled.clone(),
        _ => return Err(vm.err_type("RegExp.prototype.exec called on incompatible receiver")),
    };
    let s_val = vm.to_string_val(str_arg)?;
    let input = vm.to_utf16(s_val)?;
    let last_idx_val = vm.get_prop_atom(rx_val, ATOM_LAST_INDEX)?;
    let mut last_index = vm.to_length(last_idx_val)?;
    let global_or_sticky = compiled.global || compiled.sticky;
    if !global_or_sticky {
        last_index = 0;
    }

    if last_index > input.len() {
        if global_or_sticky {
            vm.set_prop_atom(rx_val, ATOM_LAST_INDEX, val_num(0.0), true)?;
        }
        return Ok(VAL_NULL);
    }

    let Some(m) = compiled.exec(&input, last_index) else {
        if global_or_sticky {
            vm.set_prop_atom(rx_val, ATOM_LAST_INDEX, val_num(0.0), true)?;
        }
        return Ok(VAL_NULL);
    };

    if global_or_sticky {
        vm.set_prop_atom(rx_val, ATOM_LAST_INDEX, val_num(m.end as f64), true)?;
    }

    let mut elems = Vec::with_capacity(1 + m.captures.len());
    elems.push(vm.alloc_str_utf16(&input[m.start..m.end]));
    for cap in &m.captures {
        match cap {
            Some((cs, ce)) => elems.push(vm.alloc_str_utf16(&input[*cs..*ce])),
            None => elems.push(VAL_UNDEFINED),
        }
    }
    let arr = vm.new_array(elems);
    vm.obj_mut(arr).upsert_own_prop(PropKey::Atom(ATOM_INDEX), PropSlot::Data(val_num(m.start as f64)), PROP_DEFAULT);
    vm.obj_mut(arr).upsert_own_prop(PropKey::Atom(ATOM_INPUT), PropSlot::Data(s_val), PROP_DEFAULT);

    let groups_val = if compiled.group_names.is_empty() {
        VAL_UNDEFINED
    } else {
        let g_obj = vm.alloc_obj(JsObject::new(None, ObjectKind::Ordinary));
        for (gname, _) in &compiled.group_names {
            def_prop(vm, g_obj, gname, VAL_UNDEFINED, PROP_DEFAULT);
        }
        for (gname, cidx) in &compiled.group_names {
            if let Some(Some((cs, ce))) = m.captures.get(*cidx) {
                let gv = vm.alloc_str_utf16(&input[*cs..*ce]);
                def_prop(vm, g_obj, gname, gv, PROP_DEFAULT);
            }
        }
        val_obj(g_obj)
    };
    vm.obj_mut(arr).upsert_own_prop(PropKey::Atom(ATOM_GROUPS), PropSlot::Data(groups_val), PROP_DEFAULT);

    if compiled.has_indices {
        let mut idx_elems = Vec::with_capacity(1 + m.captures.len());
        idx_elems.push(val_obj(vm.new_array(vec![val_num(m.start as f64), val_num(m.end as f64)])));
        for cap in &m.captures {
            match cap {
                Some((cs, ce)) => idx_elems.push(val_obj(vm.new_array(vec![val_num(*cs as f64), val_num(*ce as f64)]))),
                None => idx_elems.push(VAL_UNDEFINED),
            }
        }
        let idx_arr = vm.new_array(idx_elems);
        let idx_groups = if compiled.group_names.is_empty() {
            VAL_UNDEFINED
        } else {
            let ig_obj = vm.alloc_obj(JsObject::new(None, ObjectKind::Ordinary));
            for (gname, _) in &compiled.group_names {
                def_prop(vm, ig_obj, gname, VAL_UNDEFINED, PROP_DEFAULT);
            }
            for (gname, cidx) in &compiled.group_names {
                if let Some(Some((cs, ce))) = m.captures.get(*cidx) {
                    let pair = vm.new_array(vec![val_num(*cs as f64), val_num(*ce as f64)]);
                    def_prop(vm, ig_obj, gname, val_obj(pair), PROP_DEFAULT);
                }
            }
            val_obj(ig_obj)
        };
        vm.obj_mut(idx_arr).upsert_own_prop(PropKey::Atom(ATOM_GROUPS), PropSlot::Data(idx_groups), PROP_DEFAULT);
        vm.obj_mut(arr).upsert_own_prop(PropKey::Atom(ATOM_INDICES), PropSlot::Data(val_obj(idx_arr)), PROP_DEFAULT);
    }

    Ok(val_obj(arr))
}

fn regexp_exec_abstract(vm: &mut Vm, rx: Val, s_val: Val) -> Result<Val, Val> {
    let exec_atom = vm.atoms.intern_str("exec");
    let exec = vm.get_prop_atom(rx, exec_atom)?;
    if vm.is_callable(exec) {
        if let Some(eid) = exec.as_obj() {
            if let ObjectKind::NativeFn(nf) = &vm.obj(eid).kind {
                if std::ptr::fn_addr_eq(nf.func, regexp_proto_exec as NativeFnPtr) {
                    return regexp_builtin_exec(vm, rx, s_val);
                }
            }
        }
        let res = vm.call_val(exec, rx, &[s_val])?;
        if !res.is_null() && !res.is_obj() {
            return Err(vm.err_type("RegExp exec method returned something other than an Object or null"));
        }
        return Ok(res);
    }
    regexp_builtin_exec(vm, rx, s_val)
}

#[inline]
fn advance_string_index(s: &[u16], index: usize, unicode: bool) -> usize {
    if !unicode || index + 1 >= s.len() {
        return index + 1;
    }
    if (0xD800..=0xDBFF).contains(&s[index]) && (0xDC00..=0xDFFF).contains(&s[index + 1]) {
        index + 2
    } else {
        index + 1
    }
}

fn regexp_proto_exec(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    regexp_builtin_exec(vm, this_val, arg_at(args, 0))
}

fn regexp_proto_test(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype.test called on non-object"));
    }
    let s_val = vm.to_string_val(arg_at(args, 0))?;
    let m = regexp_exec_abstract(vm, this_val, s_val)?;
    Ok(val_bool(!m.is_null()))
}

fn regexp_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype.toString called on non-object"));
    }
    let src_v = vm.get_prop_atom(this_val, ATOM_SOURCE)?;
    let pat = vm.to_rust_string(src_v)?;
    let flg_v = vm.get_prop_atom(this_val, ATOM_FLAGS)?;
    let flg = vm.to_rust_string(flg_v)?;
    Ok(vm.alloc_str_utf8(&format!("/{pat}/{flg}")))
}

fn regexp_proto_match(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype[Symbol.match] called on non-object"));
    }
    let s_val = vm.to_string_val(arg_at(args, 0))?;
    let flg_v = vm.get_prop_atom(this_val, ATOM_FLAGS)?;
    let flags = vm.to_rust_string(flg_v)?;
    if !flags.contains('g') {
        return regexp_exec_abstract(vm, this_val, s_val);
    }
    let full_unicode = flags.contains('u') || flags.contains('v');
    vm.set_prop_atom(this_val, ATOM_LAST_INDEX, val_num(0.0), true)?;
    let s_u16 = vm.to_utf16(s_val)?;
    let mut out = Vec::new();
    loop {
        let res = regexp_exec_abstract(vm, this_val, s_val)?;
        if res.is_null() {
            return if out.is_empty() { Ok(VAL_NULL) } else { Ok(val_obj(vm.new_array(out))) };
        }
        let m0 = vm.get_index_with_receiver(res, 0, res)?;
        let m_str = vm.to_string_val(m0)?;
        let is_empty = vm.to_utf16(m_str)?.is_empty();
        out.push(m_str);
        if is_empty {
            let li_v = vm.get_prop_atom(this_val, ATOM_LAST_INDEX)?;
            let this_idx = vm.to_length(li_v)?;
            let next_idx = advance_string_index(&s_u16, this_idx, full_unicode);
            vm.set_prop_atom(this_val, ATOM_LAST_INDEX, val_num(next_idx as f64), true)?;
        }
    }
}

fn regexp_proto_match_all(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype[Symbol.matchAll] called on non-object"));
    }
    let s_val = vm.to_string_val(arg_at(args, 0))?;
    let c = species_constructor(vm, this_val, vm.intrinsics.regexp_ctor)?;
    let raw_flg = vm.get_prop_atom(this_val, ATOM_FLAGS)?;
    let flags_val = vm.to_string_val(raw_flg)?;
    let flags_str = vm.to_rust_string(flags_val)?;
    let matcher = vm.construct_val(c, &[this_val, flags_val], c)?;
    let Some(matcher_id) = matcher.as_obj() else {
        return Err(vm.err_type("RegExp species constructor returned non-object"));
    };
    let li_v = vm.get_prop_atom(this_val, ATOM_LAST_INDEX)?;
    let last_idx = vm.to_length(li_v)?;
    vm.set_prop_atom(matcher, ATOM_LAST_INDEX, val_num(last_idx as f64), true)?;
    let global = flags_str.contains('g');
    let unicode = flags_str.contains('u') || flags_str.contains('v');
    let iter_obj = JsObject::new(
        Some(vm.intrinsics.regexp_string_iter_proto),
        ObjectKind::RegExpStringIter(Box::new(RegExpStringIterData {
            regexp: matcher_id,
            str_val: s_val,
            global,
            unicode,
            done: false,
        })),
    );
    Ok(val_obj(vm.alloc_obj(iter_obj)))
}

fn regexp_string_iter_next(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("RegExpStringIterator.prototype.next called on non-object"));
    };
    let (regexp, str_val, global, unicode, is_done) = match &vm.obj(oid).kind {
        ObjectKind::RegExpStringIter(rsi) => {
            (rsi.regexp, rsi.str_val, rsi.global, rsi.unicode, rsi.done)
        }
        _ => return Err(vm.err_type("RegExpStringIterator.prototype.next called on incompatible receiver")),
    };
    if is_done {
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    let m = regexp_exec_abstract(vm, val_obj(regexp), str_val)?;
    if m.is_null() {
        if let ObjectKind::RegExpStringIter(rsi) = &mut vm.obj_mut(oid).kind {
            rsi.done = true;
        }
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    if !global {
        if let ObjectKind::RegExpStringIter(rsi) = &mut vm.obj_mut(oid).kind {
            rsi.done = true;
        }
        return Ok(make_iter_result(vm, m, false));
    }
    let m0 = vm.get_index_with_receiver(m, 0, m)?;
    let m_str = vm.to_string_val(m0)?;
    if vm.to_utf16(m_str)?.is_empty() {
        let s_u16 = vm.to_utf16(str_val)?;
        let li_v = vm.get_prop_atom(val_obj(regexp), ATOM_LAST_INDEX)?;
        let this_idx = vm.to_length(li_v)?;
        let next_idx = advance_string_index(&s_u16, this_idx, unicode);
        vm.set_prop_atom(val_obj(regexp), ATOM_LAST_INDEX, val_num(next_idx as f64), true)?;
    }
    Ok(make_iter_result(vm, m, false))
}

fn get_substitution(
    vm: &mut Vm,
    matched: &[u16],
    str_u16: &[u16],
    position: usize,
    captures: &[Option<Arc<[u16]>>],
    named_captures: Val,
    rep: &[u16],
) -> Result<Vec<u16>, Val> {
    let tail_pos = (position + matched.len()).min(str_u16.len());
    let m = captures.len();
    let mut out = Vec::with_capacity(rep.len() + matched.len());
    let mut i = 0;
    while i < rep.len() {
        if rep[i] == (b'$' as u16) && i + 1 < rep.len() {
            let c = rep[i + 1];
            if c == (b'$' as u16) {
                out.push(b'$' as u16);
                i += 2;
                continue;
            }
            if c == (b'&' as u16) {
                out.extend_from_slice(matched);
                i += 2;
                continue;
            }
            if c == (b'`' as u16) {
                out.extend_from_slice(&str_u16[..position]);
                i += 2;
                continue;
            }
            if c == (b'\'' as u16) {
                out.extend_from_slice(&str_u16[tail_pos..]);
                i += 2;
                continue;
            }
            if (b'0' as u16..=b'9' as u16).contains(&c) {
                let d1 = (c - b'0' as u16) as usize;
                if i + 2 < rep.len() && (b'0' as u16..=b'9' as u16).contains(&rep[i + 2]) {
                    let d2 = d1 * 10 + (rep[i + 2] - b'0' as u16) as usize;
                    if d2 >= 1 && d2 <= m {
                        if let Some(cap) = &captures[d2 - 1] {
                            out.extend_from_slice(cap);
                        }
                        i += 3;
                        continue;
                    }
                }
                if d1 >= 1 && d1 <= m {
                    if let Some(cap) = &captures[d1 - 1] {
                        out.extend_from_slice(cap);
                    }
                    i += 2;
                    continue;
                }
            }
            if c == (b'<' as u16) && !named_captures.is_undef() {
                if let Some(rel) = rep[i + 2..].iter().position(|&u| u == (b'>' as u16)) {
                    let end_gt = i + 2 + rel;
                    let name_atom = vm.atoms.intern_utf16(&rep[i + 2..end_gt]);
                    let cap_val = vm.get_prop_atom(named_captures, name_atom)?;
                    if !cap_val.is_undef() {
                        out.extend_from_slice(&vm.to_utf16(cap_val)?);
                    }
                    i = end_gt + 1;
                    continue;
                }
            }
        }
        out.push(rep[i]);
        i += 1;
    }
    Ok(out)
}

fn regexp_proto_replace(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype[Symbol.replace] called on non-object"));
    }
    let s_val = vm.to_string_val(arg_at(args, 0))?;
    let s_u16 = vm.to_utf16(s_val)?;
    let replace_val = arg_at(args, 1);
    let functional = vm.is_callable(replace_val);
    let rep_u16 = if !functional { Some(vm.to_utf16(replace_val)?) } else { None };

    let flg_v = vm.get_prop_atom(this_val, ATOM_FLAGS)?;
    let flags = vm.to_rust_string(flg_v)?;
    let global = flags.contains('g');
    let full_unicode = flags.contains('u') || flags.contains('v');
    if global {
        vm.set_prop_atom(this_val, ATOM_LAST_INDEX, val_num(0.0), true)?;
    }

    let mut results = Vec::new();
    loop {
        let res = regexp_exec_abstract(vm, this_val, s_val)?;
        if res.is_null() {
            break;
        }
        results.push(res);
        if !global {
            break;
        }
        let m0 = vm.get_index_with_receiver(res, 0, res)?;
        let m_str = vm.to_string_val(m0)?;
        if vm.to_utf16(m_str)?.is_empty() {
            let li_v = vm.get_prop_atom(this_val, ATOM_LAST_INDEX)?;
            let this_idx = vm.to_length(li_v)?;
            let next_idx = advance_string_index(&s_u16, this_idx, full_unicode);
            vm.set_prop_atom(this_val, ATOM_LAST_INDEX, val_num(next_idx as f64), true)?;
        }
    }

    let mut accumulated = Vec::with_capacity(s_u16.len());
    let mut next_src_pos = 0usize;

    for res in results {
        let len_v = vm.get_prop_atom(res, ATOM_LENGTH)?;
        let n_caps = vm.to_length(len_v)?.saturating_sub(1);
        let m0 = vm.get_index_with_receiver(res, 0, res)?;
        let matched_val = vm.to_string_val(m0)?;
        let matched_u16 = vm.to_utf16(matched_val)?;
        let idx_v = vm.get_prop_atom(res, ATOM_INDEX)?;
        let pos_f = to_integer_or_infinity(vm, idx_v)?;
        let position = (pos_f.max(0.0) as usize).min(s_u16.len());

        let mut cap_arcs = Vec::with_capacity(n_caps);
        let mut cap_vals = Vec::with_capacity(n_caps);
        for i in 1..=n_caps {
            let cv = vm.get_index_with_receiver(res, i as u32, res)?;
            if cv.is_undef() {
                cap_arcs.push(None);
                cap_vals.push(VAL_UNDEFINED);
            } else {
                let cs = vm.to_string_val(cv)?;
                cap_arcs.push(Some(vm.to_utf16(cs)?));
                cap_vals.push(cs);
            }
        }

        let mut named = vm.get_prop_atom(res, ATOM_GROUPS)?;
        let repl_u16: Vec<u16> = if functional {
            let mut call_args = Vec::with_capacity(4 + n_caps);
            call_args.push(matched_val);
            call_args.extend_from_slice(&cap_vals);
            call_args.push(val_num(position as f64));
            call_args.push(s_val);
            if !named.is_undef() {
                call_args.push(named);
            }
            let r = vm.call_val(replace_val, VAL_UNDEFINED, &call_args)?;
            vm.to_utf16(r)?.to_vec()
        } else {
            if !named.is_undef() {
                named = val_obj(vm.to_object(named)?);
            }
            get_substitution(vm, &matched_u16, &s_u16, position, &cap_arcs, named, rep_u16.as_ref().unwrap())?
        };

        if position >= next_src_pos {
            accumulated.extend_from_slice(&s_u16[next_src_pos..position]);
            accumulated.extend_from_slice(&repl_u16);
            next_src_pos = (position + matched_u16.len()).min(s_u16.len());
        }
    }

    if next_src_pos < s_u16.len() {
        accumulated.extend_from_slice(&s_u16[next_src_pos..]);
    }
    Ok(vm.alloc_str_utf16(&accumulated))
}

fn regexp_proto_search(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype[Symbol.search] called on non-object"));
    }
    let s_val = vm.to_string_val(arg_at(args, 0))?;
    let prev_last = vm.get_prop_atom(this_val, ATOM_LAST_INDEX)?;
    if !vm.same_value(prev_last, val_num(0.0)) {
        vm.set_prop_atom(this_val, ATOM_LAST_INDEX, val_num(0.0), true)?;
    }
    let res = regexp_exec_abstract(vm, this_val, s_val)?;
    let cur_last = vm.get_prop_atom(this_val, ATOM_LAST_INDEX)?;
    if !vm.same_value(cur_last, prev_last) {
        vm.set_prop_atom(this_val, ATOM_LAST_INDEX, prev_last, true)?;
    }
    if res.is_null() {
        Ok(val_num(-1.0))
    } else {
        vm.get_prop_atom(res, ATOM_INDEX)
    }
}

fn regexp_proto_split(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("RegExp.prototype[Symbol.split] called on non-object"));
    }
    let s_val = vm.to_string_val(arg_at(args, 0))?;
    let s_u16 = vm.to_utf16(s_val)?;
    let c = species_constructor(vm, this_val, vm.intrinsics.regexp_ctor)?;
    let flg_v = vm.get_prop_atom(this_val, ATOM_FLAGS)?;
    let flags = vm.to_rust_string(flg_v)?;
    let unicode_matching = flags.contains('u') || flags.contains('v');
    let new_flags = if flags.contains('y') { flags } else { format!("{flags}y") };
    let nf_val = vm.alloc_str_utf8(&new_flags);
    let splitter = vm.construct_val(c, &[this_val, nf_val], c)?;

    let limit_arg = arg_at(args, 1);
    let lim = if limit_arg.is_undef() { u32::MAX as usize } else { vm.to_uint32(limit_arg)? as usize };
    if lim == 0 {
        return Ok(val_obj(vm.new_array(Vec::new())));
    }

    if s_u16.is_empty() {
        let z = regexp_exec_abstract(vm, splitter, s_val)?;
        if !z.is_null() {
            return Ok(val_obj(vm.new_array(Vec::new())));
        }
        return Ok(val_obj(vm.new_array(vec![s_val])));
    }

    let mut out = Vec::new();
    let size = s_u16.len();
    let mut p = 0usize;
    let mut q = 0usize;

    while q < size {
        vm.set_prop_atom(splitter, ATOM_LAST_INDEX, val_num(q as f64), true)?;
        let z = regexp_exec_abstract(vm, splitter, s_val)?;
        if z.is_null() {
            q = advance_string_index(&s_u16, q, unicode_matching);
        } else {
            let li_v = vm.get_prop_atom(splitter, ATOM_LAST_INDEX)?;
            let e = vm.to_length(li_v)?.min(size);
            if e == p {
                q = advance_string_index(&s_u16, q, unicode_matching);
            } else {
                out.push(vm.alloc_str_utf16(&s_u16[p..q]));
                if out.len() == lim {
                    return Ok(val_obj(vm.new_array(out)));
                }
                p = e;
                let zlen_v = vm.get_prop_atom(z, ATOM_LENGTH)?;
                let num_caps = vm.to_length(zlen_v)?.saturating_sub(1);
                for i in 1..=num_caps {
                    let cap = vm.get_index_with_receiver(z, i as u32, z)?;
                    out.push(cap);
                    if out.len() == lim {
                        return Ok(val_obj(vm.new_array(out)));
                    }
                }
                q = p;
            }
        }
    }

    out.push(vm.alloc_str_utf16(&s_u16[p..size]));
    Ok(val_obj(vm.new_array(out)))
}

fn init_generators(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let iterator_proto = vm.intrinsics.iterator_proto;

    let generator_proto = vm.alloc_obj(JsObject::new(Some(iterator_proto), ObjectKind::Ordinary));
    vm.intrinsics.generator_proto = generator_proto;
    def_method(vm, generator_proto, "next", 1, gen_proto_next);
    def_method(vm, generator_proto, "return", 1, gen_proto_return);
    def_method(vm, generator_proto, "throw", 1, gen_proto_throw);
    let gen_tag = vm.alloc_str_utf8("Generator");
    def_sym_prop(vm, generator_proto, SYM_TO_STRING_TAG, gen_tag, PROP_CONFIGURABLE);

    let gen_fn_proto = vm.intrinsics.generator_fn_proto;
    if gen_fn_proto != 0 {
        vm.obj_mut(generator_proto).upsert_own_prop(PropKey::Atom(ATOM_CONSTRUCTOR), PropSlot::Data(val_obj(gen_fn_proto)), PROP_CONFIGURABLE);
        vm.obj_mut(gen_fn_proto).upsert_own_prop(PropKey::Atom(ATOM_PROTOTYPE), PropSlot::Data(val_obj(generator_proto)), PROP_CONFIGURABLE);
    }

    let async_iter_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.async_iterator_proto = async_iter_proto;
    def_sym_method(vm, async_iter_proto, SYM_ASYNC_ITERATOR, "[Symbol.asyncIterator]", 0, return_this);

    let async_gen_proto = vm.alloc_obj(JsObject::new(Some(async_iter_proto), ObjectKind::Ordinary));
    vm.intrinsics.async_generator_proto = async_gen_proto;
    def_method(vm, async_gen_proto, "next", 1, async_gen_proto_next);
    def_method(vm, async_gen_proto, "return", 1, async_gen_proto_return);
    def_method(vm, async_gen_proto, "throw", 1, async_gen_proto_throw);
    let agen_tag = vm.alloc_str_utf8("AsyncGenerator");
    def_sym_prop(vm, async_gen_proto, SYM_TO_STRING_TAG, agen_tag, PROP_CONFIGURABLE);

    let async_gen_fn_ctor = vm.intrinsics.async_gen_fn_ctor;
    if async_gen_fn_ctor != 0 {
        if let Ok(p) = vm.get_prop_atom(val_obj(async_gen_fn_ctor), ATOM_PROTOTYPE) {
            if let Some(ag_fn_proto) = p.as_obj() {
                vm.obj_mut(async_gen_proto).upsert_own_prop(PropKey::Atom(ATOM_CONSTRUCTOR), PropSlot::Data(val_obj(ag_fn_proto)), PROP_CONFIGURABLE);
                vm.obj_mut(ag_fn_proto).upsert_own_prop(PropKey::Atom(ATOM_PROTOTYPE), PropSlot::Data(val_obj(async_gen_proto)), PROP_CONFIGURABLE);
            }
        }
    }
}

fn gen_resume_method(vm: &mut Vm, this_val: Val, kind: ResumeKind, arg: Val) -> Result<Val, Val> {
    let Some(gen_id) = this_val.as_obj() else {
        return Err(vm.err_type("Generator method called on non-object"));
    };
    let status = match &vm.obj(gen_id).kind {
        ObjectKind::Generator(gd) if gd.async_promise.is_none() => gd.status,
        _ => return Err(vm.err_type("Generator method called on incompatible receiver")),
    };

    match status {
        GenStatus::Executing | GenStatus::Awaiting => Err(vm.err_type("Generator is already running")),
        GenStatus::Completed => match kind {
            ResumeKind::Next => Ok(make_iter_result(vm, VAL_UNDEFINED, true)),
            ResumeKind::Return => Ok(make_iter_result(vm, arg, true)),
            ResumeKind::Throw => Err(arg),
        },
        GenStatus::SuspendedStart => match kind {
            ResumeKind::Return => {
                if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                    gd.status = GenStatus::Completed;
                    gd.frame = None;
                }
                Ok(make_iter_result(vm, arg, true))
            }
            ResumeKind::Throw => {
                if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                    gd.status = GenStatus::Completed;
                    gd.frame = None;
                }
                Err(arg)
            }
            ResumeKind::Next => {
                let sf = match &mut vm.obj_mut(gen_id).kind {
                    ObjectKind::Generator(gd) => {
                        gd.status = GenStatus::Executing;
                        gd.frame.take().unwrap()
                    }
                    _ => unreachable!(),
                };
                run_sync_gen_frame(vm, gen_id, sf, ResumeKind::Next, VAL_UNDEFINED)
            }
        },
        GenStatus::SuspendedYield => {
            let sf = match &mut vm.obj_mut(gen_id).kind {
                ObjectKind::Generator(gd) => {
                    gd.status = GenStatus::Executing;
                    gd.frame.take().unwrap()
                }
                _ => unreachable!(),
            };
            run_sync_gen_frame(vm, gen_id, sf, kind, arg)
        }
    }
}

fn run_sync_gen_frame(vm: &mut Vm, gen_id: ObjId, sf: SuspendedFrame, kind: ResumeKind, arg: Val) -> Result<Val, Val> {
    match vm.resume_suspended_frame(gen_id, false, sf, kind, arg) {
        Ok(FrameOutcome::Yielded(v)) | Ok(FrameOutcome::Awaited(v)) => Ok(make_iter_result(vm, v, false)),
        Ok(FrameOutcome::Returned(v)) => {
            if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                gd.status = GenStatus::Completed;
                gd.frame = None;
            }
            Ok(make_iter_result(vm, v, true))
        }
        Err(e) => {
            if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                gd.status = GenStatus::Completed;
                gd.frame = None;
            }
            Err(e)
        }
    }
}

fn gen_proto_next(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    gen_resume_method(vm, this_val, ResumeKind::Next, arg_at(args, 0))
}
fn gen_proto_return(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    gen_resume_method(vm, this_val, ResumeKind::Return, arg_at(args, 0))
}
fn gen_proto_throw(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    gen_resume_method(vm, this_val, ResumeKind::Throw, arg_at(args, 0))
}

fn async_gen_enqueue(vm: &mut Vm, this_val: Val, kind: ResumeKind, arg: Val) -> Result<Val, Val> {
    let is_ag = this_val.as_obj().is_some_and(|id| matches!(vm.obj(id).kind, ObjectKind::AsyncGenerator(_)));
    if !is_ag {
        let p = vm.new_pending_promise();
        let err = vm.err_type("AsyncGenerator method called on incompatible receiver");
        reject_promise(vm, p, err);
        return Ok(val_obj(p));
    }
    let gen_id = this_val.as_obj().unwrap();
    let promise = vm.new_pending_promise();
    let should_drive = match &mut vm.obj_mut(gen_id).kind {
        ObjectKind::AsyncGenerator(ag) => {
            ag.queue.push_back(AsyncGenReq { kind, arg, promise });
            !matches!(ag.status, GenStatus::Executing | GenStatus::Awaiting)
        }
        _ => false,
    };
    if should_drive {
        drive_async_gen_queue(vm, gen_id);
    }
    Ok(val_obj(promise))
}

fn attach_async_gen_await(vm: &mut Vm, gen_id: ObjId, awaited: Val) -> Result<(), Val> {
    let pid = promise_resolve_intrinsic(vm, awaited)?;
    let on_f = vm.new_builtin_closure(BuiltinClosure::AsyncGenAwait { gen_obj: gen_id, is_throw: false }, 1);
    let on_r = vm.new_builtin_closure(BuiltinClosure::AsyncGenAwait { gen_obj: gen_id, is_throw: true }, 1);
    perform_promise_then(vm, pid, Some(on_f), Some(on_r), None, None);
    Ok(())
}

fn complete_front_async_gen_req(vm: &mut Vm, gen_id: ObjId, res: Result<(Val, bool), Val>) {
    let front = match &mut vm.obj_mut(gen_id).kind {
        ObjectKind::AsyncGenerator(ag) => {
            if !matches!(res, Ok((_, false))) {
                ag.status = GenStatus::Completed;
                ag.frame = None;
            }
            ag.queue.pop_front()
        }
        _ => None,
    };
    if let Some(req) = front {
        match res {
            Ok((v, done)) => {
                let iter_res = make_iter_result(vm, v, done);
                resolve_promise(vm, req.promise, iter_res);
            }
            Err(e) => reject_promise(vm, req.promise, e),
        }
    }
}

fn step_async_gen_frame(vm: &mut Vm, gen_id: ObjId, sf: SuspendedFrame, kind: ResumeKind, arg: Val) -> bool {
    match vm.resume_suspended_frame(gen_id, true, sf, kind, arg) {
        Ok(FrameOutcome::Awaited(v)) => match attach_async_gen_await(vm, gen_id, v) {
            Ok(()) => false,
            Err(e) => {
                complete_front_async_gen_req(vm, gen_id, Err(e));
                true
            }
        },
        Ok(FrameOutcome::Yielded(v)) => {
            complete_front_async_gen_req(vm, gen_id, Ok((v, false)));
            true
        }
        Ok(FrameOutcome::Returned(v)) => {
            complete_front_async_gen_req(vm, gen_id, Ok((v, true)));
            true
        }
        Err(e) => {
            complete_front_async_gen_req(vm, gen_id, Err(e));
            true
        }
    }
}

fn drive_async_gen_queue(vm: &mut Vm, gen_id: ObjId) {
    loop {
        let next_action = match &mut vm.obj_mut(gen_id).kind {
            ObjectKind::AsyncGenerator(ag) => {
                if matches!(ag.status, GenStatus::Executing | GenStatus::Awaiting) {
                    return;
                }
                let Some(req) = ag.queue.front().cloned() else {
                    return;
                };
                match ag.status {
                    GenStatus::SuspendedStart => match req.kind {
                        ResumeKind::Next => {
                            let sf = ag.frame.take().unwrap();
                            ag.status = GenStatus::Executing;
                            Ok((sf, ResumeKind::Next, VAL_UNDEFINED))
                        }
                        ResumeKind::Return => {
                            ag.frame = None;
                            ag.status = GenStatus::Awaiting;
                            Err((ResumeKind::Return, req.arg))
                        }
                        ResumeKind::Throw => {
                            ag.frame = None;
                            ag.status = GenStatus::Completed;
                            Err((ResumeKind::Throw, req.arg))
                        }
                    },
                    GenStatus::Completed => match req.kind {
                        ResumeKind::Next => Err((ResumeKind::Next, VAL_UNDEFINED)),
                        ResumeKind::Return => {
                            ag.frame = None;
                            ag.status = GenStatus::Awaiting;
                            Err((ResumeKind::Return, req.arg))
                        }
                        ResumeKind::Throw => Err((ResumeKind::Throw, req.arg)),
                    },
                    GenStatus::SuspendedYield => {
                        if req.kind == ResumeKind::Return {
                            ag.frame = None;
                            ag.status = GenStatus::Awaiting;
                            Err((ResumeKind::Return, req.arg))
                        } else {
                            let sf = ag.frame.take().unwrap();
                            ag.status = GenStatus::Executing;
                            Ok((sf, req.kind, req.arg))
                        }
                    }
                    GenStatus::Executing | GenStatus::Awaiting => return,
                }
            }
            _ => return,
        };

        match next_action {
            Ok((sf, kind, arg)) => {
                if !step_async_gen_frame(vm, gen_id, sf, kind, arg) {
                    return;
                }
            }
            Err((ResumeKind::Next, _)) => complete_front_async_gen_req(vm, gen_id, Ok((VAL_UNDEFINED, true))),
            Err((ResumeKind::Throw, e)) => complete_front_async_gen_req(vm, gen_id, Err(e)),
            Err((ResumeKind::Return, v)) => match attach_async_gen_await(vm, gen_id, v) {
                Ok(()) => return,
                Err(e) => complete_front_async_gen_req(vm, gen_id, Err(e)),
            },
        }
    }
}

fn async_gen_proto_next(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    async_gen_enqueue(vm, this_val, ResumeKind::Next, arg_at(args, 0))
}
fn async_gen_proto_return(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    async_gen_enqueue(vm, this_val, ResumeKind::Return, arg_at(args, 0))
}
fn async_gen_proto_throw(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    async_gen_enqueue(vm, this_val, ResumeKind::Throw, arg_at(args, 0))
}

fn init_promise(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let promise_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.promise_proto = promise_proto;

    let promise_ctor = vm.new_native_fn("Promise", 1, promise_ctor_fn, true);
    vm.intrinsics.promise_ctor = promise_ctor;
    link_ctor_proto(vm, promise_ctor, promise_proto);

    def_getter(vm, promise_ctor, PropKey::Sym(SYM_SPECIES), "get [Symbol.species]", return_this, PROP_CONFIGURABLE);
    def_method(vm, promise_ctor, "resolve", 1, promise_static_resolve);
    def_method(vm, promise_ctor, "reject", 1, promise_static_reject);
    def_method(vm, promise_ctor, "all", 1, promise_static_all);
    def_method(vm, promise_ctor, "allSettled", 1, promise_static_all_settled);
    def_method(vm, promise_ctor, "any", 1, promise_static_any);
    def_method(vm, promise_ctor, "race", 1, promise_static_race);
    def_method(vm, promise_ctor, "withResolvers", 0, promise_with_resolvers);
    def_method(vm, promise_ctor, "try", 1, promise_static_try);

    def_method(vm, promise_proto, "then", 2, promise_proto_then);
    def_method(vm, promise_proto, "catch", 1, promise_proto_catch);
    def_method(vm, promise_proto, "finally", 1, promise_proto_finally);

    let ptag = vm.alloc_str_utf8("Promise");
    def_sym_prop(vm, promise_proto, SYM_TO_STRING_TAG, ptag, PROP_CONFIGURABLE);
    def_prop(vm, vm.global, "Promise", val_obj(promise_ctor), PROP_METHOD);
}

fn create_resolving_functions(vm: &mut Vm, promise: ObjId) -> (ObjId, ObjId) {
    let already = Rc::new(Cell::new(false));
    let res = vm.new_builtin_closure(BuiltinClosure::PromiseResolve { promise, already: already.clone() }, 1);
    let rej = vm.new_builtin_closure(BuiltinClosure::PromiseReject { promise, already }, 1);
    (res, rej)
}

fn fulfill_promise(vm: &mut Vm, promise_id: ObjId, val: Val) {
    let reactions = match &mut vm.obj_mut(promise_id).kind {
        ObjectKind::Promise(p) if matches!(p.state, PromiseState::Pending) => {
            p.state = PromiseState::Fulfilled(val);
            std::mem::take(&mut p.reactions)
        }
        _ => return,
    };
    for reaction in reactions {
        vm.microtasks.push_back(Microtask::Reaction { reaction, val, is_reject: false });
    }
}

fn reject_promise(vm: &mut Vm, promise_id: ObjId, reason: Val) {
    let (handled, reactions) = match &mut vm.obj_mut(promise_id).kind {
        ObjectKind::Promise(p) if matches!(p.state, PromiseState::Pending) => {
            p.state = PromiseState::Rejected(reason);
            (p.handled, std::mem::take(&mut p.reactions))
        }
        _ => return,
    };
    if !handled {
        vm.unhandled_rejections.push(promise_id);
    }
    for reaction in reactions {
        vm.microtasks.push_back(Microtask::Reaction { reaction, val: reason, is_reject: true });
    }
}

fn resolve_promise(vm: &mut Vm, promise_id: ObjId, resolution: Val) {
    let is_pending = matches!(&vm.obj(promise_id).kind, ObjectKind::Promise(p) if matches!(p.state, PromiseState::Pending));
    if !is_pending {
        return;
    }
    if resolution.as_obj() == Some(promise_id) {
        let err = vm.err_type("Chaining cycle detected for promise #<Promise>");
        reject_promise(vm, promise_id, err);
        return;
    }
    if let Some(thenable_id) = resolution.as_obj() {
        match vm.get_prop_atom(resolution, ATOM_THEN) {
            Ok(then_val) if vm.is_callable(then_val) => {
                let then_fn = then_val.as_obj().unwrap();
                vm.microtasks.push_back(Microtask::ResolveThenable { promise: promise_id, thenable: thenable_id, then_fn });
                return;
            }
            Ok(_) => {}
            Err(e) => {
                reject_promise(vm, promise_id, e);
                return;
            }
        }
    }
    fulfill_promise(vm, promise_id, resolution);
}

fn perform_promise_then(
    vm: &mut Vm,
    promise_id: ObjId,
    on_fulfilled: Option<ObjId>,
    on_rejected: Option<ObjId>,
    resolve: Option<ObjId>,
    reject: Option<ObjId>,
) {
    let reaction = PromiseReaction { on_fulfilled, on_rejected, resolve, reject };
    let (val, is_reject) = match &mut vm.obj_mut(promise_id).kind {
        ObjectKind::Promise(p) => {
            p.handled = true;
            match &p.state {
                PromiseState::Pending => {
                    p.reactions.push(reaction);
                    return;
                }
                PromiseState::Fulfilled(v) => (*v, false),
                PromiseState::Rejected(r) => (*r, true),
            }
        }
        _ => return,
    };
    vm.microtasks.push_back(Microtask::Reaction { reaction, val, is_reject });
}

fn cap_executor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let cur = CAP_CAPTURE.with(|c| c.get());
    if !cur.0.is_undef() || !cur.1.is_undef() {
        return Err(vm.err_type("Promise capability executor already called"));
    }
    CAP_CAPTURE.with(|c| c.set((arg_at(args, 0), arg_at(args, 1))));
    Ok(VAL_UNDEFINED)
}

fn new_promise_capability(vm: &mut Vm, ctor_val: Val) -> Result<(Val, ObjId, ObjId), Val> {
    if ctor_val.as_obj() == Some(vm.intrinsics.promise_ctor) {
        let pid = vm.new_pending_promise();
        let (res, rej) = create_resolving_functions(vm, pid);
        return Ok((val_obj(pid), res, rej));
    }
    if !vm.is_constructor(ctor_val) {
        return Err(vm.err_type("Promise capability target is not a constructor"));
    }
    let exec = vm.new_native_fn("", 2, cap_executor_fn, false);
    let prev = CAP_CAPTURE.with(|c| c.replace((VAL_UNDEFINED, VAL_UNDEFINED)));
    let constructed = vm.construct_val(ctor_val, &[val_obj(exec)], ctor_val);
    let (res_val, rej_val) = CAP_CAPTURE.with(|c| c.replace(prev));
    let promise = constructed?;
    if !vm.is_callable(res_val) || !vm.is_callable(rej_val) {
        return Err(vm.err_type("Promise resolve or reject function is not callable"));
    }
    Ok((promise, res_val.as_obj().unwrap(), rej_val.as_obj().unwrap()))
}

fn promise_resolve_intrinsic(vm: &mut Vm, x: Val) -> Result<ObjId, Val> {
    if let Some(oid) = x.as_obj() {
        if matches!(vm.obj(oid).kind, ObjectKind::Promise(_)) {
            let c = vm.get_prop_atom(x, ATOM_CONSTRUCTOR)?;
            if c.as_obj() == Some(vm.intrinsics.promise_ctor) {
                return Ok(oid);
            }
        }
    }
    let pid = vm.new_pending_promise();
    resolve_promise(vm, pid, x);
    Ok(pid)
}

fn promise_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Promise constructor cannot be invoked without 'new'"));
    }
    let executor = arg_at(args, 0);
    if !vm.is_callable(executor) {
        return Err(vm.err_type("Promise resolver is not a function"));
    }
    let proto = subclass_proto(vm, new_target, vm.intrinsics.promise_ctor, vm.intrinsics.promise_proto)?;
    let pid = vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::Promise(Box::new(PromiseData { state: PromiseState::Pending, reactions: Vec::new(), handled: false })),
    ));
    let (res_fn, rej_fn) = create_resolving_functions(vm, pid);
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(pid));
    vm.gc_roots.push(val_obj(res_fn));
    vm.gc_roots.push(val_obj(rej_fn));
    let exec_res = vm.call_val_unblocked(executor, VAL_UNDEFINED, &[val_obj(res_fn), val_obj(rej_fn)]);
    if let Err(e) = exec_res {
        let _ = vm.call_val(val_obj(rej_fn), VAL_UNDEFINED, &[e]);
    }
    vm.gc_roots.truncate(root_mark);
    Ok(val_obj(pid))
}

fn promise_static_resolve(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("Promise.resolve called on non-object"));
    }
    let x = arg_at(args, 0);
    if let Some(xid) = x.as_obj() {
        if matches!(vm.obj(xid).kind, ObjectKind::Promise(_)) {
            let ctor = vm.get_prop_atom(x, ATOM_CONSTRUCTOR)?;
            if vm.same_value(ctor, this_val) {
                return Ok(x);
            }
        }
    }
    let (promise, res_id, _) = new_promise_capability(vm, this_val)?;
    vm.call_val(val_obj(res_id), VAL_UNDEFINED, &[x])?;
    Ok(promise)
}

fn promise_static_reject(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("Promise.reject called on non-object"));
    }
    let (promise, _, rej_id) = new_promise_capability(vm, this_val)?;
    vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[arg_at(args, 0)])?;
    Ok(promise)
}

fn promise_with_resolvers(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (promise, res_id, rej_id) = new_promise_capability(vm, this_val)?;
    let o = vm.new_ordinary();
    def_prop(vm, o, "promise", promise, PROP_DEFAULT);
    def_prop(vm, o, "resolve", val_obj(res_id), PROP_DEFAULT);
    def_prop(vm, o, "reject", val_obj(rej_id), PROP_DEFAULT);
    Ok(val_obj(o))
}

fn promise_static_try(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("Promise.try called on non-object"));
    }
    let (promise, res_id, rej_id) = new_promise_capability(vm, this_val)?;
    let cb = arg_at(args, 0);
    let call_args = if args.len() > 1 { &args[1..] } else { &[] };
    match vm.call_val(cb, VAL_UNDEFINED, call_args) {
        Ok(v) => vm.call_val(val_obj(res_id), VAL_UNDEFINED, &[v])?,
        Err(e) => vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[e])?,
    };
    Ok(promise)
}

fn set_dense_elem(vm: &mut Vm, arr_id: ObjId, idx: usize, val: Val) {
    let o = vm.obj_mut(arr_id);
    let elems = o.elements_mut();
    if idx >= elems.len() {
        elems.resize(idx + 1, VAL_UNDEFINED);
    }
    elems[idx] = val;
    if let ObjectKind::Array { len } = &mut o.kind {
        if (idx as u32) >= *len {
            *len = (idx as u32) + 1;
        }
    }
}

fn make_aggregate_error(vm: &mut Vm, errors_arr: ObjId, msg: &str) -> Val {
    let elems = vm.extract_dense_array(val_obj(errors_arr));
    let copy_arr = vm.new_array(elems);
    let mut o = JsObject::new(Some(vm.intrinsics.agg_error_proto), ObjectKind::Error(ErrKind::AggregateError));
    let msg_val = vm.alloc_str_utf8(msg);
    o.upsert_own_prop(PropKey::Atom(ATOM_MESSAGE), PropSlot::Data(msg_val), PROP_METHOD);
    let stack = vm.capture_stack_trace("AggregateError", msg);
    let stack_val = vm.alloc_str_utf8(&stack);
    o.upsert_own_prop(PropKey::Atom(ATOM_STACK), PropSlot::Data(stack_val), PROP_METHOD);
    let oid = vm.alloc_obj(o);
    def_prop(vm, oid, "errors", val_obj(copy_arr), PROP_METHOD);
    val_obj(oid)
}

#[derive(Clone, Copy)]
enum CombinatorKind {
    All,
    AllSettled,
    Any,
    Race,
}

fn run_promise_combinator(vm: &mut Vm, ctor: Val, iterable: Val, kind: CombinatorKind) -> Result<Val, Val> {
    let (result_promise, res_id, rej_id) = new_promise_capability(vm, ctor)?;
    let opened: Result<(Val, Val, Val), Val> = (|| {
        let resolve_atom = vm.atoms.intern_str("resolve");
        let pr = vm.get_prop_atom(ctor, resolve_atom)?;
        if !vm.is_callable(pr) {
            return Err(vm.err_type("Promise.resolve is not callable"));
        }
        let method = vm.get_prop_key(iterable, PropKey::Sym(SYM_ITERATOR))?;
        if !vm.is_callable(method) {
            return Err(vm.err_type("Value is not iterable"));
        }
        let iter_obj = vm.call_val(method, iterable, &[])?;
        if !iter_obj.is_obj() {
            return Err(vm.err_type("Iterator must be an object"));
        }
        let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
        Ok((pr, iter_obj, next_m))
    })();

    let (promise_resolve, iter_obj, next_m) = match opened {
        Ok(t) => t,
        Err(e) => {
            vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[e])?;
            return Ok(result_promise);
        }
    };

    let list_arr = vm.new_array(Vec::new());
    let remaining = Rc::new(Cell::new(1usize));
    let mut index = 0usize;

    loop {
        let next_step: Result<Option<Val>, Val> = (|| {
            let res = vm.call_val(next_m, iter_obj, &[])?;
            if !res.is_obj() {
                return Err(vm.err_type("Iterator result is not an object"));
            }
            let done = vm.get_prop_atom(res, ATOM_DONE)?;
            if vm.to_boolean(done) {
                Ok(None)
            } else {
                Ok(Some(vm.get_prop_atom(res, ATOM_VALUE)?))
            }
        })();

        let next_val = match next_step {
            Ok(Some(v)) => v,
            Ok(None) => {
                if !matches!(kind, CombinatorKind::Race) {
                    let rem = remaining.get() - 1;
                    remaining.set(rem);
                    if rem == 0 {
                        if matches!(kind, CombinatorKind::Any) {
                            let agg = make_aggregate_error(vm, list_arr, "All promises were rejected");
                            vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[agg])?;
                        } else {
                            vm.call_val(val_obj(res_id), VAL_UNDEFINED, &[val_obj(list_arr)])?;
                        }
                    }
                }
                return Ok(result_promise);
            }
            Err(e) => {
                vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[e])?;
                return Ok(result_promise);
            }
        };

        if !matches!(kind, CombinatorKind::Race) {
            set_dense_elem(vm, list_arr, index, VAL_UNDEFINED);
        }

        let attach_res: Result<(), Val> = (|| {
            let next_p = vm.call_val(promise_resolve, ctor, &[next_val])?;
            let (on_f, on_r) = match kind {
                CombinatorKind::Race => (res_id, rej_id),
                CombinatorKind::All => {
                    let f = vm.new_builtin_closure(
                        BuiltinClosure::PromiseAllElem {
                            index,
                            values: list_arr,
                            remaining: remaining.clone(),
                            resolve: res_id,
                            already: Rc::new(Cell::new(false)),
                        },
                        1,
                    );
                    remaining.set(remaining.get() + 1);
                    (f, rej_id)
                }
                CombinatorKind::AllSettled => {
                    let already = Rc::new(Cell::new(false));
                    let f = vm.new_builtin_closure(
                        BuiltinClosure::PromiseAllSettledElem {
                            index,
                            values: list_arr,
                            remaining: remaining.clone(),
                            resolve: res_id,
                            is_reject: false,
                            already: already.clone(),
                        },
                        1,
                    );
                    let r = vm.new_builtin_closure(
                        BuiltinClosure::PromiseAllSettledElem {
                            index,
                            values: list_arr,
                            remaining: remaining.clone(),
                            resolve: res_id,
                            is_reject: true,
                            already,
                        },
                        1,
                    );
                    remaining.set(remaining.get() + 1);
                    (f, r)
                }
                CombinatorKind::Any => {
                    let r = vm.new_builtin_closure(
                        BuiltinClosure::PromiseAnyRejectElem {
                            index,
                            errors: list_arr,
                            remaining: remaining.clone(),
                            reject: rej_id,
                            already: Rc::new(Cell::new(false)),
                        },
                        1,
                    );
                    remaining.set(remaining.get() + 1);
                    (res_id, r)
                }
            };
            let then_m = vm.get_prop_atom(next_p, ATOM_THEN)?;
            vm.call_val(then_m, next_p, &[val_obj(on_f), val_obj(on_r)])?;
            Ok(())
        })();

        if let Err(e) = attach_res {
            iterator_close_ignore(vm, iter_obj);
            vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[e])?;
            return Ok(result_promise);
        }
        index += 1;
    }
}

fn promise_static_all(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    run_promise_combinator(vm, this_val, arg_at(args, 0), CombinatorKind::All)
}
fn promise_static_all_settled(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    run_promise_combinator(vm, this_val, arg_at(args, 0), CombinatorKind::AllSettled)
}
fn promise_static_any(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    run_promise_combinator(vm, this_val, arg_at(args, 0), CombinatorKind::Any)
}
fn promise_static_race(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    run_promise_combinator(vm, this_val, arg_at(args, 0), CombinatorKind::Race)
}

fn promise_proto_then(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let is_p = this_val.as_obj().is_some_and(|id| matches!(vm.obj(id).kind, ObjectKind::Promise(_)));
    if !is_p {
        return Err(vm.err_type("Promise.prototype.then called on incompatible receiver"));
    }
    let pid = this_val.as_obj().unwrap();
    let ctor = species_constructor(vm, this_val, vm.intrinsics.promise_ctor)?;
    let (res_promise, res_id, rej_id) = new_promise_capability(vm, ctor)?;
    let on_f = arg_at(args, 0);
    let on_r = arg_at(args, 1);
    let on_f_id = if vm.is_callable(on_f) { on_f.as_obj() } else { None };
    let on_r_id = if vm.is_callable(on_r) { on_r.as_obj() } else { None };
    perform_promise_then(vm, pid, on_f_id, on_r_id, Some(res_id), Some(rej_id));
    Ok(res_promise)
}

fn promise_proto_catch(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let then_m = vm.get_prop_atom(this_val, ATOM_THEN)?;
    vm.call_val(then_m, this_val, &[VAL_UNDEFINED, arg_at(args, 0)])
}

fn promise_proto_finally(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("Promise.prototype.finally called on non-object"));
    }
    let on_finally = arg_at(args, 0);
    let (then_f, catch_f) = if !vm.is_callable(on_finally) {
        (on_finally, on_finally)
    } else {
        let of_id = on_finally.as_obj().unwrap();
        let tf = vm.new_builtin_closure(BuiltinClosure::PromiseFinally { on_finally: of_id, is_throw: false }, 1);
        let cf = vm.new_builtin_closure(BuiltinClosure::PromiseFinally { on_finally: of_id, is_throw: true }, 1);
        (val_obj(tf), val_obj(cf))
    };
    let then_m = vm.get_prop_atom(this_val, ATOM_THEN)?;
    vm.call_val(then_m, this_val, &[then_f, catch_f])
}

pub fn step_async_function(vm: &mut Vm, gen_id: ObjId, kind: ResumeKind, arg: Val) {
    let (sf, promise_id) = match &mut vm.obj_mut(gen_id).kind {
        ObjectKind::Generator(gd) => {
            let (Some(p), Some(sf)) = (gd.async_promise, gd.frame.take()) else {
                return;
            };
            gd.status = GenStatus::Executing;
            (sf, p)
        }
        _ => return,
    };

    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(gen_id));
    vm.gc_roots.push(val_obj(promise_id));

    match vm.resume_suspended_frame(gen_id, false, sf, kind, arg) {
        Ok(FrameOutcome::Returned(val)) => {
            if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                gd.status = GenStatus::Completed;
                gd.frame = None;
            }
            resolve_promise(vm, promise_id, val);
        }
        Err(err) => {
            if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                gd.status = GenStatus::Completed;
                gd.frame = None;
            }
            reject_promise(vm, promise_id, err);
        }
        Ok(FrameOutcome::Awaited(awaited)) | Ok(FrameOutcome::Yielded(awaited)) => {
            match promise_resolve_intrinsic(vm, awaited) {
                Ok(awaited_pid) => {
                    let on_f = vm.new_builtin_closure(BuiltinClosure::AsyncStep { gen_obj: gen_id, is_throw: false }, 1);
                    let on_r = vm.new_builtin_closure(BuiltinClosure::AsyncStep { gen_obj: gen_id, is_throw: true }, 1);
                    perform_promise_then(vm, awaited_pid, Some(on_f), Some(on_r), None, None);
                }
                Err(e) => {
                    if let ObjectKind::Generator(gd) = &mut vm.obj_mut(gen_id).kind {
                        gd.status = GenStatus::Completed;
                        gd.frame = None;
                    }
                    reject_promise(vm, promise_id, e);
                }
            }
        }
    }

    vm.gc_roots.truncate(root_mark);
}

pub fn execute_microtask(vm: &mut Vm, task: Microtask) {
    match task {
        Microtask::Job { callback, args } => {
            let _ = vm.call_val_safepoint(val_obj(callback), VAL_UNDEFINED, &args);
        }
        Microtask::ResolveThenable { promise, thenable, then_fn } => {
            let (res_fn, rej_fn) = create_resolving_functions(vm, promise);
            let root_mark = vm.gc_roots.len();
            vm.gc_roots.push(val_obj(rej_fn));
            let call_res = vm.call_val_safepoint(
                val_obj(then_fn),
                val_obj(thenable),
                &[val_obj(res_fn), val_obj(rej_fn)],
            );
            vm.gc_roots.truncate(root_mark);
            if let Err(e) = call_res {
                let _ = vm.call_val(val_obj(rej_fn), VAL_UNDEFINED, &[e]);
            }
        }
        Microtask::Reaction { reaction, val, is_reject } => {
            let handler = if is_reject { reaction.on_rejected } else { reaction.on_fulfilled };
            match handler {
                Some(h_id) => {
                    let root_mark = vm.gc_roots.len();
                    if let Some(r) = reaction.resolve {
                        vm.gc_roots.push(val_obj(r));
                    }
                    if let Some(r) = reaction.reject {
                        vm.gc_roots.push(val_obj(r));
                    }
                    let call_res = vm.call_val_safepoint(val_obj(h_id), VAL_UNDEFINED, &[val]);
                    vm.gc_roots.truncate(root_mark);
                    match call_res {
                        Ok(res) => {
                            if let Some(res_id) = reaction.resolve {
                                let _ = vm.call_val(val_obj(res_id), VAL_UNDEFINED, &[res]);
                            }
                        }
                        Err(err) => {
                            if let Some(rej_id) = reaction.reject {
                                let _ = vm.call_val(val_obj(rej_id), VAL_UNDEFINED, &[err]);
                            }
                        }
                    }
                }
                None => {
                    let target = if is_reject { reaction.reject } else { reaction.resolve };
                    if let Some(tid) = target {
                        let _ = vm.call_val(val_obj(tid), VAL_UNDEFINED, &[val]);
                    }
                }
            }
        }
    }
}

pub fn run_async_closure(vm: &mut Vm, cl: BuiltinClosure, _this_val: Val, args: &[Val]) -> Result<Val, Val> {
    match cl {
        BuiltinClosure::AsyncStep { gen_obj, is_throw } => {
            let kind = if is_throw { ResumeKind::Throw } else { ResumeKind::Next };
            step_async_function(vm, gen_obj, kind, arg_at(args, 0));
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::AsyncGenAwait { gen_obj, is_throw } => {
            let val = arg_at(args, 0);
            let sf_opt = match &mut vm.obj_mut(gen_obj).kind {
                ObjectKind::AsyncGenerator(ag) => {
                    let sf = ag.frame.take();
                    if sf.is_some() {
                        ag.status = GenStatus::Executing;
                    }
                    sf
                }
                _ => return Ok(VAL_UNDEFINED),
            };
            let root_mark = vm.gc_roots.len();
            vm.gc_roots.push(val_obj(gen_obj));
            if let Some(sf) = sf_opt {
                let kind = if is_throw { ResumeKind::Throw } else { ResumeKind::Next };
                if step_async_gen_frame(vm, gen_obj, sf, kind, val) {
                    drive_async_gen_queue(vm, gen_obj);
                }
            } else {
                let res = if is_throw { Err(val) } else { Ok((val, true)) };
                complete_front_async_gen_req(vm, gen_obj, res);
                drive_async_gen_queue(vm, gen_obj);
            }
            vm.gc_roots.truncate(root_mark);
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::PromiseResolve { promise, already } => {
            if !already.get() {
                already.set(true);
                resolve_promise(vm, promise, arg_at(args, 0));
            }
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::PromiseReject { promise, already } => {
            if !already.get() {
                already.set(true);
                reject_promise(vm, promise, arg_at(args, 0));
            }
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::PromiseAllElem { index, values, remaining, resolve, already } => {
            if !already.get() {
                already.set(true);
                set_dense_elem(vm, values, index, arg_at(args, 0));
                let rem = remaining.get() - 1;
                remaining.set(rem);
                if rem == 0 {
                    vm.call_val(val_obj(resolve), VAL_UNDEFINED, &[val_obj(values)])?;
                }
            }
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::PromiseAllSettledElem { index, values, remaining, resolve, is_reject, already } => {
            if !already.get() {
                already.set(true);
                let entry = vm.new_ordinary();
                if is_reject {
                    let st = vm.alloc_str_utf8("rejected");
                    def_prop(vm, entry, "status", st, PROP_DEFAULT);
                    def_prop(vm, entry, "reason", arg_at(args, 0), PROP_DEFAULT);
                } else {
                    let st = vm.alloc_str_utf8("fulfilled");
                    def_prop(vm, entry, "status", st, PROP_DEFAULT);
                    def_prop(vm, entry, "value", arg_at(args, 0), PROP_DEFAULT);
                }
                set_dense_elem(vm, values, index, val_obj(entry));
                let rem = remaining.get() - 1;
                remaining.set(rem);
                if rem == 0 {
                    vm.call_val(val_obj(resolve), VAL_UNDEFINED, &[val_obj(values)])?;
                }
            }
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::PromiseAnyRejectElem { index, errors, remaining, reject, already } => {
            if !already.get() {
                already.set(true);
                set_dense_elem(vm, errors, index, arg_at(args, 0));
                let rem = remaining.get() - 1;
                remaining.set(rem);
                if rem == 0 {
                    let agg = make_aggregate_error(vm, errors, "All promises were rejected");
                    vm.call_val(val_obj(reject), VAL_UNDEFINED, &[agg])?;
                }
            }
            Ok(VAL_UNDEFINED)
        }
        BuiltinClosure::PromiseFinally { on_finally, is_throw } => {
            let orig = arg_at(args, 0);
            let res = vm.call_val(val_obj(on_finally), VAL_UNDEFINED, &[])?;
            let p_ctor = val_obj(vm.intrinsics.promise_ctor);
            let resolve_atom = vm.atoms.intern_str("resolve");
            let resolve_m = vm.get_prop_atom(p_ctor, resolve_atom)?;
            let p = vm.call_val(resolve_m, p_ctor, &[res])?;
            let cont = vm.new_builtin_closure(BuiltinClosure::PromiseFinallyConst { val: orig, is_throw }, 0);
            let then_m = vm.get_prop_atom(p, ATOM_THEN)?;
            vm.call_val(then_m, p, &[val_obj(cont)])
        }
        BuiltinClosure::PromiseFinallyConst { val, is_throw } => {
            if is_throw { Err(val) } else { Ok(val) }
        }
        BuiltinClosure::ProxyRevoke { .. } | BuiltinClosure::IntlBoundFormat { .. } => Ok(VAL_UNDEFINED),
    }
}
