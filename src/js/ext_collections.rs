use crate::js::val::*;
use crate::js::vm::*;
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

const PRIV_MAX_BYTE_LEN: u32 = 0xffff_fff0;
const PRIV_BUFFER_OBJ: u32 = 0xffff_fff1;
const MAX_BUFFER_BYTES: usize = 1_073_741_824;

const ALL_TYPED_KINDS: [TypedKind; 12] = [
    TypedKind::Int8,
    TypedKind::Uint8,
    TypedKind::Uint8Clamped,
    TypedKind::Int16,
    TypedKind::Uint16,
    TypedKind::Int32,
    TypedKind::Uint32,
    TypedKind::Float16,
    TypedKind::Float32,
    TypedKind::Float64,
    TypedKind::BigInt64,
    TypedKind::BigUint64,
];

const TA_CTOR_FNS: [NativeFnPtr; 12] = [
    ta_ctor_0,
    ta_ctor_1,
    ta_ctor_2,
    ta_ctor_3,
    ta_ctor_4,
    ta_ctor_5,
    ta_ctor_6,
    ta_ctor_7,
    ta_ctor_8,
    ta_ctor_9,
    ta_ctor_10,
    ta_ctor_11,
];

pub fn init(vm: &mut Vm) {
    init_map_and_set(vm);
    init_weak_collections(vm);
    init_proxy_and_reflect(vm);
    init_buffers_and_views(vm);
}

fn def_method(vm: &mut Vm, target: ObjId, name: &str, len: u16, func: NativeFnPtr) -> ObjId {
    let fid = vm.new_native_fn(name, len, func, false);
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target)
        .upsert_own_prop(PropKey::Atom(atom), PropSlot::Data(val_obj(fid)), PROP_METHOD);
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

fn def_to_string_tag(vm: &mut Vm, target: ObjId, tag: &str) {
    let s = vm.alloc_str_utf8(tag);
    def_sym_prop(vm, target, SYM_TO_STRING_TAG, s, PROP_CONFIGURABLE);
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

fn def_atom_getter(vm: &mut Vm, target: ObjId, name: &str, getter_name: &str, get_fn: NativeFnPtr) {
    let atom = vm.atoms.intern_str(name);
    def_getter(vm, target, PropKey::Atom(atom), getter_name, get_fn, PROP_CONFIGURABLE);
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

fn require_obj(vm: &mut Vm, v: Val) -> Result<ObjId, Val> {
    v.as_obj()
        .ok_or_else(|| vm.err_type("Value is not an object"))
}

fn subclass_proto(
    vm: &mut Vm,
    new_target: Val,
    default_ctor: ObjId,
    default_proto: ObjId,
) -> Result<ObjId, Val> {
    if !new_target.is_undef() && new_target.as_obj() != Some(default_ctor) {
        let p = vm.get_prop_atom(new_target, ATOM_PROTOTYPE)?;
        Ok(p.as_obj().unwrap_or(default_proto))
    } else {
        Ok(default_proto)
    }
}

fn species_return_this(_vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    Ok(this_val)
}

fn species_constructor(vm: &mut Vm, obj_val: Val, default_ctor: ObjId) -> Result<Val, Val> {
    let c = vm.get_prop_atom(obj_val, ATOM_CONSTRUCTOR)?;
    if c.is_undef() {
        return Ok(val_obj(default_ctor));
    }
    if !c.is_obj() {
        return Err(vm.err_type("Constructor property must be an object"));
    }
    let s = vm.get_prop_key(c, PropKey::Sym(SYM_SPECIES))?;
    if s.is_nullish() {
        return Ok(val_obj(default_ctor));
    }
    if vm.is_constructor(s) {
        Ok(s)
    } else {
        Err(vm.err_type("Species constructor is not a constructor"))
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

fn to_index(vm: &mut Vm, v: Val) -> Result<usize, Val> {
    if v.is_undef() {
        return Ok(0);
    }
    let int = to_integer_or_infinity(vm, v)?;
    if int < 0.0 || int > 9007199254740991.0 || !int.is_finite() {
        Err(vm.err_range("Invalid index"))
    } else {
        Ok(int as usize)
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
    vm.obj_mut(o)
        .upsert_own_prop(PropKey::Atom(ATOM_VALUE), PropSlot::Data(value), PROP_DEFAULT);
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

fn for_each_iterable(
    vm: &mut Vm,
    iterable: Val,
    mut f: impl FnMut(&mut Vm, Val) -> Result<(), Val>,
) -> Result<(), Val> {
    let iter_fn = vm.get_prop_key(iterable, PropKey::Sym(SYM_ITERATOR))?;
    if !vm.is_callable(iter_fn) {
        return Err(vm.err_type("Value is not iterable"));
    }
    let iter_obj = vm.call_val(iter_fn, iterable, &[])?;
    if !iter_obj.is_obj() {
        return Err(vm.err_type("Iterator is not an object"));
    }
    let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
    for_each_open_iterator(vm, iter_obj, next_m, &mut f)
}

fn for_each_open_iterator(
    vm: &mut Vm,
    iter_obj: Val,
    next_m: Val,
    f: &mut impl FnMut(&mut Vm, Val) -> Result<(), Val>,
) -> Result<(), Val> {
    loop {
        let step = vm.call_val(next_m, iter_obj, &[])?;
        if !step.is_obj() {
            return Err(vm.err_type("Iterator result is not an object"));
        }
        let done_v = vm.get_prop_atom(step, ATOM_DONE)?;
        if vm.to_boolean(done_v) {
            return Ok(());
        }
        let val = vm.get_prop_atom(step, ATOM_VALUE)?;
        if let Err(e) = f(vm, val) {
            iterator_close_ignore(vm, iter_obj);
            return Err(e);
        }
    }
}

fn init_map_and_set(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;
    let iterator_proto = vm.intrinsics.iterator_proto;

    let map_iter_proto = vm.alloc_obj(JsObject::new(Some(iterator_proto), ObjectKind::Ordinary));
    vm.intrinsics.map_iter_proto = map_iter_proto;
    def_method(vm, map_iter_proto, "next", 0, map_iter_next);
    def_to_string_tag(vm, map_iter_proto, "Map Iterator");

    let map_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.map_proto = map_proto;
    let map_ctor = vm.new_native_fn("Map", 0, map_ctor_fn, true);
    vm.intrinsics.map_ctor = map_ctor;
    link_ctor_proto(vm, map_ctor, map_proto);

    def_method(vm, map_ctor, "groupBy", 2, map_group_by);
    def_getter(
        vm,
        map_ctor,
        PropKey::Sym(SYM_SPECIES),
        "get [Symbol.species]",
        species_return_this,
        PROP_CONFIGURABLE,
    );

    def_method(vm, map_proto, "get", 1, map_get);
    def_method(vm, map_proto, "set", 2, map_set);
    def_method(vm, map_proto, "has", 1, map_has);
    def_method(vm, map_proto, "delete", 1, map_delete);
    def_method(vm, map_proto, "clear", 0, map_clear);
    def_method(vm, map_proto, "forEach", 1, map_for_each);
    def_method(vm, map_proto, "keys", 0, map_keys);
    def_method(vm, map_proto, "values", 0, map_values);
    let map_entries_fn = def_method(vm, map_proto, "entries", 0, map_entries);
    def_sym_prop(vm, map_proto, SYM_ITERATOR, val_obj(map_entries_fn), PROP_METHOD);
    def_getter(
        vm,
        map_proto,
        PropKey::Atom(ATOM_SIZE),
        "get size",
        map_size,
        PROP_CONFIGURABLE,
    );
    def_to_string_tag(vm, map_proto, "Map");
    def_prop(vm, vm.global, "Map", val_obj(map_ctor), PROP_METHOD);

    let set_iter_proto = vm.alloc_obj(JsObject::new(Some(iterator_proto), ObjectKind::Ordinary));
    vm.intrinsics.set_iter_proto = set_iter_proto;
    def_method(vm, set_iter_proto, "next", 0, set_iter_next);
    def_to_string_tag(vm, set_iter_proto, "Set Iterator");

    let set_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.set_proto = set_proto;
    let set_ctor = vm.new_native_fn("Set", 0, set_ctor_fn, true);
    vm.intrinsics.set_ctor = set_ctor;
    link_ctor_proto(vm, set_ctor, set_proto);

    def_getter(
        vm,
        set_ctor,
        PropKey::Sym(SYM_SPECIES),
        "get [Symbol.species]",
        species_return_this,
        PROP_CONFIGURABLE,
    );

    def_method(vm, set_proto, "add", 1, set_add);
    def_method(vm, set_proto, "has", 1, set_has);
    def_method(vm, set_proto, "delete", 1, set_delete);
    def_method(vm, set_proto, "clear", 0, set_clear);
    def_method(vm, set_proto, "forEach", 1, set_for_each);
    let set_values_fn = def_method(vm, set_proto, "values", 0, set_values);
    def_prop(vm, set_proto, "keys", val_obj(set_values_fn), PROP_METHOD);
    def_method(vm, set_proto, "entries", 0, set_entries);
    def_sym_prop(vm, set_proto, SYM_ITERATOR, val_obj(set_values_fn), PROP_METHOD);
    def_getter(
        vm,
        set_proto,
        PropKey::Atom(ATOM_SIZE),
        "get size",
        set_size,
        PROP_CONFIGURABLE,
    );
    def_method(vm, set_proto, "union", 1, set_union);
    def_method(vm, set_proto, "intersection", 1, set_intersection);
    def_method(vm, set_proto, "difference", 1, set_difference);
    def_method(vm, set_proto, "symmetricDifference", 1, set_symmetric_difference);
    def_method(vm, set_proto, "isSubsetOf", 1, set_is_subset_of);
    def_method(vm, set_proto, "isSupersetOf", 1, set_is_superset_of);
    def_method(vm, set_proto, "isDisjointFrom", 1, set_is_disjoint_from);
    def_to_string_tag(vm, set_proto, "Set");
    def_prop(vm, vm.global, "Set", val_obj(set_ctor), PROP_METHOD);
}

fn require_map(vm: &mut Vm, v: Val) -> Result<ObjId, Val> {
    if let Some(oid) = v.as_obj() {
        if matches!(vm.obj(oid).kind, ObjectKind::Map(_)) {
            return Ok(oid);
        }
    }
    Err(vm.err_type("Method Map.prototype called on incompatible receiver"))
}

fn require_set(vm: &mut Vm, v: Val) -> Result<ObjId, Val> {
    if let Some(oid) = v.as_obj() {
        if matches!(vm.obj(oid).kind, ObjectKind::Set(_)) {
            return Ok(oid);
        }
    }
    Err(vm.err_type("Method Set.prototype called on incompatible receiver"))
}

fn map_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Map requires 'new'"));
    }
    let proto = subclass_proto(vm, new_target, vm.intrinsics.map_ctor, vm.intrinsics.map_proto)?;
    let oid = vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::Map(Box::new(OrderedMap::new())),
    ));
    let iterable = arg_at(args, 0);
    if !iterable.is_nullish() {
        let adder = vm.get_prop_atom(val_obj(oid), ATOM_SET)?;
        if !vm.is_callable(adder) {
            return Err(vm.err_type("Map.prototype.set is not a function"));
        }
        for_each_iterable(vm, iterable, |vm, item| {
            if !item.is_obj() {
                return Err(vm.err_type("Iterator value is not an entry object"));
            }
            let k = vm.get_index_with_receiver(item, 0, item)?;
            let v = vm.get_index_with_receiver(item, 1, item)?;
            vm.call_val(adder, val_obj(oid), &[k, v])?;
            Ok(())
        })?;
    }
    Ok(val_obj(oid))
}

fn map_get(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    let mk = vm.map_key(arg_at(args, 0));
    match &vm.obj(oid).kind {
        ObjectKind::Map(m) => Ok(m.get(&mk).unwrap_or(VAL_UNDEFINED)),
        _ => unreachable!(),
    }
}

fn map_set(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    let k = arg_at(args, 0);
    let v = arg_at(args, 1);
    let mk = vm.map_key(k);
    if let ObjectKind::Map(m) = &mut vm.obj_mut(oid).kind {
        m.set(mk, k, v);
    }
    Ok(this_val)
}

fn map_has(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    let mk = vm.map_key(arg_at(args, 0));
    match &vm.obj(oid).kind {
        ObjectKind::Map(m) => Ok(val_bool(m.has(&mk))),
        _ => unreachable!(),
    }
}

fn map_delete(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    let mk = vm.map_key(arg_at(args, 0));
    if let ObjectKind::Map(m) = &mut vm.obj_mut(oid).kind {
        Ok(val_bool(m.delete(&mk)))
    } else {
        unreachable!()
    }
}

fn map_clear(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    if let ObjectKind::Map(m) = &mut vm.obj_mut(oid).kind {
        for slot in &mut m.entries {
            *slot = None;
        }
        m.index.clear();
        m.live_count = 0;
    }
    Ok(VAL_UNDEFINED)
}

fn map_size(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    match &vm.obj(oid).kind {
        ObjectKind::Map(m) => Ok(val_num(m.live_count as f64)),
        _ => unreachable!(),
    }
}

fn map_for_each(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Map.prototype.forEach callback is not a function"));
    }
    let this_arg = arg_at(args, 1);
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(this_val);
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    vm.active_collection_iters.push(oid);
    let res: Result<Val, Val> = (|| {
        let mut i = 0usize;
        loop {
            let pair = match &vm.obj(oid).kind {
                ObjectKind::Map(m) => {
                    if i >= m.entries.len() {
                        break;
                    }
                    m.entries[i].as_ref().map(|(_, k, v)| (*k, *v))
                }
                _ => break,
            };
            i += 1;
            if let Some((k, v)) = pair {
                vm.call_val_unblocked(cb, this_arg, &[v, k, this_val])?;
            }
        }
        Ok(VAL_UNDEFINED)
    })();
    vm.active_collection_iters.pop();
    vm.gc_roots.truncate(root_mark);
    res
}

fn make_map_iter(vm: &mut Vm, this_val: Val, kind: IterKind) -> Result<Val, Val> {
    let oid = require_map(vm, this_val)?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.map_iter_proto),
        ObjectKind::MapIter {
            map: oid,
            cursor: 0,
            kind,
        },
    ))))
}

fn map_keys(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_map_iter(vm, this_val, IterKind::Keys)
}

fn map_values(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_map_iter(vm, this_val, IterKind::Values)
}

fn map_entries(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_map_iter(vm, this_val, IterKind::Entries)
}

