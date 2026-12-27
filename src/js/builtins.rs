use crate::js::compile::{self, FnCompileKind};
use crate::js::val::*;
use crate::js::vm::*;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

thread_local! {
    static JOIN_VISITED: RefCell<Vec<ObjId>> = const { RefCell::new(Vec::new()) };
}

struct JoinGuard(ObjId);

impl Drop for JoinGuard {
    fn drop(&mut self) {
        JOIN_VISITED.with(|v| {
            let mut list = v.borrow_mut();
            if let Some(pos) = list.iter().rposition(|&x| x == self.0) {
                list.remove(pos);
            }
        });
    }
}

pub fn init_builtins(vm: &mut Vm) {
    let object_proto = vm.alloc_obj(JsObject::new(None, ObjectKind::Ordinary));
    vm.intrinsics.object_proto = object_proto;

    let mut fp_obj = JsObject::new(
        Some(object_proto),
        ObjectKind::NativeFn(Box::new(NativeFn {
            func: fn_proto_noop,
            name: ATOM_EMPTY,
            is_constructor: false,
        })),
    );
    fp_obj.upsert_own_prop(
        PropKey::Atom(ATOM_LENGTH),
        PropSlot::Data(val_num(0.0)),
        PROP_CONFIGURABLE,
    );
    fp_obj.upsert_own_prop(
        PropKey::Atom(ATOM_NAME),
        PropSlot::Data(val_str(0)),
        PROP_CONFIGURABLE,
    );
    let function_proto = vm.alloc_obj(fp_obj);
    vm.intrinsics.function_proto = function_proto;

    let global = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.global = global;
    def_prop(vm, global, "globalThis", val_obj(global), PROP_METHOD);

    let iterator_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.iterator_proto = iterator_proto;
    def_sym_method(
        vm,
        iterator_proto,
        SYM_ITERATOR,
        "[Symbol.iterator]",
        0,
        iter_return_this,
    );

    init_object(vm);
    init_function(vm);
    init_array(vm);
    init_string(vm);
    init_boolean(vm);

    let parse_int_fn = vm.new_native_fn("parseInt", 2, global_parse_int, false);
    let parse_float_fn = vm.new_native_fn("parseFloat", 1, global_parse_float, false);

    init_number(vm, parse_int_fn, parse_float_fn);
    init_math(vm);
    init_bigint(vm);
    init_symbol(vm);
    init_errors(vm);
    init_globals(vm, parse_int_fn, parse_float_fn);
}

fn def_method(vm: &mut Vm, target: ObjId, name: &str, len: u16, func: NativeFnPtr) -> ObjId {
    let fid = vm.new_native_fn(name, len, func, false);
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target)
        .upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val_obj(fid)), PROP_METHOD);
    fid
}

fn def_sym_method(
    vm: &mut Vm,
    target: ObjId,
    sym: SymId,
    fn_name: &str,
    len: u16,
    func: NativeFnPtr,
) -> ObjId {
    let fid = vm.new_native_fn(fn_name, len, func, false);
    vm.obj_mut(target)
        .upsert_own_prop(PropKey::Sym(sym), PropSlot::Data(val_obj(fid)), PROP_METHOD);
    fid
}

fn def_prop(vm: &mut Vm, target: ObjId, name: &str, val: Val, flags: u8) {
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target)
        .upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val), flags);
}

fn def_sym_prop(vm: &mut Vm, target: ObjId, sym: SymId, val: Val, flags: u8) {
    vm.obj_mut(target)
        .upsert_own_prop(PropKey::Sym(sym), PropSlot::Data(val), flags);
}

fn def_getter(
    vm: &mut Vm,
    target: ObjId,
    key: PropKey,
    getter_name: &str,
    get_fn: NativeFnPtr,
    flags: u8,
) {
    let gid = vm.new_native_fn(getter_name, 0, get_fn, false);
    vm.obj_mut(target).upsert_own_prop(
        key,
        PropSlot::Accessor {
            get: Some(gid),
            set: None,
        },
        flags,
    );
}

fn def_accessor(
    vm: &mut Vm,
    target: ObjId,
    key: PropKey,
    get_name: &str,
    get_fn: NativeFnPtr,
    set_name: &str,
    set_fn: NativeFnPtr,
    flags: u8,
) {
    let gid = vm.new_native_fn(get_name, 0, get_fn, false);
    let sid = vm.new_native_fn(set_name, 1, set_fn, false);
    vm.obj_mut(target).upsert_own_prop(
        key,
        PropSlot::Accessor {
            get: Some(gid),
            set: Some(sid),
        },
        flags,
    );
}

fn link_ctor_proto(vm: &mut Vm, ctor: ObjId, proto: ObjId) {
    vm.obj_mut(ctor).upsert_own_prop(
        PropKey::Atom(ATOM_PROTOTYPE),
        PropSlot::Data(val_obj(proto)),
        0,
    );
    vm.obj_mut(proto).upsert_own_prop(
        PropKey::Atom(ATOM_CONSTRUCTOR),
        PropSlot::Data(val_obj(ctor)),
        PROP_METHOD,
    );
}

#[inline]
fn arg_at(args: &[Val], i: usize) -> Val {
    args.get(i).copied().unwrap_or(VAL_UNDEFINED)
}

#[inline]
fn require_object_coercible(vm: &mut Vm, v: Val) -> Result<Val, Val> {
    if v.is_nullish() {
        Err(vm.err_type("Cannot convert undefined or null to object"))
    } else {
        Ok(v)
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

#[inline]
fn clamp_relative_index(rel: f64, len: usize) -> usize {
    if rel < 0.0 {
        ((len as f64) + rel).max(0.0) as usize
    } else {
        rel.min(len as f64) as usize
    }
}

fn make_iter_result(vm: &mut Vm, value: Val, done: bool) -> Val {
    let o = vm.new_ordinary();
    vm.obj_mut(o).upsert_own_prop(
        PropKey::Atom(ATOM_VALUE),
        PropSlot::Data(value),
        PROP_DEFAULT,
    );
    vm.obj_mut(o).upsert_own_prop(
        PropKey::Atom(ATOM_DONE),
        PropSlot::Data(val_bool(done)),
        PROP_DEFAULT,
    );
    val_obj(o)
}

fn iterator_close_ignore(vm: &mut Vm, iter_obj: Val) {
    if let Ok(ret_m) = vm.get_prop_atom(iter_obj, ATOM_RETURN) {
        if !ret_m.is_nullish() {
            let _ = vm.call_val(ret_m, iter_obj, &[]);
        }
    }
}

fn subclass_proto(vm: &mut Vm, new_target: Val, default_ctor: ObjId, default_proto: ObjId) -> Result<ObjId, Val> {
    if !new_target.is_undef() && new_target.as_obj() != Some(default_ctor) {
        let p = vm.get_prop_atom(new_target, ATOM_PROTOTYPE)?;
        Ok(p.as_obj().unwrap_or(default_proto))
    } else {
        Ok(default_proto)
    }
}

fn fn_proto_noop(_vm: &mut Vm, _this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(VAL_UNDEFINED)
}

fn iter_return_this(_vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(this_val)
}

fn species_return_this(_vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(this_val)
}

fn init_object(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let object_ctor = vm.new_native_fn("Object", 1, object_ctor_fn, true);
    vm.intrinsics.object_ctor = object_ctor;
    link_ctor_proto(vm, object_ctor, object_proto);

    def_method(vm, object_ctor, "assign", 2, obj_assign);
    def_method(vm, object_ctor, "create", 2, obj_create);
    def_method(vm, object_ctor, "defineProperty", 3, obj_define_property);
    def_method(vm, object_ctor, "defineProperties", 2, obj_define_properties);
    def_method(vm, object_ctor, "entries", 1, obj_entries);
    def_method(vm, object_ctor, "freeze", 1, obj_freeze);
    def_method(vm, object_ctor, "fromEntries", 1, obj_from_entries);
    def_method(
        vm,
        object_ctor,
        "getOwnPropertyDescriptor",
        2,
        obj_get_own_property_descriptor,
    );
    def_method(
        vm,
        object_ctor,
        "getOwnPropertyDescriptors",
        1,
        obj_get_own_property_descriptors,
    );
    def_method(
        vm,
        object_ctor,
        "getOwnPropertyNames",
        1,
        obj_get_own_property_names,
    );
    def_method(
        vm,
        object_ctor,
        "getOwnPropertySymbols",
        1,
        obj_get_own_property_symbols,
    );
    def_method(vm, object_ctor, "getPrototypeOf", 1, obj_get_prototype_of);
    def_method(vm, object_ctor, "groupBy", 2, obj_group_by);
    def_method(vm, object_ctor, "hasOwn", 2, obj_has_own);
    def_method(vm, object_ctor, "is", 2, obj_is);
    def_method(vm, object_ctor, "isExtensible", 1, obj_is_extensible);
    def_method(vm, object_ctor, "isFrozen", 1, obj_is_frozen);
    def_method(vm, object_ctor, "isSealed", 1, obj_is_sealed);
    def_method(vm, object_ctor, "keys", 1, obj_keys);
    def_method(vm, object_ctor, "preventExtensions", 1, obj_prevent_extensions);
    def_method(vm, object_ctor, "seal", 1, obj_seal);
    def_method(vm, object_ctor, "setPrototypeOf", 2, obj_set_prototype_of);
    def_method(vm, object_ctor, "values", 1, obj_values);

    def_method(vm, object_proto, "hasOwnProperty", 1, obj_proto_has_own_property);
    def_method(vm, object_proto, "isPrototypeOf", 1, obj_proto_is_prototype_of);
    def_method(
        vm,
        object_proto,
        "propertyIsEnumerable",
        1,
        obj_proto_property_is_enumerable,
    );
    def_method(vm, object_proto, "toLocaleString", 0, obj_proto_to_locale_string);
    def_method(vm, object_proto, "toString", 0, obj_proto_to_string);
    def_method(vm, object_proto, "valueOf", 0, obj_proto_value_of);
    def_accessor(
        vm,
        object_proto,
        PropKey::Atom(ATOM_PROTO),
        "get __proto__",
        obj_proto_get_dunder_proto,
        "set __proto__",
        obj_proto_set_dunder_proto,
        PROP_CONFIGURABLE,
    );
    def_method(vm, object_proto, "__defineGetter__", 2, obj_proto_define_getter);
    def_method(vm, object_proto, "__defineSetter__", 2, obj_proto_define_setter);
    def_method(vm, object_proto, "__lookupGetter__", 1, obj_proto_lookup_getter);
    def_method(vm, object_proto, "__lookupSetter__", 1, obj_proto_lookup_setter);

    def_prop(vm, vm.global, "Object", val_obj(object_ctor), PROP_METHOD);
}

fn object_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if !new_target.is_undef() && new_target.as_obj() != Some(vm.intrinsics.object_ctor) {
        let proto = vm
            .get_prop_atom(new_target, ATOM_PROTOTYPE)?
            .as_obj()
            .unwrap_or(vm.intrinsics.object_proto);
        return Ok(val_obj(
            vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary)),
        ));
    }
    let v = arg_at(args, 0);
    if v.is_nullish() {
        Ok(val_obj(vm.new_ordinary()))
    } else {
        Ok(val_obj(vm.to_object(v)?))
    }
}

fn obj_assign(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let to = vm.to_object(arg_at(args, 0))?;
    for &src in args.iter().skip(1) {
        if src.is_nullish() {
            continue;
        }
        let from = vm.to_object(src)?;
        let keys = vm.own_property_keys(from)?;
        for k in keys {
            if vm.is_own_enumerable(from, k)? {
                let v = vm.get_elem(val_obj(from), k)?;
                vm.set_elem(val_obj(to), k, v, true)?;
            }
        }
    }
    Ok(val_obj(to))
}

fn object_define_properties_impl(vm: &mut Vm, oid: ObjId, props_val: Val) -> Result<(), Val> {
    let props_oid = vm.to_object(props_val)?;
    let keys = vm.own_property_keys(props_oid)?;
    let mut descs = Vec::new();
    for k in keys {
        if vm.is_own_enumerable(props_oid, k)? {
            let desc = vm.get_elem(val_obj(props_oid), k)?;
            if !desc.is_obj() {
                return Err(vm.err_type("Property description must be an object"));
            }
            descs.push((k, desc));
        }
    }
    for (k, desc) in descs {
        vm.define_property_from_desc(oid, k, desc, true)?;
    }
    Ok(())
}

fn obj_create(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let o_val = arg_at(args, 0);
    let proto = if o_val.is_null() {
        None
    } else if let Some(pid) = o_val.as_obj() {
        Some(pid)
    } else {
        return Err(vm.err_type("Object prototype may only be an Object or null"));
    };
    let obj = vm.alloc_obj(JsObject::new(proto, ObjectKind::Ordinary));
    let props = arg_at(args, 1);
    if !props.is_undef() {
        object_define_properties_impl(vm, obj, props)?;
    }
    Ok(val_obj(obj))
}

fn obj_define_property(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = arg_at(args, 0).as_obj() else {
        return Err(vm.err_type("Object.defineProperty called on non-object"));
    };
    let pk = vm.to_prop_key(arg_at(args, 1))?;
    let kv = vm.prop_key_to_val(pk);
    vm.define_property_from_desc(oid, kv, arg_at(args, 2), true)?;
    Ok(val_obj(oid))
}

fn obj_define_properties(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = arg_at(args, 0).as_obj() else {
        return Err(vm.err_type("Object.defineProperties called on non-object"));
    };
    object_define_properties_impl(vm, oid, arg_at(args, 1))?;
    Ok(val_obj(oid))
}

fn obj_entries(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let keys = vm.own_property_keys(oid)?;
    let mut out = Vec::new();
    for k in keys {
        if k.is_str() && vm.is_own_enumerable(oid, k)? {
            let v = vm.get_elem(val_obj(oid), k)?;
            let pair = vm.new_array(vec![k, v]);
            out.push(val_obj(pair));
        }
    }
    Ok(val_obj(vm.new_array(out)))
}

fn is_extensible_obj(vm: &mut Vm, oid: ObjId) -> Result<bool, Val> {
    if let ObjectKind::Proxy(p) = &vm.obj(oid).kind {
        let (Some(t), Some(h)) = (p.target, p.handler) else {
            return Err(vm.err_type("Cannot perform 'isExtensible' on a revoked Proxy"));
        };
        let trap = vm.get_prop_atom(val_obj(h), ATOM_IS_EXTENSIBLE)?;
        if trap.is_nullish() {
            return is_extensible_obj(vm, t);
        }
        let res = vm.call_val(trap, val_obj(h), &[val_obj(t)])?;
        return Ok(vm.to_boolean(res));
    }
    Ok(vm.obj(oid).extensible)
}

fn prevent_extensions_obj(vm: &mut Vm, oid: ObjId) -> Result<bool, Val> {
    if let ObjectKind::Proxy(p) = &vm.obj(oid).kind {
        let (Some(t), Some(h)) = (p.target, p.handler) else {
            return Err(vm.err_type("Cannot perform 'preventExtensions' on a revoked Proxy"));
        };
        let trap = vm.get_prop_atom(val_obj(h), ATOM_PREVENT_EXTENSIONS)?;
        if trap.is_nullish() {
            return prevent_extensions_obj(vm, t);
        }
        let res = vm.call_val(trap, val_obj(h), &[val_obj(t)])?;
        return Ok(vm.to_boolean(res));
    }
    vm.ensure_all_fn_props(oid);
    vm.obj_mut(oid).extensible = false;
    Ok(true)
}

fn demote_elements_to_props(vm: &mut Vm, oid: ObjId, elem_flags: u8) {
    let elems = vm.obj_mut(oid).take_elements();
    for (i, v) in elems.into_iter().enumerate() {
        if !v.is_empty() {
            let atom = vm.atoms.intern_str(&i.to_string());
            let existing = vm.obj(oid).find_own_prop(PropKey::Atom(atom));
            if existing.is_none() {
                vm.obj_mut(oid)
                    .upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(v), elem_flags);
            }
        }
    }
}

fn obj_freeze(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let o_val = arg_at(args, 0);
    let Some(oid) = o_val.as_obj() else {
        return Ok(o_val);
    };
    if matches!(vm.obj(oid).kind, ObjectKind::Proxy(_)) {
        if !prevent_extensions_obj(vm, oid)? {
            return Err(vm.err_type("'preventExtensions' on proxy: trap returned falsish"));
        }
        let keys = vm.own_property_keys(oid)?;
        for k in keys {
            let desc = vm.get_own_property_descriptor_obj(oid, k)?;
            if let Some(did) = desc.as_obj() {
                let has_get = vm.has_atom_on_obj(did, ATOM_GET)?;
                let has_set = vm.has_atom_on_obj(did, ATOM_SET)?;
                let patch = vm.new_ordinary();
                vm.obj_mut(patch).upsert_own_prop(
                    PropKey::Atom(ATOM_CONFIGURABLE),
                    PropSlot::Data(VAL_FALSE),
                    PROP_DEFAULT,
                );
                if !has_get && !has_set {
                    vm.obj_mut(patch).upsert_own_prop(
                        PropKey::Atom(ATOM_WRITABLE),
                        PropSlot::Data(VAL_FALSE),
                        PROP_DEFAULT,
                    );
                }
                vm.define_property_from_desc(oid, k, val_obj(patch), true)?;
            }
        }
        return Ok(o_val);
    }
    if let ObjectKind::TypedArray(ta) = &vm.obj(oid).kind {
        let (len, buf) = (ta.len, ta.buf);
        let detached = vm
            .buffers
            .get(buf as usize)
            .and_then(|b| b.as_ref())
            .is_none_or(|b| b.detached);
        if !detached && len > 0 {
            return Err(vm.err_type("Cannot freeze array buffer views with elements"));
        }
    }
    vm.ensure_all_fn_props(oid);
    vm.obj_mut(oid).extensible = false;
    demote_elements_to_props(vm, oid, PROP_ENUMERABLE);
    if let ObjectKind::Array { len } = vm.obj(oid).kind {
        vm.obj_mut(oid).upsert_own_prop(
            PropKey::Atom(ATOM_LENGTH),
            PropSlot::Data(val_num(len as f64)),
            0,
        );
    }
    let plen = vm.obj(oid).props.len();
    for i in 0..plen {
        let e = vm.obj(oid).props[i];
        if (e.flags & PROP_DELETED) != 0 {
            continue;
        }
        let mut nf = e.flags & !PROP_CONFIGURABLE;
        if e.is_data() {
            nf &= !PROP_WRITABLE;
        }
        vm.obj_mut(oid).props[i].flags = nf;
    }
    Ok(o_val)
}

fn obj_seal(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let o_val = arg_at(args, 0);
    let Some(oid) = o_val.as_obj() else {
        return Ok(o_val);
    };
    if matches!(vm.obj(oid).kind, ObjectKind::Proxy(_)) {
        if !prevent_extensions_obj(vm, oid)? {
            return Err(vm.err_type("'preventExtensions' on proxy: trap returned falsish"));
        }
        let keys = vm.own_property_keys(oid)?;
        for k in keys {
            let patch = vm.new_ordinary();
            vm.obj_mut(patch).upsert_own_prop(
                PropKey::Atom(ATOM_CONFIGURABLE),
                PropSlot::Data(VAL_FALSE),
                PROP_DEFAULT,
            );
            vm.define_property_from_desc(oid, k, val_obj(patch), true)?;
        }
        return Ok(o_val);
    }
    vm.ensure_all_fn_props(oid);
    vm.obj_mut(oid).extensible = false;
    demote_elements_to_props(vm, oid, PROP_WRITABLE | PROP_ENUMERABLE);
    let plen = vm.obj(oid).props.len();
    for i in 0..plen {
        if (vm.obj(oid).props[i].flags & PROP_DELETED) == 0 {
            vm.obj_mut(oid).props[i].flags &= !PROP_CONFIGURABLE;
        }
    }
    Ok(o_val)
}

fn obj_prevent_extensions(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let o_val = arg_at(args, 0);
    let Some(oid) = o_val.as_obj() else {
        return Ok(o_val);
    };
    if !prevent_extensions_obj(vm, oid)? {
        return Err(vm.err_type("'preventExtensions' on proxy: trap returned falsish"));
    }
    Ok(o_val)
}

fn obj_is_extensible(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_FALSE);
    };
    Ok(val_bool(is_extensible_obj(vm, oid)?))
}

fn obj_is_frozen(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_TRUE);
    };
    if is_extensible_obj(vm, oid)? {
        return Ok(VAL_FALSE);
    }
    if matches!(vm.obj(oid).kind, ObjectKind::Proxy(_)) {
        let keys = vm.own_property_keys(oid)?;
        for k in keys {
            let desc = vm.get_own_property_descriptor_obj(oid, k)?;
            if let Some(did) = desc.as_obj() {
                let conf = vm.get_prop_atom(val_obj(did), ATOM_CONFIGURABLE)?;
                if vm.to_boolean(conf) {
                    return Ok(VAL_FALSE);
                }
                let has_w = vm.has_atom_on_obj(did, ATOM_WRITABLE)?;
                let w_val = if has_w { vm.get_prop_atom(val_obj(did), ATOM_WRITABLE)? } else { VAL_FALSE };
                if has_w && vm.to_boolean(w_val) {
                    return Ok(VAL_FALSE);
                }
            }
        }
        return Ok(VAL_TRUE);
    }
    if let ObjectKind::TypedArray(ta) = &vm.obj(oid).kind {
        let (len, buf) = (ta.len, ta.buf);
        let detached = vm
            .buffers
            .get(buf as usize)
            .and_then(|b| b.as_ref())
            .is_none_or(|b| b.detached);
        if !detached && len > 0 {
            return Ok(VAL_FALSE);
        }
    }
    if vm.obj(oid).elements().iter().any(|v| !v.is_empty()) {
        return Ok(VAL_FALSE);
    }
    if matches!(vm.obj(oid).kind, ObjectKind::Array { .. }) {
        let len_frozen = vm
            .obj(oid)
            .find_own_prop(PropKey::Atom(ATOM_LENGTH))
            .is_some_and(|i| (vm.obj(oid).props[i].flags & PROP_WRITABLE) == 0);
        if !len_frozen {
            return Ok(VAL_FALSE);
        }
    }
    for e in &vm.obj(oid).props {
        if (e.flags & PROP_DELETED) != 0 {
            continue;
        }
        if (e.flags & PROP_CONFIGURABLE) != 0 {
            return Ok(VAL_FALSE);
        }
        if e.is_data() && (e.flags & PROP_WRITABLE) != 0 {
            return Ok(VAL_FALSE);
        }
    }
    Ok(VAL_TRUE)
}