fn map_iter_next(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Map Iterator.prototype.next called on non-object"));
    };
    let (map_id, cur_u32, kind) = match vm.obj(oid).kind {
        ObjectKind::MapIter { map, cursor, kind } => (map, cursor, kind),
        _ => return Err(vm.err_type("Incompatible Map Iterator receiver")),
    };
    if cur_u32 == u32::MAX {
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    let mut cur = cur_u32 as usize;
    let found = match &vm.obj(map_id).kind {
        ObjectKind::Map(m) => {
            let mut res = None;
            while cur < m.entries.len() {
                if let Some((_, k, v)) = &m.entries[cur] {
                    res = Some((*k, *v));
                    cur += 1;
                    break;
                }
                cur += 1;
            }
            res
        }
        _ => None,
    };
    if let Some((k, v)) = found {
        if let ObjectKind::MapIter { cursor, .. } = &mut vm.obj_mut(oid).kind {
            *cursor = cur as u32;
        }
        let out = match kind {
            IterKind::Keys => k,
            IterKind::Values => v,
            IterKind::Entries => val_obj(vm.new_array(vec![k, v])),
        };
        Ok(make_iter_result(vm, out, false))
    } else {
        if let ObjectKind::MapIter { cursor, .. } = &mut vm.obj_mut(oid).kind {
            *cursor = u32::MAX;
        }
        Ok(make_iter_result(vm, VAL_UNDEFINED, true))
    }
}

fn map_group_by(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let items = require_object_coercible(vm, arg_at(args, 0))?;
    let cb = arg_at(args, 1);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Map.groupBy callback must be a function"));
    }
    let map_oid = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.map_proto),
        ObjectKind::Map(Box::new(OrderedMap::new())),
    ));
    let mut k = 0usize;
    for_each_iterable(vm, items, |vm, item| {
        if k >= 9007199254740991 {
            return Err(vm.err_type("Too many elements in Map.groupBy"));
        }
        let key = vm.call_val(cb, VAL_UNDEFINED, &[item, val_num(k as f64)])?;
        k += 1;
        let canon_key = if key.as_num() == Some(0.0) {
            val_num(0.0)
        } else {
            key
        };
        let mk = vm.map_key(canon_key);
        let existing_arr = match &vm.obj(map_oid).kind {
            ObjectKind::Map(m) => m.get(&mk),
            _ => None,
        };
        if let Some(arr_v) = existing_arr {
            if let Some(arr_oid) = arr_v.as_obj() {
                let o = vm.obj_mut(arr_oid);
                let elems = o.elements_mut();
                elems.push(item);
                let n = elems.len() as u32;
                if let ObjectKind::Array { len } = &mut o.kind {
                    *len = n;
                }
            }
        } else {
            let arr = vm.new_array(vec![item]);
            if let ObjectKind::Map(m) = &mut vm.obj_mut(map_oid).kind {
                m.set(mk, canon_key, val_obj(arr));
            }
        }
        Ok(())
    })?;
    Ok(val_obj(map_oid))
}

fn set_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Set requires 'new'"));
    }
    let proto = subclass_proto(vm, new_target, vm.intrinsics.set_ctor, vm.intrinsics.set_proto)?;
    let oid = vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::Set(Box::new(OrderedSet::new())),
    ));
    let iterable = arg_at(args, 0);
    if !iterable.is_nullish() {
        let add_atom = vm.atoms.intern_str("add");
        let adder = vm.get_prop_atom(val_obj(oid), add_atom)?;
        if !vm.is_callable(adder) {
            return Err(vm.err_type("Set.prototype.add is not a function"));
        }
        for_each_iterable(vm, iterable, |vm, item| {
            vm.call_val(adder, val_obj(oid), &[item])?;
            Ok(())
        })?;
    }
    Ok(val_obj(oid))
}

fn set_add(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let v = arg_at(args, 0);
    let mk = vm.map_key(v);
    if let ObjectKind::Set(s) = &mut vm.obj_mut(oid).kind {
        s.add(mk, v);
    }
    Ok(this_val)
}

fn set_has(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let mk = vm.map_key(arg_at(args, 0));
    match &vm.obj(oid).kind {
        ObjectKind::Set(s) => Ok(val_bool(s.has(&mk))),
        _ => unreachable!(),
    }
}

fn set_delete(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let mk = vm.map_key(arg_at(args, 0));
    if let ObjectKind::Set(s) = &mut vm.obj_mut(oid).kind {
        Ok(val_bool(s.delete(&mk)))
    } else {
        unreachable!()
    }
}

fn set_clear(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    if let ObjectKind::Set(s) = &mut vm.obj_mut(oid).kind {
        for slot in &mut s.entries {
            *slot = None;
        }
        s.index.clear();
        s.live_count = 0;
    }
    Ok(VAL_UNDEFINED)
}

fn set_size(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    match &vm.obj(oid).kind {
        ObjectKind::Set(s) => Ok(val_num(s.live_count as f64)),
        _ => unreachable!(),
    }
}

fn set_for_each(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Set.prototype.forEach callback is not a function"));
    }
    let this_arg = arg_at(args, 1);
    let root_mark = vm.gc_roots.len();
    vm.gc_roots.push(this_val);
    vm.gc_roots.push(cb);
    vm.gc_roots.push(this_arg);
    vm.active_collection_iters.push(oid);
    let res: Result<Val, Val> = (|| {
        let mut i = 0usize;
        loop {
            let elem = match &vm.obj(oid).kind {
                ObjectKind::Set(s) => {
                    if i >= s.entries.len() {
                        break;
                    }
                    s.entries[i].as_ref().map(|(_, v)| *v)
                }
                _ => break,
            };
            i += 1;
            if let Some(v) = elem {
                vm.call_val_unblocked(cb, this_arg, &[v, v, this_val])?;
            }
        }
        Ok(VAL_UNDEFINED)
    })();
    vm.active_collection_iters.pop();
    vm.gc_roots.truncate(root_mark);
    res
}

fn make_set_iter(vm: &mut Vm, this_val: Val, kind: IterKind) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.set_iter_proto),
        ObjectKind::SetIter {
            set: oid,
            cursor: 0,
            kind,
        },
    ))))
}

fn set_values(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_set_iter(vm, this_val, IterKind::Values)
}

fn set_entries(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_set_iter(vm, this_val, IterKind::Entries)
}

fn set_iter_next(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Set Iterator.prototype.next called on non-object"));
    };
    let (set_id, cur_u32, kind) = match vm.obj(oid).kind {
        ObjectKind::SetIter { set, cursor, kind } => (set, cursor, kind),
        _ => return Err(vm.err_type("Incompatible Set Iterator receiver")),
    };
    if cur_u32 == u32::MAX {
        return Ok(make_iter_result(vm, VAL_UNDEFINED, true));
    }
    let mut cur = cur_u32 as usize;
    let found = match &vm.obj(set_id).kind {
        ObjectKind::Set(s) => {
            let mut res = None;
            while cur < s.entries.len() {
                if let Some((_, v)) = &s.entries[cur] {
                    res = Some(*v);
                    cur += 1;
                    break;
                }
                cur += 1;
            }
            res
        }
        _ => None,
    };
    if let Some(v) = found {
        if let ObjectKind::SetIter { cursor, .. } = &mut vm.obj_mut(oid).kind {
            *cursor = cur as u32;
        }
        let out = match kind {
            IterKind::Keys | IterKind::Values => v,
            IterKind::Entries => val_obj(vm.new_array(vec![v, v])),
        };
        Ok(make_iter_result(vm, out, false))
    } else {
        if let ObjectKind::SetIter { cursor, .. } = &mut vm.obj_mut(oid).kind {
            *cursor = u32::MAX;
        }
        Ok(make_iter_result(vm, VAL_UNDEFINED, true))
    }
}

struct SetRecord {
    obj: Val,
    size: f64,
    has_fn: Val,
    keys_fn: Val,
}

fn get_set_record(vm: &mut Vm, other: Val) -> Result<SetRecord, Val> {
    if !other.is_obj() {
        return Err(vm.err_type("Set operation argument must be an object"));
    }
    let raw_size = vm.get_prop_atom(other, ATOM_SIZE)?;
    let num_size = vm.to_number(raw_size)?;
    if num_size.is_nan() {
        return Err(vm.err_type("Set-like object has NaN size"));
    }
    let int_size = if !num_size.is_finite() {
        num_size
    } else {
        num_size.trunc()
    };
    if int_size < 0.0 {
        return Err(vm.err_range("Set-like object has negative size"));
    }
    let has_fn = vm.get_prop_atom(other, ATOM_HAS)?;
    if !vm.is_callable(has_fn) {
        return Err(vm.err_type("Set-like object 'has' is not callable"));
    }
    let keys_atom = vm.atoms.intern_str("keys");
    let keys_fn = vm.get_prop_atom(other, keys_atom)?;
    if !vm.is_callable(keys_fn) {
        return Err(vm.err_type("Set-like object 'keys' is not callable"));
    }
    Ok(SetRecord {
        obj: other,
        size: int_size,
        has_fn,
        keys_fn,
    })
}

fn clone_ordered_set(vm: &Vm, oid: ObjId) -> OrderedSet {
    let mut out = OrderedSet::new();
    if let ObjectKind::Set(s) = &vm.obj(oid).kind {
        for slot in &s.entries {
            if let Some((mk, v)) = slot {
                out.add(mk.clone(), *v);
            }
        }
    }
    out
}

fn set_live_len(vm: &Vm, oid: ObjId) -> usize {
    match &vm.obj(oid).kind {
        ObjectKind::Set(s) => s.live_count,
        _ => 0,
    }
}

fn alloc_set_obj(vm: &mut Vm, set: OrderedSet) -> Val {
    val_obj(vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.set_proto),
        ObjectKind::Set(Box::new(set)),
    )))
}

fn iter_set_record_keys(
    vm: &mut Vm,
    rec: &SetRecord,
    mut f: impl FnMut(&mut Vm, Val) -> Result<(), Val>,
) -> Result<(), Val> {
    let iter_obj = vm.call_val(rec.keys_fn, rec.obj, &[])?;
    if !iter_obj.is_obj() {
        return Err(vm.err_type("SetRecord keys() did not return an object"));
    }
    let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
    for_each_open_iterator(vm, iter_obj, next_m, &mut f)
}

fn set_union(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    let mut out = clone_ordered_set(vm, oid);
    iter_set_record_keys(vm, &rec, |vm, v| {
        let mk = vm.map_key(v);
        out.add(mk, v);
        Ok(())
    })?;
    Ok(alloc_set_obj(vm, out))
}

fn set_intersection(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    let mut out = OrderedSet::new();
    if (set_live_len(vm, oid) as f64) <= rec.size {
        let mut i = 0usize;
        loop {
            let elem = match &vm.obj(oid).kind {
                ObjectKind::Set(s) => {
                    if i >= s.entries.len() {
                        break;
                    }
                    s.entries[i].as_ref().map(|(_, v)| *v)
                }
                _ => break,
            };
            i += 1;
            if let Some(v) = elem {
                let has_v = vm.call_val(rec.has_fn, rec.obj, &[v])?;
                if vm.to_boolean(has_v) {
                    let mk = vm.map_key(v);
                    out.add(mk, v);
                }
            }
        }
    } else {
        iter_set_record_keys(vm, &rec, |vm, v| {
            let mk = vm.map_key(v);
            let in_this = matches!(&vm.obj(oid).kind, ObjectKind::Set(s) if s.has(&mk));
            if in_this {
                out.add(mk, v);
            }
            Ok(())
        })?;
    }
    Ok(alloc_set_obj(vm, out))
}

fn set_difference(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    let mut out = clone_ordered_set(vm, oid);
    if (set_live_len(vm, oid) as f64) <= rec.size {
        let items: Vec<(MapKey, Val)> = out.entries.iter().flatten().cloned().collect();
        for (mk, v) in items {
            let has_v = vm.call_val(rec.has_fn, rec.obj, &[v])?;
            if vm.to_boolean(has_v) {
                out.delete(&mk);
            }
        }
    } else {
        iter_set_record_keys(vm, &rec, |vm, v| {
            let mk = vm.map_key(v);
            out.delete(&mk);
            Ok(())
        })?;
    }
    Ok(alloc_set_obj(vm, out))
}

fn set_symmetric_difference(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    let mut out = clone_ordered_set(vm, oid);
    iter_set_record_keys(vm, &rec, |vm, v| {
        let mk = vm.map_key(v);
        let in_this = matches!(&vm.obj(oid).kind, ObjectKind::Set(s) if s.has(&mk));
        if in_this {
            out.delete(&mk);
        } else {
            out.add(mk, v);
        }
        Ok(())
    })?;
    Ok(alloc_set_obj(vm, out))
}

fn set_is_subset_of(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    if (set_live_len(vm, oid) as f64) > rec.size {
        return Ok(VAL_FALSE);
    }
    let mut i = 0usize;
    loop {
        let elem = match &vm.obj(oid).kind {
            ObjectKind::Set(s) => {
                if i >= s.entries.len() {
                    break;
                }
                s.entries[i].as_ref().map(|(_, v)| *v)
            }
            _ => break,
        };
        i += 1;
        if let Some(v) = elem {
            let has_v = vm.call_val(rec.has_fn, rec.obj, &[v])?;
            if !vm.to_boolean(has_v) {
                return Ok(VAL_FALSE);
            }
        }
    }
    Ok(VAL_TRUE)
}

fn set_is_superset_of(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    if (set_live_len(vm, oid) as f64) < rec.size {
        return Ok(VAL_FALSE);
    }
    let iter_obj = vm.call_val(rec.keys_fn, rec.obj, &[])?;
    if !iter_obj.is_obj() {
        return Err(vm.err_type("SetRecord keys() did not return an object"));
    }
    let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
    loop {
        let step = vm.call_val(next_m, iter_obj, &[])?;
        if !step.is_obj() {
            return Err(vm.err_type("Iterator result is not an object"));
        }
        let done_v = vm.get_prop_atom(step, ATOM_DONE)?;
        if vm.to_boolean(done_v) {
            return Ok(VAL_TRUE);
        }
        let v = vm.get_prop_atom(step, ATOM_VALUE)?;
        let mk = vm.map_key(v);
        let in_this = matches!(&vm.obj(oid).kind, ObjectKind::Set(s) if s.has(&mk));
        if !in_this {
            iterator_close_ignore(vm, iter_obj);
            return Ok(VAL_FALSE);
        }
    }
}

fn set_is_disjoint_from(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_set(vm, this_val)?;
    let rec = get_set_record(vm, arg_at(args, 0))?;
    if (set_live_len(vm, oid) as f64) <= rec.size {
        let mut i = 0usize;
        loop {
            let elem = match &vm.obj(oid).kind {
                ObjectKind::Set(s) => {
                    if i >= s.entries.len() {
                        break;
                    }
                    s.entries[i].as_ref().map(|(_, v)| *v)
                }
                _ => break,
            };
            i += 1;
            if let Some(v) = elem {
                let has_v = vm.call_val(rec.has_fn, rec.obj, &[v])?;
                if vm.to_boolean(has_v) {
                    return Ok(VAL_FALSE);
                }
            }
        }
        Ok(VAL_TRUE)
    } else {
        let iter_obj = vm.call_val(rec.keys_fn, rec.obj, &[])?;
        if !iter_obj.is_obj() {
            return Err(vm.err_type("SetRecord keys() did not return an object"));
        }
        let next_m = vm.get_prop_atom(iter_obj, ATOM_NEXT)?;
        loop {
            let step = vm.call_val(next_m, iter_obj, &[])?;
            if !step.is_obj() {
                return Err(vm.err_type("Iterator result is not an object"));
            }
            let done_v = vm.get_prop_atom(step, ATOM_DONE)?;
            if vm.to_boolean(done_v) {
                return Ok(VAL_TRUE);
            }
            let v = vm.get_prop_atom(step, ATOM_VALUE)?;
            let mk = vm.map_key(v);
            let in_this = matches!(&vm.obj(oid).kind, ObjectKind::Set(s) if s.has(&mk));
            if in_this {
                iterator_close_ignore(vm, iter_obj);
                return Ok(VAL_FALSE);
            }
        }
    }
}