fn obj_is_sealed(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_TRUE);
    };
    if is_extensible_obj(vm, oid)? {
        return Ok(VAL_FALSE);
    }
    if matches!(vm.obj(oid).kind, ObjectKind::Proxy(_)) {
        let keys = vm.own_property_keys(oid)?;
        for k in keys {
            let desc = vm.get_own_property_descriptor_obj(oid, k)?;
            if let Some(did) = desc.as_obj() {
                let conf = vm.get_prop_atom(val_obj(did), ATOM_CONFIGURABLE)?;
                if vm.to_boolean(conf) {
                    return Ok(VAL_FALSE);
                }
            }
        }
        return Ok(VAL_TRUE);
    }
    if vm.obj(oid).elements().iter().any(|v| !v.is_empty()) {
        return Ok(VAL_FALSE);
    }
    for e in &vm.obj(oid).props {
        if (e.flags & PROP_DELETED) == 0 && (e.flags & PROP_CONFIGURABLE) != 0 {
            return Ok(VAL_FALSE);
        }
    }
    Ok(VAL_TRUE)
}

fn obj_from_entries(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let iterable = require_object_coercible(vm, arg_at(args, 0))?;
    let method = vm.get_prop_key(iterable, PropKey::Sym(SYM_ITERATOR))?;
    if !vm.is_callable(method) {
        return Err(vm.err_type("Object.fromEntries requires an iterable"));
    }
    let iter_obj = vm.call_val(method, iterable, &[])?;
    if !iter_obj.is_obj() {
        return Err(vm.err_type("Iterator must be an object"));
    }
    let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
    let obj = vm.new_ordinary();
    loop {
        let res = vm.call_val(next_m, iter_obj, &[])?;
        if !res.is_obj() {
            return Err(vm.err_type("Iterator result is not an object"));
        }
        let done = vm.get_prop_atom(res, ATOM_DONE)?;
        if vm.to_boolean(done) {
            break;
        }
        let item = vm.get_prop_atom(res, ATOM_VALUE)?;
        if !item.is_obj() {
            iterator_close_ignore(vm, iter_obj);
            return Err(vm.err_type("Iterator value is not an entry object"));
        }
        let k = match vm.get_index_with_receiver(item, 0, item) {
            Ok(k) => k,
            Err(e) => {
                iterator_close_ignore(vm, iter_obj);
                return Err(e);
            }
        };
        let v = match vm.get_index_with_receiver(item, 1, item) {
            Ok(v) => v,
            Err(e) => {
                iterator_close_ignore(vm, iter_obj);
                return Err(e);
            }
        };
        let pk = match vm.to_prop_key(k) {
            Ok(pk) => pk,
            Err(e) => {
                iterator_close_ignore(vm, iter_obj);
                return Err(e);
            }
        };
        let kv = vm.prop_key_to_val(pk);
        if let Err(e) = vm.define_own_key_data(obj, kv, v, PROP_DEFAULT) {
            iterator_close_ignore(vm, iter_obj);
            return Err(e);
        }
    }
    Ok(val_obj(obj))
}

fn get_own_prop_desc_accurate(vm: &mut Vm, oid: ObjId, kv: Val) -> Result<Val, Val> {
    if let ObjectKind::Array { len } = vm.obj(oid).kind {
        if let Ok(PropKey::Atom(ATOM_LENGTH)) = vm.to_prop_key(kv) {
            if let Some(pidx) = vm.obj(oid).find_own_prop(PropKey::Atom(ATOM_LENGTH)) {
                let flags = vm.obj(oid).props[pidx].flags & PROP_WRITABLE;
                return Ok(val_obj(vm.make_data_desc_obj(val_num(len as f64), flags)));
            }
        }
    }
    vm.get_own_property_descriptor_obj(oid, kv)
}

fn obj_get_own_property_descriptor(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let pk = vm.to_prop_key(arg_at(args, 1))?;
    let kv = vm.prop_key_to_val(pk);
    get_own_prop_desc_accurate(vm, oid, kv)
}

fn obj_get_own_property_descriptors(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let keys = vm.own_property_keys(oid)?;
    let out = vm.new_ordinary();
    for k in keys {
        let desc = get_own_prop_desc_accurate(vm, oid, k)?;
        if !desc.is_undef() {
            vm.define_own_key_data(out, k, desc, PROP_DEFAULT)?;
        }
    }
    Ok(val_obj(out))
}

fn obj_get_own_property_names(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let keys = vm.own_property_keys(oid)?;
    let names: Vec<Val> = keys.into_iter().filter(|k| k.is_str()).collect();
    Ok(val_obj(vm.new_array(names)))
}

fn obj_get_own_property_symbols(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let keys = vm.own_property_keys(oid)?;
    let syms: Vec<Val> = keys.into_iter().filter(|k| k.is_sym()).collect();
    Ok(val_obj(vm.new_array(syms)))
}

fn obj_get_prototype_of(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    Ok(vm.get_prototype_of(oid)?.map_or(VAL_NULL, val_obj))
}

fn obj_group_by(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let items = require_object_coercible(vm, arg_at(args, 0))?;
    let cb = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Object.groupBy callback must be a function"));
    }
    let list = vm.iterate_to_vec(items)?;
    let mut groups: Vec<(PropKey, Vec<Val>)> = Vec::new();
    let mut index_map: HashMap<PropKey, usize> = HashMap::new();
    for (idx, item) in list.into_iter().enumerate() {
        let k_val = vm.call_val(cb, VAL_UNDEFINED, &[item, val_num(idx as f64)])?;
        let pk = vm.to_prop_key(k_val)?;
        if let Some(&gidx) = index_map.get(&pk) {
            groups[gidx].1.push(item);
        } else {
            let gidx = groups.len();
            groups.push((pk, vec![item]));
            index_map.insert(pk, gidx);
        }
    }
    let out = vm.alloc_obj(JsObject::new(None, ObjectKind::Ordinary));
    for (pk, vec) in groups {
        let arr = vm.new_array(vec);
        let kv = vm.prop_key_to_val(pk);
        vm.define_own_key_data(out, kv, val_obj(arr), PROP_DEFAULT)?;
    }
    Ok(val_obj(out))
}

fn obj_has_own(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let pk = vm.to_prop_key(arg_at(args, 1))?;
    let kv = vm.prop_key_to_val(pk);
    let desc = vm.get_own_property_descriptor_obj(oid, kv)?;
    Ok(val_bool(!desc.is_undef()))
}

fn obj_is(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(vm.same_value(arg_at(args, 0), arg_at(args, 1))))
}

fn obj_keys(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let keys = vm.own_property_keys(oid)?;
    let mut out = Vec::new();
    for k in keys {
        if k.is_str() && vm.is_own_enumerable(oid, k)? {
            out.push(k);
        }
    }
    Ok(val_obj(vm.new_array(out)))
}

fn obj_set_prototype_of(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let o_val = require_object_coercible(vm, arg_at(args, 0))?;
    let p_val = arg_at(args, 1);
    let proto = if p_val.is_null() {
        None
    } else if let Some(pid) = p_val.as_obj() {
        Some(pid)
    } else {
        return Err(vm.err_type("Object prototype may only be an Object or null"));
    };
    let Some(oid) = o_val.as_obj() else {
        return Ok(o_val);
    };
    if !vm.set_prototype_of(oid, proto)? {
        return Err(vm.err_type("Cannot set prototype of object"));
    }
    Ok(o_val)
}

fn obj_values(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(arg_at(args, 0))?;
    let keys = vm.own_property_keys(oid)?;
    let mut out = Vec::new();
    for k in keys {
        if k.is_str() && vm.is_own_enumerable(oid, k)? {
            out.push(vm.get_elem(val_obj(oid), k)?);
        }
    }
    Ok(val_obj(vm.new_array(out)))
}

fn obj_proto_has_own_property(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let pk = vm.to_prop_key(arg_at(args, 0))?;
    let oid = vm.to_object(this_val)?;
    let kv = vm.prop_key_to_val(pk);
    let desc = vm.get_own_property_descriptor_obj(oid, kv)?;
    Ok(val_bool(!desc.is_undef()))
}

fn obj_proto_is_prototype_of(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let v = arg_at(args, 0);
    let Some(mut cur) = v.as_obj() else {
        return Ok(VAL_FALSE);
    };
    let oid = vm.to_object(this_val)?;
    for _ in 0..128 {
        match vm.get_prototype_of(cur)? {
            Some(p) if p == oid => return Ok(VAL_TRUE),
            Some(p) => cur = p,
            None => return Ok(VAL_FALSE),
        }
    }
    Ok(VAL_FALSE)
}

fn obj_proto_property_is_enumerable(
    vm: &mut Vm,
    this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let pk = vm.to_prop_key(arg_at(args, 0))?;
    let oid = vm.to_object(this_val)?;
    let kv = vm.prop_key_to_val(pk);
    Ok(val_bool(vm.is_own_enumerable(oid, kv)?))
}

fn obj_proto_to_locale_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let f = vm.get_prop_atom(this_val, ATOM_TO_STRING)?;
    vm.call_val(f, this_val, &[])
}

fn obj_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if this_val.is_undef() {
        return Ok(vm.alloc_str_utf8("[object Undefined]"));
    }
    if this_val.is_null() {
        return Ok(vm.alloc_str_utf8("[object Null]"));
    }
    let oid = vm.to_object(this_val)?;
    let is_arr = vm.is_array_val(val_obj(oid))?;
    let tag_val = vm.get_prop_key(val_obj(oid), PropKey::Sym(SYM_TO_STRING_TAG))?;
    if let Some(sid) = tag_val.as_str() {
        let tag = String::from_utf16_lossy(vm.get_str(sid));
        return Ok(vm.alloc_str_utf8(&format!("[object {tag}]")));
    }
    let builtin_tag = if is_arr {
        "Array"
    } else if vm.is_callable(val_obj(oid)) {
        "Function"
    } else {
        match &vm.obj(oid).kind {
            ObjectKind::Arguments => "Arguments",
            ObjectKind::Error(_) => "Error",
            ObjectKind::BoolBox(_) => "Boolean",
            ObjectKind::NumberBox(_) => "Number",
            ObjectKind::StringBox(_) => "String",
            ObjectKind::SymbolBox(_) => "Symbol",
            ObjectKind::BigIntBox(_) => "BigInt",
            ObjectKind::Date(_) => "Date",
            ObjectKind::RegExp(_) => "RegExp",
            ObjectKind::Map(_) => "Map",
            ObjectKind::Set(_) => "Set",
            ObjectKind::WeakMap(_) => "WeakMap",
            ObjectKind::WeakSet(_) => "WeakSet",
            ObjectKind::WeakRef(_) => "WeakRef",
            ObjectKind::FinalizationRegistry => "FinalizationRegistry",
            ObjectKind::Promise(_) => "Promise",
            ObjectKind::ArrayBuffer(_) => "ArrayBuffer",
            ObjectKind::SharedArrayBuffer(_) => "SharedArrayBuffer",
            ObjectKind::TypedArray(ta) => ta.kind.name(),
            ObjectKind::DataView(_) => "DataView",
            ObjectKind::Generator(_) => "Generator",
            ObjectKind::AsyncGenerator(_) => "AsyncGenerator",
            _ => "Object",
        }
    };
    Ok(vm.alloc_str_utf8(&format!("[object {builtin_tag}]")))
}

fn obj_proto_value_of(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_obj(vm.to_object(this_val)?))
}

fn obj_proto_get_dunder_proto(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(this_val)?;
    Ok(vm.get_prototype_of(oid)?.map_or(VAL_NULL, val_obj))
}

fn obj_proto_set_dunder_proto(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let p_val = arg_at(args, 0);
    let proto = if p_val.is_null() {
        None
    } else if let Some(pid) = p_val.as_obj() {
        Some(pid)
    } else {
        return Ok(VAL_UNDEFINED);
    };
    let Some(oid) = this_val.as_obj() else {
        return Ok(VAL_UNDEFINED);
    };
    if !vm.set_prototype_of(oid, proto)? {
        return Err(vm.err_type("Cannot set __proto__"));
    }
    Ok(VAL_UNDEFINED)
}

fn obj_proto_define_getter(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(this_val)?;
    let getter = arg_at(args, 1);
    if !vm.is_callable(getter) {
        return Err(vm.err_type("Getter must be a function"));
    }
    let pk = vm.to_prop_key(arg_at(args, 0))?;
    let kv = vm.prop_key_to_val(pk);
    let desc = vm.new_ordinary();
    vm.obj_mut(desc)
        .upsert_own_prop(PropKey::Atom(ATOM_GET), PropSlot::Data(getter), PROP_DEFAULT);
    vm.obj_mut(desc).upsert_own_prop(
        PropKey::Atom(ATOM_ENUMERABLE),
        PropSlot::Data(VAL_TRUE),
        PROP_DEFAULT,
    );
    vm.obj_mut(desc).upsert_own_prop(
        PropKey::Atom(ATOM_CONFIGURABLE),
        PropSlot::Data(VAL_TRUE),
        PROP_DEFAULT,
    );
    vm.define_property_from_desc(oid, kv, val_obj(desc), true)?;
    Ok(VAL_UNDEFINED)
}

fn obj_proto_define_setter(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(this_val)?;
    let setter = arg_at(args, 1);
    if !vm.is_callable(setter) {
        return Err(vm.err_type("Setter must be a function"));
    }
    let pk = vm.to_prop_key(arg_at(args, 0))?;
    let kv = vm.prop_key_to_val(pk);
    let desc = vm.new_ordinary();
    vm.obj_mut(desc)
        .upsert_own_prop(PropKey::Atom(ATOM_SET), PropSlot::Data(setter), PROP_DEFAULT);
    vm.obj_mut(desc).upsert_own_prop(
        PropKey::Atom(ATOM_ENUMERABLE),
        PropSlot::Data(VAL_TRUE),
        PROP_DEFAULT,
    );
    vm.obj_mut(desc).upsert_own_prop(
        PropKey::Atom(ATOM_CONFIGURABLE),
        PropSlot::Data(VAL_TRUE),
        PROP_DEFAULT,
    );
    vm.define_property_from_desc(oid, kv, val_obj(desc), true)?;
    Ok(VAL_UNDEFINED)
}

fn lookup_accessor_impl(vm: &mut Vm, this_val: Val, key_arg: Val, is_getter: bool) -> Result<Val, Val> {
    let mut cur = Some(vm.to_object(this_val)?);
    let pk = vm.to_prop_key(key_arg)?;
    let kv = vm.prop_key_to_val(pk);
    let prop_name = if is_getter { "get" } else { "set" };
    let prop_atom = if is_getter { ATOM_GET } else { ATOM_SET };
    for _ in 0..64 {
        let Some(oid) = cur else { break };
        let desc = vm.get_own_property_descriptor_obj(oid, kv)?;
        if let Some(did) = desc.as_obj() {
            let k_str = vm.alloc_str_utf8(prop_name);
            if vm.has_property(did, k_str)? {
                return vm.get_prop_atom(desc, prop_atom);
            }
            return Ok(VAL_UNDEFINED);
        }
        cur = vm.get_prototype_of(oid)?;
    }
    Ok(VAL_UNDEFINED)
}

fn obj_proto_lookup_getter(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    lookup_accessor_impl(vm, this_val, arg_at(args, 0), true)
}

fn obj_proto_lookup_setter(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    lookup_accessor_impl(vm, this_val, arg_at(args, 0), false)
}

fn init_function(vm: &mut Vm) {
    let function_proto = vm.intrinsics.function_proto;
    let function_ctor = vm.new_native_fn("Function", 1, function_ctor_fn, true);
    vm.intrinsics.function_ctor = function_ctor;
    link_ctor_proto(vm, function_ctor, function_proto);

    def_method(vm, function_proto, "call", 1, fn_proto_call);
    def_method(vm, function_proto, "apply", 2, fn_proto_apply);
    def_method(vm, function_proto, "bind", 1, fn_proto_bind);
    def_method(vm, function_proto, "toString", 0, fn_proto_to_string);

    let has_inst = vm.new_native_fn("[Symbol.hasInstance]", 1, fn_proto_has_instance, false);
    def_sym_prop(vm, function_proto, SYM_HAS_INSTANCE, val_obj(has_inst), 0);

    let generator_fn_proto =
        vm.alloc_obj(JsObject::new(Some(function_proto), ObjectKind::Ordinary));
    vm.intrinsics.generator_fn_proto = generator_fn_proto;
    let gen_fn_ctor = vm.new_native_fn("GeneratorFunction", 1, gen_fn_ctor_fn, true);
    vm.obj_mut(gen_fn_ctor).set_proto(Some(function_ctor));
    vm.intrinsics.gen_fn_ctor = gen_fn_ctor;
    vm.obj_mut(gen_fn_ctor).upsert_own_prop(
        PropKey::Atom(ATOM_PROTOTYPE),
        PropSlot::Data(val_obj(generator_fn_proto)),
        0,
    );
    vm.obj_mut(generator_fn_proto).upsert_own_prop(
        PropKey::Atom(ATOM_CONSTRUCTOR),
        PropSlot::Data(val_obj(gen_fn_ctor)),
        PROP_CONFIGURABLE,
    );
    let gen_fn_tag = vm.alloc_str_utf8("GeneratorFunction");
    def_sym_prop(
        vm,
        generator_fn_proto,
        SYM_TO_STRING_TAG,
        gen_fn_tag,
        PROP_CONFIGURABLE,
    );

    let async_fn_proto = vm.alloc_obj(JsObject::new(Some(function_proto), ObjectKind::Ordinary));
    let async_fn_ctor = vm.new_native_fn("AsyncFunction", 1, async_fn_ctor_fn, true);
    vm.obj_mut(async_fn_ctor).set_proto(Some(function_ctor));
    vm.intrinsics.async_fn_ctor = async_fn_ctor;
    vm.obj_mut(async_fn_ctor).upsert_own_prop(
        PropKey::Atom(ATOM_PROTOTYPE),
        PropSlot::Data(val_obj(async_fn_proto)),
        0,
    );
    vm.obj_mut(async_fn_proto).upsert_own_prop(
        PropKey::Atom(ATOM_CONSTRUCTOR),
        PropSlot::Data(val_obj(async_fn_ctor)),
        PROP_CONFIGURABLE,
    );
    let async_fn_tag = vm.alloc_str_utf8("AsyncFunction");
    def_sym_prop(
        vm,
        async_fn_proto,
        SYM_TO_STRING_TAG,
        async_fn_tag,
        PROP_CONFIGURABLE,
    );

    let async_gen_fn_proto =
        vm.alloc_obj(JsObject::new(Some(function_proto), ObjectKind::Ordinary));
    let async_gen_fn_ctor =
        vm.new_native_fn("AsyncGeneratorFunction", 1, async_gen_fn_ctor_fn, true);
    vm.obj_mut(async_gen_fn_ctor).set_proto(Some(function_ctor));
    vm.intrinsics.async_gen_fn_ctor = async_gen_fn_ctor;
    vm.obj_mut(async_gen_fn_ctor).upsert_own_prop(
        PropKey::Atom(ATOM_PROTOTYPE),
        PropSlot::Data(val_obj(async_gen_fn_proto)),
        0,
    );
    vm.obj_mut(async_gen_fn_proto).upsert_own_prop(
        PropKey::Atom(ATOM_CONSTRUCTOR),
        PropSlot::Data(val_obj(async_gen_fn_ctor)),
        PROP_CONFIGURABLE,
    );
    let async_gen_fn_tag = vm.alloc_str_utf8("AsyncGeneratorFunction");
    def_sym_prop(
        vm,
        async_gen_fn_proto,
        SYM_TO_STRING_TAG,
        async_gen_fn_tag,
        PROP_CONFIGURABLE,
    );

    def_prop(vm, vm.global, "Function", val_obj(function_ctor), PROP_METHOD);
}

fn create_dynamic_function(
    vm: &mut Vm,
    args: &[Val],
    new_target: Val,
    kind: FnCompileKind,
    default_ctor: ObjId,
    default_proto: ObjId,
) -> Result<Val, Val> {
    let (params_joined, body) = if args.is_empty() {
        (String::new(), String::new())
    } else if args.len() == 1 {
        (String::new(), vm.to_rust_string(args[0])?)
    } else {
        let mut params = Vec::with_capacity(args.len() - 1);
        for &p in &args[..args.len() - 1] {
            params.push(vm.to_rust_string(p)?);
        }
        let b = vm.to_rust_string(args[args.len() - 1])?;
        (params.join(","), b)
    };

    vm.alloc_bytes_since_gc += (params_joined.len() + body.len()) * 4;
    let chunk = compile::compile_function(&params_joined, &body, kind, &mut vm.atoms)
        .map_err(|e| vm.err_syntax(&e))?;

    let fn_proto = subclass_proto(vm, new_target, default_ctor, default_proto)?;
    let is_ctor = matches!(kind, FnCompileKind::Normal);
    let lazy_proto = if is_ctor {
        LAZY_PROTO_ORDINARY
    } else if chunk.is_generator() {
        if chunk.is_async() {
            LAZY_PROTO_ASYNC_GENERATOR
        } else {
            LAZY_PROTO_GENERATOR
        }
    } else {
        LAZY_PROTO_NONE
    };
    let mut o = JsObject::new(
        Some(fn_proto),
        ObjectKind::BytecodeFn(Box::new(BytecodeFn {
            chunk,
            captured: None,
            env: u32::MAX,
            home_object: u32::MAX,
            is_constructor: is_ctor,
            lazy_flags: lazy_proto | LAZY_FN_LENGTH,
        })),
    );
    let anon = vm.alloc_str_utf8("anonymous");
    o.upsert_own_prop(
        PropKey::Atom(ATOM_NAME),
        PropSlot::Data(anon),
        PROP_CONFIGURABLE,
    );
    let fid = vm.alloc_obj(o);
    Ok(val_obj(fid))
}

fn function_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let ctor = vm.intrinsics.function_ctor;
    let proto = vm.intrinsics.function_proto;
    create_dynamic_function(vm, args, new_target, FnCompileKind::Normal, ctor, proto)
}

fn gen_fn_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let ctor = vm.intrinsics.gen_fn_ctor;
    let proto = vm.intrinsics.generator_fn_proto;
    create_dynamic_function(vm, args, new_target, FnCompileKind::Generator, ctor, proto)
}

fn async_fn_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let ctor = vm.intrinsics.async_fn_ctor;
    let proto = vm
        .get_prop_atom(val_obj(ctor), ATOM_PROTOTYPE)?
        .as_obj()
        .unwrap_or(vm.intrinsics.function_proto);
    create_dynamic_function(vm, args, new_target, FnCompileKind::Async, ctor, proto)
}

fn async_gen_fn_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let ctor = vm.intrinsics.async_gen_fn_ctor;
    let proto = vm
        .get_prop_atom(val_obj(ctor), ATOM_PROTOTYPE)?
        .as_obj()
        .unwrap_or(vm.intrinsics.function_proto);
    create_dynamic_function(
        vm,
        args,
        new_target,
        FnCompileKind::AsyncGenerator,
        ctor,
        proto,
    )
}

fn fn_proto_call(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if !vm.is_callable(this_val) {
        return Err(vm.err_type("Function.prototype.call called on non-callable"));
    }
    let recv = arg_at(args, 0);
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    vm.call_val_unblocked(this_val, recv, rest)
}

fn fn_proto_apply(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if !vm.is_callable(this_val) {
        return Err(vm.err_type("Function.prototype.apply called on non-callable"));
    }
    let recv = arg_at(args, 0);
    let arg_arr = arg_at(args, 1);
    if arg_arr.is_nullish() {
        return vm.call_val_unblocked(this_val, recv, &[]);
    }
    let Some(arr_oid) = arg_arr.as_obj() else {
        return Err(vm.err_type("CreateListFromArrayLike called on non-object"));
    };
    if let ObjectKind::Array { len } = vm.obj(arr_oid).kind {
        let len = len as usize;
        if vm.obj(arr_oid).props.is_empty()
            && vm.obj(arr_oid).elements().len() == len
            && !vm.obj(arr_oid).elements().iter().any(|v| v.is_empty())
        {
            let call_args = vm.obj(arr_oid).elements().to_vec();
            return vm.call_val_unblocked(this_val, recv, &call_args);
        }
    }
    let len_v = vm.get_prop_atom(val_obj(arr_oid), ATOM_LENGTH)?;
    let len = vm.to_length(len_v)?;
    if len > 1_000_000 {
        return Err(vm.err_range("Too many arguments in Function.prototype.apply"));
    }
    let mut call_args = Vec::with_capacity(len);
    for i in 0..len {
        call_args.push(vm.get_index_with_receiver(val_obj(arr_oid), i as u32, val_obj(arr_oid))?);
    }
    vm.call_val_unblocked(this_val, recv, &call_args)
}

fn fn_proto_bind(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if !vm.is_callable(this_val) {
        return Err(vm.err_type("Bind must be called on a function"));
    }
    let target = this_val.as_obj().unwrap();
    let bound_this = arg_at(args, 0);
    let bound_args = if args.len() > 1 {
        args[1..].to_vec()
    } else {
        Vec::new()
    };
    let is_ctor = vm.is_constructor(this_val);
    let proto = vm.get_prototype_of(target)?;

    let len_key = vm.alloc_str_utf8("length");
    let has_own_len = !vm
        .get_own_property_descriptor_obj(target, len_key)?
        .is_undef();
    let bound_len = if has_own_len {
        let lv = vm.get_prop_atom(this_val, ATOM_LENGTH)?;
        if lv.is_num() {
            let n = to_integer_or_infinity(vm, lv)?;
            if n == f64::INFINITY {
                f64::INFINITY
            } else {
                (n - (bound_args.len() as f64)).max(0.0)
            }
        } else {
            0.0
        }
    } else {
        0.0
    };

    let target_name = vm.get_prop_atom(this_val, ATOM_NAME)?;
    let name_str = if target_name.is_str() {
        vm.to_rust_string(target_name)?
    } else {
        String::new()
    };
    let bound_name = vm.alloc_str_utf8(&format!("bound {name_str}"));

    let mut o = JsObject::new(
        proto,
        ObjectKind::BoundFn(Box::new(BoundFn {
            target,
            bound_this,
            bound_args,
            is_constructor: is_ctor,
        })),
    );
    o.upsert_own_prop(
        PropKey::Atom(ATOM_LENGTH),
        PropSlot::Data(val_num(bound_len)),
        PROP_CONFIGURABLE,
    );
    o.upsert_own_prop(
        PropKey::Atom(ATOM_NAME),
        PropSlot::Data(bound_name),
        PROP_CONFIGURABLE,
    );
    Ok(val_obj(vm.alloc_obj(o)))
}

fn fn_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type(
            "Function.prototype.toString requires that 'this' be a Function",
        ));
    };
    match &vm.obj(oid).kind {
        ObjectKind::BytecodeFn(bf) => {
            let src = bf.chunk.source_slice().into_owned();
            if !src.is_empty() {
                Ok(vm.alloc_str_utf8(&src))
            } else {
                let n = bf
                    .chunk
                    .name
                    .map(|a| vm.atoms.to_utf8(a))
                    .unwrap_or_default();
                Ok(vm.alloc_str_utf8(&format!("function {n}() {{ [native code] }}")))
            }
        }
        ObjectKind::NativeFn(nf) => {
            let n = vm.atoms.to_utf8(nf.name);
            Ok(vm.alloc_str_utf8(&format!("function {n}() {{ [native code] }}")))
        }
        ObjectKind::HostFn(hf) => {
            let n = vm.atoms.to_utf8(hf.name);
            Ok(vm.alloc_str_utf8(&format!("function {n}() {{ [native code] }}")))
        }
        ObjectKind::BoundFn(_) | ObjectKind::BuiltinClosure(_) => {
            Ok(vm.alloc_str_utf8("function () { [native code] }"))
        }
        _ if vm.is_callable(this_val) => Ok(vm.alloc_str_utf8("function () { [native code] }")),
        _ => Err(vm.err_type(
            "Function.prototype.toString requires that 'this' be a Function",
        )),
    }
}

fn fn_proto_has_instance(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(vm.ordinary_has_instance(arg_at(args, 0), this_val)?))
}

fn init_array(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let iterator_proto = vm.intrinsics.iterator_proto;

    let array_iter_proto = vm.alloc_obj(JsObject::new(Some(iterator_proto), ObjectKind::Ordinary));
    vm.intrinsics.array_iter_proto = array_iter_proto;
    def_method(vm, array_iter_proto, "next", 0, array_iter_next);
    let ai_tag = vm.alloc_str_utf8("Array Iterator");
    def_sym_prop(
        vm,
        array_iter_proto,
        SYM_TO_STRING_TAG,
        ai_tag,
        PROP_CONFIGURABLE,
    );

    let array_proto = vm.alloc_obj(JsObject::new(
        Some(object_proto),
        ObjectKind::Array { len: 0 },
    ));
    vm.intrinsics.array_proto = array_proto;

    let array_ctor = vm.new_native_fn("Array", 1, array_ctor_fn, true);
    vm.intrinsics.array_ctor = array_ctor;
    link_ctor_proto(vm, array_ctor, array_proto);

    def_method(vm, array_ctor, "isArray", 1, array_is_array);
    def_method(vm, array_ctor, "from", 1, array_from);
    def_method(vm, array_ctor, "of", 0, array_of);
    def_getter(
        vm,
        array_ctor,
        PropKey::Sym(SYM_SPECIES),
        "get [Symbol.species]",
        species_return_this,
        PROP_CONFIGURABLE,
    );

    def_method(vm, array_proto, "at", 1, arr_proto_at);
    def_method(vm, array_proto, "concat", 1, arr_proto_concat);
    def_method(vm, array_proto, "copyWithin", 2, arr_proto_copy_within);
    def_method(vm, array_proto, "entries", 0, arr_proto_entries);
    def_method(vm, array_proto, "every", 1, arr_proto_every);
    def_method(vm, array_proto, "fill", 1, arr_proto_fill);
    def_method(vm, array_proto, "filter", 1, arr_proto_filter);
    def_method(vm, array_proto, "find", 1, arr_proto_find);
    def_method(vm, array_proto, "findIndex", 1, arr_proto_find_index);
    def_method(vm, array_proto, "findLast", 1, arr_proto_find_last);
    def_method(vm, array_proto, "findLastIndex", 1, arr_proto_find_last_index);
    def_method(vm, array_proto, "flat", 0, arr_proto_flat);
    def_method(vm, array_proto, "flatMap", 1, arr_proto_flat_map);
    def_method(vm, array_proto, "forEach", 1, arr_proto_for_each);
    def_method(vm, array_proto, "includes", 1, arr_proto_includes);
    def_method(vm, array_proto, "indexOf", 1, arr_proto_index_of);
    def_method(vm, array_proto, "join", 1, arr_proto_join);
    def_method(vm, array_proto, "keys", 0, arr_proto_keys);
    def_method(vm, array_proto, "lastIndexOf", 1, arr_proto_last_index_of);
    def_method(vm, array_proto, "map", 1, arr_proto_map);
    def_method(vm, array_proto, "pop", 0, arr_proto_pop);
    def_method(vm, array_proto, "push", 1, arr_proto_push);
    def_method(vm, array_proto, "reduce", 1, arr_proto_reduce);
    def_method(vm, array_proto, "reduceRight", 1, arr_proto_reduce_right);
    def_method(vm, array_proto, "reverse", 0, arr_proto_reverse);
    def_method(vm, array_proto, "shift", 0, arr_proto_shift);
    def_method(vm, array_proto, "slice", 2, arr_proto_slice);
    def_method(vm, array_proto, "some", 1, arr_proto_some);
    def_method(vm, array_proto, "sort", 1, arr_proto_sort);
    def_method(vm, array_proto, "splice", 2, arr_proto_splice);
    def_method(vm, array_proto, "toLocaleString", 0, arr_proto_to_locale_string);
    def_method(vm, array_proto, "toReversed", 0, arr_proto_to_reversed);
    def_method(vm, array_proto, "toSorted", 1, arr_proto_to_sorted);
    def_method(vm, array_proto, "toSpliced", 2, arr_proto_to_spliced);
    def_method(vm, array_proto, "toString", 0, arr_proto_to_string);
    def_method(vm, array_proto, "unshift", 1, arr_proto_unshift);
    let values_fn = def_method(vm, array_proto, "values", 0, arr_proto_values);
    def_method(vm, array_proto, "with", 2, arr_proto_with);
    def_sym_prop(vm, array_proto, SYM_ITERATOR, val_obj(values_fn), PROP_METHOD);

    let unscopables = vm.alloc_obj(JsObject::new(None, ObjectKind::Ordinary));
    for k in [
        "at",
        "copyWithin",
        "entries",
        "fill",
        "find",
        "findIndex",
        "findLast",
        "findLastIndex",
        "flat",
        "flatMap",
        "includes",
        "keys",
        "toReversed",
        "toSorted",
        "toSpliced",
        "values",
    ] {
        def_prop(vm, unscopables, k, VAL_TRUE, PROP_DEFAULT);
    }
    def_sym_prop(
        vm,
        array_proto,
        SYM_UNSCOPABLES,
        val_obj(unscopables),
        PROP_CONFIGURABLE,
    );

    def_prop(vm, vm.global, "Array", val_obj(array_ctor), PROP_METHOD);
}

fn array_iter_next(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Array Iterator.prototype.next called on non-object"));
    };
    let (target, cur_idx, kind, is_done) = match vm.obj(oid).kind {
        ObjectKind::ArrayIter {
            target,
            index,
            kind,
            done,
        } => (target, index, kind, done),
        _ => {
            return Err(vm.err_type(
                "Array Iterator.prototype.next requires an Array Iterator",
            ));
        }
    };
    if is_done {
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    let target_len = if let ObjectKind::TypedArray(ta) = &vm.obj(target).kind {
        let (len, buf) = (ta.len, ta.buf);
        let detached = vm
            .buffers
            .get(buf as usize)
            .and_then(|b| b.as_ref())
            .is_none_or(|b| b.detached);
        if detached {
            return Err(vm.err_type("TypedArray buffer is detached"));
        }
        len
    } else if let ObjectKind::Array { len } = vm.obj(target).kind {
        len as usize
    } else {
        let lv = vm.get_prop_atom(val_obj(target), ATOM_LENGTH)?;
        vm.to_length(lv)?
    };
    if (cur_idx as usize) >= target_len {
        if let ObjectKind::ArrayIter { done, .. } = &mut vm.obj_mut(oid).kind {
            *done = true;
        }
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    if let ObjectKind::ArrayIter { index, .. } = &mut vm.obj_mut(oid).kind {
        *index = cur_idx + 1;
    }
    let out_val = match kind {
        IterKind::Keys => val_num(cur_idx as f64),
        IterKind::Values => vm.get_index_with_receiver(val_obj(target), cur_idx, val_obj(target))?,
        IterKind::Entries => {
            let elem = vm.get_index_with_receiver(val_obj(target), cur_idx, val_obj(target))?;
            val_obj(vm.new_array(vec![val_num(cur_idx as f64), elem]))
        }
    };
    Ok(make_iter_result(vm, out_val, false))
}

fn array_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.array_ctor,
        vm.intrinsics.array_proto,
    )?;
    if args.len() == 1 && args[0].is_num() {
        let n = args[0].as_num().unwrap();
        let len = vm.to_uint32(args[0])?;
        if (len as f64) != n {
            return Err(vm.err_range("Invalid array length"));
        }
        let o = JsObject::new(Some(proto), ObjectKind::Array { len });
        return Ok(val_obj(vm.alloc_obj(o)));
    }
    let mut o = JsObject::new(
        Some(proto),
        ObjectKind::Array {
            len: args.len() as u32,
        },
    );
    o.set_elements(args.to_vec());
    Ok(val_obj(vm.alloc_obj(o)))
}

fn array_is_array(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(vm.is_array_val(arg_at(args, 0))?))
}

fn array_from(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let items = arg_at(args, 0);
    let mapfn = arg_at(args, 1);
    let this_arg = arg_at(args, 2);
    let mapping = if mapfn.is_undef() {
        false
    } else if !vm.is_callable(mapfn) {
        return Err(vm.err_type("Array.from: when provided, the second argument must be a function"));
    } else {
        true
    };
    require_object_coercible(vm, items)?;

    let custom_ctor = vm.is_constructor(this_val) && this_val.as_obj() != Some(vm.intrinsics.array_ctor);
    let using_iterator = vm.get_prop_key(items, PropKey::Sym(SYM_ITERATOR))?;

    if !using_iterator.is_nullish() {
        if !vm.is_callable(using_iterator) {
            return Err(vm.err_type("Symbol.iterator is not a function"));
        }
        let out_oid = if custom_ctor {
            vm.construct_val(this_val, &[], this_val)?.as_obj().unwrap()
        } else {
            vm.new_array(Vec::new())
        };
        let iter_obj = vm.call_val(using_iterator, items, &[])?;
        if !iter_obj.is_obj() {
            return Err(vm.err_type("Iterator is not an object"));
        }
        let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
        let mut k = 0usize;
        loop {
            let step = vm.call_val(next_m, iter_obj, &[])?;
            if !step.is_obj() {
                return Err(vm.err_type("Iterator result is not an object"));
            }
            let done_val = vm.get_prop_atom(step, ATOM_DONE)?;
            if vm.to_boolean(done_val) {
                set_arr_len(vm, out_oid, k)?;
                return Ok(val_obj(out_oid));
            }
            let next_val = vm.get_prop_atom(step, ATOM_VALUE)?;
            let mapped = if mapping {
                match vm.call_val(mapfn, this_arg, &[next_val, val_num(k as f64)]) {
                    Ok(v) => v,
                    Err(e) => {
                        iterator_close_ignore(vm, iter_obj);
                        return Err(e);
                    }
                }
            } else {
                next_val
            };
            if let Err(e) = create_data_prop_or_throw(vm, out_oid, k, mapped) {
                iterator_close_ignore(vm, iter_obj);
                return Err(e);
            }
            k += 1;
        }
    }

    let array_like = vm.to_object(items)?;
    let len_v = vm.get_prop_atom(val_obj(array_like), ATOM_LENGTH)?;
    let len = vm.to_length(len_v)?;
    if custom_ctor {
        let out_oid = vm
            .construct_val(this_val, &[val_num(len as f64)], this_val)?
            .as_obj()
            .unwrap();
        for k in 0..len {
            let k_val =
                vm.get_index_with_receiver(val_obj(array_like), k as u32, val_obj(array_like))?;
            let mapped = if mapping {
                vm.call_val(mapfn, this_arg, &[k_val, val_num(k as f64)])?
            } else {
                k_val
            };
            create_data_prop_or_throw(vm, out_oid, k, mapped)?;
        }
        set_arr_len(vm, out_oid, len)?;
        Ok(val_obj(out_oid))
    } else {
        let mut elems = Vec::with_capacity(len.min(65536));
        for k in 0..len {
            let k_val = get_arr_elem(vm, array_like, k)?;
            let mapped = if mapping {
                vm.call_val(mapfn, this_arg, &[k_val, val_num(k as f64)])?
            } else {
                k_val
            };
            elems.push(mapped);
        }
        Ok(val_obj(vm.new_array(elems)))
    }
}

fn array_of(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if vm.is_constructor(this_val) && this_val.as_obj() != Some(vm.intrinsics.array_ctor) {
        let len = args.len();
        let out_oid = vm
            .construct_val(this_val, &[val_num(len as f64)], this_val)?
            .as_obj()
            .unwrap();
        for (k, &v) in args.iter().enumerate() {
            create_data_prop_or_throw(vm, out_oid, k, v)?;
        }
        set_arr_len(vm, out_oid, len)?;
        Ok(val_obj(out_oid))
    } else {
        Ok(val_obj(vm.new_array(args.to_vec())))
    }
}

fn to_obj_and_len(vm: &mut Vm, this_val: Val) -> Result<(ObjId, usize), Val> {
    let oid = vm.to_object(this_val)?;
    if let ObjectKind::Array { len } = vm.obj(oid).kind {
        Ok((oid, len as usize))
    } else {
        let lv = vm.get_prop_atom(val_obj(oid), ATOM_LENGTH)?;
        let len = vm.to_length(lv)?;
        Ok((oid, len))
    }
}

fn alloc_array_with_len(vm: &mut Vm, len: usize) -> Result<ObjId, Val> {
    if len > (u32::MAX as usize) {
        return Err(vm.err_range("Invalid array length"));
    }
    let o = JsObject::new(
        Some(vm.intrinsics.array_proto),
        ObjectKind::Array { len: len as u32 },
    );
    Ok(vm.alloc_obj(o))
}

fn array_species_create(vm: &mut Vm, orig: ObjId, len: usize) -> Result<ObjId, Val> {
    if !vm.is_array_val(val_obj(orig))? {
        return alloc_array_with_len(vm, len);
    }
    let mut c = vm.get_prop_atom(val_obj(orig), ATOM_CONSTRUCTOR)?;
    if c.is_obj() {
        c = vm.get_prop_key(c, PropKey::Sym(SYM_SPECIES))?;
        if c.is_null() {
            c = VAL_UNDEFINED;
        }
    }
    if c.is_undef() || c.as_obj() == Some(vm.intrinsics.array_ctor) {
        return alloc_array_with_len(vm, len);
    }
    if !vm.is_constructor(c) {
        return Err(vm.err_type("Species constructor is not a constructor"));
    }
    let res = vm.construct_val(c, &[val_num(len as f64)], c)?;
    Ok(res.as_obj().unwrap())
}

fn create_data_prop_or_throw(vm: &mut Vm, oid: ObjId, idx: usize, val: Val) -> Result<(), Val> {
    let kv = if idx < (u32::MAX as usize) {
        val_num(idx as f64)
    } else {
        vm.alloc_str_utf8(&idx.to_string())
    };
    vm.define_own_key_data(oid, kv, val, PROP_DEFAULT)
}

fn has_elem(vm: &mut Vm, oid: ObjId, idx: usize) -> Result<bool, Val> {
    if !matches!(vm.obj(oid).kind, ObjectKind::Proxy(_)) {
        if vm.obj(oid).elements().get(idx).is_some_and(|v| !v.is_empty()) {
            return Ok(true);
        }
        if matches!(vm.obj(oid).kind, ObjectKind::Array { .. })
            && vm.obj(oid).props.is_empty()
            && vm.obj(oid).proto() == Some(vm.intrinsics.array_proto)
            && vm.obj(vm.intrinsics.array_proto).elements().is_empty()
            && vm.obj(vm.intrinsics.object_proto).elements().is_empty()
        {
            return Ok(false);
        }
    }
    let kv = if idx < (u32::MAX as usize) {
        val_num(idx as f64)
    } else {
        vm.alloc_str_utf8(&idx.to_string())
    };
    vm.has_property(oid, kv)
}

fn get_arr_elem(vm: &mut Vm, oid: ObjId, idx: usize) -> Result<Val, Val> {
    if !matches!(vm.obj(oid).kind, ObjectKind::Proxy(_)) {
        if let Some(&v) = vm.obj(oid).elements().get(idx) {
            if !v.is_empty() {
                return Ok(v);
            }
        }
    }
    if idx < (u32::MAX as usize) {
        vm.get_index_with_receiver(val_obj(oid), idx as u32, val_obj(oid))
    } else {
        let kv = vm.alloc_str_utf8(&idx.to_string());
        vm.get_elem(val_obj(oid), kv)
    }
}

fn set_arr_elem(vm: &mut Vm, oid: ObjId, idx: usize, val: Val) -> Result<(), Val> {
    if idx < (u32::MAX as usize) {
        vm.set_index_with_receiver(val_obj(oid), idx as u32, val, val_obj(oid), true)?;
    } else {
        let kv = vm.alloc_str_utf8(&idx.to_string());
        vm.set_elem(val_obj(oid), kv, val, true)?;
    }
    Ok(())
}

fn del_arr_elem(vm: &mut Vm, oid: ObjId, idx: usize) -> Result<(), Val> {
    let kv = vm.alloc_str_utf8(&idx.to_string());
    vm.delete_property(val_obj(oid), kv, true)?;
    Ok(())
}

fn set_arr_len(vm: &mut Vm, oid: ObjId, len: usize) -> Result<(), Val> {
    vm.set_prop_atom(val_obj(oid), ATOM_LENGTH, val_num(len as f64), true)?;
    Ok(())
}

fn make_array_iter(vm: &mut Vm, this_val: Val, kind: IterKind) -> Result<Val, Val> {
    let oid = vm.to_object(this_val)?;
    let iter = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.array_iter_proto),
        ObjectKind::ArrayIter {
            target: oid,
            index: 0,
            kind,
            done: false,
        },
    ));
    Ok(val_obj(iter))
}

fn arr_proto_at(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let rel = to_integer_or_infinity(vm, arg_at(args, 0))?;
    let k = if rel >= 0.0 { rel } else { (len as f64) + rel };
    if k < 0.0 || k >= (len as f64) {
        return Ok(VAL_UNDEFINED);
    }
    get_arr_elem(vm, oid, k as usize)
}

fn is_concat_spreadable(vm: &mut Vm, v: Val) -> Result<bool, Val> {
    if !v.is_obj() {
        return Ok(false);
    }
    let sp = vm.get_prop_key(v, PropKey::Sym(SYM_IS_CONCAT_SPREADABLE))?;
    if !sp.is_undef() {
        Ok(vm.to_boolean(sp))
    } else {
        vm.is_array_val(v)
    }
}

fn arr_proto_concat(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(this_val)?;
    let a = array_species_create(vm, oid, 0)?;
    let mut n = 0usize;
    let mut items = Vec::with_capacity(args.len() + 1);
    items.push(val_obj(oid));
    items.extend_from_slice(args);
    for e in items {
        if is_concat_spreadable(vm, e)? {
            let e_oid = e.as_obj().unwrap();
            let (_, k_len) = to_obj_and_len(vm, val_obj(e_oid))?;
            if n + k_len > 9007199254740991 {
                return Err(vm.err_type("Array length exceeded"));
            }
            for k in 0..k_len {
                if has_elem(vm, e_oid, k)? {
                    let sub = get_arr_elem(vm, e_oid, k)?;
                    create_data_prop_or_throw(vm, a, n, sub)?;
                }
                n += 1;
            }
        } else {
            if n >= 9007199254740991 {
                return Err(vm.err_type("Array length exceeded"));
            }
            create_data_prop_or_throw(vm, a, n, e)?;
            n += 1;
        }
    }
    set_arr_len(vm, a, n)?;
    Ok(val_obj(a))
}