fn init_weak_collections(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;

    let weakmap_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.weakmap_proto = weakmap_proto;
    let weakmap_ctor = vm.new_native_fn("WeakMap", 0, weakmap_ctor_fn, true);
    vm.intrinsics.weakmap_ctor = weakmap_ctor;
    link_ctor_proto(vm, weakmap_ctor, weakmap_proto);
    def_method(vm, weakmap_proto, "get", 1, weakmap_get);
    def_method(vm, weakmap_proto, "set", 2, weakmap_set);
    def_method(vm, weakmap_proto, "has", 1, weakmap_has);
    def_method(vm, weakmap_proto, "delete", 1, weakmap_delete);
    def_to_string_tag(vm, weakmap_proto, "WeakMap");
    def_prop(vm, vm.global, "WeakMap", val_obj(weakmap_ctor), PROP_METHOD);

    let weakset_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.weakset_proto = weakset_proto;
    let weakset_ctor = vm.new_native_fn("WeakSet", 0, weakset_ctor_fn, true);
    vm.intrinsics.weakset_ctor = weakset_ctor;
    link_ctor_proto(vm, weakset_ctor, weakset_proto);
    def_method(vm, weakset_proto, "add", 1, weakset_add);
    def_method(vm, weakset_proto, "has", 1, weakset_has);
    def_method(vm, weakset_proto, "delete", 1, weakset_delete);
    def_to_string_tag(vm, weakset_proto, "WeakSet");
    def_prop(vm, vm.global, "WeakSet", val_obj(weakset_ctor), PROP_METHOD);

    let weakref_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.weakref_proto = weakref_proto;
    let weakref_ctor = vm.new_native_fn("WeakRef", 1, weakref_ctor_fn, true);
    vm.intrinsics.weakref_ctor = weakref_ctor;
    link_ctor_proto(vm, weakref_ctor, weakref_proto);
    def_method(vm, weakref_proto, "deref", 0, weakref_deref);
    def_to_string_tag(vm, weakref_proto, "WeakRef");
    def_prop(vm, vm.global, "WeakRef", val_obj(weakref_ctor), PROP_METHOD);

    let finreg_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.finreg_proto = finreg_proto;
    let finreg_ctor = vm.new_native_fn("FinalizationRegistry", 1, finreg_ctor_fn, true);
    vm.intrinsics.finreg_ctor = finreg_ctor;
    link_ctor_proto(vm, finreg_ctor, finreg_proto);
    def_method(vm, finreg_proto, "register", 2, finreg_register);
    def_method(vm, finreg_proto, "unregister", 1, finreg_unregister);
    def_to_string_tag(vm, finreg_proto, "FinalizationRegistry");
    def_prop(vm, vm.global, "FinalizationRegistry", val_obj(finreg_ctor), PROP_METHOD);
}

fn require_weakmap(vm: &mut Vm, v: Val) -> Result<ObjId, Val> {
    if let Some(oid) = v.as_obj() {
        if matches!(vm.obj(oid).kind, ObjectKind::WeakMap(_)) {
            return Ok(oid);
        }
    }
    Err(vm.err_type("Incompatible WeakMap receiver"))
}

fn require_weakset(vm: &mut Vm, v: Val) -> Result<ObjId, Val> {
    if let Some(oid) = v.as_obj() {
        if matches!(vm.obj(oid).kind, ObjectKind::WeakSet(_)) {
            return Ok(oid);
        }
    }
    Err(vm.err_type("Incompatible WeakSet receiver"))
}

fn weakmap_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor WeakMap requires 'new'"));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.weakmap_ctor,
        vm.intrinsics.weakmap_proto,
    )?;
    let oid = vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::WeakMap(Box::new(HashMap::new())),
    ));
    let iterable = arg_at(args, 0);
    if !iterable.is_nullish() {
        let adder = vm.get_prop_atom(val_obj(oid), ATOM_SET)?;
        if !vm.is_callable(adder) {
            return Err(vm.err_type("WeakMap.prototype.set is not a function"));
        }
        for_each_iterable(vm, iterable, |vm, item| {
            if !item.is_obj() {
                return Err(vm.err_type("Iterator value is not an entry object"));
            }
            let k = vm.get_index_with_receiver(item, 0, item)?;
            let v = vm.get_index_with_receiver(item, 1, item)?;
            vm.call_val(adder, val_obj(oid), &[k, v])?;
            Ok(())
        })?;
    }
    Ok(val_obj(oid))
}

fn weakmap_get(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakmap(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_UNDEFINED);
    };
    match &vm.obj(oid).kind {
        ObjectKind::WeakMap(m) => Ok(m.get(&koid).copied().unwrap_or(VAL_UNDEFINED)),
        _ => unreachable!(),
    }
}

fn weakmap_set(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakmap(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Err(vm.err_type("Invalid value used as weak map key"));
    };
    let v = arg_at(args, 1);
    if let ObjectKind::WeakMap(m) = &mut vm.obj_mut(oid).kind {
        m.insert(koid, v);
    }
    Ok(this_val)
}

fn weakmap_has(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakmap(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_FALSE);
    };
    match &vm.obj(oid).kind {
        ObjectKind::WeakMap(m) => Ok(val_bool(m.contains_key(&koid))),
        _ => unreachable!(),
    }
}

fn weakmap_delete(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakmap(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_FALSE);
    };
    if let ObjectKind::WeakMap(m) = &mut vm.obj_mut(oid).kind {
        Ok(val_bool(m.remove(&koid).is_some()))
    } else {
        unreachable!()
    }
}

fn weakset_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor WeakSet requires 'new'"));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.weakset_ctor,
        vm.intrinsics.weakset_proto,
    )?;
    let oid = vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::WeakSet(Box::new(HashSet::new())),
    ));
    let iterable = arg_at(args, 0);
    if !iterable.is_nullish() {
        let add_atom = vm.atoms.intern_str("add");
        let adder = vm.get_prop_atom(val_obj(oid), add_atom)?;
        if !vm.is_callable(adder) {
            return Err(vm.err_type("WeakSet.prototype.add is not a function"));
        }
        for_each_iterable(vm, iterable, |vm, item| {
            vm.call_val(adder, val_obj(oid), &[item])?;
            Ok(())
        })?;
    }
    Ok(val_obj(oid))
}

fn weakset_add(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakset(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Err(vm.err_type("Invalid value used in weak set"));
    };
    if let ObjectKind::WeakSet(s) = &mut vm.obj_mut(oid).kind {
        s.insert(koid);
    }
    Ok(this_val)
}

fn weakset_has(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakset(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_FALSE);
    };
    match &vm.obj(oid).kind {
        ObjectKind::WeakSet(s) => Ok(val_bool(s.contains(&koid))),
        _ => unreachable!(),
    }
}

fn weakset_delete(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_weakset(vm, this_val)?;
    let Some(koid) = arg_at(args, 0).as_obj() else {
        return Ok(VAL_FALSE);
    };
    if let ObjectKind::WeakSet(s) = &mut vm.obj_mut(oid).kind {
        Ok(val_bool(s.remove(&koid)))
    } else {
        unreachable!()
    }
}

fn weakref_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor WeakRef requires 'new'"));
    }
    let Some(target) = arg_at(args, 0).as_obj() else {
        return Err(vm.err_type("WeakRef target must be an object"));
    };
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.weakref_ctor,
        vm.intrinsics.weakref_proto,
    )?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::WeakRef(Some(target)),
    ))))
}

fn weakref_deref(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::WeakRef(t) = vm.obj(oid).kind {
            return Ok(t.map_or(VAL_UNDEFINED, val_obj));
        }
    }
    Err(vm.err_type("Incompatible WeakRef receiver"))
}

fn finreg_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor FinalizationRegistry requires 'new'"));
    }
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("FinalizationRegistry cleanup must be callable"));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.finreg_ctor,
        vm.intrinsics.finreg_proto,
    )?;
    let mut o = JsObject::new(Some(proto), ObjectKind::FinalizationRegistry);
    o.privates_mut().push((PRIV_BUFFER_OBJ, PrivateSlot::Field(cb)));
    Ok(val_obj(vm.alloc_obj(o)))
}

fn require_finreg(vm: &mut Vm, v: Val) -> Result<ObjId, Val> {
    if let Some(oid) = v.as_obj() {
        if matches!(vm.obj(oid).kind, ObjectKind::FinalizationRegistry) {
            return Ok(oid);
        }
    }
    Err(vm.err_type("Incompatible FinalizationRegistry receiver"))
}

fn finreg_register(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_finreg(vm, this_val)?;
    let target = arg_at(args, 0);
    let held = arg_at(args, 1);
    let token = arg_at(args, 2);
    if !target.is_obj() {
        return Err(vm.err_type("FinalizationRegistry target must be an object"));
    }
    if vm.same_value(target, held) {
        return Err(vm.err_type("FinalizationRegistry target and heldValue cannot be the same"));
    }
    if !token.is_undef() {
        if !token.is_obj() {
            return Err(vm.err_type("FinalizationRegistry unregisterToken must be an object"));
        }
        vm.obj_mut(oid).elements_mut().push(token);
    }
    Ok(VAL_UNDEFINED)
}

fn finreg_unregister(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let oid = require_finreg(vm, this_val)?;
    let token = arg_at(args, 0);
    if !token.is_obj() {
        return Err(vm.err_type("FinalizationRegistry unregisterToken must be an object"));
    }
    let elems = vm.obj_mut(oid).take_elements();
    let mut removed = false;
    let mut kept = Vec::with_capacity(elems.len());
    for e in elems {
        if vm.same_value(e, token) {
            removed = true;
        } else {
            kept.push(e);
        }
    }
    vm.obj_mut(oid).set_elements(kept);
    Ok(val_bool(removed))
}

fn init_proxy_and_reflect(vm: &mut Vm) {
    let proxy_ctor = vm.new_native_fn("Proxy", 2, proxy_ctor_fn, true);
    def_method(vm, proxy_ctor, "revocable", 2, proxy_revocable);
    def_prop(vm, vm.global, "Proxy", val_obj(proxy_ctor), PROP_METHOD);

    let reflect = vm.new_ordinary();
    def_method(vm, reflect, "apply", 3, reflect_apply);
    def_method(vm, reflect, "construct", 2, reflect_construct);
    def_method(vm, reflect, "defineProperty", 3, reflect_define_property);
    def_method(vm, reflect, "deleteProperty", 2, reflect_delete_property);
    def_method(vm, reflect, "get", 2, reflect_get);
    def_method(
        vm,
        reflect,
        "getOwnPropertyDescriptor",
        2,
        reflect_get_own_property_descriptor,
    );
    def_method(vm, reflect, "getPrototypeOf", 1, reflect_get_prototype_of);
    def_method(vm, reflect, "has", 2, reflect_has);
    def_method(vm, reflect, "isExtensible", 1, reflect_is_extensible);
    def_method(vm, reflect, "ownKeys", 1, reflect_own_keys);
    def_method(vm, reflect, "preventExtensions", 1, reflect_prevent_extensions);
    def_method(vm, reflect, "set", 3, reflect_set);
    def_method(vm, reflect, "setPrototypeOf", 2, reflect_set_prototype_of);
    def_to_string_tag(vm, reflect, "Reflect");
    def_prop(vm, vm.global, "Reflect", val_obj(reflect), PROP_METHOD);
}

fn create_proxy(vm: &mut Vm, target: Val, handler: Val) -> Result<ObjId, Val> {
    let Some(tid) = target.as_obj() else {
        return Err(vm.err_type("Cannot create proxy with a non-object as target or handler"));
    };
    let Some(hid) = handler.as_obj() else {
        return Err(vm.err_type("Cannot create proxy with a non-object as target or handler"));
    };
    Ok(vm.alloc_obj(JsObject::new(
        None,
        ObjectKind::Proxy(Box::new(ProxyData {
            target: Some(tid),
            handler: Some(hid),
        })),
    )))
}

fn proxy_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Proxy requires 'new'"));
    }
    let pid = create_proxy(vm, arg_at(args, 0), arg_at(args, 1))?;
    Ok(val_obj(pid))
}

fn proxy_revocable(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let pid = create_proxy(vm, arg_at(args, 0), arg_at(args, 1))?;
    let revoke = vm.new_builtin_closure(BuiltinClosure::ProxyRevoke { proxy: pid }, 0);
    let res = vm.new_ordinary();
    def_prop(vm, res, "proxy", val_obj(pid), PROP_DEFAULT);
    def_prop(vm, res, "revoke", val_obj(revoke), PROP_DEFAULT);
    Ok(val_obj(res))
}

fn create_list_from_array_like(vm: &mut Vm, v: Val) -> Result<Vec<Val>, Val> {
    let oid = require_obj(vm, v)?;
    let len_v = vm.get_prop_atom(val_obj(oid), ATOM_LENGTH)?;
    let len = vm.to_length(len_v)?;
    let mut out = Vec::with_capacity(len.min(1024));
    for i in 0..len {
        out.push(vm.get_index_with_receiver(val_obj(oid), i as u32, val_obj(oid))?);
    }
    Ok(out)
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
        let b = vm.to_boolean(res);
        let expected = is_extensible_obj(vm, t)?;
        if b != expected {
            return Err(vm.err_type("'isExtensible' on proxy: trap result does not reflect extensibility of proxy target"));
        }
        return Ok(b);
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
        let b = vm.to_boolean(res);
        if b && is_extensible_obj(vm, t)? {
            return Err(vm.err_type("'preventExtensions' on proxy: trap returned truish but the proxy target is extensible"));
        }
        return Ok(b);
    }
    vm.ensure_all_fn_props(oid);
    vm.obj_mut(oid).extensible = false;
    Ok(true)
}

fn reflect_apply(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let target = arg_at(args, 0);
    if !vm.is_callable(target) {
        return Err(vm.err_type("Reflect.apply requires a callable target"));
    }
    let arg_list = create_list_from_array_like(vm, arg_at(args, 2))?;
    vm.call_val_unblocked(target, arg_at(args, 1), &arg_list)
}

fn reflect_construct(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let target = arg_at(args, 0);
    if !vm.is_constructor(target) {
        return Err(vm.err_type("Reflect.construct target is not a constructor"));
    }
    let nt = if args.len() >= 3 { args[2] } else { target };
    if !vm.is_constructor(nt) {
        return Err(vm.err_type("Reflect.construct newTarget is not a constructor"));
    }
    let arg_list = create_list_from_array_like(vm, arg_at(args, 1))?;
    vm.construct_val_unblocked(target, &arg_list, nt)
}

fn reflect_define_property(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    let pk = vm.to_prop_key(arg_at(args, 1))?;
    let kv = vm.prop_key_to_val(pk);
    let desc_val = arg_at(args, 2);
    let did = require_obj(vm, desc_val)?;
    if let ObjectKind::TypedArray(ta) = &vm.obj(tid).kind {
        let (buf, kind, byte_offset, len) = (ta.buf, ta.kind, ta.byte_offset, ta.len);
        if let Ok(idx) = vm.to_prop_key_or_index(kv)? {
            let has_value = vm.has_atom_on_obj(did, ATOM_VALUE)?;
            let has_writable = vm.has_atom_on_obj(did, ATOM_WRITABLE)?;
            let has_get = vm.has_atom_on_obj(did, ATOM_GET)?;
            let has_set = vm.has_atom_on_obj(did, ATOM_SET)?;
            let has_enum = vm.has_atom_on_obj(did, ATOM_ENUMERABLE)?;
            let has_conf = vm.has_atom_on_obj(did, ATOM_CONFIGURABLE)?;
            if (has_get || has_set) && (has_value || has_writable) {
                return Err(vm.err_type("Invalid property descriptor"));
            }
            if has_get {
                let g = vm.get_prop_atom(desc_val, ATOM_GET)?;
                if !g.is_undef() && !vm.is_callable(g) {
                    return Err(vm.err_type("Getter must be a function"));
                }
            }
            if has_set {
                let s = vm.get_prop_atom(desc_val, ATOM_SET)?;
                if !s.is_undef() && !vm.is_callable(s) {
                    return Err(vm.err_type("Setter must be a function"));
                }
            }
            if buf_is_detached(vm, buf) || (idx as usize) >= len || has_get || has_set {
                return Ok(VAL_FALSE);
            }
            if has_conf {
                let cv = vm.get_prop_atom(desc_val, ATOM_CONFIGURABLE)?;
                if !vm.to_boolean(cv) {
                    return Ok(VAL_FALSE);
                }
            }
            if has_enum {
                let ev = vm.get_prop_atom(desc_val, ATOM_ENUMERABLE)?;
                if !vm.to_boolean(ev) {
                    return Ok(VAL_FALSE);
                }
            }
            if has_writable {
                let wv = vm.get_prop_atom(desc_val, ATOM_WRITABLE)?;
                if !vm.to_boolean(wv) {
                    return Ok(VAL_FALSE);
                }
            }
            if has_value {
                let v = vm.get_prop_atom(desc_val, ATOM_VALUE)?;
                vm.set_typed_elem(buf, kind, byte_offset, len, idx as usize, v)?;
            }
            return Ok(VAL_TRUE);
        }
    }
    let ok = vm.define_property_from_desc(tid, kv, desc_val, false)?;
    Ok(val_bool(ok))
}

fn reflect_delete_property(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    Ok(val_bool(vm.delete_property(val_obj(tid), arg_at(args, 1), false)?))
}

fn reflect_get(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    let recv = if args.len() >= 3 { args[2] } else { val_obj(tid) };
    match vm.to_prop_key_or_index(arg_at(args, 1))? {
        Ok(idx) => vm.get_index_with_receiver(val_obj(tid), idx, recv),
        Err(pk) => vm.get_prop_key_with_receiver(val_obj(tid), pk, recv),
    }
}

fn reflect_get_own_property_descriptor(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _nt: Val,
) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    vm.get_own_property_descriptor_obj(tid, arg_at(args, 1))
}

fn reflect_get_prototype_of(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    Ok(vm.get_prototype_of(tid)?.map_or(VAL_NULL, val_obj))
}

fn reflect_has(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    Ok(val_bool(vm.has_property(tid, arg_at(args, 1))?))
}

fn reflect_is_extensible(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    Ok(val_bool(is_extensible_obj(vm, tid)?))
}

fn reflect_own_keys(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    let keys = vm.own_property_keys(tid)?;
    Ok(val_obj(vm.new_array(keys)))
}

fn reflect_prevent_extensions(
    vm: &mut Vm,
    _this_val: Val,
    args: &[Val],
    _nt: Val,
) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    Ok(val_bool(prevent_extensions_obj(vm, tid)?))
}

fn reflect_set(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    let val = arg_at(args, 2);
    let recv = if args.len() >= 4 { args[3] } else { val_obj(tid) };
    let ok = match vm.to_prop_key_or_index(arg_at(args, 1))? {
        Ok(idx) => vm.set_index_with_receiver(val_obj(tid), idx, val, recv, false)?,
        Err(pk) => vm.set_prop_key_with_receiver(val_obj(tid), pk, val, recv, false)?,
    };
    Ok(val_bool(ok))
}

fn reflect_set_prototype_of(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let tid = require_obj(vm, arg_at(args, 0))?;
    let p_val = arg_at(args, 1);
    let proto = if p_val.is_null() {
        None
    } else if let Some(pid) = p_val.as_obj() {
        Some(pid)
    } else {
        return Err(vm.err_type("Object prototype may only be an Object or null"));
    };
    Ok(val_bool(vm.set_prototype_of(tid, proto)?))
}

fn init_buffers_and_views(vm: &mut Vm) {
    let object_proto = vm.intrinsics.object_proto;

    let ab_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.arraybuffer_proto = ab_proto;
    let ab_ctor = vm.new_native_fn("ArrayBuffer", 1, ab_ctor_fn, true);
    vm.intrinsics.arraybuffer_ctor = ab_ctor;
    link_ctor_proto(vm, ab_ctor, ab_proto);
    def_method(vm, ab_ctor, "isView", 1, ab_is_view);
    def_getter(
        vm,
        ab_ctor,
        PropKey::Sym(SYM_SPECIES),
        "get [Symbol.species]",
        species_return_this,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        ab_proto,
        PropKey::Atom(ATOM_BYTE_LENGTH),
        "get byteLength",
        ab_byte_length,
        PROP_CONFIGURABLE,
    );
    def_atom_getter(vm, ab_proto, "detached", "get detached", ab_detached);
    def_atom_getter(
        vm,
        ab_proto,
        "maxByteLength",
        "get maxByteLength",
        ab_max_byte_length,
    );
    def_atom_getter(vm, ab_proto, "resizable", "get resizable", ab_resizable);
    def_method(vm, ab_proto, "slice", 2, ab_slice);
    def_method(vm, ab_proto, "resize", 1, ab_resize);
    def_method(vm, ab_proto, "transfer", 0, ab_transfer_preserve);
    def_method(vm, ab_proto, "transferToFixedLength", 0, ab_transfer_fixed);
    def_to_string_tag(vm, ab_proto, "ArrayBuffer");
    def_prop(vm, vm.global, "ArrayBuffer", val_obj(ab_ctor), PROP_METHOD);

    let sab_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.sharedarraybuffer_proto = sab_proto;
    let sab_ctor = vm.new_native_fn("SharedArrayBuffer", 1, sab_ctor_fn, true);
    vm.intrinsics.sharedarraybuffer_ctor = sab_ctor;
    link_ctor_proto(vm, sab_ctor, sab_proto);
    def_getter(
        vm,
        sab_ctor,
        PropKey::Sym(SYM_SPECIES),
        "get [Symbol.species]",
        species_return_this,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        sab_proto,
        PropKey::Atom(ATOM_BYTE_LENGTH),
        "get byteLength",
        sab_byte_length,
        PROP_CONFIGURABLE,
    );
    def_method(vm, sab_proto, "slice", 2, sab_slice);
    def_to_string_tag(vm, sab_proto, "SharedArrayBuffer");
    def_prop(vm, vm.global, "SharedArrayBuffer", val_obj(sab_ctor), PROP_METHOD);

    let dv_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.dataview_proto = dv_proto;
    let dv_ctor = vm.new_native_fn("DataView", 1, dv_ctor_fn, true);
    vm.intrinsics.dataview_ctor = dv_ctor;
    link_ctor_proto(vm, dv_ctor, dv_proto);
    def_getter(
        vm,
        dv_proto,
        PropKey::Atom(ATOM_BUFFER),
        "get buffer",
        dv_buffer,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        dv_proto,
        PropKey::Atom(ATOM_BYTE_LENGTH),
        "get byteLength",
        dv_byte_length,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        dv_proto,
        PropKey::Atom(ATOM_BYTE_OFFSET),
        "get byteOffset",
        dv_byte_offset,
        PROP_CONFIGURABLE,
    );
    def_method(vm, dv_proto, "getInt8", 1, dv_get_i8);
    def_method(vm, dv_proto, "getUint8", 1, dv_get_u8);
    def_method(vm, dv_proto, "getInt16", 1, dv_get_i16);
    def_method(vm, dv_proto, "getUint16", 1, dv_get_u16);
    def_method(vm, dv_proto, "getInt32", 1, dv_get_i32);
    def_method(vm, dv_proto, "getUint32", 1, dv_get_u32);
    def_method(vm, dv_proto, "getFloat16", 1, dv_get_f16);
    def_method(vm, dv_proto, "getFloat32", 1, dv_get_f32);
    def_method(vm, dv_proto, "getFloat64", 1, dv_get_f64);
    def_method(vm, dv_proto, "getBigInt64", 1, dv_get_bi64);
    def_method(vm, dv_proto, "getBigUint64", 1, dv_get_bu64);
    def_method(vm, dv_proto, "setInt8", 2, dv_set_i8);
    def_method(vm, dv_proto, "setUint8", 2, dv_set_u8);
    def_method(vm, dv_proto, "setInt16", 2, dv_set_i16);
    def_method(vm, dv_proto, "setUint16", 2, dv_set_u16);
    def_method(vm, dv_proto, "setInt32", 2, dv_set_i32);
    def_method(vm, dv_proto, "setUint32", 2, dv_set_u32);
    def_method(vm, dv_proto, "setFloat16", 2, dv_set_f16);
    def_method(vm, dv_proto, "setFloat32", 2, dv_set_f32);
    def_method(vm, dv_proto, "setFloat64", 2, dv_set_f64);
    def_method(vm, dv_proto, "setBigInt64", 2, dv_set_bi64);
    def_method(vm, dv_proto, "setBigUint64", 2, dv_set_bu64);
    def_to_string_tag(vm, dv_proto, "DataView");
    def_prop(vm, vm.global, "DataView", val_obj(dv_ctor), PROP_METHOD);

    let ta_proto = vm.alloc_obj(JsObject::new(Some(object_proto), ObjectKind::Ordinary));
    vm.intrinsics.typed_array_proto = ta_proto;
    let ta_ctor = vm.new_native_fn("TypedArray", 0, ta_base_ctor_fn, true);
    vm.intrinsics.typed_array_ctor = ta_ctor;
    link_ctor_proto(vm, ta_ctor, ta_proto);
    def_method(vm, ta_ctor, "from", 1, ta_static_from);
    def_method(vm, ta_ctor, "of", 0, ta_static_of);
    def_getter(
        vm,
        ta_ctor,
        PropKey::Sym(SYM_SPECIES),
        "get [Symbol.species]",
        species_return_this,
        PROP_CONFIGURABLE,
    );

    def_getter(
        vm,
        ta_proto,
        PropKey::Atom(ATOM_BUFFER),
        "get buffer",
        ta_buffer,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        ta_proto,
        PropKey::Atom(ATOM_BYTE_LENGTH),
        "get byteLength",
        ta_byte_length,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        ta_proto,
        PropKey::Atom(ATOM_BYTE_OFFSET),
        "get byteOffset",
        ta_byte_offset,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        ta_proto,
        PropKey::Atom(ATOM_LENGTH),
        "get length",
        ta_length,
        PROP_CONFIGURABLE,
    );
    def_getter(
        vm,
        ta_proto,
        PropKey::Sym(SYM_TO_STRING_TAG),
        "get [Symbol.toStringTag]",
        ta_to_string_tag,
        PROP_CONFIGURABLE,
    );

    def_method(vm, ta_proto, "set", 1, ta_set);
    def_method(vm, ta_proto, "subarray", 2, ta_subarray);
    def_method(vm, ta_proto, "slice", 2, ta_slice);
    def_method(vm, ta_proto, "fill", 1, ta_fill);
    def_method(vm, ta_proto, "copyWithin", 2, ta_copy_within);
    def_method(vm, ta_proto, "at", 1, ta_at);
    def_method(vm, ta_proto, "forEach", 1, ta_for_each);
    def_method(vm, ta_proto, "map", 1, ta_map);
    def_method(vm, ta_proto, "filter", 1, ta_filter);
    def_method(vm, ta_proto, "every", 1, ta_every);
    def_method(vm, ta_proto, "some", 1, ta_some);
    def_method(vm, ta_proto, "find", 1, ta_find);
    def_method(vm, ta_proto, "findIndex", 1, ta_find_index);
    def_method(vm, ta_proto, "findLast", 1, ta_find_last);
    def_method(vm, ta_proto, "findLastIndex", 1, ta_find_last_index);
    def_method(vm, ta_proto, "reduce", 1, ta_reduce);
    def_method(vm, ta_proto, "reduceRight", 1, ta_reduce_right);
    def_method(vm, ta_proto, "indexOf", 1, ta_index_of);
    def_method(vm, ta_proto, "lastIndexOf", 1, ta_last_index_of);
    def_method(vm, ta_proto, "includes", 1, ta_includes);
    def_method(vm, ta_proto, "join", 1, ta_join);
    def_method(vm, ta_proto, "reverse", 0, ta_reverse);
    def_method(vm, ta_proto, "sort", 1, ta_sort);
    def_method(vm, ta_proto, "toReversed", 0, ta_to_reversed);
    def_method(vm, ta_proto, "toSorted", 1, ta_to_sorted);
    def_method(vm, ta_proto, "with", 2, ta_with);
    def_method(vm, ta_proto, "toLocaleString", 0, ta_to_locale_string);
    def_method(vm, ta_proto, "entries", 0, ta_entries);
    def_method(vm, ta_proto, "keys", 0, ta_keys);
    let ta_values_fn = def_method(vm, ta_proto, "values", 0, ta_values);
    def_sym_prop(vm, ta_proto, SYM_ITERATOR, val_obj(ta_values_fn), PROP_METHOD);
    if let Ok(arr_to_str) = vm.get_prop_atom(val_obj(vm.intrinsics.array_proto), ATOM_TO_STRING) {
        if arr_to_str.is_obj() {
            vm.obj_mut(ta_proto).upsert_own_prop(
                PropKey::Atom(ATOM_TO_STRING),
                PropSlot::Data(arr_to_str),
                PROP_METHOD,
            );
        }
    }

    for (i, kind) in ALL_TYPED_KINDS.iter().copied().enumerate() {
        let sub_proto = vm.alloc_obj(JsObject::new(Some(ta_proto), ObjectKind::Ordinary));
        let sub_ctor = vm.new_native_fn(kind.name(), 3, TA_CTOR_FNS[i], true);
        vm.obj_mut(sub_ctor).set_proto(Some(ta_ctor));
        link_ctor_proto(vm, sub_ctor, sub_proto);
        let bpe = val_num(kind.elem_size() as f64);
        def_prop(vm, sub_ctor, "BYTES_PER_ELEMENT", bpe, 0);
        def_prop(vm, sub_proto, "BYTES_PER_ELEMENT", bpe, 0);
        vm.intrinsics.typed_protos[i] = sub_proto;
        vm.intrinsics.typed_ctors[i] = sub_ctor;
        def_prop(vm, vm.global, kind.name(), val_obj(sub_ctor), PROP_METHOD);
    }
}