fn arr_proto_copy_within(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let to = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let from = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 1))?, len);
    let end_arg = arg_at(args, 2);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    let count = fin.saturating_sub(from).min(len.saturating_sub(to));
    if count == 0 {
        return Ok(val_obj(oid));
    }
    if from < to && to < from + count {
        for step in (0..count).rev() {
            let f = from + step;
            let t = to + step;
            if has_elem(vm, oid, f)? {
                let v = get_arr_elem(vm, oid, f)?;
                set_arr_elem(vm, oid, t, v)?;
            } else {
                del_arr_elem(vm, oid, t)?;
            }
        }
    } else {
        for step in 0..count {
            let f = from + step;
            let t = to + step;
            if has_elem(vm, oid, f)? {
                let v = get_arr_elem(vm, oid, f)?;
                set_arr_elem(vm, oid, t, v)?;
            } else {
                del_arr_elem(vm, oid, t)?;
            }
        }
    }
    Ok(val_obj(oid))
}

fn arr_proto_entries(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    make_array_iter(vm, this_val, IterKind::Entries)
}

fn arr_proto_keys(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    make_array_iter(vm, this_val, IterKind::Keys)
}

fn arr_proto_values(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    make_array_iter(vm, this_val, IterKind::Values)
}

fn arr_proto_every(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let res: Result<Val, Val> = (|| {
        for k in 0..len {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                let r = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
                if !vm.to_boolean(r) {
                    return Ok(VAL_FALSE);
                }
            }
        }
        Ok(VAL_TRUE)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_some(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let res: Result<Val, Val> = (|| {
        for k in 0..len {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                let r = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
                if vm.to_boolean(r) {
                    return Ok(VAL_TRUE);
                }
            }
        }
        Ok(VAL_FALSE)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_for_each(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let res: Result<Val, Val> = (|| {
        for k in 0..len {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
            }
        }
        Ok(VAL_UNDEFINED)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_fill(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let value = arg_at(args, 0);
    let mut k = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 1))?, len);
    let end_arg = arg_at(args, 2);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    while k < fin {
        set_arr_elem(vm, oid, k, value)?;
        k += 1;
    }
    Ok(val_obj(oid))
}

fn arr_proto_filter(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let a = array_species_create(vm, oid, 0)?;
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    vm.gc_roots.push(val_obj(a));
    let v_slot = vm.gc_roots.len();
    vm.gc_roots.push(VAL_UNDEFINED);
    let res: Result<Val, Val> = (|| {
        let mut to = 0usize;
        for k in 0..len {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                vm.gc_roots[v_slot] = v;
                let sel = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
                if vm.to_boolean(sel) {
                    create_data_prop_or_throw(vm, a, to, v)?;
                    to += 1;
                }
            }
        }
        Ok(val_obj(a))
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_map(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let a = array_species_create(vm, oid, len)?;
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    vm.gc_roots.push(val_obj(a));
    let res: Result<Val, Val> = (|| {
        for k in 0..len {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                let mapped = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
                create_data_prop_or_throw(vm, a, k, mapped)?;
            }
        }
        Ok(val_obj(a))
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_find(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let v_slot = vm.gc_roots.len();
    vm.gc_roots.push(VAL_UNDEFINED);
    let res: Result<Val, Val> = (|| {
        for k in 0..len {
            let v = get_arr_elem(vm, oid, k)?;
            vm.gc_roots[v_slot] = v;
            let r = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
            if vm.to_boolean(r) {
                return Ok(v);
            }
        }
        Ok(VAL_UNDEFINED)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_find_index(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let res: Result<Val, Val> = (|| {
        for k in 0..len {
            let v = get_arr_elem(vm, oid, k)?;
            let r = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
            if vm.to_boolean(r) {
                return Ok(val_num(k as f64));
            }
        }
        Ok(val_num(-1.0))
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_find_last(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let v_slot = vm.gc_roots.len();
    vm.gc_roots.push(VAL_UNDEFINED);
    let res: Result<Val, Val> = (|| {
        for k in (0..len).rev() {
            let v = get_arr_elem(vm, oid, k)?;
            vm.gc_roots[v_slot] = v;
            let r = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
            if vm.to_boolean(r) {
                return Ok(v);
            }
        }
        Ok(VAL_UNDEFINED)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_find_last_index(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    let res: Result<Val, Val> = (|| {
        for k in (0..len).rev() {
            let v = get_arr_elem(vm, oid, k)?;
            let r = vm.call_val_unblocked(cb, this_arg, &[v, val_num(k as f64), val_obj(oid)])?;
            if vm.to_boolean(r) {
                return Ok(val_num(k as f64));
            }
        }
        Ok(val_num(-1.0))
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn flatten_into_array(
    vm: &mut Vm,
    target: ObjId,
    source: ObjId,
    source_len: usize,
    mut target_index: usize,
    depth: f64,
    mapper: Option<Val>,
    this_arg: Val,
    rec_depth: usize,
) -> Result<usize, Val> {
    if rec_depth > 256 {
        return Err(vm.err_range("Maximum call stack size exceeded"));
    }
    for source_index in 0..source_len {
        if has_elem(vm, source, source_index)? {
            let mut elem = get_arr_elem(vm, source, source_index)?;
            if let Some(m) = mapper {
                elem = vm.call_val_unblocked(
                    m,
                    this_arg,
                    &[elem, val_num(source_index as f64), val_obj(source)],
                )?;
            }
            let should_flat = if depth > 0.0 {
                vm.is_array_val(elem)?
            } else {
                false
            };
            if should_flat {
                let elem_oid = elem.as_obj().unwrap();
                let (_, elem_len) = to_obj_and_len(vm, val_obj(elem_oid))?;
                target_index = flatten_into_array(
                    vm,
                    target,
                    elem_oid,
                    elem_len,
                    target_index,
                    depth - 1.0,
                    None,
                    VAL_UNDEFINED,
                    rec_depth + 1,
                )?;
            } else {
                if target_index >= 9007199254740991 {
                    return Err(vm.err_type("Array length exceeded"));
                }
                create_data_prop_or_throw(vm, target, target_index, elem)?;
                target_index += 1;
            }
        }
    }
    Ok(target_index)
}

fn arr_proto_flat(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let d_arg = arg_at(args, 0);
    let depth = if d_arg.is_undef() {
        1.0
    } else {
        to_integer_or_infinity(vm, d_arg)?.max(0.0)
    };
    let a = array_species_create(vm, oid, 0)?;
    flatten_into_array(vm, a, oid, len, 0, depth, None, VAL_UNDEFINED, 0)?;
    Ok(val_obj(a))
}

fn arr_proto_flat_map(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let mapper = arg_at(args, 0);
    let this_arg = arg_at(args, 1);
    if !vm.is_callable(mapper) {
        return Err(vm.err_type("Mapper function is not callable"));
    }
    let a = array_species_create(vm, oid, 0)?;
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(mapper);
    vm.gc_roots.push(this_arg);
    vm.gc_roots.push(val_obj(a));
    let res = flatten_into_array(vm, a, oid, len, 0, 1.0, Some(mapper), this_arg, 0);
    vm.gc_roots.truncate(root_mark);
    res?;
    Ok(val_obj(a))
}

fn arr_proto_includes(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    if len == 0 {
        return Ok(VAL_FALSE);
    }
    let search = arg_at(args, 0);
    let n = to_integer_or_infinity(vm, arg_at(args, 1))?;
    if n >= (len as f64) {
        return Ok(VAL_FALSE);
    }
    let k = if n >= 0.0 {
        n as usize
    } else {
        ((len as f64) + n).max(0.0) as usize
    };
    for idx in k..len {
        let v = get_arr_elem(vm, oid, idx)?;
        if vm.same_value_zero(search, v) {
            return Ok(VAL_TRUE);
        }
    }
    Ok(VAL_FALSE)
}

fn arr_proto_index_of(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    if len == 0 {
        return Ok(val_num(-1.0));
    }
    let search = arg_at(args, 0);
    let n = to_integer_or_infinity(vm, arg_at(args, 1))?;
    if n >= (len as f64) {
        return Ok(val_num(-1.0));
    }
    let k = if n >= 0.0 {
        n as usize
    } else {
        ((len as f64) + n).max(0.0) as usize
    };
    for idx in k..len {
        if has_elem(vm, oid, idx)? {
            let v = get_arr_elem(vm, oid, idx)?;
            if vm.strict_eq(search, v) {
                return Ok(val_num(idx as f64));
            }
        }
    }
    Ok(val_num(-1.0))
}

fn arr_proto_last_index_of(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    if len == 0 {
        return Ok(val_num(-1.0));
    }
    let search = arg_at(args, 0);
    let n = if args.len() > 1 {
        to_integer_or_infinity(vm, args[1])?
    } else {
        (len - 1) as f64
    };
    let k_signed = if n >= 0.0 {
        n.min((len - 1) as f64)
    } else {
        (len as f64) + n
    };
    if k_signed < 0.0 {
        return Ok(val_num(-1.0));
    }
    for idx in (0..=(k_signed as usize)).rev() {
        if has_elem(vm, oid, idx)? {
            let v = get_arr_elem(vm, oid, idx)?;
            if vm.strict_eq(search, v) {
                return Ok(val_num(idx as f64));
            }
        }
    }
    Ok(val_num(-1.0))
}

fn arr_proto_join(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let sep_arg = arg_at(args, 0);
    let sep: Arc<[u16]> = if sep_arg.is_undef() {
        Arc::from(&[b',' as u16][..])
    } else {
        vm.to_utf16(sep_arg)?
    };
    let already_in = JOIN_VISITED.with(|v| v.borrow().contains(&oid));
    if already_in {
        return Ok(val_str(0));
    }
    JOIN_VISITED.with(|v| v.borrow_mut().push(oid));
    let _guard = JoinGuard(oid);

    let mut out: Vec<u16> = Vec::new();
    for k in 0..len {
        if k > 0 {
            out.extend_from_slice(&sep);
        }
        let elem = get_arr_elem(vm, oid, k)?;
        if !elem.is_nullish() {
            let s = vm.to_utf16(elem)?;
            out.extend_from_slice(&s);
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn arr_proto_to_locale_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let already_in = JOIN_VISITED.with(|v| v.borrow().contains(&oid));
    if already_in {
        return Ok(val_str(0));
    }
    JOIN_VISITED.with(|v| v.borrow_mut().push(oid));
    let _guard = JoinGuard(oid);

    let tls_atom = vm.atoms.intern_str("toLocaleString");
    let mut out: Vec<u16> = Vec::new();
    for k in 0..len {
        if k > 0 {
            out.push(b',' as u16);
        }
        let elem = get_arr_elem(vm, oid, k)?;
        if !elem.is_nullish() {
            let m = vm.get_prop_atom(elem, tls_atom)?;
            let sv = vm.call_val(m, elem, &[])?;
            let u = vm.to_utf16(sv)?;
            out.extend_from_slice(&u);
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn arr_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let oid = vm.to_object(this_val)?;
    let join_atom = vm.atoms.intern_str("join");
    let func = vm.get_prop_atom(val_obj(oid), join_atom)?;
    if vm.is_callable(func) {
        vm.call_val(func, val_obj(oid), &[])
    } else {
        obj_proto_to_string(vm, val_obj(oid), &[], VAL_UNDEFINED)
    }
}

fn arr_proto_pop(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::Array { len } = vm.obj(oid).kind {
            if len > 0
                && vm.obj(oid).props.is_empty()
                && vm.obj(oid).elements().len() == (len as usize)
            {
                let v = vm.obj_mut(oid).elements_mut().pop().unwrap();
                if let ObjectKind::Array { len: l } = &mut vm.obj_mut(oid).kind {
                    *l -= 1;
                }
                if !v.is_empty() {
                    return Ok(v);
                }
            }
        }
    }
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    if len == 0 {
        set_arr_len(vm, oid, 0)?;
        return Ok(VAL_UNDEFINED);
    }
    let idx = len - 1;
    let elem = get_arr_elem(vm, oid, idx)?;
    del_arr_elem(vm, oid, idx)?;
    set_arr_len(vm, oid, idx)?;
    Ok(elem)
}

fn arr_proto_push(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::Array { len } = vm.obj(oid).kind {
            let cur = len as usize;
            if vm.obj(oid).extensible
                && vm.obj(oid).props.is_empty()
                && vm.obj(oid).elements().len() == cur
                && cur + args.len() < (MAX_DENSE_ARRAY_LEN as usize)
            {
                let new_len = (cur + args.len()) as u32;
                let o = vm.obj_mut(oid);
                o.elements_mut().extend_from_slice(args);
                if let ObjectKind::Array { len: l } = &mut o.kind {
                    *l = new_len;
                }
                return Ok(val_num(new_len as f64));
            }
        }
    }
    let (oid, mut len) = to_obj_and_len(vm, this_val)?;
    if len + args.len() > 9007199254740991 {
        return Err(vm.err_type("Array length exceeded"));
    }
    for &v in args {
        set_arr_elem(vm, oid, len, v)?;
        len += 1;
    }
    set_arr_len(vm, oid, len)?;
    Ok(val_num(len as f64))
}

fn arr_proto_reduce(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let mut k = 0usize;
    let mut acc = if args.len() >= 2 {
        args[1]
    } else {
        let mut found = None;
        while k < len {
            if has_elem(vm, oid, k)? {
                found = Some(get_arr_elem(vm, oid, k)?);
                k += 1;
                break;
            }
            k += 1;
        }
        match found {
            Some(v) => v,
            None => return Err(vm.err_type("Reduce of empty array with no initial value")),
        }
    };
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    let acc_slot = vm.gc_roots.len();
    vm.gc_roots.push(acc);
    let res: Result<Val, Val> = (|| {
        while k < len {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                acc = vm.call_val_unblocked(cb, VAL_UNDEFINED, &[acc, v, val_num(k as f64), val_obj(oid)])?;
                vm.gc_roots[acc_slot] = acc;
            }
            k += 1;
        }
        Ok(acc)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_reduce_right(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    if len == 0 {
        if args.len() >= 2 {
            return Ok(args[1]);
        }
        return Err(vm.err_type("Reduce of empty array with no initial value"));
    }
    let mut k = len;
    let mut acc = if args.len() >= 2 {
        args[1]
    } else {
        let mut found = None;
        while k > 0 {
            k -= 1;
            if has_elem(vm, oid, k)? {
                found = Some(get_arr_elem(vm, oid, k)?);
                break;
            }
        }
        match found {
            Some(v) => v,
            None => return Err(vm.err_type("Reduce of empty array with no initial value")),
        }
    };
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(val_obj(oid));
    vm.gc_roots.push(cb);
    let acc_slot = vm.gc_roots.len();
    vm.gc_roots.push(acc);
    let res: Result<Val, Val> = (|| {
        while k > 0 {
            k -= 1;
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                acc = vm.call_val_unblocked(cb, VAL_UNDEFINED, &[acc, v, val_num(k as f64), val_obj(oid)])?;
                vm.gc_roots[acc_slot] = acc;
            }
        }
        Ok(acc)
    })();
    vm.gc_roots.truncate(root_mark);
    res
}

fn arr_proto_reverse(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let mid = len / 2;
    for lower in 0..mid {
        let upper = len - lower - 1;
        let l_has = has_elem(vm, oid, lower)?;
        let l_val = if l_has {
            get_arr_elem(vm, oid, lower)?
        } else {
            VAL_UNDEFINED
        };
        let u_has = has_elem(vm, oid, upper)?;
        let u_val = if u_has {
            get_arr_elem(vm, oid, upper)?
        } else {
            VAL_UNDEFINED
        };
        match (l_has, u_has) {
            (true, true) => {
                set_arr_elem(vm, oid, lower, u_val)?;
                set_arr_elem(vm, oid, upper, l_val)?;
            }
            (false, true) => {
                set_arr_elem(vm, oid, lower, u_val)?;
                del_arr_elem(vm, oid, upper)?;
            }
            (true, false) => {
                del_arr_elem(vm, oid, lower)?;
                set_arr_elem(vm, oid, upper, l_val)?;
            }
            (false, false) => {}
        }
    }
    Ok(val_obj(oid))
}

fn arr_proto_shift(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::Array { len } = vm.obj(oid).kind {
            if len > 0
                && vm.obj(oid).extensible
                && vm.obj(oid).props.is_empty()
                && vm.obj(oid).elements().len() == (len as usize)
                && !vm.obj(oid).elements()[0].is_empty()
            {
                let first = vm.obj_mut(oid).elements_mut().remove(0);
                if let ObjectKind::Array { len: l } = &mut vm.obj_mut(oid).kind {
                    *l -= 1;
                }
                return Ok(first);
            }
        }
    }
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    if len == 0 {
        set_arr_len(vm, oid, 0)?;
        return Ok(VAL_UNDEFINED);
    }
    let first = get_arr_elem(vm, oid, 0)?;
    for k in 1..len {
        if has_elem(vm, oid, k)? {
            let v = get_arr_elem(vm, oid, k)?;
            set_arr_elem(vm, oid, k - 1, v)?;
        } else {
            del_arr_elem(vm, oid, k - 1)?;
        }
    }
    del_arr_elem(vm, oid, len - 1)?;
    set_arr_len(vm, oid, len - 1)?;
    Ok(first)
}

fn arr_proto_unshift(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let arg_count = args.len();
    if arg_count > 0 {
        if len + arg_count > 9007199254740991 {
            return Err(vm.err_type("Array length exceeded"));
        }
        for k in (0..len).rev() {
            if has_elem(vm, oid, k)? {
                let v = get_arr_elem(vm, oid, k)?;
                set_arr_elem(vm, oid, k + arg_count, v)?;
            } else {
                del_arr_elem(vm, oid, k + arg_count)?;
            }
        }
        for (j, &v) in args.iter().enumerate() {
            set_arr_elem(vm, oid, j, v)?;
        }
    }
    let new_len = len + arg_count;
    set_arr_len(vm, oid, new_len)?;
    Ok(val_num(new_len as f64))
}

fn arr_proto_slice(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let k = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let end_arg = arg_at(args, 1);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    let count = fin.saturating_sub(k);
    let a = array_species_create(vm, oid, count)?;
    for (n, idx) in (k..fin).enumerate() {
        if has_elem(vm, oid, idx)? {
            let v = get_arr_elem(vm, oid, idx)?;
            create_data_prop_or_throw(vm, a, n, v)?;
        }
    }
    set_arr_len(vm, a, count)?;
    Ok(val_obj(a))
}

fn merge_sort_js(vm: &mut Vm, items: &mut [Val], comparefn: Val) -> Result<(), Val> {
    let n = items.len();
    if n <= 1 {
        return Ok(());
    }
    if comparefn.is_undef() {
        let mut keyed: Vec<(Arc<[u16]>, usize, Val)> = Vec::with_capacity(n);
        for (idx, &v) in items.iter().enumerate() {
            keyed.push((vm.to_utf16(v)?, idx, v));
        }
        keyed.sort_by(|a, b| a.0.as_ref().cmp(b.0.as_ref()).then_with(|| a.1.cmp(&b.1)));
        for (dst, (_, _, v)) in items.iter_mut().zip(keyed) {
            *dst = v;
        }
        return Ok(());
    }

    let mut buf = items.to_vec();
    let mut width = 1usize;
    while width < n {
        let mut start = 0usize;
        while start < n {
            let mid = (start + width).min(n);
            let end = (start + 2 * width).min(n);
            let mut l = start;
            let mut r = mid;
            let mut out = start;
            while l < mid && r < end {
                let cv = vm.call_val(comparefn, VAL_UNDEFINED, &[items[l], items[r]])?;
                let cn = vm.to_number(cv)?;
                let take_left = cn.is_nan() || cn <= 0.0;
                if take_left {
                    buf[out] = items[l];
                    l += 1;
                } else {
                    buf[out] = items[r];
                    r += 1;
                }
                out += 1;
            }
            while l < mid {
                buf[out] = items[l];
                l += 1;
                out += 1;
            }
            while r < end {
                buf[out] = items[r];
                r += 1;
                out += 1;
            }
            start += 2 * width;
        }
        items.copy_from_slice(&buf);
        width *= 2;
    }
    Ok(())
}

fn arr_proto_sort(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let comparefn = arg_at(args, 0);
    if !comparefn.is_undef() && !vm.is_callable(comparefn) {
        return Err(vm.err_type(
            "The comparison function must be either a function or undefined",
        ));
    }
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    if len <= 1 {
        return Ok(val_obj(oid));
    }
    let mut defined = Vec::new();
    let mut undef_count = 0usize;
    for k in 0..len {
        if has_elem(vm, oid, k)? {
            let v = get_arr_elem(vm, oid, k)?;
            if v.is_undef() {
                undef_count += 1;
            } else {
                defined.push(v);
            }
        }
    }
    merge_sort_js(vm, &mut defined, comparefn)?;
    let def_len = defined.len();
    for (i, v) in defined.into_iter().enumerate() {
        set_arr_elem(vm, oid, i, v)?;
    }
    for i in def_len..(def_len + undef_count) {
        set_arr_elem(vm, oid, i, VAL_UNDEFINED)?;
    }
    for i in (def_len + undef_count)..len {
        del_arr_elem(vm, oid, i)?;
    }
    Ok(val_obj(oid))
}

fn arr_proto_splice(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let actual_start = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let (insert_count, actual_delete_count) = if args.is_empty() {
        (0usize, 0usize)
    } else if args.len() == 1 {
        (0usize, len - actual_start)
    } else {
        let dc = to_integer_or_infinity(vm, args[1])?
            .max(0.0)
            .min((len - actual_start) as f64) as usize;
        (args.len() - 2, dc)
    };
    if len + insert_count - actual_delete_count > 9007199254740991 {
        return Err(vm.err_type("Array length exceeded"));
    }
    let a = array_species_create(vm, oid, actual_delete_count)?;
    for k in 0..actual_delete_count {
        let from = actual_start + k;
        if has_elem(vm, oid, from)? {
            let v = get_arr_elem(vm, oid, from)?;
            create_data_prop_or_throw(vm, a, k, v)?;
        }
    }
    set_arr_len(vm, a, actual_delete_count)?;

    if insert_count < actual_delete_count {
        for k in actual_start..(len - actual_delete_count) {
            let from = k + actual_delete_count;
            let to = k + insert_count;
            if has_elem(vm, oid, from)? {
                let v = get_arr_elem(vm, oid, from)?;
                set_arr_elem(vm, oid, to, v)?;
            } else {
                del_arr_elem(vm, oid, to)?;
            }
        }
        let new_len = len - actual_delete_count + insert_count;
        for k in (new_len..len).rev() {
            del_arr_elem(vm, oid, k)?;
        }
    } else if insert_count > actual_delete_count {
        for k in (actual_start..(len - actual_delete_count)).rev() {
            let from = k + actual_delete_count;
            let to = k + insert_count;
            if has_elem(vm, oid, from)? {
                let v = get_arr_elem(vm, oid, from)?;
                set_arr_elem(vm, oid, to, v)?;
            } else {
                del_arr_elem(vm, oid, to)?;
            }
        }
    }
    if insert_count > 0 {
        for (j, &item) in args[2..].iter().enumerate() {
            set_arr_elem(vm, oid, actual_start + j, item)?;
        }
    }
    set_arr_len(vm, oid, len - actual_delete_count + insert_count)?;
    Ok(val_obj(a))
}

fn arr_proto_to_reversed(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let mut out = Vec::with_capacity(len.min(65536));
    for k in (0..len).rev() {
        out.push(get_arr_elem(vm, oid, k)?);
    }
    Ok(val_obj(vm.new_array(out)))
}

fn arr_proto_to_sorted(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let comparefn = arg_at(args, 0);
    if !comparefn.is_undef() && !vm.is_callable(comparefn) {
        return Err(vm.err_type(
            "The comparison function must be either a function or undefined",
        ));
    }
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let mut defined = Vec::with_capacity(len.min(65536));
    let mut undef_count = 0usize;
    for k in 0..len {
        let v = get_arr_elem(vm, oid, k)?;
        if v.is_undef() {
            undef_count += 1;
        } else {
            defined.push(v);
        }
    }
    merge_sort_js(vm, &mut defined, comparefn)?;
    defined.resize(defined.len() + undef_count, VAL_UNDEFINED);
    Ok(val_obj(vm.new_array(defined)))
}

fn arr_proto_to_spliced(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let actual_start = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let (insert_count, actual_skip_count) = if args.is_empty() {
        (0usize, 0usize)
    } else if args.len() == 1 {
        (0usize, len - actual_start)
    } else {
        let sc = to_integer_or_infinity(vm, args[1])?
            .max(0.0)
            .min((len - actual_start) as f64) as usize;
        (args.len() - 2, sc)
    };
    let new_len = len - actual_skip_count + insert_count;
    if new_len > 9007199254740991 {
        return Err(vm.err_type("Array length exceeded"));
    }
    let mut out = Vec::with_capacity(new_len.min(65536));
    for k in 0..actual_start {
        out.push(get_arr_elem(vm, oid, k)?);
    }
    if insert_count > 0 {
        out.extend_from_slice(&args[2..]);
    }
    for k in (actual_start + actual_skip_count)..len {
        out.push(get_arr_elem(vm, oid, k)?);
    }
    Ok(val_obj(vm.new_array(out)))
}

fn arr_proto_with(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let (oid, len) = to_obj_and_len(vm, this_val)?;
    let rel = to_integer_or_infinity(vm, arg_at(args, 0))?;
    let actual_idx = if rel >= 0.0 { rel } else { (len as f64) + rel };
    if actual_idx < 0.0 || actual_idx >= (len as f64) {
        return Err(vm.err_range("Invalid index in Array.prototype.with"));
    }
    let actual = actual_idx as usize;
    let value = arg_at(args, 1);
    let mut out = Vec::with_capacity(len.min(65536));
    for k in 0..len {
        if k == actual {
            out.push(value);
        } else {
            out.push(get_arr_elem(vm, oid, k)?);
        }
    }
    Ok(val_obj(vm.new_array(out)))
}

fn init_string(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let iterator_proto = vm.intrinsics.iterator_proto;

    let string_iter_proto = vm.alloc_obj(JsObject::new(Some(iterator_proto), ObjectKind::Ordinary));
    vm.intrinsics.string_iter_proto = string_iter_proto;
    def_method(vm, string_iter_proto, "next", 0, string_iter_next);
    let si_tag = vm.alloc_str_utf8("String Iterator");
    def_sym_prop(
        vm,
        string_iter_proto,
        SYM_TO_STRING_TAG,
        si_tag,
        PROP_CONFIGURABLE,
    );

    let empty_arc: Arc<[u16]> = Arc::from(&[][..]);
    let mut sp_obj = JsObject::new(Some(object_proto), ObjectKind::StringBox(Box::new(empty_arc)));
    sp_obj.upsert_own_prop(
        PropKey::Atom(ATOM_LENGTH),
        PropSlot::Data(val_num(0.0)),
        0,
    );
    let string_proto = vm.alloc_obj(sp_obj);
    vm.intrinsics.string_proto = string_proto;

    let string_ctor = vm.new_native_fn("String", 1, string_ctor_fn, true);
    vm.intrinsics.string_ctor = string_ctor;
    link_ctor_proto(vm, string_ctor, string_proto);

    def_method(vm, string_ctor, "fromCharCode", 1, str_from_char_code);
    def_method(vm, string_ctor, "fromCodePoint", 1, str_from_code_point);
    def_method(vm, string_ctor, "raw", 1, str_raw);

    def_method(vm, string_proto, "at", 1, str_proto_at);
    def_method(vm, string_proto, "charAt", 1, str_proto_char_at);
    def_method(vm, string_proto, "charCodeAt", 1, str_proto_char_code_at);
    def_method(vm, string_proto, "codePointAt", 1, str_proto_code_point_at);
    def_method(vm, string_proto, "concat", 1, str_proto_concat);
    def_method(vm, string_proto, "endsWith", 1, str_proto_ends_with);
    def_method(vm, string_proto, "includes", 1, str_proto_includes);
    def_method(vm, string_proto, "indexOf", 1, str_proto_index_of);
    def_method(vm, string_proto, "isWellFormed", 0, str_proto_is_well_formed);
    def_method(vm, string_proto, "lastIndexOf", 1, str_proto_last_index_of);
    def_method(vm, string_proto, "localeCompare", 1, str_proto_locale_compare);
    def_method(vm, string_proto, "match", 1, str_proto_match);
    def_method(vm, string_proto, "matchAll", 1, str_proto_match_all);
    def_method(vm, string_proto, "normalize", 0, str_proto_normalize);
    def_method(vm, string_proto, "padEnd", 1, str_proto_pad_end);
    def_method(vm, string_proto, "padStart", 1, str_proto_pad_start);
    def_method(vm, string_proto, "repeat", 1, str_proto_repeat);
    def_method(vm, string_proto, "replace", 2, str_proto_replace);
    def_method(vm, string_proto, "replaceAll", 2, str_proto_replace_all);
    def_method(vm, string_proto, "search", 1, str_proto_search);
    def_method(vm, string_proto, "slice", 2, str_proto_slice);
    def_method(vm, string_proto, "split", 2, str_proto_split);
    def_method(vm, string_proto, "startsWith", 1, str_proto_starts_with);
    def_method(vm, string_proto, "substr", 2, str_proto_substr);
    def_method(vm, string_proto, "substring", 2, str_proto_substring);
    def_method(
        vm,
        string_proto,
        "toLocaleLowerCase",
        0,
        str_proto_to_lower_case,
    );
    def_method(
        vm,
        string_proto,
        "toLocaleUpperCase",
        0,
        str_proto_to_upper_case,
    );
    def_method(vm, string_proto, "toLowerCase", 0, str_proto_to_lower_case);
    def_method(vm, string_proto, "toString", 0, str_proto_value_of);
    def_method(vm, string_proto, "toUpperCase", 0, str_proto_to_upper_case);
    def_method(vm, string_proto, "toWellFormed", 0, str_proto_to_well_formed);
    def_method(vm, string_proto, "trim", 0, str_proto_trim);
    let trim_end_fn = def_method(vm, string_proto, "trimEnd", 0, str_proto_trim_end);
    let trim_right_atom = vm.atoms.intern_str("trimRight");
    vm.obj_mut(string_proto).upsert_own_prop(
        PropKey::Atom(trim_right_atom),
        PropSlot::Data(val_obj(trim_end_fn)),
        PROP_METHOD,
    );
    let trim_start_fn = def_method(vm, string_proto, "trimStart", 0, str_proto_trim_start);
    let trim_left_atom = vm.atoms.intern_str("trimLeft");
    vm.obj_mut(string_proto).upsert_own_prop(
        PropKey::Atom(trim_left_atom),
        PropSlot::Data(val_obj(trim_start_fn)),
        PROP_METHOD,
    );
    def_method(vm, string_proto, "valueOf", 0, str_proto_value_of);
    def_sym_method(
        vm,
        string_proto,
        SYM_ITERATOR,
        "[Symbol.iterator]",
        0,
        str_proto_iterator,
    );

    def_prop(vm, vm.global, "String", val_obj(string_ctor), PROP_METHOD);
}

fn format_symbol_utf16(vm: &Vm, sym_id: SymId) -> Vec<u16> {
    let prefix = [b'S' as u16, b'y' as u16, b'm' as u16, b'b' as u16, b'o' as u16, b'l' as u16, b'(' as u16];
    let desc = vm
        .symbols
        .get(sym_id as usize)
        .and_then(|d| d.desc.as_deref())
        .unwrap_or(&[]);
    let mut out = Vec::with_capacity(prefix.len() + desc.len() + 1);
    out.extend_from_slice(&prefix);
    out.extend_from_slice(desc);
    out.push(b')' as u16);
    out
}

fn string_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        if args.is_empty() {
            return Ok(val_str(0));
        }
        if let Some(sym) = args[0].as_sym() {
            let u = format_symbol_utf16(vm, sym);
            return Ok(vm.alloc_str_utf16(&u));
        }
        return vm.to_string_val(args[0]);
    }
    let arc: Arc<[u16]> = if args.is_empty() {
        Arc::from(&[][..])
    } else {
        vm.to_utf16(args[0])?
    };
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.string_ctor,
        vm.intrinsics.string_proto,
    )?;
    let len = arc.len();
    let mut o = JsObject::new(Some(proto), ObjectKind::StringBox(Box::new(arc)));
    o.upsert_own_prop(
        PropKey::Atom(ATOM_LENGTH),
        PropSlot::Data(val_num(len as f64)),
        0,
    );
    Ok(val_obj(vm.alloc_obj(o)))
}

fn string_iter_next(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("String Iterator.prototype.next called on non-object"));
    };
    let (data, pos) = match &vm.obj(oid).kind {
        ObjectKind::StringIter(si) => (si.data.clone(), si.pos),
        _ => {
            return Err(vm.err_type(
                "String Iterator.prototype.next requires a String Iterator",
            ));
        }
    };
    if pos >= data.len() {
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    let c1 = data[pos];
    let (step, val) = if (0xD800..=0xDBFF).contains(&c1)
        && pos + 1 < data.len()
        && (0xDC00..=0xDFFF).contains(&data[pos + 1])
    {
        (2, vm.alloc_str_utf16(&[c1, data[pos + 1]]))
    } else {
        (1, vm.alloc_str_utf16(&[c1]))
    };
    if let ObjectKind::StringIter(si) = &mut vm.obj_mut(oid).kind {
        si.pos = pos + step;
    }
    Ok(make_iter_result(vm, val, false))
}

fn str_from_char_code(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let mut units = Vec::with_capacity(args.len());
    for &a in args {
        units.push(vm.to_uint32(a)? as u16);
    }
    Ok(vm.alloc_str_utf16(&units))
}

fn str_from_code_point(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let mut units = Vec::with_capacity(args.len());
    for &a in args {
        let n = vm.to_number(a)?;
        if !n.is_finite() || n.fract() != 0.0 || n < 0.0 || n > (0x10FFFF as f64) {
            return Err(vm.err_range(&format!("Invalid code point {n}")));
        }
        let cp = n as u32;
        if cp <= 0xFFFF {
            units.push(cp as u16);
        } else {
            let v = cp - 0x10000;
            units.push(0xD800 + ((v >> 10) as u16));
            units.push(0xDC00 + ((v & 0x3FF) as u16));
        }
    }
    Ok(vm.alloc_str_utf16(&units))
}

fn str_raw(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let cooked = vm.to_object(arg_at(args, 0))?;
    let raw_val = vm.get_prop_atom(val_obj(cooked), ATOM_RAW)?;
    let raw = vm.to_object(raw_val)?;
    let len_v = vm.get_prop_atom(val_obj(raw), ATOM_LENGTH)?;
    let literal_segments = vm.to_length(len_v)?;
    if literal_segments == 0 {
        return Ok(val_str(0));
    }
    let mut out = Vec::new();
    for idx in 0..literal_segments {
        let seg = vm.get_index_with_receiver(val_obj(raw), idx as u32, val_obj(raw))?;
        out.extend_from_slice(&vm.to_utf16(seg)?);
        if idx + 1 == literal_segments {
            break;
        }
        if let Some(&sub) = args.get(idx + 1) {
            out.extend_from_slice(&vm.to_utf16(sub)?);
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

#[inline]
fn this_string_utf16(vm: &mut Vm, this_val: Val) -> Result<Arc<[u16]>, Val> {
    require_object_coercible(vm, this_val)?;
    vm.to_utf16(this_val)
}

fn is_regexp(vm: &mut Vm, v: Val) -> Result<bool, Val> {
    let Some(oid) = v.as_obj() else {
        return Ok(false);
    };
    let matcher = vm.get_prop_key(v, PropKey::Sym(SYM_MATCH))?;
    if !matcher.is_undef() {
        return Ok(vm.to_boolean(matcher));
    }
    Ok(matches!(vm.obj(oid).kind, ObjectKind::RegExp(_)))
}

fn utf16_find(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from.min(haystack.len()));
    }
    if from + needle.len() > haystack.len() {
        return None;
    }
    let limit = haystack.len() - needle.len();
    let first = needle[0];
    let mut i = from;
    while i <= limit {
        if haystack[i] == first && &haystack[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn str_proto_value_of(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if this_val.is_str() {
        return Ok(this_val);
    }
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::StringBox(arc) = &vm.obj(oid).kind {
            return Ok(vm.alloc_str_arc((**arc).clone()));
        }
    }
    Err(vm.err_type("String.prototype.valueOf requires that 'this' be a String"))
}

fn str_proto_iterator(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let data = this_string_utf16(vm, this_val)?;
    let iter = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.string_iter_proto),
        ObjectKind::StringIter(Box::new(StringIterData { data, pos: 0 })),
    ));
    Ok(val_obj(iter))
}

fn str_proto_at(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let len = s.len() as f64;
    let rel = to_integer_or_infinity(vm, arg_at(args, 0))?;
    let k = if rel >= 0.0 { rel } else { len + rel };
    if k < 0.0 || k >= len {
        return Ok(VAL_UNDEFINED);
    }
    Ok(vm.alloc_str_utf16(&[s[k as usize]]))
}

fn str_proto_char_at(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let pos = to_integer_or_infinity(vm, arg_at(args, 0))?;
    if pos < 0.0 || pos >= (s.len() as f64) {
        return Ok(val_str(0));
    }
    Ok(vm.alloc_str_utf16(&[s[pos as usize]]))
}

fn str_proto_char_code_at(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let pos = to_integer_or_infinity(vm, arg_at(args, 0))?;
    if pos < 0.0 || pos >= (s.len() as f64) {
        return Ok(val_num(f64::NAN));
    }
    Ok(val_num(s[pos as usize] as f64))
}

fn str_proto_code_point_at(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let pos = to_integer_or_infinity(vm, arg_at(args, 0))?;
    if pos < 0.0 || pos >= (s.len() as f64) {
        return Ok(VAL_UNDEFINED);
    }
    let i = pos as usize;
    let c1 = s[i] as u32;
    if (0xD800..=0xDBFF).contains(&c1) && i + 1 < s.len() {
        let c2 = s[i + 1] as u32;
        if (0xDC00..=0xDFFF).contains(&c2) {
            let cp = ((c1 - 0xD800) << 10) + (c2 - 0xDC00) + 0x10000;
            return Ok(val_num(cp as f64));
        }
    }
    Ok(val_num(c1 as f64))
}

fn str_proto_concat(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let mut out = s.to_vec();
    for &a in args {
        out.extend_from_slice(&vm.to_utf16(a)?);
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn str_proto_ends_with(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let search_val = arg_at(args, 0);
    if is_regexp(vm, search_val)? {
        return Err(vm.err_type(
            "First argument to String.prototype.endsWith must not be a regular expression",
        ));
    }
    let search = vm.to_utf16(search_val)?;
    let end_arg = arg_at(args, 1);
    let end = if end_arg.is_undef() {
        s.len()
    } else {
        to_integer_or_infinity(vm, end_arg)?.clamp(0.0, s.len() as f64) as usize
    };
    if search.len() > end {
        return Ok(VAL_FALSE);
    }
    let start = end - search.len();
    Ok(val_bool(&s[start..end] == search.as_ref()))
}

fn str_proto_starts_with(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let search_val = arg_at(args, 0);
    if is_regexp(vm, search_val)? {
        return Err(vm.err_type(
            "First argument to String.prototype.startsWith must not be a regular expression",
        ));
    }
    let search = vm.to_utf16(search_val)?;
    let pos_arg = arg_at(args, 1);
    let start = if pos_arg.is_undef() {
        0
    } else {
        to_integer_or_infinity(vm, pos_arg)?.clamp(0.0, s.len() as f64) as usize
    };
    if start + search.len() > s.len() {
        return Ok(VAL_FALSE);
    }
    Ok(val_bool(&s[start..start + search.len()] == search.as_ref()))
}

fn str_proto_includes(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let search_val = arg_at(args, 0);
    if is_regexp(vm, search_val)? {
        return Err(vm.err_type(
            "First argument to String.prototype.includes must not be a regular expression",
        ));
    }
    let search = vm.to_utf16(search_val)?;
    let pos_arg = arg_at(args, 1);
    let pos = if pos_arg.is_undef() {
        0
    } else {
        to_integer_or_infinity(vm, pos_arg)?.clamp(0.0, s.len() as f64) as usize
    };
    Ok(val_bool(utf16_find(&s, &search, pos).is_some()))
}

fn str_proto_index_of(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let search = vm.to_utf16(arg_at(args, 0))?;
    let pos_arg = arg_at(args, 1);
    let pos = if pos_arg.is_undef() {
        0
    } else {
        to_integer_or_infinity(vm, pos_arg)?.clamp(0.0, s.len() as f64) as usize
    };
    match utf16_find(&s, &search, pos) {
        Some(i) => Ok(val_num(i as f64)),
        None => Ok(val_num(-1.0)),
    }
}

fn str_proto_last_index_of(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let search = vm.to_utf16(arg_at(args, 0))?;
    let num_pos = vm.to_number(arg_at(args, 1))?;
    let pos = if num_pos.is_nan() {
        s.len()
    } else {
        num_pos.trunc().clamp(0.0, s.len() as f64) as usize
    };
    if search.is_empty() {
        return Ok(val_num(pos as f64));
    }
    if search.len() > s.len() {
        return Ok(val_num(-1.0));
    }
    let max_start = pos.min(s.len() - search.len());
    for i in (0..=max_start).rev() {
        if &s[i..i + search.len()] == search.as_ref() {
            return Ok(val_num(i as f64));
        }
    }
    Ok(val_num(-1.0))
}

fn str_proto_is_well_formed(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let ok = char::decode_utf16(s.iter().copied()).all(|r| r.is_ok());
    Ok(val_bool(ok))
}

fn str_proto_to_well_formed(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    if char::decode_utf16(s.iter().copied()).all(|r| r.is_ok()) {
        return Ok(vm.alloc_str_arc(s));
    }
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u16; 2];
    for item in char::decode_utf16(s.iter().copied()) {
        match item {
            Ok(ch) => out.extend_from_slice(ch.encode_utf16(&mut buf)),
            Err(_) => out.push(0xFFFD),
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn str_proto_locale_compare(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let t = vm.to_utf16(arg_at(args, 0))?;
    let n = match s.as_ref().cmp(t.as_ref()) {
        Ordering::Less => -1.0,
        Ordering::Equal => 0.0,
        Ordering::Greater => 1.0,
    };
    Ok(val_num(n))
}

fn str_proto_match(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let regexp = arg_at(args, 0);
    if !regexp.is_nullish() {
        let matcher = vm.get_prop_key(regexp, PropKey::Sym(SYM_MATCH))?;
        if !matcher.is_nullish() {
            return vm.call_val(matcher, regexp, &[this_val]);
        }
    }
    let s = vm.to_string_val(this_val)?;
    let rx_ctor = val_obj(vm.intrinsics.regexp_ctor);
    let rx = if regexp.is_undef() {
        vm.construct_val(rx_ctor, &[], rx_ctor)?
    } else {
        vm.construct_val(rx_ctor, &[regexp], rx_ctor)?
    };
    let m = vm.get_prop_key(rx, PropKey::Sym(SYM_MATCH))?;
    vm.call_val(m, rx, &[s])
}

fn str_proto_match_all(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let regexp = arg_at(args, 0);
    if !regexp.is_nullish() {
        if is_regexp(vm, regexp)? {
            let flags = vm.get_prop_atom(regexp, ATOM_FLAGS)?;
            require_object_coercible(vm, flags)?;
            let fs = vm.to_rust_string(flags)?;
            if !fs.contains('g') {
                return Err(vm.err_type(
                    "String.prototype.matchAll called with a non-global RegExp argument",
                ));
            }
        }
        let matcher = vm.get_prop_key(regexp, PropKey::Sym(SYM_MATCH_ALL))?;
        if !matcher.is_nullish() {
            return vm.call_val(matcher, regexp, &[this_val]);
        }
    }
    let s = vm.to_string_val(this_val)?;
    let g = vm.alloc_str_utf8("g");
    let rx_ctor = val_obj(vm.intrinsics.regexp_ctor);
    let rx = vm.construct_val(rx_ctor, &[regexp, g], rx_ctor)?;
    let m = vm.get_prop_key(rx, PropKey::Sym(SYM_MATCH_ALL))?;
    vm.call_val(m, rx, &[s])
}

fn str_proto_search(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let regexp = arg_at(args, 0);
    if !regexp.is_nullish() {
        let searcher = vm.get_prop_key(regexp, PropKey::Sym(SYM_SEARCH))?;
        if !searcher.is_nullish() {
            return vm.call_val(searcher, regexp, &[this_val]);
        }
    }
    let s = vm.to_string_val(this_val)?;
    let rx_ctor = val_obj(vm.intrinsics.regexp_ctor);
    let rx = if regexp.is_undef() {
        vm.construct_val(rx_ctor, &[], rx_ctor)?
    } else {
        vm.construct_val(rx_ctor, &[regexp], rx_ctor)?
    };
    let m = vm.get_prop_key(rx, PropKey::Sym(SYM_SEARCH))?;
    vm.call_val(m, rx, &[s])
}

fn str_proto_normalize(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let form_arg = arg_at(args, 0);
    if !form_arg.is_undef() {
        let f = vm.to_rust_string(form_arg)?;
        if !matches!(f.as_str(), "NFC" | "NFD" | "NFKC" | "NFKD") {
            return Err(vm.err_range(
                "The normalization form should be one of NFC, NFD, NFKC, NFKD.",
            ));
        }
    }
    Ok(vm.alloc_str_arc(s))
}

fn str_pad_impl(vm: &mut Vm, this_val: Val, args: &[Val], is_start: bool) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let max_len = vm.to_length(arg_at(args, 0))?;
    if max_len <= s.len() {
        return Ok(vm.alloc_str_arc(s));
    }
    let fill_arg = arg_at(args, 1);
    let filler: Arc<[u16]> = if fill_arg.is_undef() {
        Arc::from(&[b' ' as u16][..])
    } else {
        vm.to_utf16(fill_arg)?
    };
    if filler.is_empty() {
        return Ok(vm.alloc_str_arc(s));
    }
    if max_len > (1 << 28) {
        return Err(vm.err_range("Invalid string length"));
    }
    let fill_len = max_len - s.len();
    let mut out = Vec::with_capacity(max_len);
    if !is_start {
        out.extend_from_slice(&s);
    }
    let mut rem = fill_len;
    while rem > 0 {
        let take = rem.min(filler.len());
        out.extend_from_slice(&filler[..take]);
        rem -= take;
    }
    if is_start {
        out.extend_from_slice(&s);
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn str_proto_pad_start(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    str_pad_impl(vm, this_val, args, true)
}

fn str_proto_pad_end(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    str_pad_impl(vm, this_val, args, false)
}

fn str_proto_repeat(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let n = to_integer_or_infinity(vm, arg_at(args, 0))?;
    if n < 0.0 || n.is_infinite() {
        return Err(vm.err_range("Invalid count value"));
    }
    let count = n as usize;
    if count == 0 || s.is_empty() {
        return Ok(val_str(0));
    }
    if s.len().saturating_mul(count) > (1 << 28) {
        return Err(vm.err_range("Invalid string length"));
    }
    let mut out = Vec::with_capacity(s.len() * count);
    for _ in 0..count {
        out.extend_from_slice(&s);
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn apply_string_substitution(
    matched: &[u16],
    str_u16: &[u16],
    pos: usize,
    rep: &[u16],
    out: &mut Vec<u16>,
) {
    let tail_pos = pos + matched.len();
    let mut i = 0;
    while i < rep.len() {
        if rep[i] == (b'$' as u16) && i + 1 < rep.len() {
            match rep[i + 1] {
                c if c == (b'$' as u16) => {
                    out.push(b'$' as u16);
                    i += 2;
                    continue;
                }
                c if c == (b'&' as u16) => {
                    out.extend_from_slice(matched);
                    i += 2;
                    continue;
                }
                c if c == (b'`' as u16) => {
                    out.extend_from_slice(&str_u16[..pos]);
                    i += 2;
                    continue;
                }
                c if c == (b'\'' as u16) => {
                    out.extend_from_slice(&str_u16[tail_pos..]);
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        out.push(rep[i]);
        i += 1;
    }
}

fn str_proto_replace(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let search_val = arg_at(args, 0);
    let replace_val = arg_at(args, 1);
    if !search_val.is_nullish() {
        let replacer = vm.get_prop_key(search_val, PropKey::Sym(SYM_REPLACE))?;
        if !replacer.is_nullish() {
            return vm.call_val(replacer, search_val, &[this_val, replace_val]);
        }
    }
    let s_val = vm.to_string_val(this_val)?;
    let s_arc = vm.to_utf16(s_val)?;
    let search_arc = vm.to_utf16(search_val)?;
    let functional = vm.is_callable(replace_val);
    let rep_arc = if !functional {
        Some(vm.to_utf16(replace_val)?)
    } else {
        None
    };

    let Some(pos) = utf16_find(&s_arc, &search_arc, 0) else {
        return Ok(s_val);
    };

    let mut out = Vec::with_capacity(s_arc.len());
    out.extend_from_slice(&s_arc[..pos]);
    let matched = &s_arc[pos..pos + search_arc.len()];
    if functional {
        let m_val = vm.alloc_str_utf16(matched);
        let r = vm.call_val(
            replace_val,
            VAL_UNDEFINED,
            &[m_val, val_num(pos as f64), s_val],
        )?;
        out.extend_from_slice(&vm.to_utf16(r)?);
    } else {
        apply_string_substitution(matched, &s_arc, pos, rep_arc.as_ref().unwrap(), &mut out);
    }
    out.extend_from_slice(&s_arc[pos + search_arc.len()..]);
    Ok(vm.alloc_str_utf16(&out))
}

fn str_proto_replace_all(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let search_val = arg_at(args, 0);
    let replace_val = arg_at(args, 1);
    if !search_val.is_nullish() {
        if is_regexp(vm, search_val)? {
            let flags = vm.get_prop_atom(search_val, ATOM_FLAGS)?;
            require_object_coercible(vm, flags)?;
            let fs = vm.to_rust_string(flags)?;
            if !fs.contains('g') {
                return Err(vm.err_type(
                    "String.prototype.replaceAll called with a non-global RegExp argument",
                ));
            }
        }
        let replacer = vm.get_prop_key(search_val, PropKey::Sym(SYM_REPLACE))?;
        if !replacer.is_nullish() {
            return vm.call_val(replacer, search_val, &[this_val, replace_val]);
        }
    }
    let s_val = vm.to_string_val(this_val)?;
    let s_arc = vm.to_utf16(s_val)?;
    let search_arc = vm.to_utf16(search_val)?;
    let functional = vm.is_callable(replace_val);
    let rep_arc = if !functional {
        Some(vm.to_utf16(replace_val)?)
    } else {
        None
    };

    let mut positions = Vec::new();
    if search_arc.is_empty() {
        for i in 0..=s_arc.len() {
            positions.push(i);
        }
    } else {
        let mut cur = 0;
        while let Some(p) = utf16_find(&s_arc, &search_arc, cur) {
            positions.push(p);
            cur = p + search_arc.len();
        }
    }
    if positions.is_empty() {
        return Ok(s_val);
    }

    let mut out = Vec::with_capacity(s_arc.len());
    let mut end_of_last = 0;
    for pos in positions {
        out.extend_from_slice(&s_arc[end_of_last..pos]);
        let matched = &s_arc[pos..pos + search_arc.len()];
        if functional {
            let m_val = vm.alloc_str_utf16(matched);
            let r = vm.call_val(
                replace_val,
                VAL_UNDEFINED,
                &[m_val, val_num(pos as f64), s_val],
            )?;
            out.extend_from_slice(&vm.to_utf16(r)?);
        } else {
            apply_string_substitution(matched, &s_arc, pos, rep_arc.as_ref().unwrap(), &mut out);
        }
        end_of_last = pos + search_arc.len();
    }
    out.extend_from_slice(&s_arc[end_of_last..]);
    Ok(vm.alloc_str_utf16(&out))
}

fn str_proto_slice(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let len = s.len();
    let from = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let end_arg = arg_at(args, 1);
    let to = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    if from >= to {
        Ok(val_str(0))
    } else {
        Ok(vm.alloc_str_utf16(&s[from..to]))
    }
}

fn str_proto_split(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    require_object_coercible(vm, this_val)?;
    let separator = arg_at(args, 0);
    let limit_arg = arg_at(args, 1);
    if !separator.is_nullish() {
        let splitter = vm.get_prop_key(separator, PropKey::Sym(SYM_SPLIT))?;
        if !splitter.is_nullish() {
            return vm.call_val(splitter, separator, &[this_val, limit_arg]);
        }
    }
    let s_val = vm.to_string_val(this_val)?;
    let lim = if limit_arg.is_undef() {
        u32::MAX as usize
    } else {
        vm.to_uint32(limit_arg)? as usize
    };
    let sep_arc = if separator.is_undef() {
        None
    } else {
        Some(vm.to_utf16(separator)?)
    };
    if lim == 0 {
        return Ok(val_obj(vm.new_array(Vec::new())));
    }
    let Some(sep) = sep_arc else {
        return Ok(val_obj(vm.new_array(vec![s_val])));
    };
    let s = vm.to_utf16(s_val)?;
    if sep.is_empty() {
        let count = s.len().min(lim);
        let mut out = Vec::with_capacity(count);
        for &u in &s[..count] {
            out.push(vm.alloc_str_utf16(&[u]));
        }
        return Ok(val_obj(vm.new_array(out)));
    }
    if s.is_empty() {
        return Ok(val_obj(vm.new_array(vec![val_str(0)])));
    }
    let mut out = Vec::new();
    let mut p = 0usize;
    let mut q = 0usize;
    while q <= s.len() {
        if let Some(e) = utf16_find(&s, &sep, q) {
            if e == p && sep.is_empty() {
                q += 1;
                continue;
            }
            out.push(vm.alloc_str_utf16(&s[p..e]));
            if out.len() == lim {
                return Ok(val_obj(vm.new_array(out)));
            }
            p = e + sep.len();
            q = p;
        } else {
            break;
        }
    }
    out.push(vm.alloc_str_utf16(&s[p..]));
    Ok(val_obj(vm.new_array(out)))
}

fn str_proto_substr(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if let Some(sid) = this_val.as_str() {
        if let (Some(sn), Some(ln)) = (
            args.first().and_then(|v| v.as_num()),
            args.get(1).and_then(|v| v.as_num()),
        ) {
            if sn >= 0.0 && ln >= 0.0 && sn.is_finite() && ln.is_finite() {
                let s = vm.get_str(sid);
                let from = (sn as usize).min(s.len());
                let count = (ln as usize).min(s.len() - from);
                if count == 0 {
                    return Ok(val_str(0));
                }
                let sub: Arc<[u16]> = Arc::from(&s[from..from + count]);
                return Ok(vm.alloc_str_arc(sub));
            }
        }
    }
    let s = this_string_utf16(vm, this_val)?;
    let size = s.len();
    let int_start = to_integer_or_infinity(vm, arg_at(args, 0))?;
    if int_start == f64::INFINITY {
        return Ok(val_str(0));
    }
    let from = if int_start < 0.0 {
        ((size as f64) + int_start).max(0.0) as usize
    } else {
        (int_start as usize).min(size)
    };
    let len_arg = arg_at(args, 1);
    let result_len = if len_arg.is_undef() {
        size - from
    } else {
        to_integer_or_infinity(vm, len_arg)?.clamp(0.0, (size - from) as f64) as usize
    };
    if result_len == 0 {
        Ok(val_str(0))
    } else {
        Ok(vm.alloc_str_utf16(&s[from..from + result_len]))
    }
}

fn str_proto_substring(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let len = s.len();
    let int_start = to_integer_or_infinity(vm, arg_at(args, 0))?.clamp(0.0, len as f64) as usize;
    let end_arg = arg_at(args, 1);
    let int_end = if end_arg.is_undef() {
        len
    } else {
        to_integer_or_infinity(vm, end_arg)?.clamp(0.0, len as f64) as usize
    };
    let (from, to) = if int_start <= int_end {
        (int_start, int_end)
    } else {
        (int_end, int_start)
    };
    Ok(vm.alloc_str_utf16(&s[from..to]))
}

fn str_proto_to_lower_case(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    if s.iter().all(|&u| u < 128) {
        if !s.iter().any(|&u| (b'A' as u16..=b'Z' as u16).contains(&u)) {
            return Ok(vm.alloc_str_arc(s));
        }
        let out: Vec<u16> = s
            .iter()
            .map(|&u| (u as u8).to_ascii_lowercase() as u16)
            .collect();
        return Ok(vm.alloc_str_utf16(&out));
    }
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u16; 2];
    for item in char::decode_utf16(s.iter().copied()) {
        match item {
            Ok(ch) => {
                for lc in ch.to_lowercase() {
                    out.extend_from_slice(lc.encode_utf16(&mut buf));
                }
            }
            Err(e) => out.push(e.unpaired_surrogate()),
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn str_proto_to_upper_case(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    if s.iter().all(|&u| u < 128) {
        if !s.iter().any(|&u| (b'a' as u16..=b'z' as u16).contains(&u)) {
            return Ok(vm.alloc_str_arc(s));
        }
        let out: Vec<u16> = s
            .iter()
            .map(|&u| (u as u8).to_ascii_uppercase() as u16)
            .collect();
        return Ok(vm.alloc_str_utf16(&out));
    }
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u16; 2];
    for item in char::decode_utf16(s.iter().copied()) {
        match item {
            Ok(ch) => {
                for uc in ch.to_uppercase() {
                    out.extend_from_slice(uc.encode_utf16(&mut buf));
                }
            }
            Err(e) => out.push(e.unpaired_surrogate()),
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

#[inline]
fn is_js_whitespace_u16(u: u16) -> bool {
    matches!(
        u,
        0x0009
            | 0x000A
            | 0x000B
            | 0x000C
            | 0x000D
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

fn str_proto_trim(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let start = s
        .iter()
        .position(|&u| !is_js_whitespace_u16(u))
        .unwrap_or(s.len());
    if start == s.len() {
        return Ok(val_str(0));
    }
    let end = s
        .iter()
        .rposition(|&u| !is_js_whitespace_u16(u))
        .map_or(start, |i| i + 1);
    if start == 0 && end == s.len() {
        Ok(vm.alloc_str_arc(s))
    } else {
        Ok(vm.alloc_str_utf16(&s[start..end]))
    }
}

fn str_proto_trim_start(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let start = s
        .iter()
        .position(|&u| !is_js_whitespace_u16(u))
        .unwrap_or(s.len());
    if start == 0 {
        Ok(vm.alloc_str_arc(s))
    } else if start == s.len() {
        Ok(val_str(0))
    } else {
        Ok(vm.alloc_str_utf16(&s[start..]))
    }
}

fn str_proto_trim_end(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = this_string_utf16(vm, this_val)?;
    let Some(last) = s.iter().rposition(|&u| !is_js_whitespace_u16(u)) else {
        return Ok(val_str(0));
    };
    let end = last + 1;
    if end == s.len() {
        Ok(vm.alloc_str_arc(s))
    } else {
        Ok(vm.alloc_str_utf16(&s[..end]))
    }
}

fn init_boolean(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let boolean_proto =
        vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::BoolBox(false)));
    vm.intrinsics.boolean_proto = boolean_proto;

    let boolean_ctor = vm.new_native_fn("Boolean", 1, boolean_ctor_fn, true);
    vm.intrinsics.boolean_ctor = boolean_ctor;
    link_ctor_proto(vm, boolean_ctor, boolean_proto);

    def_method(vm, boolean_proto, "toString", 0, bool_proto_to_string);
    def_method(vm, boolean_proto, "valueOf", 0, bool_proto_value_of);

    def_prop(vm, vm.global, "Boolean", val_obj(boolean_ctor), PROP_METHOD);
}

fn boolean_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let b = vm.to_boolean(arg_at(args, 0));
    if new_target.is_undef() {
        return Ok(val_bool(b));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.boolean_ctor,
        vm.intrinsics.boolean_proto,
    )?;
    Ok(val_obj(
        vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::BoolBox(b))),
    ))
}

fn this_bool_val(vm: &mut Vm, this_val: Val) -> Result<bool, Val> {
    if let Some(b) = this_val.as_bool() {
        return Ok(b);
    }
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::BoolBox(b) = vm.obj(oid).kind {
            return Ok(b);
        }
    }
    Err(vm.err_type("Boolean.prototype requires that 'this' be a Boolean"))
}

fn bool_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let b = this_bool_val(vm, this_val)?;
    Ok(vm.alloc_str_utf8(if b { "true" } else { "false" }))
}

fn bool_proto_value_of(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(this_bool_val(vm, this_val)?))
}

fn init_number(vm: &mut Vm, parse_int_fn: ObjId, parse_float_fn: ObjId) {
    let object_proto = vm.intrinsics.object_proto;
    let number_proto =
        vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::NumberBox(0.0)));
    vm.intrinsics.number_proto = number_proto;

    let number_ctor = vm.new_native_fn("Number", 1, number_ctor_fn, true);
    vm.intrinsics.number_ctor = number_ctor;
    link_ctor_proto(vm, number_ctor, number_proto);

    def_prop(vm, number_ctor, "EPSILON", val_num(f64::EPSILON), 0);
    def_prop(
        vm,
        number_ctor,
        "MAX_SAFE_INTEGER",
        val_num(9007199254740991.0),
        0,
    );
    def_prop(
        vm,
        number_ctor,
        "MIN_SAFE_INTEGER",
        val_num(-9007199254740991.0),
        0,
    );
    def_prop(vm, number_ctor, "MAX_VALUE", val_num(f64::MAX), 0);
    def_prop(vm, number_ctor, "MIN_VALUE", val_num(f64::from_bits(1)), 0);
    def_prop(vm, number_ctor, "NaN", val_num(f64::NAN), 0);
    def_prop(
        vm,
        number_ctor,
        "NEGATIVE_INFINITY",
        val_num(f64::NEG_INFINITY),
        0,
    );
    def_prop(
        vm,
        number_ctor,
        "POSITIVE_INFINITY",
        val_num(f64::INFINITY),
        0,
    );

    def_method(vm, number_ctor, "isFinite", 1, num_is_finite);
    def_method(vm, number_ctor, "isInteger", 1, num_is_integer);
    def_method(vm, number_ctor, "isNaN", 1, num_is_nan);
    def_method(vm, number_ctor, "isSafeInteger", 1, num_is_safe_integer);
    def_prop(
        vm,
        number_ctor,
        "parseInt",
        val_obj(parse_int_fn),
        PROP_METHOD,
    );
    def_prop(
        vm,
        number_ctor,
        "parseFloat",
        val_obj(parse_float_fn),
        PROP_METHOD,
    );

    def_method(vm, number_proto, "toExponential", 1, num_proto_to_exponential);
    def_method(vm, number_proto, "toFixed", 1, num_proto_to_fixed);
    def_method(vm, number_proto, "toLocaleString", 0, num_proto_to_locale_string);
    def_method(vm, number_proto, "toPrecision", 1, num_proto_to_precision);
    def_method(vm, number_proto, "toString", 1, num_proto_to_string);
    def_method(vm, number_proto, "valueOf", 0, num_proto_value_of);

    def_prop(vm, vm.global, "Number", val_obj(number_ctor), PROP_METHOD);
}

fn number_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let n = if args.is_empty() {
        0.0
    } else {
        let num_val = vm.to_numeric(args[0])?;
        if let Some(bid) = num_val.as_bigint() {
            vm.get_bigint(bid).to_f64().unwrap_or_else(|| {
                if vm.get_bigint(bid).is_negative() {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            })
        } else {
            num_val.as_num().unwrap()
        }
    };
    if new_target.is_undef() {
        return Ok(val_num(n));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.number_ctor,
        vm.intrinsics.number_proto,
    )?;
    Ok(val_obj(
        vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::NumberBox(n))),
    ))
}

fn num_is_finite(_vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(
        arg_at(args, 0).as_num().is_some_and(|n| n.is_finite()),
    ))
}

fn num_is_integer(_vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(
        arg_at(args, 0)
            .as_num()
            .is_some_and(|n| n.is_finite() && n.trunc() == n),
    ))
}

fn num_is_nan(_vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(
        arg_at(args, 0).as_num().is_some_and(|n| n.is_nan()),
    ))
}

fn num_is_safe_integer(_vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bool(arg_at(args, 0).as_num().is_some_and(|n| {
        n.is_finite() && n.trunc() == n && n.abs() <= 9007199254740991.0
    })))
}

fn this_number_val(vm: &mut Vm, this_val: Val) -> Result<f64, Val> {
    if let Some(n) = this_val.as_num() {
        return Ok(n);
    }
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::NumberBox(n) = vm.obj(oid).kind {
            return Ok(n);
        }
    }
    Err(vm.err_type("Number.prototype requires that 'this' be a Number"))
}

fn num_proto_value_of(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_num(this_number_val(vm, this_val)?))
}

fn num_proto_to_locale_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = this_number_val(vm, this_val)?;
    Ok(vm.alloc_str_utf8(&format_js_number(n)))
}

fn f64_int_to_bigint(n: f64) -> BigInt {
    if n == 0.0 {
        return BigInt::zero();
    }
    if n.abs() < (i128::MAX as f64) {
        return BigInt::from(n as i128);
    }
    let bits = n.to_bits();
    let neg = (bits >> 63) != 0;
    let exp = (((bits >> 52) & 0x7ff) as i32) - 1023 - 52;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let mut bi = BigInt::from(mant);
    if exp > 0 {
        bi <<= exp as usize;
    } else if exp < 0 {
        bi >>= (-exp) as usize;
    }
    if neg { -bi } else { bi }
}

fn format_f64_radix(n: f64, radix: u32) -> String {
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
    let neg = n < 0.0;
    let abs_n = n.abs();
    let int_f = abs_n.trunc();
    let mut frac = abs_n - int_f;

    let mut int_str = if int_f < (u128::MAX as f64) {
        let mut v = int_f as u128;
        if v == 0 {
            "0".to_string()
        } else {
            let mut chars = Vec::new();
            while v > 0 {
                let d = (v % (radix as u128)) as u32;
                chars.push(char::from_digit(d, radix).unwrap());
                v /= radix as u128;
            }
            chars.into_iter().rev().collect()
        }
    } else {
        f64_int_to_bigint(int_f).to_str_radix(radix)
    };

    if frac > 0.0 {
        let ulp = f64::from_bits(abs_n.to_bits() + 1) - abs_n;
        let mut delta = 0.5 * ulp;
        let mut fdigits: Vec<u32> = Vec::new();
        for _ in 0..64 {
            frac *= radix as f64;
            delta *= radix as f64;
            let mut d = frac.trunc() as u32;
            frac -= d as f64;
            if frac < delta || frac > 1.0 - delta {
                if frac > 0.5 || (frac == 0.5 && (d & 1) == 1) {
                    d += 1;
                }
                fdigits.push(d);
                break;
            }
            fdigits.push(d);
            if frac == 0.0 {
                break;
            }
        }
        let mut carry = false;
        for d in fdigits.iter_mut().rev() {
            if carry {
                *d += 1;
                carry = false;
            }
            if *d >= radix {
                *d -= radix;
                carry = true;
            }
        }
        if carry {
            int_str = (f64_int_to_bigint(int_f) + BigInt::from(1)).to_str_radix(radix);
        }
        while fdigits.last() == Some(&0) {
            fdigits.pop();
        }
        if !fdigits.is_empty() {
            int_str.push('.');
            for d in fdigits {
                int_str.push(char::from_digit(d, radix).unwrap());
            }
        }
    }

    if neg {
        format!("-{int_str}")
    } else {
        int_str
    }
}

fn num_proto_to_string(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = this_number_val(vm, this_val)?;
    let r_arg = arg_at(args, 0);
    let radix = if r_arg.is_undef() {
        10
    } else {
        let r = to_integer_or_infinity(vm, r_arg)?;
        if !(2.0..=36.0).contains(&r) {
            return Err(vm.err_range("toString() radix argument must be between 2 and 36"));
        }
        r as u32
    };
    if radix == 10 {
        Ok(vm.alloc_str_utf8(&format_js_number(n)))
    } else {
        Ok(vm.alloc_str_utf8(&format_f64_radix(n, radix)))
    }
}

fn num_proto_to_fixed(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = this_number_val(vm, this_val)?;
    let f = to_integer_or_infinity(vm, arg_at(args, 0))?;
    if !(0.0..=100.0).contains(&f) {
        return Err(vm.err_range("toFixed() digits argument must be between 0 and 100"));
    }
    if !n.is_finite() || n.abs() >= 1e21 {
        return Ok(vm.alloc_str_utf8(&format_js_number(n)));
    }
    let digits = f as usize;
    if n == 0.0 {
        if digits == 0 {
            return Ok(vm.alloc_str_utf8("0"));
        }
        return Ok(vm.alloc_str_utf8(&format!("0.{}", "0".repeat(digits))));
    }
    let neg = n < 0.0;
    let abs_n = n.abs();
    let body = if digits == 0 && abs_n < 4503599627370496.0 {
        let fl = abs_n.floor();
        let r = if abs_n - fl >= 0.5 { fl + 1.0 } else { fl };
        format!("{}", r as u64)
    } else if digits <= 15 && abs_n < 1e15 {
        let scale = 10f64.powi(digits as i32);
        let scaled = abs_n * scale;
        if (scaled - scaled.floor()) == 0.5 && (scaled + 0.5) < 4503599627370496.0 {
            let rounded = (scaled + 0.5) as u64;
            let p10 = 10u64.pow(digits as u32);
            format!("{}.{:0width$}", rounded / p10, rounded % p10, width = digits)
        } else {
            format!("{:.*}", digits, abs_n)
        }
    } else {
        format!("{:.*}", digits, abs_n)
    };
    if neg {
        Ok(vm.alloc_str_utf8(&format!("-{body}")))
    } else {
        Ok(vm.alloc_str_utf8(&body))
    }
}

fn format_exp_js(n: f64, digits: Option<usize>) -> String {
    if n == 0.0 {
        return match digits {
            Some(0) | None => "0e+0".to_string(),
            Some(d) => format!("0.{}e+0", "0".repeat(d)),
        };
    }
    let neg = n < 0.0;
    let abs_n = n.abs();
    let raw = match digits {
        Some(d) => format!("{:.*e}", d, abs_n),
        None => format!("{:e}", abs_n),
    };
    let formatted = if let Some((mant, exp_part)) = raw.split_once('e') {
        let exp_num: i32 = exp_part.parse().unwrap_or(0);
        let sign_ch = if exp_num >= 0 { '+' } else { '-' };
        format!("{mant}e{sign_ch}{}", exp_num.abs())
    } else {
        raw
    };
    if neg {
        format!("-{formatted}")
    } else {
        formatted
    }
}

fn num_proto_to_exponential(
    vm: &mut Vm,
    this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let n = this_number_val(vm, this_val)?;
    let frac_arg = arg_at(args, 0);
    let f = to_integer_or_infinity(vm, frac_arg)?;
    if !n.is_finite() {
        return Ok(vm.alloc_str_utf8(&format_js_number(n)));
    }
    if !(0.0..=100.0).contains(&f) {
        return Err(vm.err_range("toExponential() argument must be between 0 and 100"));
    }
    let digits = if frac_arg.is_undef() {
        None
    } else {
        Some(f as usize)
    };
    Ok(vm.alloc_str_utf8(&format_exp_js(n, digits)))
}

fn num_proto_to_precision(
    vm: &mut Vm,
    this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let n = this_number_val(vm, this_val)?;
    let prec_arg = arg_at(args, 0);
    if prec_arg.is_undef() {
        return Ok(vm.alloc_str_utf8(&format_js_number(n)));
    }
    let p = to_integer_or_infinity(vm, prec_arg)?;
    if !n.is_finite() {
        return Ok(vm.alloc_str_utf8(&format_js_number(n)));
    }
    if !(1.0..=100.0).contains(&p) {
        return Err(vm.err_range("toPrecision() argument must be between 1 and 100"));
    }
    let prec = p as usize;
    if n == 0.0 {
        if prec == 1 {
            return Ok(vm.alloc_str_utf8("0"));
        }
        return Ok(vm.alloc_str_utf8(&format!("0.{}", "0".repeat(prec - 1))));
    }
    let abs_n = n.abs();
    let e = abs_n.log10().floor() as i32;
    if e < -6 || e >= (prec as i32) {
        Ok(vm.alloc_str_utf8(&format_exp_js(n, Some(prec - 1))))
    } else {
        let frac_digits = ((prec as i32) - 1 - e).max(0) as usize;
        num_proto_to_fixed(vm, val_num(n), &[val_num(frac_digits as f64)], VAL_UNDEFINED)
    }
}

fn init_math(vm: &mut Vm) {
    let math = vm.new_ordinary();
    def_prop(vm, math, "E", val_num(std::f64::consts::E), 0);
    def_prop(vm, math, "LN10", val_num(std::f64::consts::LN_10), 0);
    def_prop(vm, math, "LN2", val_num(std::f64::consts::LN_2), 0);
    def_prop(vm, math, "LOG10E", val_num(std::f64::consts::LOG10_E), 0);
    def_prop(vm, math, "LOG2E", val_num(std::f64::consts::LOG2_E), 0);
    def_prop(vm, math, "PI", val_num(std::f64::consts::PI), 0);
    def_prop(
        vm,
        math,
        "SQRT1_2",
        val_num(std::f64::consts::FRAC_1_SQRT_2),
        0,
    );
    def_prop(vm, math, "SQRT2", val_num(std::f64::consts::SQRT_2), 0);

    let math_tag = vm.alloc_str_utf8("Math");
    def_sym_prop(vm, math, SYM_TO_STRING_TAG, math_tag, PROP_CONFIGURABLE);

    def_method(vm, math, "abs", 1, math_abs);
    def_method(vm, math, "acos", 1, math_acos);
    def_method(vm, math, "acosh", 1, math_acosh);
    def_method(vm, math, "asin", 1, math_asin);
    def_method(vm, math, "asinh", 1, math_asinh);
    def_method(vm, math, "atan", 1, math_atan);
    def_method(vm, math, "atan2", 2, math_atan2);
    def_method(vm, math, "atanh", 1, math_atanh);
    def_method(vm, math, "cbrt", 1, math_cbrt);
    def_method(vm, math, "ceil", 1, math_ceil);
    def_method(vm, math, "clz32", 1, math_clz32);
    def_method(vm, math, "cos", 1, math_cos);
    def_method(vm, math, "cosh", 1, math_cosh);
    def_method(vm, math, "exp", 1, math_exp);
    def_method(vm, math, "expm1", 1, math_expm1);
    def_method(vm, math, "floor", 1, math_floor);
    def_method(vm, math, "fround", 1, math_fround);
    def_method(vm, math, "hypot", 2, math_hypot);
    def_method(vm, math, "imul", 2, math_imul);
    def_method(vm, math, "log", 1, math_log);
    def_method(vm, math, "log10", 1, math_log10);
    def_method(vm, math, "log1p", 1, math_log1p);
    def_method(vm, math, "log2", 1, math_log2);
    def_method(vm, math, "max", 2, math_max);
    def_method(vm, math, "min", 2, math_min);
    def_method(vm, math, "pow", 2, math_pow);
    def_method(vm, math, "random", 0, math_random);
    def_method(vm, math, "round", 1, math_round);
    def_method(vm, math, "sign", 1, math_sign);
    def_method(vm, math, "sin", 1, math_sin);
    def_method(vm, math, "sinh", 1, math_sinh);
    def_method(vm, math, "sqrt", 1, math_sqrt);
    def_method(vm, math, "tan", 1, math_tan);
    def_method(vm, math, "tanh", 1, math_tanh);
    def_method(vm, math, "trunc", 1, math_trunc);

    def_prop(vm, vm.global, "Math", val_obj(math), PROP_METHOD);
}

macro_rules! math_unary {
    ($fn_name:ident, $op:expr) => {
        fn $fn_name(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
            let n = vm.to_number(arg_at(args, 0))?;
            let f: fn(f64) -> f64 = $op;
            Ok(val_num(f(n)))
        }
    };
}

math_unary!(math_abs, f64::abs);
math_unary!(math_acos, f64::acos);
math_unary!(math_acosh, f64::acosh);
math_unary!(math_asin, f64::asin);
math_unary!(math_asinh, f64::asinh);
math_unary!(math_atan, f64::atan);
math_unary!(math_atanh, f64::atanh);
math_unary!(math_cbrt, f64::cbrt);
math_unary!(math_ceil, f64::ceil);
math_unary!(math_cos, f64::cos);
math_unary!(math_cosh, f64::cosh);
math_unary!(math_exp, f64::exp);
math_unary!(math_expm1, f64::exp_m1);
math_unary!(math_floor, f64::floor);
math_unary!(math_fround, |n: f64| (n as f32) as f64);
math_unary!(math_log, f64::ln);
math_unary!(math_log10, f64::log10);
math_unary!(math_log1p, f64::ln_1p);
math_unary!(math_log2, f64::log2);
math_unary!(math_sin, f64::sin);
math_unary!(math_sinh, f64::sinh);
math_unary!(math_sqrt, f64::sqrt);
math_unary!(math_tan, f64::tan);
math_unary!(math_tanh, f64::tanh);
math_unary!(math_trunc, f64::trunc);

fn math_atan2(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let y = vm.to_number(arg_at(args, 0))?;
    let x = vm.to_number(arg_at(args, 1))?;
    Ok(val_num(y.atan2(x)))
}

fn math_clz32(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let u = vm.to_uint32(arg_at(args, 0))?;
    Ok(val_num(u.leading_zeros() as f64))
}

fn math_hypot(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let mut nums = Vec::with_capacity(args.len());
    for &a in args {
        nums.push(vm.to_number(a)?);
    }
    if nums.iter().any(|n| n.is_infinite()) {
        return Ok(val_num(f64::INFINITY));
    }
    if nums.iter().any(|n| n.is_nan()) {
        return Ok(val_num(f64::NAN));
    }
    let mut max = 0.0f64;
    for &n in &nums {
        let a = n.abs();
        if a > max {
            max = a;
        }
    }
    if max == 0.0 {
        return Ok(val_num(0.0));
    }
    let mut sum = 0.0f64;
    for &n in &nums {
        let r = n / max;
        sum += r * r;
    }
    Ok(val_num(max * sum.sqrt()))
}

fn math_imul(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let a = vm.to_int32(arg_at(args, 0))?;
    let b = vm.to_int32(arg_at(args, 1))?;
    Ok(val_num(a.wrapping_mul(b) as f64))
}

fn math_max(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let mut highest = f64::NEG_INFINITY;
    let mut has_nan = false;
    for &a in args {
        let n = vm.to_number(a)?;
        if n.is_nan() {
            has_nan = true;
        } else if !has_nan
            && (n > highest || (n == 0.0 && highest == 0.0 && n.is_sign_positive()))
        {
            highest = n;
        }
    }
    Ok(val_num(if has_nan { f64::NAN } else { highest }))
}

fn math_min(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let mut lowest = f64::INFINITY;
    let mut has_nan = false;
    for &a in args {
        let n = vm.to_number(a)?;
        if n.is_nan() {
            has_nan = true;
        } else if !has_nan
            && (n < lowest || (n == 0.0 && lowest == 0.0 && n.is_sign_negative()))
        {
            lowest = n;
        }
    }
    Ok(val_num(if has_nan { f64::NAN } else { lowest }))
}

fn math_pow(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let base = vm.to_number(arg_at(args, 0))?;
    let exp = vm.to_number(arg_at(args, 1))?;
    Ok(val_num(js_pow(base, exp)))
}

fn math_random(_vm: &mut Vm, _this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let mut buf = [0u8; 8];
    let _ = getrandom::fill(&mut buf);
    let bits = u64::from_ne_bytes(buf) >> 11;
    let r = (bits as f64) * (1.0 / ((1u64 << 53) as f64));
    Ok(val_num(r))
}

fn math_round(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = vm.to_number(arg_at(args, 0))?;
    if !n.is_finite() || n == 0.0 {
        return Ok(val_num(n));
    }
    if (-0.5..0.0).contains(&n) {
        return Ok(val_num(-0.0));
    }
    if (0.0..0.5).contains(&n) {
        return Ok(val_num(0.0));
    }
    let fl = n.floor();
    let res = if n - fl >= 0.5 { fl + 1.0 } else { fl };
    Ok(val_num(res))
}

fn math_sign(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = vm.to_number(arg_at(args, 0))?;
    let res = if n.is_nan() || n == 0.0 {
        n
    } else if n > 0.0 {
        1.0
    } else {
        -1.0
    };
    Ok(val_num(res))
}

fn init_bigint(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let bigint_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.bigint_proto = bigint_proto;

    let bigint_ctor = vm.new_native_fn("BigInt", 1, bigint_ctor_fn, false);
    vm.intrinsics.bigint_ctor = bigint_ctor;
    link_ctor_proto(vm, bigint_ctor, bigint_proto);

    def_method(vm, bigint_ctor, "asIntN", 2, bigint_as_int_n);
    def_method(vm, bigint_ctor, "asUintN", 2, bigint_as_uint_n);

    def_method(vm, bigint_proto, "toString", 0, bigint_proto_to_string);
    def_method(
        vm,
        bigint_proto,
        "toLocaleString",
        0,
        bigint_proto_to_locale_string,
    );
    def_method(vm, bigint_proto, "valueOf", 0, bigint_proto_value_of);
    let bi_tag = vm.alloc_str_utf8("BigInt");
    def_sym_prop(vm, bigint_proto, SYM_TO_STRING_TAG, bi_tag, PROP_CONFIGURABLE);

    def_prop(vm, vm.global, "BigInt", val_obj(bigint_ctor), PROP_METHOD);
}

fn bigint_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if !new_target.is_undef() {
        return Err(vm.err_type("BigInt is not a constructor"));
    }
    let prim = vm.to_primitive(arg_at(args, 0), Some(false))?;
    if let Some(n) = prim.as_num() {
        if !n.is_finite() || n.fract() != 0.0 {
            return Err(vm.err_range(&format!(
                "The number {n} cannot be converted to a BigInt because it is not an integer"
            )));
        }
        return Ok(vm.alloc_bigint(f64_int_to_bigint(n)));
    }
    let bi = vm.to_bigint_val(prim)?;
    Ok(vm.alloc_bigint_arc(bi))
}

fn to_index(vm: &mut Vm, v: Val) -> Result<usize, Val> {
    if v.is_undef() {
        return Ok(0);
    }
    let i = to_integer_or_infinity(vm, v)?;
    if !(0.0..=9007199254740991.0).contains(&i) {
        return Err(vm.err_range("Invalid index"));
    }
    Ok(i as usize)
}

fn bigint_as_uint_n(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let bits = to_index(vm, arg_at(args, 0))?;
    let bi = vm.to_bigint_val(arg_at(args, 1))?;
    if bits == 0 {
        return Ok(val_bigint(0));
    }
    if bits > 1_000_000 {
        if !bi.is_negative() {
            return Ok(vm.alloc_bigint_arc(bi));
        }
        return Err(vm.err_range("BigInt bit width too large"));
    }
    let modulus = BigInt::from(1u8) << bits;
    let u = ((&*bi % &modulus) + &modulus) % &modulus;
    Ok(vm.alloc_bigint(u))
}

fn bigint_as_int_n(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let bits = to_index(vm, arg_at(args, 0))?;
    let bi = vm.to_bigint_val(arg_at(args, 1))?;
    if bits == 0 {
        return Ok(val_bigint(0));
    }
    if bits > 1_000_000 {
        return Ok(vm.alloc_bigint_arc(bi));
    }
    let modulus = BigInt::from(1u8) << bits;
    let mut u = ((&*bi % &modulus) + &modulus) % &modulus;
    let half = BigInt::from(1u8) << (bits - 1);
    if u >= half {
        u -= modulus;
    }
    Ok(vm.alloc_bigint(u))
}

fn this_bigint_id(vm: &mut Vm, this_val: Val) -> Result<BigIntId, Val> {
    if let Some(bid) = this_val.as_bigint() {
        return Ok(bid);
    }
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::BigIntBox(bid) = vm.obj(oid).kind {
            return Ok(bid);
        }
    }
    Err(vm.err_type("BigInt.prototype requires that 'this' be a BigInt"))
}

fn bigint_proto_value_of(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_bigint(this_bigint_id(vm, this_val)?))
}

fn bigint_proto_to_locale_string(
    vm: &mut Vm,
    this_val: Val,
    _args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let bid = this_bigint_id(vm, this_val)?;
    let s = vm.get_bigint(bid).to_string();
    Ok(vm.alloc_str_utf8(&s))
}

fn bigint_proto_to_string(vm: &mut Vm, this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let bid = this_bigint_id(vm, this_val)?;
    let r_arg = arg_at(args, 0);
    let radix = if r_arg.is_undef() {
        10
    } else {
        let r = to_integer_or_infinity(vm, r_arg)?;
        if !(2.0..=36.0).contains(&r) {
            return Err(vm.err_range("toString() radix argument must be between 2 and 36"));
        }
        r as u32
    };
    let s = vm.get_bigint(bid).to_str_radix(radix);
    Ok(vm.alloc_str_utf8(&s))
}

fn init_symbol(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let symbol_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.symbol_proto = symbol_proto;

    let symbol_ctor = vm.new_native_fn("Symbol", 0, symbol_ctor_fn, false);
    vm.intrinsics.symbol_ctor = symbol_ctor;
    link_ctor_proto(vm, symbol_ctor, symbol_proto);

    def_method(vm, symbol_ctor, "for", 1, symbol_for);
    def_method(vm, symbol_ctor, "keyFor", 1, symbol_key_for);

    for (name, sym) in [
        ("iterator", SYM_ITERATOR),
        ("asyncIterator", SYM_ASYNC_ITERATOR),
        ("toStringTag", SYM_TO_STRING_TAG),
        ("hasInstance", SYM_HAS_INSTANCE),
        ("toPrimitive", SYM_TO_PRIMITIVE),
        ("species", SYM_SPECIES),
        ("isConcatSpreadable", SYM_IS_CONCAT_SPREADABLE),
        ("unscopables", SYM_UNSCOPABLES),
        ("match", SYM_MATCH),
        ("matchAll", SYM_MATCH_ALL),
        ("replace", SYM_REPLACE),
        ("search", SYM_SEARCH),
        ("split", SYM_SPLIT),
    ] {
        def_prop(vm, symbol_ctor, name, val_sym(sym), 0);
    }

    def_method(vm, symbol_proto, "toString", 0, symbol_proto_to_string);
    def_method(vm, symbol_proto, "valueOf", 0, symbol_proto_value_of);
    let desc_atom = vm.atoms.intern_str("description");
    def_getter(
        vm,
        symbol_proto,
        PropKey::Atom(desc_atom),
        "get description",
        symbol_proto_get_description,
        PROP_CONFIGURABLE,
    );
    let to_prim_fn = vm.new_native_fn("[Symbol.toPrimitive]", 1, symbol_proto_value_of, false);
    def_sym_prop(
        vm,
        symbol_proto,
        SYM_TO_PRIMITIVE,
        val_obj(to_prim_fn),
        PROP_CONFIGURABLE,
    );
    let sym_tag = vm.alloc_str_utf8("Symbol");
    def_sym_prop(
        vm,
        symbol_proto,
        SYM_TO_STRING_TAG,
        sym_tag,
        PROP_CONFIGURABLE,
    );

    def_prop(vm, vm.global, "Symbol", val_obj(symbol_ctor), PROP_METHOD);
}

fn symbol_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if !new_target.is_undef() {
        return Err(vm.err_type("Symbol is not a constructor"));
    }
    let desc_arg = arg_at(args, 0);
    let desc = if desc_arg.is_undef() {
        None
    } else {
        Some(vm.to_utf16(desc_arg)?)
    };
    Ok(vm.alloc_sym(desc))
}

fn symbol_for(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let key = vm.to_utf16(arg_at(args, 0))?;
    if let Some(&sid) = vm.symbol_registry.get(&key) {
        return Ok(val_sym(sid));
    }
    let sym_val = vm.alloc_sym(Some(key.clone()));
    let sid = sym_val.as_sym().unwrap();
    vm.symbol_registry.insert(key, sid);
    Ok(sym_val)
}

fn symbol_key_for(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(sid) = arg_at(args, 0).as_sym() else {
        return Err(vm.err_type("Symbol.keyFor requires a Symbol"));
    };
    for (arc, &reg_id) in &vm.symbol_registry {
        if reg_id == sid {
            return Ok(vm.alloc_str_arc(arc.clone()));
        }
    }
    Ok(VAL_UNDEFINED)
}

fn this_sym_id(vm: &mut Vm, this_val: Val) -> Result<SymId, Val> {
    if let Some(sid) = this_val.as_sym() {
        return Ok(sid);
    }
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::SymbolBox(sid) = vm.obj(oid).kind {
            return Ok(sid);
        }
    }
    Err(vm.err_type("Symbol.prototype requires that 'this' be a Symbol"))
}

fn symbol_proto_value_of(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_sym(this_sym_id(vm, this_val)?))
}

fn symbol_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let sid = this_sym_id(vm, this_val)?;
    let u = format_symbol_utf16(vm, sid);
    Ok(vm.alloc_str_utf16(&u))
}

fn symbol_proto_get_description(
    vm: &mut Vm,
    this_val: Val,
    _args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let sid = this_sym_id(vm, this_val)?;
    match vm.symbols.get(sid as usize).and_then(|d| d.desc.clone()) {
        Some(arc) => Ok(vm.alloc_str_arc(arc)),
        None => Ok(VAL_UNDEFINED),
    }
}

fn init_errors(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;

    let error_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.error_proto = error_proto;
    let error_ctor = vm.new_native_fn("Error", 1, err_ctor_base, true);
    vm.intrinsics.error_ctor = error_ctor;
    link_ctor_proto(vm, error_ctor, error_proto);

    let err_name = vm.alloc_str_utf8("Error");
    vm.obj_mut(error_proto)
        .upsert_own_prop(PropKey::Atom(ATOM_NAME), PropSlot::Data(err_name), PROP_METHOD);
    vm.obj_mut(error_proto).upsert_own_prop(
        PropKey::Atom(ATOM_MESSAGE),
        PropSlot::Data(val_str(0)),
        PROP_METHOD,
    );
    def_method(vm, error_proto, "toString", 0, error_proto_to_string);
    def_method(
        vm,
        error_ctor,
        "captureStackTrace",
        2,
        error_capture_stack_trace,
    );
    def_method(vm, error_ctor, "isError", 1, error_is_error);
    def_prop(vm, vm.global, "Error", val_obj(error_ctor), PROP_METHOD);

    let (tp, tc) = setup_sub_error(vm, "TypeError", 1, err_ctor_type);
    vm.intrinsics.type_error_proto = tp;
    vm.intrinsics.type_error_ctor = tc;

    let (rp, rc) = setup_sub_error(vm, "RangeError", 1, err_ctor_range);
    vm.intrinsics.range_error_proto = rp;
    vm.intrinsics.range_error_ctor = rc;

    let (rfp, rfc) = setup_sub_error(vm, "ReferenceError", 1, err_ctor_ref);
    vm.intrinsics.ref_error_proto = rfp;
    vm.intrinsics.ref_error_ctor = rfc;

    let (sp, sc) = setup_sub_error(vm, "SyntaxError", 1, err_ctor_syntax);
    vm.intrinsics.syntax_error_proto = sp;
    vm.intrinsics.syntax_error_ctor = sc;

    let (up, uc) = setup_sub_error(vm, "URIError", 1, err_ctor_uri);
    vm.intrinsics.uri_error_proto = up;
    vm.intrinsics.uri_error_ctor = uc;

    let (ep, ec) = setup_sub_error(vm, "EvalError", 1, err_ctor_eval);
    vm.intrinsics.eval_error_proto = ep;
    vm.intrinsics.eval_error_ctor = ec;

    let (ap, ac) = setup_sub_error(vm, "AggregateError", 2, err_ctor_aggregate);
    vm.intrinsics.agg_error_proto = ap;
    vm.intrinsics.agg_error_ctor = ac;
}

fn setup_sub_error(
    vm: &mut Vm,
    name: &str,
    len: u16,
    func: NativeFnPtr,
) -> (ObjId, ObjId) {
    let error_proto = vm.intrinsics.error_proto;
    let error_ctor = vm.intrinsics.error_ctor;
    let proto = vm.alloc_obj(JsObject::new(Some(error_proto), ObjectKind::Ordinary));
    let ctor = vm.new_native_fn(name, len, func, true);
    vm.obj_mut(ctor).set_proto(Some(error_ctor));
    link_ctor_proto(vm, ctor, proto);
    let n_val = vm.alloc_str_utf8(name);
    vm.obj_mut(proto)
        .upsert_own_prop(PropKey::Atom(ATOM_NAME), PropSlot::Data(n_val), PROP_METHOD);
    vm.obj_mut(proto).upsert_own_prop(
        PropKey::Atom(ATOM_MESSAGE),
        PropSlot::Data(val_str(0)),
        PROP_METHOD,
    );
    def_prop(vm, vm.global, name, val_obj(ctor), PROP_METHOD);
    (proto, ctor)
}

fn install_error_cause(vm: &mut Vm, err_oid: ObjId, opts: Val) -> Result<(), Val> {
    if let Some(opts_oid) = opts.as_obj() {
        let cause_key = vm.alloc_str_utf8("cause");
        if vm.has_property(opts_oid, cause_key)? {
            let cause = vm.get_prop_atom(opts, ATOM_CAUSE)?;
            vm.obj_mut(err_oid).upsert_own_prop(
                PropKey::Atom(ATOM_CAUSE),
                PropSlot::Data(cause),
                PROP_METHOD,
            );
        }
    }
    Ok(())
}

fn construct_std_error(
    vm: &mut Vm,
    kind: ErrKind,
    default_ctor: ObjId,
    default_proto: ObjId,
    args: &[Val],
    new_target: Val,
) -> Result<Val, Val> {
    let proto = subclass_proto(vm, new_target, default_ctor, default_proto)?;
    let msg_arg = arg_at(args, 0);
    let (has_msg, msg_arc, msg_str) = if !msg_arg.is_undef() {
        let u = vm.to_utf16(msg_arg)?;
        let s = String::from_utf16_lossy(&u);
        (true, Some(u), s)
    } else {
        (false, None, String::new())
    };
    let mut o = JsObject::new(Some(proto), ObjectKind::Error(kind));
    if has_msg {
        let mv = vm.alloc_str_arc(msg_arc.unwrap());
        o.upsert_own_prop(PropKey::Atom(ATOM_MESSAGE), PropSlot::Data(mv), PROP_METHOD);
    }
    let stack = vm.capture_stack_trace(kind.name(), &msg_str);
    let sv = vm.alloc_str_utf8(&stack);
    o.upsert_own_prop(PropKey::Atom(ATOM_STACK), PropSlot::Data(sv), PROP_METHOD);
    let oid = vm.alloc_obj(o);
    install_error_cause(vm, oid, arg_at(args, 1))?;
    Ok(val_obj(oid))
}

fn err_ctor_base(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.error_ctor;
    let p = vm.intrinsics.error_proto;
    construct_std_error(vm, ErrKind::Error, c, p, args, new_target)
}

fn err_ctor_type(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.type_error_ctor;
    let p = vm.intrinsics.type_error_proto;
    construct_std_error(vm, ErrKind::TypeError, c, p, args, new_target)
}

fn err_ctor_range(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.range_error_ctor;
    let p = vm.intrinsics.range_error_proto;
    construct_std_error(vm, ErrKind::RangeError, c, p, args, new_target)
}

fn err_ctor_ref(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.ref_error_ctor;
    let p = vm.intrinsics.ref_error_proto;
    construct_std_error(vm, ErrKind::ReferenceError, c, p, args, new_target)
}

fn err_ctor_syntax(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.syntax_error_ctor;
    let p = vm.intrinsics.syntax_error_proto;
    construct_std_error(vm, ErrKind::SyntaxError, c, p, args, new_target)
}

fn err_ctor_uri(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.uri_error_ctor;
    let p = vm.intrinsics.uri_error_proto;
    construct_std_error(vm, ErrKind::URIError, c, p, args, new_target)
}

fn err_ctor_eval(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let c = vm.intrinsics.eval_error_ctor;
    let p = vm.intrinsics.eval_error_proto;
    construct_std_error(vm, ErrKind::EvalError, c, p, args, new_target)
}

fn err_ctor_aggregate(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.agg_error_ctor,
        vm.intrinsics.agg_error_proto,
    )?;
    let msg_arg = arg_at(args, 1);
    let (has_msg, msg_arc, msg_str) = if !msg_arg.is_undef() {
        let u = vm.to_utf16(msg_arg)?;
        let s = String::from_utf16_lossy(&u);
        (true, Some(u), s)
    } else {
        (false, None, String::new())
    };
    let mut o = JsObject::new(Some(proto), ObjectKind::Error(ErrKind::AggregateError));
    if has_msg {
        let mv = vm.alloc_str_arc(msg_arc.unwrap());
        o.upsert_own_prop(PropKey::Atom(ATOM_MESSAGE), PropSlot::Data(mv), PROP_METHOD);
    }
    let stack = vm.capture_stack_trace("AggregateError", &msg_str);
    let sv = vm.alloc_str_utf8(&stack);
    o.upsert_own_prop(PropKey::Atom(ATOM_STACK), PropSlot::Data(sv), PROP_METHOD);
    let oid = vm.alloc_obj(o);
    install_error_cause(vm, oid, arg_at(args, 2))?;
    let err_list = vm.iterate_to_vec(arg_at(args, 0))?;
    let err_arr = vm.new_array(err_list);
    def_prop(vm, oid, "errors", val_obj(err_arr), PROP_METHOD);
    Ok(val_obj(oid))
}

fn error_proto_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Error.prototype.toString called on non-object"));
    };
    let name_v = vm.get_prop_atom(val_obj(oid), ATOM_NAME)?;
    let name = if name_v.is_undef() {
        "Error".to_string()
    } else {
        vm.to_rust_string(name_v)?
    };
    let msg_v = vm.get_prop_atom(val_obj(oid), ATOM_MESSAGE)?;
    let msg = if msg_v.is_undef() {
        String::new()
    } else {
        vm.to_rust_string(msg_v)?
    };
    if name.is_empty() {
        Ok(vm.alloc_str_utf8(&msg))
    } else if msg.is_empty() {
        Ok(vm.alloc_str_utf8(&name))
    } else {
        Ok(vm.alloc_str_utf8(&format!("{name}: {msg}")))
    }
}

fn error_capture_stack_trace(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let target = arg_at(args, 0);
    let Some(oid) = target.as_obj() else {
        return Err(vm.err_type("invalid_argument"));
    };
    let name_v = vm.get_prop_atom(target, ATOM_NAME).unwrap_or(VAL_UNDEFINED);
    let name = if name_v.is_undef() {
        "Error".to_string()
    } else {
        vm.to_rust_string(name_v)
            .unwrap_or_else(|_| "Error".to_string())
    };
    let msg_v = vm.get_prop_atom(target, ATOM_MESSAGE).unwrap_or(VAL_UNDEFINED);
    let msg = if msg_v.is_undef() {
        String::new()
    } else {
        vm.to_rust_string(msg_v).unwrap_or_default()
    };
    let stack = vm.capture_stack_trace(&name, &msg);
    let sv = vm.alloc_str_utf8(&stack);
    vm.obj_mut(oid)
        .upsert_own_prop(PropKey::Atom(ATOM_STACK), PropSlot::Data(sv), PROP_METHOD);
    Ok(VAL_UNDEFINED)
}

fn error_is_error(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let Some(oid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_FALSE);
    };
    Ok(val_bool(matches!(vm.obj(oid).kind, ObjectKind::Error(_))))
}

fn init_globals(vm: &mut Vm, parse_int_fn: ObjId, parse_float_fn: ObjId) {
    let g = vm.global;
    def_prop(vm, g, "undefined", VAL_UNDEFINED, 0);
    def_prop(vm, g, "NaN", val_num(f64::NAN), 0);
    def_prop(vm, g, "Infinity", val_num(f64::INFINITY), 0);

    let eval_fn = def_method(vm, g, "eval", 1, global_eval);
    vm.intrinsics.eval_fn = eval_fn;

    def_prop(vm, g, "parseInt", val_obj(parse_int_fn), PROP_METHOD);
    def_prop(vm, g, "parseFloat", val_obj(parse_float_fn), PROP_METHOD);
    def_method(vm, g, "isNaN", 1, global_is_nan);
    def_method(vm, g, "isFinite", 1, global_is_finite);
    def_method(vm, g, "encodeURI", 1, global_encode_uri);
    def_method(vm, g, "decodeURI", 1, global_decode_uri);
    def_method(vm, g, "encodeURIComponent", 1, global_encode_uri_component);
    def_method(vm, g, "decodeURIComponent", 1, global_decode_uri_component);
    def_method(vm, g, "escape", 1, global_escape);
    def_method(vm, g, "unescape", 1, global_unescape);
}

fn global_eval(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let x = arg_at(args, 0);
    let Some(sid) = x.as_str() else {
        return Ok(x);
    };
    let src = String::from_utf16_lossy(vm.get_str(sid));
    vm.alloc_bytes_since_gc += src.len() * 4;
    let chunk = compile::compile_eval(&src, "eval", &mut vm.atoms, false, false)
        .map_err(|e| vm.err_syntax(&e))?;
    drop(src);
    let fn_obj = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.function_proto),
        ObjectKind::BytecodeFn(Box::new(BytecodeFn {
            chunk: chunk.clone(),
            captured: BytecodeFn::pack_captured(Some(val_obj(vm.global)), VAL_UNDEFINED),
            env: u32::MAX,
            home_object: u32::MAX,
            is_constructor: false,
            lazy_flags: LAZY_PROTO_NONE,
        })),
    ));
    let root_env = if chunk.root_env_size > 0 {
        Some(vm.alloc_env(
            None,
            EnvKind::Declarative(vec![VAL_TDZ; chunk.root_env_size as usize]),
        ))
    } else {
        None
    };
    let local_base = vm.locals.len();
    vm.locals
        .resize(local_base + (chunk.local_count as usize), VAL_UNDEFINED);
    let stack_base = vm.stack.len();
    let target_depth = vm.frames.len();
    vm.frames.push(CallFrame {
        func_obj: fn_obj,
        chunk,
        ip: 0,
        stack_base,
        local_base,
        env: root_env,
        env_stack: Vec::new(),
        tries: Vec::new(),
        this_val: val_obj(vm.global),
        new_target: VAL_UNDEFINED,
        home_object: None,
        generator: None,
        is_async_gen: false,
    });
    let dec = vm.native_inhibit > 0;
    if dec {
        vm.native_inhibit -= 1;
    }
    let res = vm.run_frames(target_depth);
    if dec {
        vm.native_inhibit += 1;
    }
    match res {
        Ok(FrameOutcome::Returned(v))
        | Ok(FrameOutcome::Yielded(v))
        | Ok(FrameOutcome::Awaited(v)) => Ok(v),
        Err((e, _)) => Err(e),
    }
}

fn u16_to_digit(u: u16, radix: u32) -> Option<u32> {
    let d = if (b'0' as u16..=b'9' as u16).contains(&u) {
        (u - (b'0' as u16)) as u32
    } else if (b'a' as u16..=b'z' as u16).contains(&u) {
        (u - (b'a' as u16)) as u32 + 10
    } else if (b'A' as u16..=b'Z' as u16).contains(&u) {
        (u - (b'A' as u16)) as u32 + 10
    } else {
        return None;
    };
    (d < radix).then_some(d)
}

fn global_parse_int(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let input = vm.to_utf16(arg_at(args, 0))?;
    let start = input
        .iter()
        .position(|&u| !is_js_whitespace_u16(u))
        .unwrap_or(input.len());
    let mut s = &input[start..];
    let mut sign = 1.0f64;
    if let Some(&first) = s.first() {
        if first == (b'-' as u16) {
            sign = -1.0;
            s = &s[1..];
        } else if first == (b'+' as u16) {
            s = &s[1..];
        }
    }
    let r_int = vm.to_int32(arg_at(args, 1))?;
    let mut strip_prefix = true;
    let mut radix = if r_int != 0 {
        if !(2..=36).contains(&r_int) {
            return Ok(val_num(f64::NAN));
        }
        if r_int != 16 {
            strip_prefix = false;
        }
        r_int as u32
    } else {
        10
    };
    if strip_prefix
        && s.len() >= 2
        && s[0] == (b'0' as u16)
        && (s[1] == (b'x' as u16) || s[1] == (b'X' as u16))
    {
        s = &s[2..];
        radix = 16;
    }

    let mut digits = Vec::new();
    for &u in s {
        if let Some(d) = u16_to_digit(u, radix) {
            digits.push(d);
        } else {
            break;
        }
    }
    if digits.is_empty() {
        return Ok(val_num(f64::NAN));
    }
    let magnitude = if digits.len() <= 14 {
        let mut acc = 0.0f64;
        for d in digits {
            acc = acc * (radix as f64) + (d as f64);
        }
        acc
    } else {
        let mut bi = BigInt::zero();
        let rb = BigInt::from(radix);
        for d in digits {
            bi = bi * &rb + BigInt::from(d);
        }
        bi.to_f64().unwrap_or(f64::INFINITY)
    };
    Ok(val_num(sign * magnitude))
}