#[inline]
fn buf_is_detached(vm: &Vm, buf_id: BufId) -> bool {
    vm.buffers
        .get(buf_id as usize)
        .and_then(|b| b.as_ref())
        .is_none_or(|b| b.detached)
}

#[inline]
fn buf_byte_len(vm: &Vm, buf_id: BufId) -> usize {
    vm.buffers
        .get(buf_id as usize)
        .and_then(|b| b.as_ref())
        .map_or(0, |b| if b.detached { 0 } else { b.byte_len })
}

fn ab_max_byte_len(vm: &Vm, oid: ObjId) -> Option<usize> {
    vm.obj(oid)
        .privates()
        .iter()
        .find(|(id, _)| *id == PRIV_MAX_BYTE_LEN)
        .and_then(|(_, slot)| match slot {
            PrivateSlot::Field(v) => v.as_num().map(|n| n as usize),
            _ => None,
        })
}

fn set_view_buffer_obj(obj: &mut JsObject, buf_oid: ObjId) {
    obj.privates_mut()
        .push((PRIV_BUFFER_OBJ, PrivateSlot::Field(val_obj(buf_oid))));
}

fn get_or_init_view_buffer_obj(vm: &mut Vm, view_oid: ObjId, buf_id: BufId) -> Val {
    for (id, slot) in vm.obj(view_oid).privates() {
        if *id == PRIV_BUFFER_OBJ {
            if let PrivateSlot::Field(v) = slot {
                return *v;
            }
        }
    }
    let ab_oid = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.arraybuffer_proto),
        ObjectKind::ArrayBuffer(buf_id),
    ));
    set_view_buffer_obj(vm.obj_mut(view_oid), ab_oid);
    val_obj(ab_oid)
}

fn require_ab(vm: &mut Vm, v: Val) -> Result<(ObjId, BufId), Val> {
    if let Some(oid) = v.as_obj() {
        if let ObjectKind::ArrayBuffer(buf_id) = vm.obj(oid).kind {
            return Ok((oid, buf_id));
        }
    }
    Err(vm.err_type("Method ArrayBuffer.prototype called on incompatible receiver"))
}

fn ab_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor ArrayBuffer requires 'new'"));
    }
    let byte_len = to_index(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    let mut max_byte_len = None;
    if opts.is_obj() {
        let max_atom = vm.atoms.intern_str("maxByteLength");
        let mv = vm.get_prop_atom(opts, max_atom)?;
        if !mv.is_undef() {
            let m = to_index(vm, mv)?;
            if byte_len > m || m > MAX_BUFFER_BYTES {
                return Err(vm.err_range("Invalid ArrayBuffer maxByteLength"));
            }
            max_byte_len = Some(m);
        }
    }
    if byte_len > MAX_BUFFER_BYTES {
        return Err(vm.err_range("Invalid array buffer length"));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.arraybuffer_ctor,
        vm.intrinsics.arraybuffer_proto,
    )?;
    let buf_id = vm.alloc_buffer(AlignedBuffer::new(byte_len));
    let mut obj = JsObject::new(Some(proto), ObjectKind::ArrayBuffer(buf_id));
    if let Some(m) = max_byte_len {
        obj.privates_mut()
            .push((PRIV_MAX_BYTE_LEN, PrivateSlot::Field(val_num(m as f64))));
    }
    Ok(val_obj(vm.alloc_obj(obj)))
}

fn ab_is_view(vm: &mut Vm, _this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let ok = arg_at(args, 0).as_obj().is_some_and(|oid| {
        matches!(
            vm.obj(oid).kind,
            ObjectKind::TypedArray(_) | ObjectKind::DataView(_)
        )
    });
    Ok(val_bool(ok))
}

fn ab_byte_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf_id) = require_ab(vm, this_val)?;
    Ok(val_num(buf_byte_len(vm, buf_id) as f64))
}

fn ab_detached(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf_id) = require_ab(vm, this_val)?;
    Ok(val_bool(buf_is_detached(vm, buf_id)))
}

fn ab_resizable(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _) = require_ab(vm, this_val)?;
    Ok(val_bool(ab_max_byte_len(vm, oid).is_some()))
}

fn ab_max_byte_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf_id) = require_ab(vm, this_val)?;
    if buf_is_detached(vm, buf_id) {
        return Ok(val_num(0.0));
    }
    let len = ab_max_byte_len(vm, oid).unwrap_or_else(|| buf_byte_len(vm, buf_id));
    Ok(val_num(len as f64))
}

fn ab_resize(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf_id) = require_ab(vm, this_val)?;
    let Some(max_len) = ab_max_byte_len(vm, oid) else {
        return Err(vm.err_type("ArrayBuffer is not resizable"));
    };
    let new_len = to_index(vm, arg_at(args, 0))?;
    if buf_is_detached(vm, buf_id) {
        return Err(vm.err_type("Cannot resize a detached ArrayBuffer"));
    }
    if new_len > max_len {
        return Err(vm.err_range("newLength exceeds maxByteLength"));
    }
    if let Some(Some(buf)) = vm.buffers.get_mut(buf_id as usize) {
        let old_len = buf.byte_len;
        if new_len < old_len {
            buf.as_bytes_mut()[new_len..old_len].fill(0);
            buf.words.truncate(new_len.div_ceil(8));
            if buf.words.capacity() > buf.words.len() * 2 + 16 {
                buf.words.shrink_to_fit();
            }
            buf.byte_len = new_len;
        } else if new_len > old_len {
            let new_words = new_len.div_ceil(8);
            if new_words > buf.words.len() {
                buf.words.resize(new_words, 0);
            }
            buf.byte_len = new_len;
            buf.as_bytes_mut()[old_len..new_len].fill(0);
        }
    }
    Ok(VAL_UNDEFINED)
}

fn ab_slice(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf_id) = require_ab(vm, this_val)?;
    if buf_is_detached(vm, buf_id) {
        return Err(vm.err_type("Cannot slice a detached ArrayBuffer"));
    }
    let len = buf_byte_len(vm, buf_id);
    let first = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let end_arg = arg_at(args, 1);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    let new_len = fin.saturating_sub(first);
    let ctor = species_constructor(vm, this_val, vm.intrinsics.arraybuffer_ctor)?;
    let new_val = vm.construct_val(ctor, &[val_num(new_len as f64)], ctor)?;
    let (new_oid, dst_buf_id) = require_ab(vm, new_val)?;
    if new_oid == oid {
        return Err(vm.err_type("ArrayBuffer species returned same buffer"));
    }
    if buf_is_detached(vm, dst_buf_id) || buf_byte_len(vm, dst_buf_id) < new_len {
        return Err(vm.err_type("ArrayBuffer species buffer is detached or too small"));
    }
    if buf_is_detached(vm, buf_id) || first + new_len > buf_byte_len(vm, buf_id) {
        return Err(vm.err_type("Source ArrayBuffer became detached during slice"));
    }
    if new_len > 0 {
        let tmp = vm.buffers[buf_id as usize].as_ref().unwrap().as_bytes()[first..first + new_len]
            .to_vec();
        vm.buffers[dst_buf_id as usize]
            .as_mut()
            .unwrap()
            .as_bytes_mut()[..new_len]
            .copy_from_slice(&tmp);
    }
    Ok(new_val)
}

fn ab_transfer_impl(
    vm: &mut Vm,
    this_val: Val,
    new_len_arg: Val,
    preserve_resizable: bool,
) -> Result<Val, Val> {
    let (oid, buf_id) = require_ab(vm, this_val)?;
    let new_len_opt = if new_len_arg.is_undef() {
        None
    } else {
        Some(to_index(vm, new_len_arg)?)
    };
    if buf_is_detached(vm, buf_id) {
        return Err(vm.err_type("Cannot transfer a detached ArrayBuffer"));
    }
    let cur_len = buf_byte_len(vm, buf_id);
    let new_byte_len = new_len_opt.unwrap_or(cur_len);
    if new_byte_len > MAX_BUFFER_BYTES {
        return Err(vm.err_range("Invalid array buffer length"));
    }
    let new_max = if preserve_resizable {
        ab_max_byte_len(vm, oid)
    } else {
        None
    };
    if let Some(m) = new_max {
        if new_byte_len > m {
            return Err(vm.err_range("newByteLength exceeds maxByteLength"));
        }
    }
    let old_aligned = vm.buffers[buf_id as usize].as_mut().unwrap().detach();
    let new_aligned = if new_byte_len == old_aligned.byte_len {
        old_aligned
    } else {
        let mut b = AlignedBuffer::new(new_byte_len);
        let copy_n = new_byte_len.min(old_aligned.byte_len);
        if copy_n > 0 {
            b.as_bytes_mut()[..copy_n].copy_from_slice(&old_aligned.as_bytes()[..copy_n]);
        }
        b
    };
    let new_buf_id = vm.alloc_buffer(new_aligned);
    let mut obj = JsObject::new(
        Some(vm.intrinsics.arraybuffer_proto),
        ObjectKind::ArrayBuffer(new_buf_id),
    );
    if let Some(m) = new_max {
        obj.privates_mut()
            .push((PRIV_MAX_BYTE_LEN, PrivateSlot::Field(val_num(m as f64))));
    }
    Ok(val_obj(vm.alloc_obj(obj)))
}

fn ab_transfer_preserve(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    ab_transfer_impl(vm, this_val, arg_at(args, 0), true)
}

fn ab_transfer_fixed(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    ab_transfer_impl(vm, this_val, arg_at(args, 0), false)
}

fn require_sab(vm: &mut Vm, v: Val) -> Result<(ObjId, BufId), Val> {
    if let Some(oid) = v.as_obj() {
        if let ObjectKind::SharedArrayBuffer(buf_id) = vm.obj(oid).kind {
            return Ok((oid, buf_id));
        }
    }
    Err(vm.err_type("Method SharedArrayBuffer.prototype called on incompatible receiver"))
}

fn sab_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor SharedArrayBuffer requires 'new'"));
    }
    let byte_len = to_index(vm, arg_at(args, 0))?;
    if byte_len > MAX_BUFFER_BYTES {
        return Err(vm.err_range("Invalid SharedArrayBuffer length"));
    }
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.sharedarraybuffer_ctor,
        vm.intrinsics.sharedarraybuffer_proto,
    )?;
    let buf_id = vm.alloc_buffer(AlignedBuffer::new(byte_len));
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::SharedArrayBuffer(buf_id),
    ))))
}

fn sab_byte_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf_id) = require_sab(vm, this_val)?;
    Ok(val_num(buf_byte_len(vm, buf_id) as f64))
}

fn sab_slice(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf_id) = require_sab(vm, this_val)?;
    let len = buf_byte_len(vm, buf_id);
    let first = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let end_arg = arg_at(args, 1);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    let new_len = fin.saturating_sub(first);
    let ctor = species_constructor(vm, this_val, vm.intrinsics.sharedarraybuffer_ctor)?;
    let new_val = vm.construct_val(ctor, &[val_num(new_len as f64)], ctor)?;
    let (new_oid, dst_buf_id) = require_sab(vm, new_val)?;
    if new_oid == oid || buf_byte_len(vm, dst_buf_id) < new_len {
        return Err(vm.err_type("Invalid SharedArrayBuffer species result"));
    }
    if new_len > 0 {
        let tmp = vm.buffers[buf_id as usize].as_ref().unwrap().as_bytes()[first..first + new_len]
            .to_vec();
        vm.buffers[dst_buf_id as usize]
            .as_mut()
            .unwrap()
            .as_bytes_mut()[..new_len]
            .copy_from_slice(&tmp);
    }
    Ok(new_val)
}

fn extract_any_buffer(vm: &mut Vm, v: Val) -> Result<(ObjId, BufId), Val> {
    if let Some(oid) = v.as_obj() {
        match vm.obj(oid).kind {
            ObjectKind::ArrayBuffer(b) | ObjectKind::SharedArrayBuffer(b) => return Ok((oid, b)),
            _ => {}
        }
    }
    Err(vm.err_type("First argument must be an ArrayBuffer or SharedArrayBuffer"))
}

fn require_dv(vm: &mut Vm, v: Val) -> Result<(ObjId, BufId, usize, usize), Val> {
    if let Some(oid) = v.as_obj() {
        if let ObjectKind::DataView(dv) = &vm.obj(oid).kind {
            return Ok((oid, dv.buf, dv.byte_offset, dv.byte_len));
        }
    }
    Err(vm.err_type("Incompatible DataView receiver"))
}

fn dv_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor DataView requires 'new'"));
    }
    let (buf_oid, buf_id) = extract_any_buffer(vm, arg_at(args, 0))?;
    let offset = to_index(vm, arg_at(args, 1))?;
    if buf_is_detached(vm, buf_id) {
        return Err(vm.err_type("Cannot construct DataView from detached ArrayBuffer"));
    }
    let blen = buf_byte_len(vm, buf_id);
    if offset > blen {
        return Err(vm.err_range("Start offset is outside the bounds of the buffer"));
    }
    let len_arg = arg_at(args, 2);
    let view_len = if len_arg.is_undef() {
        blen - offset
    } else {
        let l = to_index(vm, len_arg)?;
        if offset.checked_add(l).is_none_or(|end| end > blen) {
            return Err(vm.err_range("Invalid DataView length"));
        }
        l
    };
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.dataview_ctor,
        vm.intrinsics.dataview_proto,
    )?;
    if buf_is_detached(vm, buf_id) || offset + view_len > buf_byte_len(vm, buf_id) {
        return Err(vm.err_type("ArrayBuffer detached or shrunk during DataView construction"));
    }
    let mut obj = JsObject::new(
        Some(proto),
        ObjectKind::DataView(Box::new(DataViewData {
            buf: buf_id,
            byte_offset: offset,
            byte_len: view_len,
        })),
    );
    set_view_buffer_obj(&mut obj, buf_oid);
    Ok(val_obj(vm.alloc_obj(obj)))
}

fn dv_buffer(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf_id, _, _) = require_dv(vm, this_val)?;
    Ok(get_or_init_view_buffer_obj(vm, oid, buf_id))
}

fn dv_byte_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf_id, byte_offset, byte_len) = require_dv(vm, this_val)?;
    if buf_is_detached(vm, buf_id) || byte_offset + byte_len > buf_byte_len(vm, buf_id) {
        return Err(vm.err_type("DataView buffer is detached or out of bounds"));
    }
    Ok(val_num(byte_len as f64))
}

fn dv_byte_offset(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf_id, byte_offset, byte_len) = require_dv(vm, this_val)?;
    if buf_is_detached(vm, buf_id) || byte_offset + byte_len > buf_byte_len(vm, buf_id) {
        return Err(vm.err_type("DataView buffer is detached or out of bounds"));
    }
    Ok(val_num(byte_offset as f64))
}

fn f16_bits_to_f64(bits: u16) -> f64 {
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
            return if sign != 0 {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        return f64::NAN;
    }
    let f64_exp = ((exp - 15 + 1023) as u64) << 52;
    let f64_frac = frac << 42;
    f64::from_bits((sign << 63) | f64_exp | f64_frac)
}

fn f64_to_f16_bits(n: f64) -> u16 {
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

fn bigint_to_u64_wrapping(b: &BigInt) -> u64 {
    let modulus = BigInt::from(1u128 << 64);
    let rem = ((b % &modulus) + &modulus) % &modulus;
    rem.to_u64().unwrap_or(0)
}

fn dv_get(vm: &mut Vm, this_val: Val, args: &[Val], kind: TypedKind) -> Result<Val, Val> {
    let (_, buf_id, byte_offset, view_len) = require_dv(vm, this_val)?;
    let idx = to_index(vm, arg_at(args, 0))?;
    let le = vm.to_boolean(arg_at(args, 1));
    if buf_is_detached(vm, buf_id) || byte_offset + view_len > buf_byte_len(vm, buf_id) {
        return Err(vm.err_type("DataView buffer is detached or out of bounds"));
    }
    let esz = kind.elem_size();
    if idx.checked_add(esz).is_none_or(|end| end > view_len) {
        return Err(vm.err_range("Offset is outside the bounds of the DataView"));
    }
    let off = byte_offset + idx;
    let mut raw = [0u8; 8];
    raw[..esz].copy_from_slice(
        &vm.buffers[buf_id as usize].as_ref().unwrap().as_bytes()[off..off + esz],
    );
    match kind {
        TypedKind::Int8 => Ok(val_num(raw[0] as i8 as f64)),
        TypedKind::Uint8 | TypedKind::Uint8Clamped => Ok(val_num(raw[0] as f64)),
        TypedKind::Int16 => {
            let b = [raw[0], raw[1]];
            let n = if le { i16::from_le_bytes(b) } else { i16::from_be_bytes(b) };
            Ok(val_num(n as f64))
        }
        TypedKind::Uint16 => {
            let b = [raw[0], raw[1]];
            let n = if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
            Ok(val_num(n as f64))
        }
        TypedKind::Float16 => {
            let b = [raw[0], raw[1]];
            let bits = if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
            Ok(val_num(f16_bits_to_f64(bits)))
        }
        TypedKind::Int32 => {
            let b = [raw[0], raw[1], raw[2], raw[3]];
            let n = if le { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) };
            Ok(val_num(n as f64))
        }
        TypedKind::Uint32 => {
            let b = [raw[0], raw[1], raw[2], raw[3]];
            let n = if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) };
            Ok(val_num(n as f64))
        }
        TypedKind::Float32 => {
            let b = [raw[0], raw[1], raw[2], raw[3]];
            let n = if le { f32::from_le_bytes(b) } else { f32::from_be_bytes(b) };
            Ok(val_num(n as f64))
        }
        TypedKind::Float64 => {
            let n = if le { f64::from_le_bytes(raw) } else { f64::from_be_bytes(raw) };
            Ok(val_num(n))
        }
        TypedKind::BigInt64 => {
            let n = if le { i64::from_le_bytes(raw) } else { i64::from_be_bytes(raw) };
            Ok(vm.alloc_bigint(BigInt::from(n)))
        }
        TypedKind::BigUint64 => {
            let n = if le { u64::from_le_bytes(raw) } else { u64::from_be_bytes(raw) };
            Ok(vm.alloc_bigint(BigInt::from(n)))
        }
    }
}

fn dv_set(vm: &mut Vm, this_val: Val, args: &[Val], kind: TypedKind) -> Result<Val, Val> {
    let (_, buf_id, byte_offset, view_len) = require_dv(vm, this_val)?;
    let idx = to_index(vm, arg_at(args, 0))?;
    let is_big = matches!(kind, TypedKind::BigInt64 | TypedKind::BigUint64);
    let big_v = if is_big {
        Some(vm.to_bigint_val(arg_at(args, 1))?)
    } else {
        None
    };
    let num_v = if is_big {
        0.0
    } else {
        vm.to_number(arg_at(args, 1))?
    };
    let le = vm.to_boolean(arg_at(args, 2));
    if buf_is_detached(vm, buf_id) || byte_offset + view_len > buf_byte_len(vm, buf_id) {
        return Err(vm.err_type("DataView buffer is detached or out of bounds"));
    }
    let esz = kind.elem_size();
    if idx.checked_add(esz).is_none_or(|end| end > view_len) {
        return Err(vm.err_range("Offset is outside the bounds of the DataView"));
    }
    let off = byte_offset + idx;
    let dst = &mut vm.buffers[buf_id as usize]
        .as_mut()
        .unwrap()
        .as_bytes_mut()[off..off + esz];
    match kind {
        TypedKind::Int8 | TypedKind::Uint8 | TypedKind::Uint8Clamped => {
            dst[0] = f64_to_int32(num_v) as u8;
        }
        TypedKind::Int16 => {
            let v = f64_to_int32(num_v) as i16;
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::Uint16 => {
            let v = f64_to_int32(num_v) as u16;
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::Float16 => {
            let v = f64_to_f16_bits(num_v);
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::Int32 => {
            let v = f64_to_int32(num_v);
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::Uint32 => {
            let v = f64_to_int32(num_v) as u32;
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::Float32 => {
            let v = num_v as f32;
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::Float64 => {
            dst.copy_from_slice(&if le { num_v.to_le_bytes() } else { num_v.to_be_bytes() });
        }
        TypedKind::BigInt64 => {
            let v = bigint_to_u64_wrapping(big_v.as_ref().unwrap()) as i64;
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
        TypedKind::BigUint64 => {
            let v = bigint_to_u64_wrapping(big_v.as_ref().unwrap());
            dst.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
        }
    }
    Ok(VAL_UNDEFINED)
}

fn dv_get_i8(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Int8) }
fn dv_get_u8(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Uint8) }
fn dv_get_i16(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Int16) }
fn dv_get_u16(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Uint16) }
fn dv_get_i32(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Int32) }
fn dv_get_u32(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Uint32) }
fn dv_get_f16(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Float16) }
fn dv_get_f32(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Float32) }
fn dv_get_f64(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::Float64) }
fn dv_get_bi64(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::BigInt64) }
fn dv_get_bu64(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_get(vm, t, a, TypedKind::BigUint64) }

fn dv_set_i8(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Int8) }
fn dv_set_u8(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Uint8) }
fn dv_set_i16(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Int16) }
fn dv_set_u16(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Uint16) }
fn dv_set_i32(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Int32) }
fn dv_set_u32(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Uint32) }
fn dv_set_f16(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Float16) }
fn dv_set_f32(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Float32) }
fn dv_set_f64(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::Float64) }
fn dv_set_bi64(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::BigInt64) }
fn dv_set_bu64(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> { dv_set(vm, t, a, TypedKind::BigUint64) }

#[inline]
fn kind_index(kind: TypedKind) -> usize {
    match kind {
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
    }
}

fn ta_base_ctor_fn(vm: &mut Vm, _t: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    Err(vm.err_type("Abstract class TypedArray not directly constructable"))
}

fn ta_ctor_0(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Int8, t, a, nt) }
fn ta_ctor_1(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Uint8, t, a, nt) }
fn ta_ctor_2(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Uint8Clamped, t, a, nt) }
fn ta_ctor_3(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Int16, t, a, nt) }
fn ta_ctor_4(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Uint16, t, a, nt) }
fn ta_ctor_5(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Int32, t, a, nt) }
fn ta_ctor_6(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Uint32, t, a, nt) }
fn ta_ctor_7(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Float16, t, a, nt) }
fn ta_ctor_8(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Float32, t, a, nt) }
fn ta_ctor_9(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::Float64, t, a, nt) }
fn ta_ctor_10(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::BigInt64, t, a, nt) }
fn ta_ctor_11(vm: &mut Vm, t: Val, a: &[Val], nt: Val) -> Result<Val, Val> { ta_construct(vm, TypedKind::BigUint64, t, a, nt) }

fn alloc_fresh_ta(
    vm: &mut Vm,
    proto: ObjId,
    kind: TypedKind,
    len: usize,
) -> Result<(ObjId, BufId), Val> {
    let byte_len = len
        .checked_mul(kind.elem_size())
        .filter(|&b| b <= MAX_BUFFER_BYTES)
        .ok_or_else(|| vm.err_range("Invalid typed array length"))?;
    let buf_id = vm.alloc_buffer(AlignedBuffer::new(byte_len));
    let ab_oid = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.arraybuffer_proto),
        ObjectKind::ArrayBuffer(buf_id),
    ));
    let mut obj = JsObject::new(
        Some(proto),
        ObjectKind::TypedArray(Box::new(TypedArrayData {
            buf: buf_id,
            kind,
            byte_offset: 0,
            len,
        })),
    );
    set_view_buffer_obj(&mut obj, ab_oid);
    Ok((vm.alloc_obj(obj), buf_id))
}

fn ta_construct(
    vm: &mut Vm,
    kind: TypedKind,
    _this_val: Val,
    args: &[Val],
    new_target: Val,
) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("TypedArray constructor requires 'new'"));
    }
    let kidx = kind_index(kind);
    let proto = subclass_proto(
        vm,
        new_target,
        vm.intrinsics.typed_ctors[kidx],
        vm.intrinsics.typed_protos[kidx],
    )?;
    let esz = kind.elem_size();
    if args.is_empty() {
        let (oid, _) = alloc_fresh_ta(vm, proto, kind, 0)?;
        return Ok(val_obj(oid));
    }
    let first = args[0];
    let Some(src_oid) = first.as_obj() else {
        let len = to_index(vm, first)?;
        let (oid, _) = alloc_fresh_ta(vm, proto, kind, len)?;
        return Ok(val_obj(oid));
    };
    let src_kind_info = match &vm.obj(src_oid).kind {
        ObjectKind::ArrayBuffer(buf_id) | ObjectKind::SharedArrayBuffer(buf_id) => Some(Ok(*buf_id)),
        ObjectKind::TypedArray(ta) => Some(Err((ta.buf, ta.kind, ta.byte_offset, ta.len))),
        _ => None,
    };
    match src_kind_info {
        Some(Ok(buf_id)) => {
            let offset = to_index(vm, arg_at(args, 1))?;
            if offset % esz != 0 {
                return Err(vm.err_range("Start offset of TypedArray must be a multiple of BYTES_PER_ELEMENT"));
            }
            let len_arg = arg_at(args, 2);
            let new_len_opt = if len_arg.is_undef() {
                None
            } else {
                Some(to_index(vm, len_arg)?)
            };
            if buf_is_detached(vm, buf_id) {
                return Err(vm.err_type("Cannot construct TypedArray on detached ArrayBuffer"));
            }
            let blen = buf_byte_len(vm, buf_id);
            let len = if let Some(nl) = new_len_opt {
                let span = nl
                    .checked_mul(esz)
                    .ok_or_else(|| vm.err_range("Invalid typed array length"))?;
                if offset.checked_add(span).is_none_or(|end| end > blen) {
                    return Err(vm.err_range("Invalid typed array length"));
                }
                nl
            } else {
                if offset > blen || (blen - offset) % esz != 0 {
                    return Err(vm.err_range("Byte length of ArrayBuffer must be a multiple of BYTES_PER_ELEMENT"));
                }
                (blen - offset) / esz
            };
            let mut obj = JsObject::new(
                Some(proto),
                ObjectKind::TypedArray(Box::new(TypedArrayData {
                    buf: buf_id,
                    kind,
                    byte_offset: offset,
                    len,
                })),
            );
            set_view_buffer_obj(&mut obj, src_oid);
            Ok(val_obj(vm.alloc_obj(obj)))
        }
        Some(Err((src_buf, src_kind, src_off, src_len))) => {
            if buf_is_detached(vm, src_buf)
                || src_off + src_len * src_kind.elem_size() > buf_byte_len(vm, src_buf)
            {
                return Err(vm.err_type("Source TypedArray buffer is detached"));
            }
            let (dst_oid, dst_buf) = alloc_fresh_ta(vm, proto, kind, src_len)?;
            if src_kind == kind {
                let byte_span = src_len * esz;
                if byte_span > 0 {
                    let bytes = vm.buffers[src_buf as usize].as_ref().unwrap().as_bytes()
                        [src_off..src_off + byte_span]
                        .to_vec();
                    vm.buffers[dst_buf as usize]
                        .as_mut()
                        .unwrap()
                        .as_bytes_mut()[..byte_span]
                        .copy_from_slice(&bytes);
                }
            } else {
                for i in 0..src_len {
                    let v = vm.get_typed_elem(src_buf, src_kind, src_off, src_len, i);
                    vm.set_typed_elem(dst_buf, kind, 0, src_len, i, v)?;
                }
            }
            Ok(val_obj(dst_oid))
        }
        None => {
            let iter_fn = vm.get_prop_key(first, PropKey::Sym(SYM_ITERATOR))?;
            if !iter_fn.is_nullish() {
                if !vm.is_callable(iter_fn) {
                    return Err(vm.err_type("Symbol.iterator is not a function"));
                }
                let mut vals = Vec::new();
                for_each_iterable(vm, first, |_vm, v| {
                    vals.push(v);
                    Ok(())
                })?;
                let len = vals.len();
                let (dst_oid, dst_buf) = alloc_fresh_ta(vm, proto, kind, len)?;
                for (i, v) in vals.into_iter().enumerate() {
                    vm.set_typed_elem(dst_buf, kind, 0, len, i, v)?;
                }
                Ok(val_obj(dst_oid))
            } else {
                let len_v = vm.get_prop_atom(first, ATOM_LENGTH)?;
                let len = vm.to_length(len_v)?;
                let (dst_oid, dst_buf) = alloc_fresh_ta(vm, proto, kind, len)?;
                for i in 0..len {
                    let v = vm.get_index_with_receiver(first, i as u32, first)?;
                    vm.set_typed_elem(dst_buf, kind, 0, len, i, v)?;
                }
                Ok(val_obj(dst_oid))
            }
        }
    }
}