fn global_parse_float(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let input = vm.to_utf16(arg_at(args, 0))?;
    let start = input
        .iter()
        .position(|&u| !is_js_whitespace_u16(u))
        .unwrap_or(input.len());
    let s = &input[start..];
    if s.is_empty() {
        return Ok(val_num(f64::NAN));
    }
    let mut ascii = String::new();
    for &u in s {
        if u < 128 {
            ascii.push((u as u8) as char);
        } else {
            break;
        }
    }
    let bytes = ascii.as_bytes();
    if bytes.is_empty() {
        return Ok(val_num(f64::NAN));
    }
    let mut idx = 0usize;
    if bytes[0] == b'+' || bytes[0] == b'-' {
        idx += 1;
    }
    if ascii[idx..].starts_with("Infinity") {
        let sign = if bytes[0] == b'-' {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
        return Ok(val_num(sign));
    }
    let mut has_digits = false;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        has_digits = true;
        idx += 1;
    }
    if idx < bytes.len() && bytes[idx] == b'.' {
        idx += 1;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            has_digits = true;
            idx += 1;
        }
    }
    if !has_digits {
        return Ok(val_num(f64::NAN));
    }
    let before_exp = idx;
    if idx < bytes.len() && (bytes[idx] == b'e' || bytes[idx] == b'E') {
        idx += 1;
        if idx < bytes.len() && (bytes[idx] == b'+' || bytes[idx] == b'-') {
            idx += 1;
        }
        let exp_digits_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == exp_digits_start {
            idx = before_exp;
        }
    }
    let parsed = ascii[..idx].parse::<f64>().unwrap_or(f64::NAN);
    Ok(val_num(parsed))
}