fn require_ta_raw(vm: &mut Vm, v: Val) -> Result<(ObjId, BufId, TypedKind, usize, usize), Val> {
    if let Some(oid) = v.as_obj() {
        if let ObjectKind::TypedArray(ta) = &vm.obj(oid).kind {
            return Ok((oid, ta.buf, ta.kind, ta.byte_offset, ta.len));
        }
    }
    Err(vm.err_type("Receiver is not a TypedArray"))
}

fn ta_is_out_of_bounds(vm: &Vm, buf: BufId, kind: TypedKind, byte_offset: usize, len: usize) -> bool {
    buf_is_detached(vm, buf) || byte_offset + len * kind.elem_size() > buf_byte_len(vm, buf)
}

fn require_ta(vm: &mut Vm, v: Val) -> Result<(ObjId, BufId, TypedKind, usize, usize), Val> {
    let info = require_ta_raw(vm, v)?;
    if ta_is_out_of_bounds(vm, info.1, info.2, info.3, info.4) {
        return Err(vm.err_type("TypedArray buffer is detached or out of bounds"));
    }
    Ok(info)
}

fn ta_get_elem_or_undef(vm: &mut Vm, oid: ObjId, idx: usize) -> Val {
    let ta_info = match &vm.obj(oid).kind {
        ObjectKind::TypedArray(ta) => Some((ta.buf, ta.kind, ta.byte_offset, ta.len)),
        _ => None,
    };
    if let Some((buf, kind, byte_offset, len)) = ta_info {
        if !ta_is_out_of_bounds(vm, buf, kind, byte_offset, len) && idx < len {
            return vm.get_typed_elem(buf, kind, byte_offset, len, idx);
        }
    }
    VAL_UNDEFINED
}

fn ta_set_elem_checked(vm: &mut Vm, oid: ObjId, idx: usize, val: Val) -> Result<(), Val> {
    let ta_info = match &vm.obj(oid).kind {
        ObjectKind::TypedArray(ta) => Some((ta.buf, ta.kind, ta.byte_offset, ta.len)),
        _ => None,
    };
    if let Some((buf, kind, byte_offset, len)) = ta_info {
        vm.set_typed_elem(buf, kind, byte_offset, len, idx, val)?;
    }
    Ok(())
}

fn typed_array_create(
    vm: &mut Vm,
    ctor: Val,
    args: &[Val],
    min_len: Option<usize>,
) -> Result<(ObjId, BufId, TypedKind, usize, usize), Val> {
    if !vm.is_constructor(ctor) {
        return Err(vm.err_type("TypedArray constructor expected"));
    }
    let res = vm.construct_val(ctor, args, ctor)?;
    let info = require_ta(vm, res)?;
    if let Some(req) = min_len {
        if info.4 < req {
            return Err(vm.err_type("Derived TypedArray constructor created array that is too small"));
        }
    }
    Ok(info)
}

fn typed_array_species_create(
    vm: &mut Vm,
    exemplar_oid: ObjId,
    exemplar_kind: TypedKind,
    args: &[Val],
    min_len: Option<usize>,
) -> Result<(ObjId, BufId, TypedKind, usize, usize), Val> {
    let default_ctor = vm.intrinsics.typed_ctors[kind_index(exemplar_kind)];
    let ctor = species_constructor(vm, val_obj(exemplar_oid), default_ctor)?;
    typed_array_create(vm, ctor, args, min_len)
}

fn ta_static_of(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let len = args.len();
    let (oid, ..) = typed_array_create(vm, this_val, &[val_num(len as f64)], Some(len))?;
    for (i, &v) in args.iter().enumerate() {
        ta_set_elem_checked(vm, oid, i, v)?;
    }
    Ok(val_obj(oid))
}

fn ta_static_from(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !vm.is_constructor(this_val) {
        return Err(vm.err_type("TypedArray.from requires 'this' to be a constructor"));
    }
    let src = require_object_coercible(vm, arg_at(args, 0))?;
    let mapfn = arg_at(args, 1);
    let this_arg = arg_at(args, 2);
    let mapping = if mapfn.is_undef() {
        false
    } else if !vm.is_callable(mapfn) {
        return Err(vm.err_type("TypedArray.from mapFn must be a function"));
    } else {
        true
    };
    let iter_fn = vm.get_prop_key(src, PropKey::Sym(SYM_ITERATOR))?;
    if !iter_fn.is_nullish() {
        if !vm.is_callable(iter_fn) {
            return Err(vm.err_type("Symbol.iterator is not a function"));
        }
        let mut values = Vec::new();
        for_each_iterable(vm, src, |_vm, v| {
            values.push(v);
            Ok(())
        })?;
        let len = values.len();
        let (oid, ..) = typed_array_create(vm, this_val, &[val_num(len as f64)], Some(len))?;
        for (k, v) in values.into_iter().enumerate() {
            let mapped = if mapping {
                vm.call_val(mapfn, this_arg, &[v, val_num(k as f64)])?
            } else {
                v
            };
            ta_set_elem_checked(vm, oid, k, mapped)?;
        }
        Ok(val_obj(oid))
    } else {
        let arr_like = vm.to_object(src)?;
        let len_v = vm.get_prop_atom(val_obj(arr_like), ATOM_LENGTH)?;
        let len = vm.to_length(len_v)?;
        let (oid, ..) = typed_array_create(vm, this_val, &[val_num(len as f64)], Some(len))?;
        for k in 0..len {
            let v = vm.get_index_with_receiver(val_obj(arr_like), k as u32, val_obj(arr_like))?;
            let mapped = if mapping {
                vm.call_val(mapfn, this_arg, &[v, val_num(k as f64)])?
            } else {
                v
            };
            ta_set_elem_checked(vm, oid, k, mapped)?;
        }
        Ok(val_obj(oid))
    }
}

fn ta_buffer(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf, ..) = require_ta_raw(vm, this_val)?;
    Ok(get_or_init_view_buffer_obj(vm, oid, buf))
}

fn ta_byte_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf, kind, byte_offset, len) = require_ta_raw(vm, this_val)?;
    if ta_is_out_of_bounds(vm, buf, kind, byte_offset, len) {
        return Ok(val_num(0.0));
    }
    Ok(val_num((len * kind.elem_size()) as f64))
}

fn ta_byte_offset(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf, kind, byte_offset, len) = require_ta_raw(vm, this_val)?;
    if ta_is_out_of_bounds(vm, buf, kind, byte_offset, len) {
        return Ok(val_num(0.0));
    }
    Ok(val_num(byte_offset as f64))
}

fn ta_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf, kind, byte_offset, len) = require_ta_raw(vm, this_val)?;
    if ta_is_out_of_bounds(vm, buf, kind, byte_offset, len) {
        return Ok(val_num(0.0));
    }
    Ok(val_num(len as f64))
}

fn ta_to_string_tag(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::TypedArray(ta) = &vm.obj(oid).kind {
            let name = ta.kind.name();
            return Ok(vm.alloc_str_utf8(name));
        }
    }
    Ok(VAL_UNDEFINED)
}

fn ta_set(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (dst_oid, ..) = require_ta_raw(vm, this_val)?;
    let target_offset_f = to_integer_or_infinity(vm, arg_at(args, 1))?;
    if target_offset_f < 0.0 {
        return Err(vm.err_range("TypedArray.prototype.set offset out of bounds"));
    }
    let (_, dst_buf, dst_kind, dst_off, dst_len) = require_ta(vm, val_obj(dst_oid))?;
    let src = arg_at(args, 0);
    if let Some(src_oid) = src.as_obj() {
        let src_ta = match &vm.obj(src_oid).kind {
            ObjectKind::TypedArray(ta) => Some((ta.buf, ta.kind, ta.byte_offset, ta.len)),
            _ => None,
        };
        if let Some((src_buf, src_kind, src_off, src_len)) = src_ta {
            if ta_is_out_of_bounds(vm, src_buf, src_kind, src_off, src_len) {
                return Err(vm.err_type("Source TypedArray buffer is detached"));
            }
            if !target_offset_f.is_finite()
                || (target_offset_f as usize)
                    .checked_add(src_len)
                    .is_none_or(|end| end > dst_len)
            {
                return Err(vm.err_range("Source TypedArray is too large"));
            }
            let dst_idx = target_offset_f as usize;
            let dst_esz = dst_kind.elem_size();
            if src_kind == dst_kind {
                let byte_span = src_len * dst_esz;
                if byte_span > 0 {
                    if src_buf == dst_buf {
                        vm.buffers[dst_buf as usize]
                            .as_mut()
                            .unwrap()
                            .as_bytes_mut()
                            .copy_within(src_off..src_off + byte_span, dst_off + dst_idx * dst_esz);
                    } else {
                        let tmp = vm.buffers[src_buf as usize].as_ref().unwrap().as_bytes()
                            [src_off..src_off + byte_span]
                            .to_vec();
                        let dst_start = dst_off + dst_idx * dst_esz;
                        vm.buffers[dst_buf as usize]
                            .as_mut()
                            .unwrap()
                            .as_bytes_mut()[dst_start..dst_start + byte_span]
                            .copy_from_slice(&tmp);
                    }
                }
            } else {
                let mut vals = Vec::with_capacity(src_len);
                for i in 0..src_len {
                    vals.push(vm.get_typed_elem(src_buf, src_kind, src_off, src_len, i));
                }
                for (i, v) in vals.into_iter().enumerate() {
                    vm.set_typed_elem(dst_buf, dst_kind, dst_off, dst_len, dst_idx + i, v)?;
                }
            }
            return Ok(VAL_UNDEFINED);
        }
    }
    let src_obj = vm.to_object(src)?;
    let src_len_v = vm.get_prop_atom(val_obj(src_obj), ATOM_LENGTH)?;
    let src_len = vm.to_length(src_len_v)?;
    if !target_offset_f.is_finite()
        || (target_offset_f as usize)
            .checked_add(src_len)
            .is_none_or(|end| end > dst_len)
    {
        return Err(vm.err_range("Source array is too large"));
    }
    let dst_idx = target_offset_f as usize;
    for i in 0..src_len {
        let v = vm.get_index_with_receiver(val_obj(src_obj), i as u32, val_obj(src_obj))?;
        ta_set_elem_checked(vm, dst_oid, dst_idx + i, v)?;
    }
    Ok(VAL_UNDEFINED)
}

fn ta_subarray(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf, kind, byte_offset, len) = require_ta_raw(vm, this_val)?;
    let buf_val = get_or_init_view_buffer_obj(vm, oid, buf);
    let live_len = if ta_is_out_of_bounds(vm, buf, kind, byte_offset, len) {
        0
    } else {
        len
    };
    let begin_idx = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, live_len);
    let end_arg = arg_at(args, 1);
    let end_idx = if end_arg.is_undef() {
        live_len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, live_len)
    };
    let new_len = end_idx.saturating_sub(begin_idx);
    let begin_byte_offset = byte_offset + begin_idx * kind.elem_size();
    let (sub_oid, ..) = typed_array_species_create(
        vm,
        oid,
        kind,
        &[
            buf_val,
            val_num(begin_byte_offset as f64),
            val_num(new_len as f64),
        ],
        None,
    )?;
    Ok(val_obj(sub_oid))
}

fn ta_slice(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, src_buf, src_kind, src_off, src_len) = require_ta(vm, this_val)?;
    let k = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, src_len);
    let end_arg = arg_at(args, 1);
    let fin = if end_arg.is_undef() {
        src_len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, src_len)
    };
    let count = fin.saturating_sub(k);
    let (dst_oid, dst_buf, dst_kind, dst_off, dst_len) =
        typed_array_species_create(vm, oid, src_kind, &[val_num(count as f64)], Some(count))?;
    if count > 0 {
        if ta_is_out_of_bounds(vm, src_buf, src_kind, src_off, src_len) {
            return Err(vm.err_type("Source TypedArray detached during slice"));
        }
        if src_kind == dst_kind && src_buf != dst_buf {
            let esz = src_kind.elem_size();
            let byte_span = count * esz;
            let s_start = src_off + k * esz;
            let tmp = vm.buffers[src_buf as usize].as_ref().unwrap().as_bytes()
                [s_start..s_start + byte_span]
                .to_vec();
            vm.buffers[dst_buf as usize]
                .as_mut()
                .unwrap()
                .as_bytes_mut()[dst_off..dst_off + byte_span]
                .copy_from_slice(&tmp);
        } else {
            for i in 0..count {
                let v = vm.get_typed_elem(src_buf, src_kind, src_off, src_len, k + i);
                vm.set_typed_elem(dst_buf, dst_kind, dst_off, dst_len, i, v)?;
            }
        }
    }
    Ok(val_obj(dst_oid))
}

fn ta_fill(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, _, kind, _, len) = require_ta(vm, this_val)?;
    let converted = if matches!(kind, TypedKind::BigInt64 | TypedKind::BigUint64) {
        let b = vm.to_bigint_val(arg_at(args, 0))?;
        vm.alloc_bigint((*b).clone())
    } else {
        val_num(vm.to_number(arg_at(args, 0))?)
    };
    let k = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 1))?, len);
    let end_arg = arg_at(args, 2);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    let (_, buf, kind, byte_offset, cur_len) = require_ta(vm, this_val)?;
    let limit = fin.min(cur_len);
    for i in k..limit {
        vm.set_typed_elem(buf, kind, byte_offset, cur_len, i, converted)?;
    }
    Ok(this_val)
}

fn ta_copy_within(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, _, _, _, len) = require_ta(vm, this_val)?;
    let to = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 0))?, len);
    let from = clamp_relative_index(to_integer_or_infinity(vm, arg_at(args, 1))?, len);
    let end_arg = arg_at(args, 2);
    let fin = if end_arg.is_undef() {
        len
    } else {
        clamp_relative_index(to_integer_or_infinity(vm, end_arg)?, len)
    };
    let count = fin.saturating_sub(from).min(len.saturating_sub(to));
    if count > 0 {
        let (_, buf, kind, byte_offset, _) = require_ta(vm, this_val)?;
        let esz = kind.elem_size();
        let src_start = byte_offset + from * esz;
        let dst_start = byte_offset + to * esz;
        vm.buffers[buf as usize]
            .as_mut()
            .unwrap()
            .as_bytes_mut()
            .copy_within(src_start..src_start + count * esz, dst_start);
    }
    Ok(this_val)
}

fn ta_at(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let rel = to_integer_or_infinity(vm, arg_at(args, 0))?;
    let k = if rel >= 0.0 { rel } else { (len as f64) + rel };
    if k < 0.0 || k >= (len as f64) {
        return Ok(VAL_UNDEFINED);
    }
    Ok(ta_get_elem_or_undef(vm, oid, k as usize))
}

fn ta_for_each(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let this_arg = arg_at(args, 1);
    for i in 0..len {
        let v = ta_get_elem_or_undef(vm, oid, i);
        vm.call_val(cb, this_arg, &[v, val_num(i as f64), val_obj(oid)])?;
    }
    Ok(VAL_UNDEFINED)
}