fn global_is_nan(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = vm.to_number(arg_at(args, 0))?;
    Ok(val_bool(n.is_nan()))
}

fn global_is_finite(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let n = vm.to_number(arg_at(args, 0))?;
    Ok(val_bool(n.is_finite()))
}

#[inline]
fn is_uri_unescaped(b: u8, is_component: bool) -> bool {
    if b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
        )
    {
        return true;
    }
    !is_component
        && matches!(
            b,
            b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'
        )
}

#[inline]
fn is_uri_reserved(b: u8) -> bool {
    matches!(
        b,
        b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'
    )
}

#[inline]
fn hex_nibble_upper(n: u8) -> u16 {
    let n = n & 0xf;
    if n < 10 {
        (b'0' + n) as u16
    } else {
        (b'A' + (n - 10)) as u16
    }
}

#[inline]
fn parse_hex_u16(u: u16) -> Option<u8> {
    if (b'0' as u16..=b'9' as u16).contains(&u) {
        Some((u - (b'0' as u16)) as u8)
    } else if (b'a' as u16..=b'f' as u16).contains(&u) {
        Some((u - (b'a' as u16)) as u8 + 10)
    } else if (b'A' as u16..=b'F' as u16).contains(&u) {
        Some((u - (b'A' as u16)) as u8 + 10)
    } else {
        None
    }
}

fn encode_uri_impl(vm: &mut Vm, s: &[u16], is_component: bool) -> Result<Val, Val> {
    let mut out = Vec::with_capacity(s.len());
    let mut k = 0usize;
    while k < s.len() {
        let c = s[k];
        if c < 128 && is_uri_unescaped(c as u8, is_component) {
            out.push(c);
            k += 1;
            continue;
        }
        if (0xDC00..=0xDFFF).contains(&c) {
            return Err(vm.err_uri("URI malformed"));
        }
        let cp = if (0xD800..=0xDBFF).contains(&c) {
            if k + 1 >= s.len() || !(0xDC00..=0xDFFF).contains(&s[k + 1]) {
                return Err(vm.err_uri("URI malformed"));
            }
            let c2 = s[k + 1] as u32;
            k += 1;
            (((c as u32) - 0xD800) << 10) + (c2 - 0xDC00) + 0x10000
        } else {
            c as u32
        };
        let Some(ch) = char::from_u32(cp) else {
            return Err(vm.err_uri("URI malformed"));
        };
        let mut u8_buf = [0u8; 4];
        for &b in ch.encode_utf8(&mut u8_buf).as_bytes() {
            out.push(b'%' as u16);
            out.push(hex_nibble_upper(b >> 4));
            out.push(hex_nibble_upper(b & 0xf));
        }
        k += 1;
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn decode_uri_impl(vm: &mut Vm, s: &[u16], is_component: bool) -> Result<Val, Val> {
    let mut out = Vec::with_capacity(s.len());
    let mut k = 0usize;
    while k < s.len() {
        if s[k] != (b'%' as u16) {
            out.push(s[k]);
            k += 1;
            continue;
        }
        if k + 2 >= s.len() {
            return Err(vm.err_uri("URI malformed"));
        }
        let (Some(h1), Some(h2)) = (parse_hex_u16(s[k + 1]), parse_hex_u16(s[k + 2])) else {
            return Err(vm.err_uri("URI malformed"));
        };
        let b0 = (h1 << 4) | h2;
        if (b0 & 0x80) == 0 {
            if !is_component && is_uri_reserved(b0) {
                out.push(s[k]);
                out.push(s[k + 1]);
                out.push(s[k + 2]);
            } else {
                out.push(b0 as u16);
            }
            k += 3;
            continue;
        }
        let n = b0.leading_ones() as usize;
        if !(2..=4).contains(&n) || k + 3 * n > s.len() {
            return Err(vm.err_uri("URI malformed"));
        }
        let mut octets = [0u8; 4];
        octets[0] = b0;
        for i in 1..n {
            let base = k + 3 * i;
            if s[base] != (b'%' as u16) {
                return Err(vm.err_uri("URI malformed"));
            }
            let (Some(a), Some(b)) = (parse_hex_u16(s[base + 1]), parse_hex_u16(s[base + 2]))
            else {
                return Err(vm.err_uri("URI malformed"));
            };
            let bi = (a << 4) | b;
            if (bi & 0xC0) != 0x80 {
                return Err(vm.err_uri("URI malformed"));
            }
            octets[i] = bi;
        }
        let Ok(decoded_str) = std::str::from_utf8(&octets[..n]) else {
            return Err(vm.err_uri("URI malformed"));
        };
        let mut u16_buf = [0u16; 2];
        for ch in decoded_str.chars() {
            out.extend_from_slice(ch.encode_utf16(&mut u16_buf));
        }
        k += 3 * n;
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn global_encode_uri(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = vm.to_utf16(arg_at(args, 0))?;
    encode_uri_impl(vm, &s, false)
}

fn global_encode_uri_component(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let s = vm.to_utf16(arg_at(args, 0))?;
    encode_uri_impl(vm, &s, true)
}

fn global_decode_uri(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = vm.to_utf16(arg_at(args, 0))?;
    decode_uri_impl(vm, &s, false)
}

fn global_decode_uri_component(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _new_target: Val,
) -> Result<Val, Val> {
    let s = vm.to_utf16(arg_at(args, 0))?;
    decode_uri_impl(vm, &s, true)
}

fn global_escape(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = vm.to_utf16(arg_at(args, 0))?;
    let mut out = Vec::with_capacity(s.len());
    for &u in s.iter() {
        let keep = (b'A' as u16..=b'Z' as u16).contains(&u)
            || (b'a' as u16..=b'z' as u16).contains(&u)
            || (b'0' as u16..=b'9' as u16).contains(&u)
            || matches!(u, 0x40 | 0x2A | 0x5F | 0x2B | 0x2D | 0x2E | 0x2F);
        if keep {
            out.push(u);
        } else if u < 256 {
            out.push(b'%' as u16);
            out.push(hex_nibble_upper((u >> 4) as u8));
            out.push(hex_nibble_upper((u & 0xf) as u8));
        } else {
            out.push(b'%' as u16);
            out.push(b'u' as u16);
            out.push(hex_nibble_upper((u >> 12) as u8));
            out.push(hex_nibble_upper(((u >> 8) & 0xf) as u8));
            out.push(hex_nibble_upper(((u >> 4) & 0xf) as u8));
            out.push(hex_nibble_upper((u & 0xf) as u8));
        }
    }
    Ok(vm.alloc_str_utf16(&out))
}

fn global_unescape(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = vm.to_utf16(arg_at(args, 0))?;
    let mut out = Vec::with_capacity(s.len());
    let mut k = 0usize;
    while k < s.len() {
        if s[k] == (b'%' as u16) {
            if k + 5 < s.len() && (s[k + 1] == (b'u' as u16) || s[k + 1] == (b'U' as u16)) {
                if let (Some(a), Some(b), Some(c), Some(d)) = (
                    parse_hex_u16(s[k + 2]),
                    parse_hex_u16(s[k + 3]),
                    parse_hex_u16(s[k + 4]),
                    parse_hex_u16(s[k + 5]),
                ) {
                    let code =
                        ((a as u16) << 12) | ((b as u16) << 8) | ((c as u16) << 4) | (d as u16);
                    out.push(code);
                    k += 6;
                    continue;
                }
            }
            if k + 2 < s.len() {
                if let (Some(a), Some(b)) = (parse_hex_u16(s[k + 1]), parse_hex_u16(s[k + 2])) {
                    out.push(((a << 4) | b) as u16);
                    k += 3;
                    continue;
                }
            }
        }
        out.push(s[k]);
        k += 1;
    }
    Ok(vm.alloc_str_utf16(&out))
}