fn ta_map(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, kind, _, len) = require_ta(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let this_arg = arg_at(args, 1);
    let (dst_oid, ..) =
        typed_array_species_create(vm, oid, kind, &[val_num(len as f64)], Some(len))?;
    for i in 0..len {
        let v = ta_get_elem_or_undef(vm, oid, i);
        let mapped = vm.call_val(cb, this_arg, &[v, val_num(i as f64), val_obj(oid)])?;
        ta_set_elem_checked(vm, dst_oid, i, mapped)?;
    }
    Ok(val_obj(dst_oid))
}

fn ta_filter(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, kind, _, len) = require_ta(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let this_arg = arg_at(args, 1);
    let mut kept = Vec::new();
    for i in 0..len {
        let v = ta_get_elem_or_undef(vm, oid, i);
        let sel = vm.call_val(cb, this_arg, &[v, val_num(i as f64), val_obj(oid)])?;
        if vm.to_boolean(sel) {
            kept.push(v);
        }
    }
    let klen = kept.len();
    let (dst_oid, ..) =
        typed_array_species_create(vm, oid, kind, &[val_num(klen as f64)], Some(klen))?;
    for (i, v) in kept.into_iter().enumerate() {
        ta_set_elem_checked(vm, dst_oid, i, v)?;
    }
    Ok(val_obj(dst_oid))
}

fn ta_every_some(vm: &mut Vm, this_val: Val, args: &[Val], is_some: bool) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let this_arg = arg_at(args, 1);
    for i in 0..len {
        let v = ta_get_elem_or_undef(vm, oid, i);
        let r = vm.call_val(cb, this_arg, &[v, val_num(i as f64), val_obj(oid)])?;
        if vm.to_boolean(r) == is_some {
            return Ok(val_bool(is_some));
        }
    }
    Ok(val_bool(!is_some))
}

fn ta_every(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_every_some(vm, t, a, false)
}

fn ta_some(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_every_some(vm, t, a, true)
}

fn ta_find_helper(
    vm: &mut Vm,
    this_val: Val,
    args: &[Val],
    return_index: bool,
    from_end: bool,
) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    let this_arg = arg_at(args, 1);
    for step in 0..len {
        let i = if from_end { len - 1 - step } else { step };
        let v = ta_get_elem_or_undef(vm, oid, i);
        let r = vm.call_val(cb, this_arg, &[v, val_num(i as f64), val_obj(oid)])?;
        if vm.to_boolean(r) {
            return Ok(if return_index { val_num(i as f64) } else { v });
        }
    }
    Ok(if return_index {
        val_num(-1.0)
    } else {
        VAL_UNDEFINED
    })
}

fn ta_find(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_find_helper(vm, t, a, false, false)
}
fn ta_find_index(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_find_helper(vm, t, a, true, false)
}
fn ta_find_last(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_find_helper(vm, t, a, false, true)
}
fn ta_find_last_index(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_find_helper(vm, t, a, true, true)
}

fn ta_reduce_helper(vm: &mut Vm, this_val: Val, args: &[Val], right: bool) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let cb = arg_at(args, 0);
    if !vm.is_callable(cb) {
        return Err(vm.err_type("Callback must be a function"));
    }
    if len == 0 && args.len() < 2 {
        return Err(vm.err_type("Reduce of empty TypedArray with no initial value"));
    }
    let (mut acc, start_step) = if args.len() >= 2 {
        (args[1], 0usize)
    } else {
        let first_idx = if right { len - 1 } else { 0 };
        (ta_get_elem_or_undef(vm, oid, first_idx), 1usize)
    };
    for step in start_step..len {
        let i = if right { len - 1 - step } else { step };
        let v = ta_get_elem_or_undef(vm, oid, i);
        acc = vm.call_val(cb, VAL_UNDEFINED, &[acc, v, val_num(i as f64), val_obj(oid)])?;
    }
    Ok(acc)
}

fn ta_reduce(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_reduce_helper(vm, t, a, false)
}
fn ta_reduce_right(vm: &mut Vm, t: Val, a: &[Val], _: Val) -> Result<Val, Val> {
    ta_reduce_helper(vm, t, a, true)
}

fn ta_index_of(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    if len == 0 {
        return Ok(val_num(-1.0));
    }
    let search = arg_at(args, 0);
    let n = to_integer_or_infinity(vm, arg_at(args, 1))?;
    if n >= (len as f64) {
        return Ok(val_num(-1.0));
    }
    let start = clamp_relative_index(n, len);
    for i in start..len {
        let ta_info = match &vm.obj(oid).kind {
            ObjectKind::TypedArray(ta) => Some((ta.buf, ta.kind, ta.byte_offset, ta.len)),
            _ => None,
        };
        if let Some((buf, kind, byte_offset, cur_len)) = ta_info {
            if !ta_is_out_of_bounds(vm, buf, kind, byte_offset, cur_len) && i < cur_len {
                let v = vm.get_typed_elem(buf, kind, byte_offset, cur_len, i);
                if vm.strict_eq(v, search) {
                    return Ok(val_num(i as f64));
                }
            }
        }
    }
    Ok(val_num(-1.0))
}

fn ta_last_index_of(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    if len == 0 {
        return Ok(val_num(-1.0));
    }
    let search = arg_at(args, 0);
    let n = if args.len() >= 2 {
        to_integer_or_infinity(vm, args[1])?
    } else {
        (len - 1) as f64
    };
    let k = if n >= 0.0 {
        n.min((len - 1) as f64)
    } else {
        (len as f64) + n
    };
    if k < 0.0 {
        return Ok(val_num(-1.0));
    }
    for i in (0..=(k as usize)).rev() {
        let ta_info = match &vm.obj(oid).kind {
            ObjectKind::TypedArray(ta) => Some((ta.buf, ta.kind, ta.byte_offset, ta.len)),
            _ => None,
        };
        if let Some((buf, kind, byte_offset, cur_len)) = ta_info {
            if !ta_is_out_of_bounds(vm, buf, kind, byte_offset, cur_len) && i < cur_len {
                let v = vm.get_typed_elem(buf, kind, byte_offset, cur_len, i);
                if vm.strict_eq(v, search) {
                    return Ok(val_num(i as f64));
                }
            }
        }
    }
    Ok(val_num(-1.0))
}

fn ta_includes(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    if len == 0 {
        return Ok(VAL_FALSE);
    }
    let search = arg_at(args, 0);
    let n = to_integer_or_infinity(vm, arg_at(args, 1))?;
    if n >= (len as f64) {
        return Ok(VAL_FALSE);
    }
    let start = clamp_relative_index(n, len);
    for i in start..len {
        let v = ta_get_elem_or_undef(vm, oid, i);
        if vm.same_value_zero(v, search) {
            return Ok(VAL_TRUE);
        }
    }
    Ok(VAL_FALSE)
}

fn ta_join(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let sep_arg = arg_at(args, 0);
    let sep = if sep_arg.is_undef() {
        ",".to_string()
    } else {
        vm.to_rust_string(sep_arg)?
    };
    let mut out = String::new();
    for i in 0..len {
        if i > 0 {
            out.push_str(&sep);
        }
        let v = ta_get_elem_or_undef(vm, oid, i);
        if !v.is_nullish() {
            out.push_str(&vm.to_rust_string(v)?);
        }
    }
    Ok(vm.alloc_str_utf8(&out))
}

fn ta_to_locale_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, _, _, _, len) = require_ta(vm, this_val)?;
    let to_loc_atom = vm.atoms.intern_str("toLocaleString");
    let mut out = String::new();
    for i in 0..len {
        if i > 0 {
            out.push(',');
        }
        let v = ta_get_elem_or_undef(vm, oid, i);
        if !v.is_nullish() {
            let f = vm.get_prop_atom(v, to_loc_atom)?;
            let s = vm.call_val(f, v, &[])?;
            out.push_str(&vm.to_rust_string(s)?);
        }
    }
    Ok(vm.alloc_str_utf8(&out))
}

fn reverse_ta_bytes(vm: &mut Vm, buf: BufId, kind: TypedKind, byte_offset: usize, len: usize) {
    if len <= 1 {
        return;
    }
    let esz = kind.elem_size();
    let bytes = vm.buffers[buf as usize].as_mut().unwrap().as_bytes_mut();
    for i in 0..(len / 2) {
        let a = byte_offset + i * esz;
        let b = byte_offset + (len - 1 - i) * esz;
        for k in 0..esz {
            bytes.swap(a + k, b + k);
        }
    }
}

fn ta_reverse(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf, kind, byte_offset, len) = require_ta(vm, this_val)?;
    reverse_ta_bytes(vm, buf, kind, byte_offset, len);
    Ok(this_val)
}

fn ta_to_reversed(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (oid, buf, kind, byte_offset, len) = require_ta(vm, this_val)?;
    let proto = vm.intrinsics.typed_protos[kind_index(kind)];
    let (dst_oid, dst_buf) = alloc_fresh_ta(vm, proto, kind, len)?;
    for i in 0..len {
        let v = vm.get_typed_elem(buf, kind, byte_offset, len, len - 1 - i);
        vm.set_typed_elem(dst_buf, kind, 0, len, i, v)?;
    }
    let _ = oid;
    Ok(val_obj(dst_oid))
}

fn cmp_ta_numbers(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            if a == 0.0 && b == 0.0 {
                match (a.is_sign_negative(), b.is_sign_negative()) {
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    _ => Ordering::Equal,
                }
            } else {
                a.partial_cmp(&b).unwrap_or(Ordering::Equal)
            }
        }
    }
}

fn merge_sort_vals(vm: &mut Vm, slice: &[Val], cmp_fn: Val) -> Result<Vec<Val>, Val> {
    if slice.len() <= 1 {
        return Ok(slice.to_vec());
    }
    let mid = slice.len() / 2;
    let left = merge_sort_vals(vm, &slice[..mid], cmp_fn)?;
    let right = merge_sort_vals(vm, &slice[mid..], cmp_fn)?;
    let mut out = Vec::with_capacity(slice.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        let r = vm.call_val(cmp_fn, VAL_UNDEFINED, &[left[i], right[j]])?;
        let n = vm.to_number(r)?;
        if n > 0.0 {
            out.push(right[j]);
            j += 1;
        } else {
            out.push(left[i]);
            i += 1;
        }
    }
    out.extend_from_slice(&left[i..]);
    out.extend_from_slice(&right[j..]);
    Ok(out)
}

fn sort_ta_elems(
    vm: &mut Vm,
    buf: BufId,
    kind: TypedKind,
    byte_offset: usize,
    len: usize,
    cmp_fn: Val,
) -> Result<Vec<Val>, Val> {
    let mut elems = Vec::with_capacity(len);
    for i in 0..len {
        elems.push(vm.get_typed_elem(buf, kind, byte_offset, len, i));
    }
    if cmp_fn.is_undef() {
        if matches!(kind, TypedKind::BigInt64 | TypedKind::BigUint64) {
            elems.sort_by(|a, b| {
                let ba = vm.get_bigint(a.as_bigint().unwrap_or(0));
                let bb = vm.get_bigint(b.as_bigint().unwrap_or(0));
                ba.cmp(&bb)
            });
        } else {
            elems.sort_by(|a, b| {
                cmp_ta_numbers(a.as_num().unwrap_or(0.0), b.as_num().unwrap_or(0.0))
            });
        }
        Ok(elems)
    } else {
        merge_sort_vals(vm, &elems, cmp_fn)
    }
}

fn ta_sort(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let cmp_fn = arg_at(args, 0);
    if !cmp_fn.is_undef() && !vm.is_callable(cmp_fn) {
        return Err(vm.err_type("Comparison argument must be a function or undefined"));
    }
    let (oid, buf, kind, byte_offset, len) = require_ta(vm, this_val)?;
    let sorted = sort_ta_elems(vm, buf, kind, byte_offset, len, cmp_fn)?;
    for (i, v) in sorted.into_iter().enumerate() {
        ta_set_elem_checked(vm, oid, i, v)?;
    }
    Ok(this_val)
}

fn ta_to_sorted(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let cmp_fn = arg_at(args, 0);
    if !cmp_fn.is_undef() && !vm.is_callable(cmp_fn) {
        return Err(vm.err_type("Comparison argument must be a function or undefined"));
    }
    let (_, buf, kind, byte_offset, len) = require_ta(vm, this_val)?;
    let sorted = sort_ta_elems(vm, buf, kind, byte_offset, len, cmp_fn)?;
    let proto = vm.intrinsics.typed_protos[kind_index(kind)];
    let (dst_oid, dst_buf) = alloc_fresh_ta(vm, proto, kind, len)?;
    for (i, v) in sorted.into_iter().enumerate() {
        vm.set_typed_elem(dst_buf, kind, 0, len, i, v)?;
    }
    Ok(val_obj(dst_oid))
}

fn ta_with(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let (_, buf, kind, byte_offset, len) = require_ta(vm, this_val)?;
    let rel = to_integer_or_infinity(vm, arg_at(args, 0))?;
    let actual = if rel >= 0.0 { rel } else { (len as f64) + rel };
    let converted = if matches!(kind, TypedKind::BigInt64 | TypedKind::BigUint64) {
        let b = vm.to_bigint_val(arg_at(args, 1))?;
        vm.alloc_bigint((*b).clone())
    } else {
        val_num(vm.to_number(arg_at(args, 1))?)
    };
    if ta_is_out_of_bounds(vm, buf, kind, byte_offset, len)
        || actual < 0.0
        || actual >= (len as f64)
    {
        return Err(vm.err_range("TypedArray.prototype.with index out of bounds"));
    }
    let proto = vm.intrinsics.typed_protos[kind_index(kind)];
    let (dst_oid, dst_buf) = alloc_fresh_ta(vm, proto, kind, len)?;
    let byte_span = len * kind.elem_size();
    if byte_span > 0 {
        let tmp = vm.buffers[buf as usize].as_ref().unwrap().as_bytes()
            [byte_offset..byte_offset + byte_span]
            .to_vec();
        vm.buffers[dst_buf as usize]
            .as_mut()
            .unwrap()
            .as_bytes_mut()[..byte_span]
            .copy_from_slice(&tmp);
    }
    vm.set_typed_elem(dst_buf, kind, 0, len, actual as usize, converted)?;
    Ok(val_obj(dst_oid))
}

fn make_ta_iter(vm: &mut Vm, this_val: Val, kind: IterKind) -> Result<Val, Val> {
    let (oid, ..) = require_ta(vm, this_val)?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.array_iter_proto),
        ObjectKind::ArrayIter {
            target: oid,
            index: 0,
            kind,
            done: false,
        },
    ))))
}

fn ta_entries(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_ta_iter(vm, this_val, IterKind::Entries)
}

fn ta_keys(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_ta_iter(vm, this_val, IterKind::Keys)
}

fn ta_values(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    make_ta_iter(vm, this_val, IterKind::Values)
}
