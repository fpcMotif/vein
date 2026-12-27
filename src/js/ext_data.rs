use crate::js::val::*;
use crate::js::vm::*;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const PRIV_INTL_BOUND: u32 = 0x776d_0001;
const PRIV_WASM_MODULE: u32 = 0x776d_0002;
const PRIV_WASM_INSTANCE: u32 = 0x776d_0003;
const PRIV_WASM_MEM_BUF: u32 = 0x776d_0004;
const PRIV_WASM_MEM_MAX: u32 = 0x776d_0005;
const PRIV_WASM_TBL_ELEMS: u32 = 0x776d_0006;
const PRIV_WASM_TBL_MAX: u32 = 0x776d_0007;
const PRIV_WASM_GLOB_VAL: u32 = 0x776d_0008;
const PRIV_WASM_GLOB_MUT: u32 = 0x776d_0009;

pub fn init(vm: &mut Vm) {
    init_json(vm);
    init_date(vm);
    init_intl(vm);
    init_wasm(vm);
}

#[inline]
fn arg_at(args: &[Val], i: usize) -> Val {
    args.get(i).copied().unwrap_or(VAL_UNDEFINED)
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

fn def_getter(vm: &mut Vm, target: ObjId, name: &str, getter_name: &str, get_fn: NativeFnPtr) {
    let gid = vm.new_native_fn(getter_name, 0, get_fn, false);
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target).upsert_own_prop(
        PropKey::Atom(atom),
        PropSlot::Accessor { get: Some(gid), set: None },
        PROP_CONFIGURABLE,
    );
}

fn def_accessor(
    vm: &mut Vm,
    target: ObjId,
    name: &str,
    get_name: &str,
    get_fn: NativeFnPtr,
    set_name: &str,
    set_fn: NativeFnPtr,
) {
    let gid = vm.new_native_fn(get_name, 0, get_fn, false);
    let sid = vm.new_native_fn(set_name, 1, set_fn, false);
    let atom = vm.atoms.intern_str(name);
    vm.obj_mut(target).upsert_own_prop(
        PropKey::Atom(atom),
        PropSlot::Accessor { get: Some(gid), set: Some(sid) },
        PROP_CONFIGURABLE,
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

fn set_to_string_tag(vm: &mut Vm, target: ObjId, tag: &str) {
    let s = vm.alloc_str_utf8(tag);
    def_sym_prop(vm, target, SYM_TO_STRING_TAG, s, PROP_CONFIGURABLE);
}

fn subclass_proto(vm: &mut Vm, new_target: Val, default_ctor: ObjId, default_proto: ObjId) -> Result<ObjId, Val> {
    if !new_target.is_undef() && new_target.as_obj() != Some(default_ctor) {
        let p = vm.get_prop_atom(new_target, ATOM_PROTOTYPE)?;
        Ok(p.as_obj().unwrap_or(default_proto))
    } else {
        Ok(default_proto)
    }
}

fn get_priv_val(vm: &Vm, oid: ObjId, key: u32) -> Option<Val> {
    vm.obj(oid).privates().iter().find_map(|&(k, slot)| {
        if k == key {
            match slot {
                PrivateSlot::Field(v) => Some(v),
                PrivateSlot::Method(m) => Some(val_obj(m)),
                _ => None,
            }
        } else {
            None
        }
    })
}

fn set_priv_val(vm: &mut Vm, oid: ObjId, key: u32, val: Val) {
    let privs = vm.obj_mut(oid).privates_mut();
    if let Some(entry) = privs.iter_mut().find(|(k, _)| *k == key) {
        entry.1 = PrivateSlot::Field(val);
    } else {
        privs.push((key, PrivateSlot::Field(val)));
    }
}

fn get_opt_prop(vm: &mut Vm, opts: Val, name: &str) -> Result<Val, Val> {
    if opts.is_undef() {
        return Ok(VAL_UNDEFINED);
    }
    let oid = vm.to_object(opts)?;
    let atom = vm.atoms.intern_str(name);
    vm.get_prop_atom(val_obj(oid), atom)
}

fn get_opt_str(vm: &mut Vm, opts: Val, name: &str) -> Result<Option<String>, Val> {
    let v = get_opt_prop(vm, opts, name)?;
    if v.is_undef() {
        Ok(None)
    } else {
        Ok(Some(vm.to_rust_string(v)?))
    }
}

fn init_json(vm: &mut Vm) {
    let json = vm.new_ordinary();
    def_method(vm, json, "parse", 2, json_parse);
    def_method(vm, json, "stringify", 3, json_stringify);
    set_to_string_tag(vm, json, "JSON");
    def_prop(vm, vm.global, "JSON", val_obj(json), PROP_METHOD);
}

struct JsonParser<'a> {
    src: &'a [u16],
    pos: usize,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.src.len() {
            match self.src[self.pos] {
                0x20 | 0x09 | 0x0a | 0x0d => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u16> {
        self.src.get(self.pos).copied()
    }

    fn parse_val(&mut self, vm: &mut Vm) -> Result<Val, Val> {
        self.skip_ws();
        let Some(ch) = self.peek() else {
            return Err(vm.err_syntax("Unexpected end of JSON input"));
        };
        match ch {
            0x6e => self.parse_kw(vm, &[0x6e, 0x75, 0x6c, 0x6c], VAL_NULL),
            0x74 => self.parse_kw(vm, &[0x74, 0x72, 0x75, 0x65], VAL_TRUE),
            0x66 => self.parse_kw(vm, &[0x66, 0x61, 0x6c, 0x73, 0x65], VAL_FALSE),
            0x22 => {
                let s = self.parse_str_raw(vm)?;
                Ok(vm.alloc_str_utf16(&s))
            }
            0x5b => self.parse_arr(vm),
            0x7b => self.parse_obj(vm),
            0x2d | 0x30..=0x39 => self.parse_num(vm),
            _ => Err(vm.err_syntax("Unexpected token in JSON")),
        }
    }

    fn parse_kw(&mut self, vm: &mut Vm, kw: &[u16], out: Val) -> Result<Val, Val> {
        if self.src.get(self.pos..self.pos + kw.len()) == Some(kw) {
            self.pos += kw.len();
            Ok(out)
        } else {
            Err(vm.err_syntax("Unexpected token in JSON"))
        }
    }

    fn parse_hex4(&mut self, vm: &mut Vm) -> Result<u16, Val> {
        if self.pos + 4 > self.src.len() {
            return Err(vm.err_syntax("Bad Unicode escape in JSON"));
        }
        let mut val: u16 = 0;
        for _ in 0..4 {
            let c = self.src[self.pos];
            self.pos += 1;
            let d = match c {
                0x30..=0x39 => c - 0x30,
                0x61..=0x66 => c - 0x61 + 10,
                0x41..=0x46 => c - 0x41 + 10,
                _ => return Err(vm.err_syntax("Bad Unicode escape in JSON")),
            };
            val = (val << 4) | d;
        }
        Ok(val)
    }

    fn parse_str_raw(&mut self, vm: &mut Vm) -> Result<Vec<u16>, Val> {
        self.pos += 1;
        let mut out = Vec::new();
        while self.pos < self.src.len() {
            let c = self.src[self.pos];
            self.pos += 1;
            if c == 0x22 {
                return Ok(out);
            }
            if c < 0x20 {
                return Err(vm.err_syntax("Bad control character in string literal in JSON"));
            }
            if c == 0x5c {
                if self.pos >= self.src.len() {
                    return Err(vm.err_syntax("Unterminated string in JSON"));
                }
                let esc = self.src[self.pos];
                self.pos += 1;
                let mapped = match esc {
                    0x22 => 0x22,
                    0x5c => 0x5c,
                    0x2f => 0x2f,
                    0x62 => 0x08,
                    0x66 => 0x0c,
                    0x6e => 0x0a,
                    0x72 => 0x0d,
                    0x74 => 0x09,
                    0x75 => self.parse_hex4(vm)?,
                    _ => return Err(vm.err_syntax("Bad escaped character in JSON")),
                };
                out.push(mapped);
            } else {
                out.push(c);
            }
        }
        Err(vm.err_syntax("Unterminated string in JSON"))
    }

    fn parse_num(&mut self, vm: &mut Vm) -> Result<Val, Val> {
        let start = self.pos;
        if self.peek() == Some(0x2d) {
            self.pos += 1;
        }
        match self.peek() {
            Some(0x30) => {
                self.pos += 1;
                if matches!(self.peek(), Some(0x30..=0x39)) {
                    return Err(vm.err_syntax("Unexpected number in JSON"));
                }
            }
            Some(0x31..=0x39) => {
                self.pos += 1;
                while matches!(self.peek(), Some(0x30..=0x39)) {
                    self.pos += 1;
                }
            }
            _ => return Err(vm.err_syntax("Unexpected number in JSON")),
        }
        if self.peek() == Some(0x2e) {
            self.pos += 1;
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(vm.err_syntax("Unterminated fractional number in JSON"));
            }
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(0x65 | 0x45)) {
            self.pos += 1;
            if matches!(self.peek(), Some(0x2b | 0x2d)) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(0x30..=0x39)) {
                return Err(vm.err_syntax("Exponent part is missing a number in JSON"));
            }
            while matches!(self.peek(), Some(0x30..=0x39)) {
                self.pos += 1;
            }
        }
        let ascii: Vec<u8> = self.src[start..self.pos].iter().map(|&u| u as u8).collect();
        let s = std::str::from_utf8(&ascii).map_err(|_| vm.err_syntax("Invalid JSON number"))?;
        let n = s.parse::<f64>().map_err(|_| vm.err_syntax("Invalid JSON number"))?;
        Ok(val_num(n))
    }

    fn parse_arr(&mut self, vm: &mut Vm) -> Result<Val, Val> {
        if self.depth >= 512 {
            return Err(vm.err_range("JSON nesting depth exceeded"));
        }
        self.depth += 1;
        self.pos += 1;
        self.skip_ws();
        let mut elems = Vec::new();
        if self.peek() == Some(0x5d) {
            self.pos += 1;
            self.depth -= 1;
            return Ok(val_obj(vm.new_array(elems)));
        }
        loop {
            let v = self.parse_val(vm)?;
            elems.push(v);
            self.skip_ws();
            match self.peek() {
                Some(0x2c) => {
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(0x5d) {
                        self.depth -= 1;
                        return Err(vm.err_syntax("Trailing comma in JSON array"));
                    }
                }
                Some(0x5d) => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(val_obj(vm.new_array(elems)));
                }
                _ => {
                    self.depth -= 1;
                    return Err(vm.err_syntax("Expected ',' or ']' after array element in JSON"));
                }
            }
        }
    }

    fn parse_obj(&mut self, vm: &mut Vm) -> Result<Val, Val> {
        if self.depth >= 512 {
            return Err(vm.err_range("JSON nesting depth exceeded"));
        }
        self.depth += 1;
        self.pos += 1;
        self.skip_ws();
        let obj = vm.new_ordinary();
        if self.peek() == Some(0x7d) {
            self.pos += 1;
            self.depth -= 1;
            return Ok(val_obj(obj));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(0x22) {
                self.depth -= 1;
                return Err(vm.err_syntax("Expected property name in JSON"));
            }
            let key_u16 = self.parse_str_raw(vm)?;
            self.skip_ws();
            if self.peek() != Some(0x3a) {
                self.depth -= 1;
                return Err(vm.err_syntax("Expected ':' after property name in JSON"));
            }
            self.pos += 1;
            let val = self.parse_val(vm)?;
            let kv = vm.alloc_str_utf16(&key_u16);
            vm.define_own_key_data(obj, kv, val, PROP_DEFAULT)?;
            self.skip_ws();
            match self.peek() {
                Some(0x2c) => {
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() != Some(0x22) {
                        self.depth -= 1;
                        return Err(vm.err_syntax("Expected property name after ',' in JSON"));
                    }
                }
                Some(0x7d) => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(val_obj(obj));
                }
                _ => {
                    self.depth -= 1;
                    return Err(vm.err_syntax("Expected ',' or '}' after property value in JSON"));
                }
            }
        }
    }
}

fn internalize_json_prop(vm: &mut Vm, holder: Val, name: Val, reviver: Val) -> Result<Val, Val> {
    let val = vm.get_elem(holder, name)?;
    if let Some(oid) = val.as_obj() {
        if vm.is_array_val(val)? {
            let len_v = vm.get_prop_atom(val, ATOM_LENGTH)?;
            let len = vm.to_length(len_v)?;
            for i in 0..len {
                let ik = vm.alloc_str_utf8(&i.to_string());
                let new_elem = internalize_json_prop(vm, val, ik, reviver)?;
                if new_elem.is_undef() {
                    let _ = vm.delete_property(val, ik, false)?;
                } else {
                    let _ = vm.define_own_key_data(oid, ik, new_elem, PROP_DEFAULT);
                }
            }
        } else {
            let keys = vm.own_property_keys(oid)?;
            for k in keys {
                if k.is_str() && vm.is_own_enumerable(oid, k)? {
                    let new_elem = internalize_json_prop(vm, val, k, reviver)?;
                    if new_elem.is_undef() {
                        let _ = vm.delete_property(val, k, false)?;
                    } else {
                        let _ = vm.define_own_key_data(oid, k, new_elem, PROP_DEFAULT);
                    }
                }
            }
        }
    }
    vm.call_val(reviver, holder, &[name, val])
}

fn json_parse(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let text = vm.to_utf16(arg_at(args, 0))?;
    let mut parser = JsonParser { src: &text, pos: 0, depth: 0 };
    let unfiltered = parser.parse_val(vm)?;
    parser.skip_ws();
    if parser.pos != text.len() {
        return Err(vm.err_syntax("Unexpected non-whitespace character after JSON"));
    }
    let reviver = arg_at(args, 1);
    if vm.is_callable(reviver) {
        let root = vm.new_ordinary();
        let empty = val_str(0);
        vm.define_own_key_data(root, empty, unfiltered, PROP_DEFAULT)?;
        internalize_json_prop(vm, val_obj(root), empty, reviver)
    } else {
        Ok(unfiltered)
    }
}

struct JsonStringifyState {
    stack: Vec<ObjId>,
    indent: Vec<u16>,
    gap: Vec<u16>,
    replacer_fn: Option<Val>,
    prop_list: Option<Vec<Val>>,
}

fn push_ascii_u16(dst: &mut Vec<u16>, s: &str) {
    dst.extend(s.bytes().map(|b| b as u16));
}

fn push_hex4_u16(dst: &mut Vec<u16>, v: u16) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    dst.push(0x5c);
    dst.push(0x75);
    dst.push(HEX[((v >> 12) & 0xf) as usize] as u16);
    dst.push(HEX[((v >> 8) & 0xf) as usize] as u16);
    dst.push(HEX[((v >> 4) & 0xf) as usize] as u16);
    dst.push(HEX[(v & 0xf) as usize] as u16);
}

fn quote_json_utf16(s: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(s.len() + 2);
    out.push(0x22);
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        match c {
            0x08 => push_ascii_u16(&mut out, "\\b"),
            0x09 => push_ascii_u16(&mut out, "\\t"),
            0x0a => push_ascii_u16(&mut out, "\\n"),
            0x0c => push_ascii_u16(&mut out, "\\f"),
            0x0d => push_ascii_u16(&mut out, "\\r"),
            0x22 => push_ascii_u16(&mut out, "\\\""),
            0x5c => push_ascii_u16(&mut out, "\\\\"),
            0x00..=0x1f => push_hex4_u16(&mut out, c),
            0xd800..=0xdbff => {
                if i + 1 < s.len() && (0xdc00..=0xdfff).contains(&s[i + 1]) {
                    out.push(c);
                    out.push(s[i + 1]);
                    i += 2;
                    continue;
                }
                push_hex4_u16(&mut out, c);
            }
            0xdc00..=0xdfff => push_hex4_u16(&mut out, c),
            _ => out.push(c),
        }
        i += 1;
    }
    out.push(0x22);
    out
}

fn serialize_json_prop(
    vm: &mut Vm,
    st: &mut JsonStringifyState,
    key: Val,
    holder: Val,
) -> Result<Option<Vec<u16>>, Val> {
    let mut val = vm.get_elem(holder, key)?;
    if val.is_obj() || val.is_bigint() {
        let to_json = vm.get_prop_atom(val, ATOM_TO_JSON)?;
        if vm.is_callable(to_json) {
            val = vm.call_val(to_json, val, &[key])?;
        }
    }
    if let Some(rfn) = st.replacer_fn {
        val = vm.call_val(rfn, holder, &[key, val])?;
    }
    if let Some(oid) = val.as_obj() {
        enum BoxedPrim {
            Num,
            Str,
            Bool(bool),
            Big(BigIntId),
            Other,
        }
        let bp = match &vm.obj(oid).kind {
            ObjectKind::NumberBox(_) => BoxedPrim::Num,
            ObjectKind::StringBox(_) => BoxedPrim::Str,
            ObjectKind::BoolBox(b) => BoxedPrim::Bool(*b),
            ObjectKind::BigIntBox(bid) => BoxedPrim::Big(*bid),
            _ => BoxedPrim::Other,
        };
        match bp {
            BoxedPrim::Num => val = val_num(vm.to_number(val)?),
            BoxedPrim::Str => val = vm.to_string_val(val)?,
            BoxedPrim::Bool(b) => val = val_bool(b),
            BoxedPrim::Big(bid) => val = val_bigint(bid),
            BoxedPrim::Other => {}
        }
    }
    if val.is_null() {
        return Ok(Some(vec![0x6e, 0x75, 0x6c, 0x6c]));
    }
    if let Some(b) = val.as_bool() {
        return Ok(Some(if b {
            vec![0x74, 0x72, 0x75, 0x65]
        } else {
            vec![0x66, 0x61, 0x6c, 0x73, 0x65]
        }));
    }
    if let Some(sid) = val.as_str() {
        let arc = vm.get_str_arc(sid);
        return Ok(Some(quote_json_utf16(&arc)));
    }
    if let Some(n) = val.as_num() {
        if n.is_finite() {
            return Ok(Some(format_js_number(n).encode_utf16().collect()));
        }
        return Ok(Some(vec![0x6e, 0x75, 0x6c, 0x6c]));
    }
    if val.is_bigint() {
        return Err(vm.err_type("Do not know how to serialize a BigInt"));
    }
    if val.is_undef() || val.is_sym() || vm.is_callable(val) {
        return Ok(None);
    }
    let Some(oid) = val.as_obj() else {
        return Ok(None);
    };
    if st.stack.contains(&oid) {
        return Err(vm.err_type("Converting circular structure to JSON"));
    }
    st.stack.push(oid);
    let stepback = st.indent.clone();
    st.indent.extend_from_slice(&st.gap);
    let is_arr = vm.is_array_val(val)?;
    let res = if is_arr {
        serialize_json_array(vm, st, val, &stepback)
    } else {
        serialize_json_object(vm, st, oid, val, &stepback)
    };
    st.indent = stepback;
    st.stack.pop();
    res.map(Some)
}

fn serialize_json_array(
    vm: &mut Vm,
    st: &mut JsonStringifyState,
    val: Val,
    stepback: &[u16],
) -> Result<Vec<u16>, Val> {
    let len_v = vm.get_prop_atom(val, ATOM_LENGTH)?;
    let len = vm.to_length(len_v)?;
    if len == 0 {
        return Ok(vec![0x5b, 0x5d]);
    }
    let mut partial = Vec::with_capacity(len);
    for i in 0..len {
        let ik = vm.alloc_str_utf8(&i.to_string());
        let elem = serialize_json_prop(vm, st, ik, val)?
            .unwrap_or_else(|| vec![0x6e, 0x75, 0x6c, 0x6c]);
        partial.push(elem);
    }
    let mut out = Vec::new();
    out.push(0x5b);
    if st.gap.is_empty() {
        for (idx, item) in partial.iter().enumerate() {
            if idx > 0 {
                out.push(0x2c);
            }
            out.extend_from_slice(item);
        }
    } else {
        out.push(0x0a);
        out.extend_from_slice(&st.indent);
        for (idx, item) in partial.iter().enumerate() {
            if idx > 0 {
                out.push(0x2c);
                out.push(0x0a);
                out.extend_from_slice(&st.indent);
            }
            out.extend_from_slice(item);
        }
        out.push(0x0a);
        out.extend_from_slice(stepback);
    }
    out.push(0x5d);
    Ok(out)
}

fn serialize_json_object(
    vm: &mut Vm,
    st: &mut JsonStringifyState,
    oid: ObjId,
    val: Val,
    stepback: &[u16],
) -> Result<Vec<u16>, Val> {
    let keys = if let Some(list) = &st.prop_list {
        list.clone()
    } else {
        let all = vm.own_property_keys(oid)?;
        let mut out_keys = Vec::new();
        for k in all {
            if k.is_str() && vm.is_own_enumerable(oid, k)? {
                out_keys.push(k);
            }
        }
        out_keys
    };
    let mut partial = Vec::new();
    for k in keys {
        if let Some(ser_v) = serialize_json_prop(vm, st, k, val)? {
            let k_u16 = vm.to_utf16(k)?;
            let mut member = quote_json_utf16(&k_u16);
            member.push(0x3a);
            if !st.gap.is_empty() {
                member.push(0x20);
            }
            member.extend_from_slice(&ser_v);
            partial.push(member);
        }
    }
    if partial.is_empty() {
        return Ok(vec![0x7b, 0x7d]);
    }
    let mut out = Vec::new();
    out.push(0x7b);
    if st.gap.is_empty() {
        for (idx, item) in partial.iter().enumerate() {
            if idx > 0 {
                out.push(0x2c);
            }
            out.extend_from_slice(item);
        }
    } else {
        out.push(0x0a);
        out.extend_from_slice(&st.indent);
        for (idx, item) in partial.iter().enumerate() {
            if idx > 0 {
                out.push(0x2c);
                out.push(0x0a);
                out.extend_from_slice(&st.indent);
            }
            out.extend_from_slice(item);
        }
        out.push(0x0a);
        out.extend_from_slice(stepback);
    }
    out.push(0x7d);
    Ok(out)
}

fn json_stringify(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let value = arg_at(args, 0);
    let replacer = arg_at(args, 1);
    let mut space = arg_at(args, 2);

    let mut replacer_fn = None;
    let mut prop_list = None;
    if replacer.is_obj() {
        if vm.is_callable(replacer) {
            replacer_fn = Some(replacer);
        } else if vm.is_array_val(replacer)? {
            let len_v = vm.get_prop_atom(replacer, ATOM_LENGTH)?;
            let len = vm.to_length(len_v)?;
            let mut list = Vec::new();
            let mut seen: Vec<Arc<[u16]>> = Vec::new();
            for i in 0..len {
                let v = vm.get_index_with_receiver(replacer, i as u32, replacer)?;
                let item_u = if let Some(sid) = v.as_str() {
                    Some(vm.get_str_arc(sid))
                } else if v.is_num() {
                    Some(vm.to_utf16(v)?)
                } else if let Some(void) = v.as_obj() {
                    if matches!(vm.obj(void).kind, ObjectKind::StringBox(_) | ObjectKind::NumberBox(_)) {
                        Some(vm.to_utf16(v)?)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(u) = item_u {
                    if !seen.iter().any(|x| x.as_ref() == u.as_ref()) {
                        seen.push(u.clone());
                        list.push(vm.alloc_str_arc(u));
                    }
                }
            }
            prop_list = Some(list);
        }
    }

    if let Some(soid) = space.as_obj() {
        let is_num_box = matches!(vm.obj(soid).kind, ObjectKind::NumberBox(_));
        let is_str_box = matches!(vm.obj(soid).kind, ObjectKind::StringBox(_));
        if is_num_box {
            space = val_num(vm.to_number(space)?);
        } else if is_str_box {
            space = vm.to_string_val(space)?;
        }
    }
    let gap: Vec<u16> = if let Some(n) = space.as_num() {
        let count = if n.is_nan() || n < 1.0 {
            0
        } else if n >= 10.0 {
            10
        } else {
            n.trunc() as usize
        };
        vec![0x20; count]
    } else if let Some(sid) = space.as_str() {
        let s = vm.get_str(sid);
        s[..s.len().min(10)].to_vec()
    } else {
        Vec::new()
    };

    let wrapper = vm.new_ordinary();
    let empty = val_str(0);
    vm.define_own_key_data(wrapper, empty, value, PROP_DEFAULT)?;

    let mut st = JsonStringifyState {
        stack: Vec::new(),
        indent: Vec::new(),
        gap,
        replacer_fn,
        prop_list,
    };
    match serialize_json_prop(vm, &mut st, empty, val_obj(wrapper))? {
        Some(u16s) => Ok(vm.alloc_str_utf16(&u16s)),
        None => Ok(VAL_UNDEFINED),
    }
}

const WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEKDAYS_LONG: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = [
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
];

fn now_ms() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as f64) * 1000.0 + (d.subsec_millis() as f64),
        Err(e) => {
            let d = e.duration();
            -((d.as_secs() as f64) * 1000.0 + (d.subsec_millis() as f64))
        }
    }
}

#[inline]
fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return f64::NAN;
    }
    let tr = t.trunc();
    if tr == 0.0 { 0.0 } else { tr }
}

fn days_from_civil(y: i64, m_zero: i64, d: i64) -> i64 {
    let ym = y + m_zero.div_euclid(12);
    let m = m_zero.rem_euclid(12) + 1;
    let yr = ym - if m <= 2 { 1 } else { 0 };
    let era = (if yr >= 0 { yr } else { yr - 399 }) / 400;
    let yoe = yr - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468 + (d - 1)
}

fn civil_from_days(z: i64) -> (i64, i32, i32) {
    let z = z + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + if m <= 2 { 1 } else { 0 };
    (yr, (m - 1) as i32, d as i32)
}

fn breakdown_ms(ms: i64) -> (i64, i32, i32, i32, i32, i32, i32, i32) {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    let wd = (days + 4).rem_euclid(7) as i32;
    let hour = (rem / 3_600_000) as i32;
    let min = ((rem / 60_000) % 60) as i32;
    let sec = ((rem / 1_000) % 60) as i32;
    let msec = (rem % 1_000) as i32;
    (y, m, d, wd, hour, min, sec, msec)
}

fn local_offset_ms(utc_ms: i64) -> i64 {
    let sec = utc_ms.div_euclid(1000).clamp(-2_147_483_648, 2_147_483_647);
    let t = sec as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        return 0;
    }
    let local_days = days_from_civil(tm.tm_year as i64 + 1900, tm.tm_mon as i64, tm.tm_mday as i64);
    let local_sec = local_days * 86400
        + (tm.tm_hour as i64) * 3600
        + (tm.tm_min as i64) * 60
        + (tm.tm_sec as i64);
    (local_sec - sec) * 1000
}

fn local_to_utc_ms(local_ms: i64) -> i64 {
    let off1 = local_offset_ms(local_ms);
    let guess = local_ms.saturating_sub(off1);
    let off2 = local_offset_ms(guess);
    local_ms.saturating_sub(off2)
}

fn make_date_ms(y: f64, m: f64, d: f64, h: f64, min: f64, s: f64, ms: f64, is_local: bool, map_2digit: bool) -> f64 {
    if !y.is_finite() || !m.is_finite() || !d.is_finite() || !h.is_finite() || !min.is_finite() || !s.is_finite() || !ms.is_finite() {
        return f64::NAN;
    }
    let mut yi = y.trunc();
    if map_2digit && (0.0..=99.0).contains(&yi) {
        yi += 1900.0;
    }
    if yi.abs() > 1e8 || m.abs() > 1e9 || d.abs() > 1e11 {
        return f64::NAN;
    }
    let day = days_from_civil(yi as i64, m.trunc() as i64, d.trunc() as i64) as f64;
    let time = h.trunc() * 3_600_000.0 + min.trunc() * 60_000.0 + s.trunc() * 1_000.0 + ms.trunc();
    let total = day * 86_400_000.0 + time;
    if !total.is_finite() || total.abs() > 8.65e15 {
        return f64::NAN;
    }
    let utc = if is_local {
        local_to_utc_ms(total as i64) as f64
    } else {
        total
    };
    time_clip(utc)
}

fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i64, m1: u32) -> u32 {
    match m1 {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap_year(y) { 29 } else { 28 },
        _ => 0,
    }
}

fn parse_iso_date(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0usize;
    let (year, y_digits) = if matches!(b.first(), Some(b'+' | b'-')) {
        let neg = b[0] == b'-';
        i += 1;
        if b.len() < i + 6 || !b[i..i + 6].iter().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let yv: i64 = s[i..i + 6].parse().ok()?;
        if neg && yv == 0 {
            return None;
        }
        i += 6;
        (if neg { -yv } else { yv }, 6)
    } else {
        if b.len() < 4 || !b[..4].iter().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let yv: i64 = s[..4].parse().ok()?;
        i = 4;
        (yv, 4)
    };
    let _ = y_digits;
    let mut month: u32 = 1;
    let mut day: u32 = 1;
    if i < b.len() && b[i] == b'-' {
        i += 1;
        if i + 2 > b.len() || !b[i..i + 2].iter().all(|c| c.is_ascii_digit()) {
            return None;
        }
        month = s[i..i + 2].parse().ok()?;
        if !(1..=12).contains(&month) {
            return None;
        }
        i += 2;
        if i < b.len() && b[i] == b'-' {
            i += 1;
            if i + 2 > b.len() || !b[i..i + 2].iter().all(|c| c.is_ascii_digit()) {
                return None;
            }
            day = s[i..i + 2].parse().ok()?;
            if day < 1 || day > days_in_month(year, month) {
                return None;
            }
            i += 2;
        }
    }
    if i == b.len() {
        let ms = days_from_civil(year, (month as i64) - 1, day as i64) * 86_400_000;
        return Some(time_clip(ms as f64));
    }
    if !matches!(b[i], b'T' | b't' | b' ') {
        return None;
    }
    i += 1;
    if i + 5 > b.len()
        || !b[i..i + 2].iter().all(|c| c.is_ascii_digit())
        || b[i + 2] != b':'
        || !b[i + 3..i + 5].iter().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let hour: u32 = s[i..i + 2].parse().ok()?;
    let min: u32 = s[i + 3..i + 5].parse().ok()?;
    i += 5;
    let mut sec: u32 = 0;
    let mut msec: u32 = 0;
    if i < b.len() && b[i] == b':' {
        i += 1;
        if i + 2 > b.len() || !b[i..i + 2].iter().all(|c| c.is_ascii_digit()) {
            return None;
        }
        sec = s[i..i + 2].parse().ok()?;
        i += 2;
        if i < b.len() && b[i] == b'.' {
            i += 1;
            let fstart = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i == fstart {
                return None;
            }
            let mut frac = [b'0'; 3];
            for (k, &ch) in b[fstart..i].iter().take(3).enumerate() {
                frac[k] = ch;
            }
            msec = ((frac[0] - b'0') as u32) * 100
                + ((frac[1] - b'0') as u32) * 10
                + ((frac[2] - b'0') as u32);
        }
    }
    if min > 59 || sec > 59 || hour > 24 || (hour == 24 && (min > 0 || sec > 0 || msec > 0)) {
        return None;
    }
    let raw_ms = days_from_civil(year, (month as i64) - 1, day as i64) * 86_400_000
        + (hour as i64) * 3_600_000
        + (min as i64) * 60_000
        + (sec as i64) * 1_000
        + (msec as i64);
    if i == b.len() {
        return Some(time_clip(local_to_utc_ms(raw_ms) as f64));
    }
    if matches!(b[i], b'Z' | b'z') && i + 1 == b.len() {
        return Some(time_clip(raw_ms as f64));
    }
    if matches!(b[i], b'+' | b'-') {
        let sign: i64 = if b[i] == b'+' { 1 } else { -1 };
        i += 1;
        let rem = &s[i..];
        let (oh, om) = if rem.len() == 5 && rem.as_bytes()[2] == b':' {
            (rem[..2].parse::<u32>().ok()?, rem[3..5].parse::<u32>().ok()?)
        } else if rem.len() == 4 {
            (rem[..2].parse::<u32>().ok()?, rem[2..4].parse::<u32>().ok()?)
        } else if rem.len() == 2 {
            (rem.parse::<u32>().ok()?, 0)
        } else {
            return None;
        };
        if oh > 23 || om > 59 {
            return None;
        }
        let off_ms = sign * ((oh as i64) * 3_600_000 + (om as i64) * 60_000);
        return Some(time_clip((raw_ms - off_ms) as f64));
    }
    None
}

fn match_month_name(tok: &str) -> Option<i64> {
    let low = tok.to_ascii_lowercase();
    for (idx, (&sh, &lg)) in MONTHS_SHORT.iter().zip(MONTHS_LONG.iter()).enumerate() {
        if low == sh.to_ascii_lowercase() || low == lg.to_ascii_lowercase() {
            return Some(idx as i64);
        }
    }
    None
}

fn parse_tz_token(tok: &str) -> Option<i64> {
    let u = tok.to_ascii_uppercase();
    let named = match u.as_str() {
        "Z" | "UTC" | "GMT" | "UT" => return Some(0),
        "EDT" => return Some(-4 * 60),
        "EST" | "CDT" => return Some(-5 * 60),
        "CST" | "MDT" => return Some(-6 * 60),
        "MST" | "PDT" => return Some(-7 * 60),
        "PST" => return Some(-8 * 60),
        _ => u.strip_prefix("GMT").or_else(|| u.strip_prefix("UTC")).unwrap_or(&u),
    };
    let b = named.as_bytes();
    if !matches!(b.first(), Some(b'+' | b'-')) {
        return None;
    }
    let sign = if b[0] == b'+' { 1i64 } else { -1i64 };
    let rest = &named[1..];
    let (h, m) = if rest.len() == 5 && rest.as_bytes()[2] == b':' {
        (rest[..2].parse::<i64>().ok()?, rest[3..5].parse::<i64>().ok()?)
    } else if rest.len() == 4 {
        (rest[..2].parse::<i64>().ok()?, rest[2..4].parse::<i64>().ok()?)
    } else if rest.len() <= 2 && !rest.is_empty() {
        (rest.parse::<i64>().ok()?, 0)
    } else {
        return None;
    };
    if h > 23 || m > 59 {
        return None;
    }
    Some(sign * (h * 60 + m))
}

fn parse_date_str(input: &str) -> f64 {
    let s = input.trim();
    if s.is_empty() {
        return f64::NAN;
    }
    if let Some(t) = parse_iso_date(s) {
        return t;
    }
    let mut cleaned = String::with_capacity(s.len());
    let mut paren = 0i32;
    for ch in s.chars() {
        if ch == '(' {
            paren += 1;
        } else if ch == ')' {
            paren = (paren - 1).max(0);
        } else if paren == 0 {
            if ch == ',' {
                cleaned.push(' ');
            } else {
                cleaned.push(ch);
            }
        }
    }
    let mut year: Option<i64> = None;
    let mut month: Option<i64> = None;
    let mut day: Option<i64> = None;
    let mut hour: i64 = 0;
    let mut min: i64 = 0;
    let mut sec: i64 = 0;
    let mut msec: i64 = 0;
    let mut has_time = false;
    let mut ampm: Option<bool> = None;
    let mut tz_min: Option<i64> = None;
    let mut nums: Vec<i64> = Vec::new();

    for raw_tok in cleaned.split_whitespace() {
        let tok = raw_tok.trim_end_matches('.');
        if tok.is_empty() {
            continue;
        }
        let low = tok.to_ascii_lowercase();
        if WEEKDAYS_SHORT.iter().any(|w| w.eq_ignore_ascii_case(tok))
            || WEEKDAYS_LONG.iter().any(|w| w.eq_ignore_ascii_case(tok))
        {
            continue;
        }
        if low == "am" {
            ampm = Some(false);
            continue;
        }
        if low == "pm" {
            ampm = Some(true);
            continue;
        }
        if let Some(m) = match_month_name(tok) {
            month = Some(m);
            continue;
        }
        if tok.contains('/') || (tok.contains('-') && year.is_none() && month.is_none() && !tok.starts_with(['+', '-'])) {
            let sep = if tok.contains('/') { '/' } else { '-' };
            let parts: Vec<&str> = tok.split(sep).collect();
            if parts.len() == 3 {
                if let (Ok(a), Ok(b), Ok(c)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>(), parts[2].parse::<i64>()) {
                    if parts[0].len() >= 4 || a > 31 {
                        year = Some(a);
                        month = Some(b - 1);
                        day = Some(c);
                    } else {
                        month = Some(a - 1);
                        day = Some(b);
                        year = Some(if (0..=99).contains(&c) { 1900 + c } else { c });
                    }
                    continue;
                }
            }
        }
        if tok.contains(':') && !has_time {
            let mut tstr = tok;
            if let Some(rest) = tstr.strip_suffix("am").or_else(|| tstr.strip_suffix("AM")) {
                ampm = Some(false);
                tstr = rest;
            } else if let Some(rest) = tstr.strip_suffix("pm").or_else(|| tstr.strip_suffix("PM")) {
                ampm = Some(true);
                tstr = rest;
            }
            let parts: Vec<&str> = tstr.split(':').collect();
            if (2..=3).contains(&parts.len()) {
                let Ok(hv) = parts[0].parse::<i64>() else { return f64::NAN };
                let Ok(mv) = parts[1].parse::<i64>() else { return f64::NAN };
                hour = hv;
                min = mv;
                if parts.len() == 3 {
                    if let Some((sp, fp)) = parts[2].split_once('.') {
                        let Ok(sv) = sp.parse::<i64>() else { return f64::NAN };
                        sec = sv;
                        let mut fbytes = [b'0'; 3];
                        for (k, ch) in fp.bytes().take(3).enumerate() {
                            if !ch.is_ascii_digit() {
                                return f64::NAN;
                            }
                            fbytes[k] = ch;
                        }
                        msec = ((fbytes[0] - b'0') as i64) * 100
                            + ((fbytes[1] - b'0') as i64) * 10
                            + ((fbytes[2] - b'0') as i64);
                    } else {
                        let Ok(sv) = parts[2].parse::<i64>() else { return f64::NAN };
                        sec = sv;
                    }
                }
                has_time = true;
                continue;
            }
        }
        if (has_time || !nums.is_empty()) && parse_tz_token(tok).is_some() && (tok.starts_with(['+', '-', 'G', 'g', 'U', 'u', 'Z', 'z', 'E', 'C', 'M', 'P'])) {
            tz_min = parse_tz_token(tok);
            continue;
        }
        if let Ok(n) = tok.parse::<i64>() {
            nums.push(n);
            continue;
        }
        if let Some(off) = parse_tz_token(tok) {
            tz_min = Some(off);
            continue;
        }
        return f64::NAN;
    }

    if let Some(is_pm) = ampm {
        if !(1..=12).contains(&hour) {
            return f64::NAN;
        }
        if is_pm && hour < 12 {
            hour += 12;
        } else if !is_pm && hour == 12 {
            hour = 0;
        }
    }

    if month.is_some() && year.is_none() && day.is_none() {
        if nums.len() == 2 {
            if nums[0] > 31 {
                year = Some(nums[0]);
                day = Some(nums[1]);
            } else {
                day = Some(nums[0]);
                let y = nums[1];
                year = Some(if (0..=99).contains(&y) { 1900 + y } else { y });
            }
        } else if nums.len() == 1 {
            if nums[0] > 31 {
                year = Some(nums[0]);
                day = Some(1);
            } else {
                day = Some(nums[0]);
                year = Some(2001);
            }
        }
    }

    let (Some(y), Some(m), Some(d)) = (year, month, day) else {
        return f64::NAN;
    };
    if !(0..=11).contains(&m) || d < 1 || d > (days_in_month(y, (m + 1) as u32) as i64) || hour > 24 || min > 59 || sec > 59 {
        return f64::NAN;
    }
    let raw_ms = days_from_civil(y, m, d) * 86_400_000
        + hour * 3_600_000
        + min * 60_000
        + sec * 1_000
        + msec;
    let utc_ms = match tz_min {
        Some(off_m) => raw_ms - off_m * 60_000,
        None => local_to_utc_ms(raw_ms),
    };
    time_clip(utc_ms as f64)
}

fn format_year_4(y: i64) -> String {
    if y < 0 {
        format!("-{:04}", y.unsigned_abs())
    } else {
        format!("{:04}", y)
    }
}

fn format_tz_offset(off_ms: i64) -> String {
    let total_min = off_ms / 60_000;
    let sign = if total_min >= 0 { '+' } else { '-' };
    let abs_m = total_min.unsigned_abs();
    format!("GMT{}{:02}{:02}", sign, abs_m / 60, abs_m % 60)
}

fn format_date_full(utc_ms: f64) -> String {
    if !utc_ms.is_finite() {
        return "Invalid Date".to_string();
    }
    let u = utc_ms as i64;
    let off = local_offset_ms(u);
    let (y, m, d, wd, hh, mm, ss, _) = breakdown_ms(u + off);
    format!(
        "{} {} {:02} {} {:02}:{:02}:{:02} {}",
        WEEKDAYS_SHORT[wd as usize],
        MONTHS_SHORT[m as usize],
        d,
        format_year_4(y),
        hh,
        mm,
        ss,
        format_tz_offset(off)
    )
}

fn this_time_value(vm: &mut Vm, this_val: Val) -> Result<f64, Val> {
    if let Some(oid) = this_val.as_obj() {
        if let ObjectKind::Date(t) = vm.obj(oid).kind {
            return Ok(t);
        }
    }
    Err(vm.err_type("this is not a Date object"))
}

fn set_this_time(vm: &mut Vm, this_val: Val, t: f64) -> Result<Val, Val> {
    let is_date = this_val
        .as_obj()
        .is_some_and(|oid| matches!(vm.obj(oid).kind, ObjectKind::Date(_)));
    if !is_date {
        return Err(vm.err_type("this is not a Date object"));
    }
    let oid = this_val.as_obj().unwrap();
    let clipped = time_clip(t);
    if let ObjectKind::Date(slot) = &mut vm.obj_mut(oid).kind {
        *slot = clipped;
    }
    Ok(val_num(clipped))
}

fn init_date(vm: &mut Vm) {
    let date_proto = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.object_proto),
        ObjectKind::Ordinary,
    ));
    let date_ctor = vm.new_native_fn("Date", 7, date_ctor_fn, true);
    vm.intrinsics.date_proto = date_proto;
    vm.intrinsics.date_ctor = date_ctor;
    link_ctor_proto(vm, date_ctor, date_proto);

    def_method(vm, date_ctor, "now", 0, date_now);
    def_method(vm, date_ctor, "parse", 1, date_parse);
    def_method(vm, date_ctor, "UTC", 7, date_utc);

    def_method(vm, date_proto, "getTime", 0, date_get_time);
    def_method(vm, date_proto, "valueOf", 0, date_get_time);
    def_method(vm, date_proto, "getFullYear", 0, date_get_full_year);
    def_method(vm, date_proto, "getUTCFullYear", 0, date_get_utc_full_year);
    def_method(vm, date_proto, "getYear", 0, date_get_year);
    def_method(vm, date_proto, "getMonth", 0, date_get_month);
    def_method(vm, date_proto, "getUTCMonth", 0, date_get_utc_month);
    def_method(vm, date_proto, "getDate", 0, date_get_date);
    def_method(vm, date_proto, "getUTCDate", 0, date_get_utc_date);
    def_method(vm, date_proto, "getDay", 0, date_get_day);
    def_method(vm, date_proto, "getUTCDay", 0, date_get_utc_day);
    def_method(vm, date_proto, "getHours", 0, date_get_hours);
    def_method(vm, date_proto, "getUTCHours", 0, date_get_utc_hours);
    def_method(vm, date_proto, "getMinutes", 0, date_get_minutes);
    def_method(vm, date_proto, "getUTCMinutes", 0, date_get_utc_minutes);
    def_method(vm, date_proto, "getSeconds", 0, date_get_seconds);
    def_method(vm, date_proto, "getUTCSeconds", 0, date_get_utc_seconds);
    def_method(vm, date_proto, "getMilliseconds", 0, date_get_milliseconds);
    def_method(vm, date_proto, "getUTCMilliseconds", 0, date_get_utc_milliseconds);
    def_method(vm, date_proto, "getTimezoneOffset", 0, date_get_timezone_offset);

    def_method(vm, date_proto, "setTime", 1, date_set_time);
    def_method(vm, date_proto, "setFullYear", 3, date_set_full_year);
    def_method(vm, date_proto, "setUTCFullYear", 3, date_set_utc_full_year);
    def_method(vm, date_proto, "setYear", 1, date_set_year);
    def_method(vm, date_proto, "setMonth", 2, date_set_month);
    def_method(vm, date_proto, "setUTCMonth", 2, date_set_utc_month);
    def_method(vm, date_proto, "setDate", 1, date_set_date);
    def_method(vm, date_proto, "setUTCDate", 1, date_set_utc_date);
    def_method(vm, date_proto, "setHours", 4, date_set_hours);
    def_method(vm, date_proto, "setUTCHours", 4, date_set_utc_hours);
    def_method(vm, date_proto, "setMinutes", 3, date_set_minutes);
    def_method(vm, date_proto, "setUTCMinutes", 3, date_set_utc_minutes);
    def_method(vm, date_proto, "setSeconds", 2, date_set_seconds);
    def_method(vm, date_proto, "setUTCSeconds", 2, date_set_utc_seconds);
    def_method(vm, date_proto, "setMilliseconds", 1, date_set_milliseconds);
    def_method(vm, date_proto, "setUTCMilliseconds", 1, date_set_utc_milliseconds);

    def_method(vm, date_proto, "toISOString", 0, date_to_iso_string);
    def_method(vm, date_proto, "toJSON", 1, date_to_json);
    let utc_str_fn = def_method(vm, date_proto, "toUTCString", 0, date_to_utc_string);
    def_prop(vm, date_proto, "toGMTString", val_obj(utc_str_fn), PROP_METHOD);
    def_method(vm, date_proto, "toDateString", 0, date_to_date_string);
    def_method(vm, date_proto, "toTimeString", 0, date_to_time_string);
    def_method(vm, date_proto, "toString", 0, date_to_string);
    def_method(vm, date_proto, "toLocaleString", 0, date_to_locale_string);
    def_method(vm, date_proto, "toLocaleDateString", 0, date_to_locale_date_string);
    def_method(vm, date_proto, "toLocaleTimeString", 0, date_to_locale_time_string);

    let to_prim = vm.new_native_fn("[Symbol.toPrimitive]", 1, date_to_primitive, false);
    def_sym_prop(vm, date_proto, SYM_TO_PRIMITIVE, val_obj(to_prim), PROP_CONFIGURABLE);

    def_prop(vm, vm.global, "Date", val_obj(date_ctor), PROP_METHOD);
}

fn date_ctor_fn(vm: &mut Vm, _this_val: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        let s = format_date_full(now_ms());
        return Ok(vm.alloc_str_utf8(&s));
    }
    let tv = if args.is_empty() {
        time_clip(now_ms())
    } else if args.len() == 1 {
        let v = args[0];
        let date_num = if let Some(oid) = v.as_obj() {
            if let ObjectKind::Date(t) = vm.obj(oid).kind {
                Some(t)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(t) = date_num {
            time_clip(t)
        } else {
            let prim = vm.to_primitive(v, None)?;
            if let Some(sid) = prim.as_str() {
                let s = String::from_utf16_lossy(vm.get_str(sid));
                parse_date_str(&s)
            } else {
                time_clip(vm.to_number(prim)?)
            }
        }
    } else {
        let y = vm.to_number(args[0])?;
        let m = vm.to_number(args[1])?;
        let dt = if args.len() > 2 { vm.to_number(args[2])? } else { 1.0 };
        let h = if args.len() > 3 { vm.to_number(args[3])? } else { 0.0 };
        let min = if args.len() > 4 { vm.to_number(args[4])? } else { 0.0 };
        let s = if args.len() > 5 { vm.to_number(args[5])? } else { 0.0 };
        let ms = if args.len() > 6 { vm.to_number(args[6])? } else { 0.0 };
        make_date_ms(y, m, dt, h, min, s, ms, true, true)
    };
    let proto = subclass_proto(vm, new_target, vm.intrinsics.date_ctor, vm.intrinsics.date_proto)?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Date(tv)))))
}

fn date_now(_vm: &mut Vm, _this_val: Val, _args: &[Val], _new_target: Val) -> Result<Val, Val> {
    Ok(val_num(now_ms()))
}

fn date_parse(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    let s = vm.to_rust_string(arg_at(args, 0))?;
    Ok(val_num(parse_date_str(&s)))
}

fn date_utc(vm: &mut Vm, _this_val: Val, args: &[Val], _new_target: Val) -> Result<Val, Val> {
    if args.is_empty() {
        return Ok(val_num(f64::NAN));
    }
    let y = vm.to_number(args[0])?;
    let m = if args.len() > 1 { vm.to_number(args[1])? } else { 0.0 };
    let dt = if args.len() > 2 { vm.to_number(args[2])? } else { 1.0 };
    let h = if args.len() > 3 { vm.to_number(args[3])? } else { 0.0 };
    let min = if args.len() > 4 { vm.to_number(args[4])? } else { 0.0 };
    let s = if args.len() > 5 { vm.to_number(args[5])? } else { 0.0 };
    let ms = if args.len() > 6 { vm.to_number(args[6])? } else { 0.0 };
    Ok(val_num(make_date_ms(y, m, dt, h, min, s, ms, false, true)))
}

fn date_field(vm: &mut Vm, this_val: Val, is_local: bool, pick: fn((i64, i32, i32, i32, i32, i32, i32, i32)) -> f64) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Ok(val_num(f64::NAN));
    }
    let u = t as i64;
    let ms = if is_local { u + local_offset_ms(u) } else { u };
    Ok(val_num(pick(breakdown_ms(ms))))
}

fn date_get_time(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    Ok(val_num(this_time_value(vm, this_val)?))
}
fn date_get_full_year(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.0 as f64)
}
fn date_get_utc_full_year(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.0 as f64)
}
fn date_get_year(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| (f.0 - 1900) as f64)
}
fn date_get_month(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.1 as f64)
}
fn date_get_utc_month(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.1 as f64)
}
fn date_get_date(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.2 as f64)
}
fn date_get_utc_date(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.2 as f64)
}
fn date_get_day(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.3 as f64)
}
fn date_get_utc_day(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.3 as f64)
}
fn date_get_hours(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.4 as f64)
}
fn date_get_utc_hours(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.4 as f64)
}
fn date_get_minutes(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.5 as f64)
}
fn date_get_utc_minutes(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.5 as f64)
}
fn date_get_seconds(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.6 as f64)
}
fn date_get_utc_seconds(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.6 as f64)
}
fn date_get_milliseconds(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, true, |f| f.7 as f64)
}
fn date_get_utc_milliseconds(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    date_field(vm, this_val, false, |f| f.7 as f64)
}

fn date_get_timezone_offset(vm: &mut Vm, this_val: Val, _a: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Ok(val_num(f64::NAN));
    }
    let off_min = -(local_offset_ms(t as i64) as f64) / 60_000.0;
    Ok(val_num(if off_min == 0.0 { 0.0 } else { off_min }))
}

fn date_set_time(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    this_time_value(vm, this_val)?;
    let n = vm.to_number(arg_at(args, 0))?;
    set_this_time(vm, this_val, n)
}

fn date_set_parts(
    vm: &mut Vm,
    this_val: Val,
    args: &[Val],
    is_local: bool,
    nan_as_zero: bool,
    max_args: usize,
    apply: fn(&mut (f64, f64, f64, f64, f64, f64, f64), &[f64]),
) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    let count = args.len().min(max_args).max(1);
    let mut nums = Vec::with_capacity(count);
    for i in 0..count {
        nums.push(vm.to_number(arg_at(args, i))?);
    }
    let base = if t.is_finite() {
        let u = t as i64;
        if is_local { u + local_offset_ms(u) } else { u }
    } else if nan_as_zero {
        0
    } else {
        return set_this_time(vm, this_val, f64::NAN);
    };
    let (y, m, d, _, hh, mm, ss, ms) = breakdown_ms(base);
    let mut fields = (y as f64, m as f64, d as f64, hh as f64, mm as f64, ss as f64, ms as f64);
    apply(&mut fields, &nums);
    let new_t = make_date_ms(fields.0, fields.1, fields.2, fields.3, fields.4, fields.5, fields.6, is_local, false);
    set_this_time(vm, this_val, new_t)
}

fn apply_full_year(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.0 = n[0];
    if n.len() > 1 { f.1 = n[1]; }
    if n.len() > 2 { f.2 = n[2]; }
}
fn apply_month(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.1 = n[0];
    if n.len() > 1 { f.2 = n[1]; }
}
fn apply_date(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.2 = n[0];
}
fn apply_hours(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.3 = n[0];
    if n.len() > 1 { f.4 = n[1]; }
    if n.len() > 2 { f.5 = n[2]; }
    if n.len() > 3 { f.6 = n[3]; }
}
fn apply_minutes(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.4 = n[0];
    if n.len() > 1 { f.5 = n[1]; }
    if n.len() > 2 { f.6 = n[2]; }
}
fn apply_seconds(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.5 = n[0];
    if n.len() > 1 { f.6 = n[1]; }
}
fn apply_ms(f: &mut (f64, f64, f64, f64, f64, f64, f64), n: &[f64]) {
    f.6 = n[0];
}

fn date_set_full_year(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, true, 3, apply_full_year)
}
fn date_set_utc_full_year(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, true, 3, apply_full_year)
}
fn date_set_year(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    let y = vm.to_number(arg_at(args, 0))?;
    if y.is_nan() {
        return set_this_time(vm, this_val, f64::NAN);
    }
    let base = if t.is_finite() { (t as i64) + local_offset_ms(t as i64) } else { 0 };
    let (_, m, d, _, hh, mm, ss, ms) = breakdown_ms(base);
    let yr = if (0.0..=99.0).contains(&y.trunc()) { 1900.0 + y.trunc() } else { y.trunc() };
    let new_t = make_date_ms(yr, m as f64, d as f64, hh as f64, mm as f64, ss as f64, ms as f64, true, false);
    set_this_time(vm, this_val, new_t)
}
fn date_set_month(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, false, 2, apply_month)
}
fn date_set_utc_month(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, false, 2, apply_month)
}
fn date_set_date(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, false, 1, apply_date)
}
fn date_set_utc_date(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, false, 1, apply_date)
}
fn date_set_hours(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, false, 4, apply_hours)
}
fn date_set_utc_hours(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, false, 4, apply_hours)
}
fn date_set_minutes(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, false, 3, apply_minutes)
}
fn date_set_utc_minutes(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, false, 3, apply_minutes)
}
fn date_set_seconds(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, false, 2, apply_seconds)
}
fn date_set_utc_seconds(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, false, 2, apply_seconds)
}
fn date_set_milliseconds(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, true, false, 1, apply_ms)
}
fn date_set_utc_milliseconds(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_set_parts(vm, this_val, args, false, false, 1, apply_ms)
}

fn date_to_iso_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Err(vm.err_range("Invalid time value"));
    }
    let (y, m, d, _, hh, mm, ss, ms) = breakdown_ms(t as i64);
    let y_str = if (0..=9999).contains(&y) {
        format!("{:04}", y)
    } else if y < 0 {
        format!("-{:06}", y.unsigned_abs())
    } else {
        format!("+{:06}", y)
    };
    let s = format!("{y_str}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", m + 1, d, hh, mm, ss, ms);
    Ok(vm.alloc_str_utf8(&s))
}

fn date_to_json(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let o = vm.to_object(this_val)?;
    let tv = vm.to_primitive(val_obj(o), Some(false))?;
    if let Some(n) = tv.as_num() {
        if !n.is_finite() {
            return Ok(VAL_NULL);
        }
    }
    let iso_atom = vm.atoms.intern_str("toISOString");
    let method = vm.get_prop_atom(val_obj(o), iso_atom)?;
    vm.call_val(method, val_obj(o), &[])
}

fn date_to_utc_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Ok(vm.alloc_str_utf8("Invalid Date"));
    }
    let (y, m, d, wd, hh, mm, ss, _) = breakdown_ms(t as i64);
    let s = format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        WEEKDAYS_SHORT[wd as usize],
        d,
        MONTHS_SHORT[m as usize],
        format_year_4(y),
        hh,
        mm,
        ss
    );
    Ok(vm.alloc_str_utf8(&s))
}

fn date_to_date_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Ok(vm.alloc_str_utf8("Invalid Date"));
    }
    let u = t as i64;
    let (y, m, d, wd, _, _, _, _) = breakdown_ms(u + local_offset_ms(u));
    let s = format!(
        "{} {} {:02} {}",
        WEEKDAYS_SHORT[wd as usize],
        MONTHS_SHORT[m as usize],
        d,
        format_year_4(y)
    );
    Ok(vm.alloc_str_utf8(&s))
}

fn date_to_time_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Ok(vm.alloc_str_utf8("Invalid Date"));
    }
    let u = t as i64;
    let off = local_offset_ms(u);
    let (_, _, _, _, hh, mm, ss, _) = breakdown_ms(u + off);
    let s = format!("{:02}:{:02}:{:02} {}", hh, mm, ss, format_tz_offset(off));
    Ok(vm.alloc_str_utf8(&s))
}

fn date_to_string(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    Ok(vm.alloc_str_utf8(&format_date_full(t)))
}

fn date_to_locale_common(vm: &mut Vm, this_val: Val, args: &[Val], mode: u8) -> Result<Val, Val> {
    let t = this_time_value(vm, this_val)?;
    if !t.is_finite() {
        return Ok(vm.alloc_str_utf8("Invalid Date"));
    }
    let mut opts = parse_intl_date_opts(vm, args, mode)?;
    if opts.year.is_empty() && opts.month.is_empty() && opts.day.is_empty()
        && opts.hour.is_empty() && opts.minute.is_empty() && opts.second.is_empty() && opts.weekday.is_empty()
    {
        if mode != 2 {
            opts.year = "numeric".to_string();
            opts.month = "numeric".to_string();
            opts.day = "numeric".to_string();
        }
        if mode != 1 {
            opts.hour = "numeric".to_string();
            opts.minute = "2-digit".to_string();
            opts.second = "2-digit".to_string();
        }
    }
    let parts = format_date_parts(&opts, t).map_err(|m| vm.err_range(m))?;
    let s: String = parts.into_iter().map(|(_, v)| v).collect();
    Ok(vm.alloc_str_utf8(&s))
}

fn date_to_locale_string(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_to_locale_common(vm, this_val, args, 0)
}
fn date_to_locale_date_string(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_to_locale_common(vm, this_val, args, 1)
}
fn date_to_locale_time_string(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    date_to_locale_common(vm, this_val, args, 2)
}

fn date_to_primitive(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if !this_val.is_obj() {
        return Err(vm.err_type("Date.prototype[Symbol.toPrimitive] requires an object"));
    }
    let hint_val = arg_at(args, 0);
    let Some(sid) = hint_val.as_str() else {
        return Err(vm.err_type("Invalid hint in Date.prototype[Symbol.toPrimitive]"));
    };
    let hint = String::from_utf16_lossy(vm.get_str(sid));
    let methods = match hint.as_str() {
        "string" | "default" => [ATOM_TO_STRING, ATOM_VALUE_OF],
        "number" => [ATOM_VALUE_OF, ATOM_TO_STRING],
        _ => return Err(vm.err_type("Invalid hint in Date.prototype[Symbol.toPrimitive]")),
    };
    for m in methods {
        let f = vm.get_prop_atom(this_val, m)?;
        if vm.is_callable(f) {
            let res = vm.call_val(f, this_val, &[])?;
            if !res.is_obj() {
                return Ok(res);
            }
        }
    }
    Err(vm.err_type("Cannot convert Date object to primitive value"))
}

fn canonicalize_locale_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(['-', '_']).collect();
    if parts.is_empty() || parts[0].len() < 2 || parts[0].len() > 8 || !parts[0].chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut out = parts[0].to_ascii_lowercase();
    let mut in_ext = false;
    for (idx, p) in parts.iter().enumerate().skip(1) {
        if p.is_empty() || p.len() > 8 || !p.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        out.push('-');
        if p.len() == 1 {
            in_ext = true;
            out.push_str(&p.to_ascii_lowercase());
        } else if in_ext {
            out.push_str(&p.to_ascii_lowercase());
        } else if idx == 1 && p.len() == 4 && p.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut chs = p.chars();
            out.push(chs.next().unwrap().to_ascii_uppercase());
            out.push_str(&chs.as_str().to_ascii_lowercase());
        } else if (p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
            || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit()))
        {
            out.push_str(&p.to_ascii_uppercase());
        } else {
            out.push_str(&p.to_ascii_lowercase());
        }
    }
    Some(out)
}

fn resolve_locale_list(vm: &mut Vm, locales: Val) -> Result<Vec<String>, Val> {
    if locales.is_undef() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    if locales.is_str() {
        let s = vm.to_rust_string(locales)?;
        let Some(canon) = canonicalize_locale_tag(&s) else {
            return Err(vm.err_range(&format!("Incorrect locale information provided: {s}")));
        };
        out.push(canon);
        return Ok(out);
    }
    let oid = vm.to_object(locales)?;
    let len_v = vm.get_prop_atom(val_obj(oid), ATOM_LENGTH)?;
    let len = vm.to_length(len_v)?;
    for i in 0..len {
        let ik = vm.alloc_str_utf8(&i.to_string());
        if vm.has_property(oid, ik)? {
            let item = vm.get_index_with_receiver(val_obj(oid), i as u32, val_obj(oid))?;
            if !item.is_str() && !item.is_obj() {
                return Err(vm.err_type("Language ID should be string or object"));
            }
            let s = vm.to_rust_string(item)?;
            let Some(canon) = canonicalize_locale_tag(&s) else {
                return Err(vm.err_range(&format!("Incorrect locale information provided: {s}")));
            };
            if !out.contains(&canon) {
                out.push(canon);
            }
        }
    }
    Ok(out)
}

fn primary_locale(vm: &mut Vm, locales: Val) -> Result<String, Val> {
    let list = resolve_locale_list(vm, locales)?;
    Ok(list.into_iter().next().unwrap_or_else(|| "en-US".to_string()))
}

fn currency_digits(code: &str) -> usize {
    match code {
        "JPY" | "KRW" | "VND" | "CLP" | "ISK" => 0,
        "BHD" | "JOD" | "KWD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

fn currency_symbol(code: &str) -> String {
    match code {
        "USD" => "$".to_string(),
        "EUR" => "€".to_string(),
        "GBP" => "£".to_string(),
        "JPY" => "¥".to_string(),
        "CNY" => "CN¥".to_string(),
        "CAD" => "CA$".to_string(),
        "AUD" => "A$".to_string(),
        "INR" => "₹".to_string(),
        "KRW" => "₩".to_string(),
        _ => format!("{code}\u{00a0}"),
    }
}

fn get_opt_digits(vm: &mut Vm, opts: Val, name: &str, min_v: usize, max_v: usize) -> Result<Option<usize>, Val> {
    let v = get_opt_prop(vm, opts, name)?;
    if v.is_undef() {
        return Ok(None);
    }
    let n = vm.to_number(v)?;
    if !n.is_finite() || n.floor() < (min_v as f64) || n.floor() > (max_v as f64) {
        return Err(vm.err_range(&format!("{name} value is out of range")));
    }
    Ok(Some(n.floor() as usize))
}

fn parse_intl_num_opts(vm: &mut Vm, args: &[Val]) -> Result<IntlNumOpts, Val> {
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    if opts.is_null() {
        return Err(vm.err_type("Options cannot be null"));
    }
    let style = get_opt_str(vm, opts, "style")?.unwrap_or_else(|| "decimal".to_string());
    if !matches!(style.as_str(), "decimal" | "percent" | "currency" | "unit") {
        return Err(vm.err_range(&format!("Invalid style: {style}")));
    }
    let currency = if let Some(c) = get_opt_str(vm, opts, "currency")? {
        if c.len() != 3 || !c.chars().all(|ch| ch.is_ascii_alphabetic()) {
            return Err(vm.err_range(&format!("Invalid currency code: {c}")));
        }
        c.to_ascii_uppercase()
    } else if style == "currency" {
        return Err(vm.err_type("Currency code is required with currency style"));
    } else {
        String::new()
    };
    let notation = get_opt_str(vm, opts, "notation")?.unwrap_or_else(|| "standard".to_string());
    if !matches!(notation.as_str(), "standard" | "scientific" | "engineering" | "compact") {
        return Err(vm.err_range(&format!("Invalid notation: {notation}")));
    }
    let ug_val = get_opt_prop(vm, opts, "useGrouping")?;
    let use_grouping = if ug_val.is_undef() {
        true
    } else if ug_val.is_str() {
        let s = vm.to_rust_string(ug_val)?;
        s != "false" && !s.is_empty()
    } else {
        vm.to_boolean(ug_val)
    };
    let min_int = get_opt_digits(vm, opts, "minimumIntegerDigits", 1, 21)?.unwrap_or(1);
    let opt_min_f = get_opt_digits(vm, opts, "minimumFractionDigits", 0, 100)?;
    let opt_max_f = get_opt_digits(vm, opts, "maximumFractionDigits", 0, 100)?;

    let (def_min, def_max) = if notation == "compact" && opt_min_f.is_none() && opt_max_f.is_none() {
        (0, 1)
    } else if style == "currency" {
        let cd = currency_digits(&currency);
        (cd, cd)
    } else if style == "percent" {
        (0, 0)
    } else {
        (0, 3)
    };

    let min_frac = opt_min_f.unwrap_or(def_min);
    let max_frac = match opt_max_f {
        Some(mx) => {
            if mx < min_frac {
                return Err(vm.err_range("maximumFractionDigits < minimumFractionDigits"));
            }
            mx
        }
        None => def_max.max(min_frac),
    };

    Ok(IntlNumOpts {
        locale,
        style,
        currency,
        use_grouping,
        min_int,
        min_frac,
        max_frac,
        notation,
    })
}

fn format_number_parts(opts: &IntlNumOpts, raw_n: f64) -> Vec<(&'static str, String)> {
    let mut parts = Vec::new();
    if raw_n.is_nan() {
        parts.push(("nan", "NaN".to_string()));
        return parts;
    }
    let neg = raw_n.is_sign_negative() && raw_n != 0.0;
    if neg {
        parts.push(("minusSign", "-".to_string()));
    }
    if opts.style == "currency" {
        parts.push(("currency", currency_symbol(&opts.currency)));
    }
    if !raw_n.is_finite() {
        parts.push(("infinity", "∞".to_string()));
        if opts.style == "percent" {
            parts.push(("percentSign", "%".to_string()));
        }
        return parts;
    }

    let mut val = raw_n.abs();
    if opts.style == "percent" {
        val *= 100.0;
    }

    let mut compact_suffix: Option<&'static str> = None;
    let effective_min_frac = opts.min_frac;
    let mut effective_max_frac = opts.max_frac;
    if opts.notation == "compact" {
        if val >= 999_950_000_000.0 {
            val /= 1e12;
            compact_suffix = Some("T");
        } else if val >= 999_950_000.0 {
            val /= 1e9;
            compact_suffix = Some("B");
        } else if val >= 999_950.0 {
            val /= 1e6;
            compact_suffix = Some("M");
        } else if val >= 1_000.0 {
            val /= 1e3;
            compact_suffix = Some("K");
        }
        if compact_suffix.is_some() && val >= 100.0 && effective_min_frac == 0 {
            effective_max_frac = 0;
        }
    }

    let prec = effective_max_frac.min(20);
    let rounded_val = if val < 1e15 && prec <= 9 {
        let scale = 10f64.powi(prec as i32);
        ((val * scale) + 1e-12).round() / scale
    } else {
        val
    };
    let formatted = format!("{:.prec$}", rounded_val, prec = prec);
    let (raw_int, raw_frac) = match formatted.split_once('.') {
        Some((i, f)) => (i, f),
        None => (formatted.as_str(), ""),
    };

    let mut int_str = if raw_int.len() < opts.min_int {
        format!("{}{raw_int}", "0".repeat(opts.min_int - raw_int.len()))
    } else {
        raw_int.to_string()
    };
    if int_str.is_empty() {
        int_str.push('0');
    }

    let mut frac_bytes = raw_frac.as_bytes().to_vec();
    while frac_bytes.len() > effective_min_frac && frac_bytes.last() == Some(&b'0') {
        frac_bytes.pop();
    }
    while frac_bytes.len() < effective_min_frac {
        frac_bytes.push(b'0');
    }

    if opts.use_grouping && int_str.len() > 3 {
        let bytes = int_str.as_bytes();
        let first_len = {
            let r = bytes.len() % 3;
            if r == 0 { 3 } else { r }
        };
        parts.push(("integer", std::str::from_utf8(&bytes[..first_len]).unwrap().to_string()));
        let mut idx = first_len;
        while idx < bytes.len() {
            parts.push(("group", ",".to_string()));
            parts.push(("integer", std::str::from_utf8(&bytes[idx..idx + 3]).unwrap().to_string()));
            idx += 3;
        }
    } else {
        parts.push(("integer", int_str));
    }

    if !frac_bytes.is_empty() {
        parts.push(("decimal", ".".to_string()));
        parts.push(("fraction", String::from_utf8(frac_bytes).unwrap()));
    }
    if let Some(sfx) = compact_suffix {
        parts.push(("compact", sfx.to_string()));
    }
    if opts.style == "percent" {
        parts.push(("percentSign", "%".to_string()));
    }
    parts
}

fn resolve_iana_tz_offset_ms(tz: &str, utc_ms: i64) -> Result<Option<i64>, &'static str> {
    if tz.is_empty() || tz == "Local" {
        return Ok(None);
    }
    let up = tz.to_ascii_uppercase();
    let fixed_hours: i64 = match up.as_str() {
        "UTC" | "GMT" | "ETC/UTC" | "ETC/GMT" | "Z" | "EUROPE/LONDON" => 0,
        "EUROPE/PARIS" | "EUROPE/BERLIN" | "EUROPE/MADRID" | "EUROPE/ROME" => 1,
        "EUROPE/ATHENS" | "AFRICA/CAIRO" => 2,
        "EUROPE/MOSCOW" => 3,
        "ASIA/DUBAI" => 4,
        "ASIA/KOLKATA" | "ASIA/CALCUTTA" => return Ok(Some(5 * 3_600_000 + 30 * 60_000)),
        "ASIA/BANGKOK" => 7,
        "ASIA/SHANGHAI" | "ASIA/HONG_KONG" | "ASIA/SINGAPORE" | "ASIA/TAIPEI" => 8,
        "ASIA/TOKYO" | "ASIA/SEOUL" => 9,
        "AUSTRALIA/SYDNEY" => 10,
        "PACIFIC/AUCKLAND" => 12,
        "AMERICA/SAO_PAULO" => -3,
        "AMERICA/NEW_YORK" | "AMERICA/TORONTO" | "US/EASTERN" => -5,
        "AMERICA/CHICAGO" | "US/CENTRAL" => -6,
        "AMERICA/DENVER" | "US/MOUNTAIN" => -7,
        "AMERICA/LOS_ANGELES" | "AMERICA/VANCOUVER" | "US/PACIFIC" => -8,
        _ => {
            if let Some(off_m) = parse_tz_token(tz) {
                return Ok(Some(off_m * 60_000));
            }
            if tz.contains('/') && tz.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '_' | '-')) {
                return Ok(Some(local_offset_ms(utc_ms)));
            }
            return Err("Invalid time zone specified");
        }
    };
    Ok(Some(fixed_hours * 3_600_000))
}

fn parse_intl_date_opts(vm: &mut Vm, args: &[Val], default_mode: u8) -> Result<IntlDateOpts, Val> {
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    if opts.is_null() {
        return Err(vm.err_type("Options cannot be null"));
    }
    let time_zone_effective = if let Some(tz) = get_opt_str(vm, opts, "timeZone")? {
        resolve_iana_tz_offset_ms(&tz, 0).map_err(|m| vm.err_range(m))?;
        tz
    } else {
        "Local".to_string()
    };

    let h12_prop = get_opt_prop(vm, opts, "hour12")?;
    let mut hour12 = if h12_prop.is_undef() {
        None
    } else {
        Some(vm.to_boolean(h12_prop))
    };
    if hour12.is_none() {
        if let Some(hc) = get_opt_str(vm, opts, "hourCycle")? {
            hour12 = match hc.as_str() {
                "h11" | "h12" => Some(true),
                "h23" | "h24" => Some(false),
                _ => return Err(vm.err_range("Invalid hourCycle")),
            };
        }
    }

    let mut weekday = get_opt_str(vm, opts, "weekday")?.unwrap_or_default();
    let mut year = get_opt_str(vm, opts, "year")?.unwrap_or_default();
    let mut month = get_opt_str(vm, opts, "month")?.unwrap_or_default();
    let mut day = get_opt_str(vm, opts, "day")?.unwrap_or_default();
    let mut hour = get_opt_str(vm, opts, "hour")?.unwrap_or_default();
    let mut minute = get_opt_str(vm, opts, "minute")?.unwrap_or_default();
    let mut second = get_opt_str(vm, opts, "second")?.unwrap_or_default();

    if let Some(ds) = get_opt_str(vm, opts, "dateStyle")? {
        match ds.as_str() {
            "full" => {
                weekday = "long".to_string();
                year = "numeric".to_string();
                month = "long".to_string();
                day = "numeric".to_string();
            }
            "long" => {
                year = "numeric".to_string();
                month = "long".to_string();
                day = "numeric".to_string();
            }
            "medium" => {
                year = "numeric".to_string();
                month = "short".to_string();
                day = "numeric".to_string();
            }
            "short" => {
                year = "2-digit".to_string();
                month = "numeric".to_string();
                day = "numeric".to_string();
            }
            _ => return Err(vm.err_range("Invalid dateStyle")),
        }
    }
    if let Some(ts) = get_opt_str(vm, opts, "timeStyle")? {
        match ts.as_str() {
            "full" | "long" | "medium" => {
                hour = "numeric".to_string();
                minute = "2-digit".to_string();
                second = "2-digit".to_string();
            }
            "short" => {
                hour = "numeric".to_string();
                minute = "2-digit".to_string();
            }
            _ => return Err(vm.err_range("Invalid timeStyle")),
        }
    }

    if default_mode == 3
        && weekday.is_empty() && year.is_empty() && month.is_empty() && day.is_empty()
        && hour.is_empty() && minute.is_empty() && second.is_empty()
    {
        year = "numeric".to_string();
        month = "numeric".to_string();
        day = "numeric".to_string();
    }

    Ok(IntlDateOpts {
        locale,
        time_zone: time_zone_effective,
        hour12,
        year,
        month,
        day,
        hour,
        minute,
        second,
        weekday,
    })
}

fn format_date_parts(opts: &IntlDateOpts, raw_ms: f64) -> Result<Vec<(&'static str, String)>, &'static str> {
    let clipped = time_clip(raw_ms);
    if clipped.is_nan() {
        return Err("Invalid time value");
    }
    let u = clipped as i64;
    let off = match resolve_iana_tz_offset_ms(&opts.time_zone, u)? {
        Some(o) => o,
        None => local_offset_ms(u),
    };
    let (y, m, d, wd, hh, mm, ss, _) = breakdown_ms(u + off);
    let mut parts: Vec<(&'static str, String)> = Vec::new();

    if !opts.weekday.is_empty() {
        let w = match opts.weekday.as_str() {
            "long" => WEEKDAYS_LONG[wd as usize].to_string(),
            "narrow" => WEEKDAYS_SHORT[wd as usize][..1].to_string(),
            _ => WEEKDAYS_SHORT[wd as usize].to_string(),
        };
        parts.push(("weekday", w));
    }

    let has_date = !opts.year.is_empty() || !opts.month.is_empty() || !opts.day.is_empty();
    let text_month = matches!(opts.month.as_str(), "long" | "short" | "narrow");
    if has_date {
        if !parts.is_empty() {
            parts.push(("literal", ", ".to_string()));
        }
        if text_month {
            let mstr = match opts.month.as_str() {
                "long" => MONTHS_LONG[m as usize].to_string(),
                "narrow" => MONTHS_LONG[m as usize][..1].to_string(),
                _ => MONTHS_SHORT[m as usize].to_string(),
            };
            parts.push(("month", mstr));
            if !opts.day.is_empty() {
                parts.push(("literal", " ".to_string()));
                let dstr = if opts.day == "2-digit" { format!("{:02}", d) } else { d.to_string() };
                parts.push(("day", dstr));
            }
            if !opts.year.is_empty() {
                parts.push(("literal", if !opts.day.is_empty() { ", ".to_string() } else { " ".to_string() }));
                let ystr = if opts.year == "2-digit" { format!("{:02}", y.rem_euclid(100)) } else { y.to_string() };
                parts.push(("year", ystr));
            }
        } else {
            let mut need_slash = false;
            if !opts.month.is_empty() {
                let mstr = if opts.month == "2-digit" { format!("{:02}", m + 1) } else { (m + 1).to_string() };
                parts.push(("month", mstr));
                need_slash = true;
            }
            if !opts.day.is_empty() {
                if need_slash {
                    parts.push(("literal", "/".to_string()));
                }
                let dstr = if opts.day == "2-digit" { format!("{:02}", d) } else { d.to_string() };
                parts.push(("day", dstr));
                need_slash = true;
            }
            if !opts.year.is_empty() {
                if need_slash {
                    parts.push(("literal", "/".to_string()));
                }
                let ystr = if opts.year == "2-digit" { format!("{:02}", y.rem_euclid(100)) } else { y.to_string() };
                parts.push(("year", ystr));
            }
        }
    }

    let has_time = !opts.hour.is_empty() || !opts.minute.is_empty() || !opts.second.is_empty();
    if has_time {
        if !parts.is_empty() {
            parts.push(("literal", ", ".to_string()));
        }
        let use_12 = opts.hour12.unwrap_or_else(|| opts.locale.starts_with("en"));
        let mut need_colon = false;
        if !opts.hour.is_empty() {
            let disp_h = if use_12 {
                let h12 = hh % 12;
                if h12 == 0 { 12 } else { h12 }
            } else {
                hh
            };
            let hstr = if opts.hour == "2-digit" { format!("{:02}", disp_h) } else { disp_h.to_string() };
            parts.push(("hour", hstr));
            need_colon = true;
        }
        if !opts.minute.is_empty() {
            if need_colon {
                parts.push(("literal", ":".to_string()));
            }
            let mstr = if opts.minute == "2-digit" || need_colon { format!("{:02}", mm) } else { mm.to_string() };
            parts.push(("minute", mstr));
            need_colon = true;
        }
        if !opts.second.is_empty() {
            if need_colon {
                parts.push(("literal", ":".to_string()));
            }
            let sstr = if opts.second == "2-digit" || need_colon { format!("{:02}", ss) } else { ss.to_string() };
            parts.push(("second", sstr));
        }
        if use_12 && !opts.hour.is_empty() {
            parts.push(("literal", " ".to_string()));
            parts.push(("dayPeriod", if hh < 12 { "AM" } else { "PM" }.to_string()));
        }
    }
    Ok(parts)
}

fn parts_to_js_array(vm: &mut Vm, parts: Vec<(&'static str, String)>) -> Val {
    let type_atom = vm.atoms.intern_str("type");
    let mut arr = Vec::with_capacity(parts.len());
    for (ty, val) in parts {
        let obj = vm.new_ordinary();
        let ty_v = vm.alloc_str_utf8(ty);
        let val_v = vm.alloc_str_utf8(&val);
        vm.obj_mut(obj).upsert_own_prop(PropKey::Atom(type_atom), PropSlot::Data(ty_v), PROP_DEFAULT);
        vm.obj_mut(obj).upsert_own_prop(PropKey::Atom(ATOM_VALUE), PropSlot::Data(val_v), PROP_DEFAULT);
        arr.push(val_obj(obj));
    }
    val_obj(vm.new_array(arr))
}

fn clone_num_opts(vm: &mut Vm, this_val: Val) -> Result<IntlNumOpts, Val> {
    let opt = this_val.as_obj().and_then(|oid| match &vm.obj(oid).kind {
        ObjectKind::IntlNumberFormat(o) => Some((**o).clone()),
        _ => None,
    });
    opt.ok_or_else(|| vm.err_type("Receiver is not an Intl.NumberFormat"))
}

fn clone_date_opts(vm: &mut Vm, this_val: Val) -> Result<IntlDateOpts, Val> {
    let opt = this_val.as_obj().and_then(|oid| match &vm.obj(oid).kind {
        ObjectKind::IntlDateTimeFormat(o) => Some((**o).clone()),
        _ => None,
    });
    opt.ok_or_else(|| vm.err_type("Receiver is not an Intl.DateTimeFormat"))
}

pub fn run_intl_format(vm: &mut Vm, formatter: ObjId, is_date: bool, args: &[Val]) -> Result<Val, Val> {
    if !is_date {
        let opts = clone_num_opts(vm, val_obj(formatter))?;
        let n = vm.to_number(arg_at(args, 0))?;
        let s: String = format_number_parts(&opts, n).into_iter().map(|(_, v)| v).collect();
        Ok(vm.alloc_str_utf8(&s))
    } else {
        let opts = clone_date_opts(vm, val_obj(formatter))?;
        let arg = arg_at(args, 0);
        let t = if arg.is_undef() { now_ms() } else { vm.to_number(arg)? };
        let parts = format_date_parts(&opts, t).map_err(|m| vm.err_range(m))?;
        let s: String = parts.into_iter().map(|(_, v)| v).collect();
        Ok(vm.alloc_str_utf8(&s))
    }
}

fn init_intl(vm: &mut Vm) {
    let intl = vm.new_ordinary();
    set_to_string_tag(vm, intl, "Intl");

    def_method(vm, intl, "getCanonicalLocales", 1, intl_get_canonical_locales);
    def_method(vm, intl, "supportedValuesOf", 1, intl_supported_values_of);

    let nf_proto = vm.new_ordinary();
    let nf_ctor = vm.new_native_fn("NumberFormat", 0, intl_nf_ctor, true);
    link_ctor_proto(vm, nf_ctor, nf_proto);
    set_to_string_tag(vm, nf_proto, "Intl.NumberFormat");
    def_getter(vm, nf_proto, "format", "get format", intl_nf_get_format);
    def_method(vm, nf_proto, "formatToParts", 1, intl_nf_format_to_parts);
    def_method(vm, nf_proto, "resolvedOptions", 0, intl_nf_resolved_options);
    def_method(vm, nf_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "NumberFormat", val_obj(nf_ctor), PROP_METHOD);

    let dtf_proto = vm.new_ordinary();
    let dtf_ctor = vm.new_native_fn("DateTimeFormat", 0, intl_dtf_ctor, true);
    link_ctor_proto(vm, dtf_ctor, dtf_proto);
    set_to_string_tag(vm, dtf_proto, "Intl.DateTimeFormat");
    def_getter(vm, dtf_proto, "format", "get format", intl_dtf_get_format);
    def_method(vm, dtf_proto, "formatToParts", 1, intl_dtf_format_to_parts);
    def_method(vm, dtf_proto, "formatRange", 2, intl_dtf_format_range);
    def_method(vm, dtf_proto, "resolvedOptions", 0, intl_dtf_resolved_options);
    def_method(vm, dtf_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "DateTimeFormat", val_obj(dtf_ctor), PROP_METHOD);

    let pr_proto = vm.new_ordinary();
    let pr_ctor = vm.new_native_fn("PluralRules", 0, intl_pr_ctor, true);
    link_ctor_proto(vm, pr_ctor, pr_proto);
    set_to_string_tag(vm, pr_proto, "Intl.PluralRules");
    def_method(vm, pr_proto, "select", 1, intl_pr_select);
    def_method(vm, pr_proto, "resolvedOptions", 0, intl_generic_resolved);
    def_method(vm, pr_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "PluralRules", val_obj(pr_ctor), PROP_METHOD);

    let rtf_proto = vm.new_ordinary();
    let rtf_ctor = vm.new_native_fn("RelativeTimeFormat", 0, intl_rtf_ctor, true);
    link_ctor_proto(vm, rtf_ctor, rtf_proto);
    set_to_string_tag(vm, rtf_proto, "Intl.RelativeTimeFormat");
    def_method(vm, rtf_proto, "format", 2, intl_rtf_format);
    def_method(vm, rtf_proto, "formatToParts", 2, intl_rtf_format_to_parts);
    def_method(vm, rtf_proto, "resolvedOptions", 0, intl_generic_resolved);
    def_method(vm, rtf_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "RelativeTimeFormat", val_obj(rtf_ctor), PROP_METHOD);

    let col_proto = vm.new_ordinary();
    let col_ctor = vm.new_native_fn("Collator", 0, intl_col_ctor, true);
    link_ctor_proto(vm, col_ctor, col_proto);
    set_to_string_tag(vm, col_proto, "Intl.Collator");
    def_method(vm, col_proto, "compare", 2, intl_col_compare);
    def_method(vm, col_proto, "resolvedOptions", 0, intl_generic_resolved);
    def_method(vm, col_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "Collator", val_obj(col_ctor), PROP_METHOD);

    let lf_proto = vm.new_ordinary();
    let lf_ctor = vm.new_native_fn("ListFormat", 0, intl_lf_ctor, true);
    link_ctor_proto(vm, lf_ctor, lf_proto);
    set_to_string_tag(vm, lf_proto, "Intl.ListFormat");
    def_method(vm, lf_proto, "format", 1, intl_lf_format);
    def_method(vm, lf_proto, "formatToParts", 1, intl_lf_format_to_parts);
    def_method(vm, lf_proto, "resolvedOptions", 0, intl_generic_resolved);
    def_method(vm, lf_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "ListFormat", val_obj(lf_ctor), PROP_METHOD);

    let seg_proto = vm.new_ordinary();
    let seg_ctor = vm.new_native_fn("Segmenter", 0, intl_seg_ctor, true);
    link_ctor_proto(vm, seg_ctor, seg_proto);
    set_to_string_tag(vm, seg_proto, "Intl.Segmenter");
    def_method(vm, seg_proto, "segment", 1, intl_seg_segment);
    def_method(vm, seg_proto, "resolvedOptions", 0, intl_generic_resolved);
    def_method(vm, seg_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "Segmenter", val_obj(seg_ctor), PROP_METHOD);

    let dn_proto = vm.new_ordinary();
    let dn_ctor = vm.new_native_fn("DisplayNames", 2, intl_dn_ctor, true);
    link_ctor_proto(vm, dn_ctor, dn_proto);
    set_to_string_tag(vm, dn_proto, "Intl.DisplayNames");
    def_method(vm, dn_proto, "of", 1, intl_dn_of);
    def_method(vm, dn_proto, "resolvedOptions", 0, intl_generic_resolved);
    def_method(vm, dn_ctor, "supportedLocalesOf", 1, intl_supported_locales_of);
    def_prop(vm, intl, "DisplayNames", val_obj(dn_ctor), PROP_METHOD);

    def_prop(vm, vm.global, "Intl", val_obj(intl), PROP_METHOD);
}

fn intl_ctor_proto(vm: &mut Vm, new_target: Val, intl_prop: &str) -> Result<ObjId, Val> {
    let intl_atom = vm.atoms.intern_str("Intl");
    let intl_v = vm.get_prop_atom(val_obj(vm.global), intl_atom)?;
    let ctor_atom = vm.atoms.intern_str(intl_prop);
    let ctor_v = vm.get_prop_atom(intl_v, ctor_atom)?;
    let def_proto = vm
        .get_prop_atom(ctor_v, ATOM_PROTOTYPE)?
        .as_obj()
        .unwrap_or(vm.intrinsics.object_proto);
    if !new_target.is_undef() && new_target.as_obj() != ctor_v.as_obj() {
        Ok(vm.get_prop_atom(new_target, ATOM_PROTOTYPE)?.as_obj().unwrap_or(def_proto))
    } else {
        Ok(def_proto)
    }
}

fn intl_get_canonical_locales(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let list = resolve_locale_list(vm, arg_at(args, 0))?;
    let vals: Vec<Val> = list.iter().map(|s| vm.alloc_str_utf8(s)).collect();
    Ok(val_obj(vm.new_array(vals)))
}

fn intl_supported_locales_of(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    intl_get_canonical_locales(vm, VAL_UNDEFINED, args, VAL_UNDEFINED)
}

fn intl_supported_values_of(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let key = vm.to_rust_string(arg_at(args, 0))?;
    let items: &[&str] = match key.as_str() {
        "calendar" => &["gregory", "iso8601"],
        "collation" => &["default", "emoji", "eor"],
        "currency" => &["AUD", "CAD", "CNY", "EUR", "GBP", "INR", "JPY", "KRW", "USD"],
        "numberingSystem" => &["latn"],
        "timeZone" => &[
            "America/Chicago", "America/Denver", "America/Los_Angeles", "America/New_York",
            "Asia/Shanghai", "Asia/Tokyo", "Europe/Berlin", "Europe/London", "Europe/Paris", "UTC",
        ],
        "unit" => &["byte", "day", "hour", "kilometer", "meter", "millisecond", "minute", "month", "percent", "second", "week", "year"],
        _ => return Err(vm.err_range(&format!("Invalid key : {key}"))),
    };
    let vals: Vec<Val> = items.iter().map(|s| vm.alloc_str_utf8(s)).collect();
    Ok(val_obj(vm.new_array(vals)))
}

fn intl_nf_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let opts = parse_intl_num_opts(vm, args)?;
    let proto = intl_ctor_proto(vm, new_target, "NumberFormat")?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::IntlNumberFormat(Box::new(opts)),
    ))))
}

fn intl_nf_get_format(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Intl.NumberFormat.prototype.format called on non-object"));
    };
    if !matches!(vm.obj(oid).kind, ObjectKind::IntlNumberFormat(_)) {
        return Err(vm.err_type("Receiver is not an Intl.NumberFormat"));
    }
    if let Some(cached) = get_priv_val(vm, oid, PRIV_INTL_BOUND) {
        return Ok(cached);
    }
    let fid = vm.new_builtin_closure(
        BuiltinClosure::IntlBoundFormat { formatter: oid, is_date: false },
        1,
    );
    set_priv_val(vm, oid, PRIV_INTL_BOUND, val_obj(fid));
    Ok(val_obj(fid))
}

fn intl_nf_format_to_parts(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let opts = clone_num_opts(vm, this_val)?;
    let n = vm.to_number(arg_at(args, 0))?;
    Ok(parts_to_js_array(vm, format_number_parts(&opts, n)))
}

fn intl_nf_resolved_options(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let opts = clone_num_opts(vm, this_val)?;
    let res = vm.new_ordinary();
    let loc_v = vm.alloc_str_utf8(&opts.locale);
    let ns_v = vm.alloc_str_utf8("latn");
    let st_v = vm.alloc_str_utf8(&opts.style);
    let not_v = vm.alloc_str_utf8(&opts.notation);
    def_prop(vm, res, "locale", loc_v, PROP_DEFAULT);
    def_prop(vm, res, "numberingSystem", ns_v, PROP_DEFAULT);
    def_prop(vm, res, "style", st_v, PROP_DEFAULT);
    if opts.style == "currency" {
        let cv = vm.alloc_str_utf8(&opts.currency);
        let cd = vm.alloc_str_utf8("symbol");
        def_prop(vm, res, "currency", cv, PROP_DEFAULT);
        def_prop(vm, res, "currencyDisplay", cd, PROP_DEFAULT);
    }
    def_prop(vm, res, "minimumIntegerDigits", val_num(opts.min_int as f64), PROP_DEFAULT);
    def_prop(vm, res, "minimumFractionDigits", val_num(opts.min_frac as f64), PROP_DEFAULT);
    def_prop(vm, res, "maximumFractionDigits", val_num(opts.max_frac as f64), PROP_DEFAULT);
    def_prop(vm, res, "useGrouping", val_bool(opts.use_grouping), PROP_DEFAULT);
    def_prop(vm, res, "notation", not_v, PROP_DEFAULT);
    Ok(val_obj(res))
}

fn intl_dtf_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let opts = parse_intl_date_opts(vm, args, 3)?;
    let proto = intl_ctor_proto(vm, new_target, "DateTimeFormat")?;
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(proto),
        ObjectKind::IntlDateTimeFormat(Box::new(opts)),
    ))))
}

fn intl_dtf_get_format(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Intl.DateTimeFormat.prototype.format called on non-object"));
    };
    if !matches!(vm.obj(oid).kind, ObjectKind::IntlDateTimeFormat(_)) {
        return Err(vm.err_type("Receiver is not an Intl.DateTimeFormat"));
    }
    if let Some(cached) = get_priv_val(vm, oid, PRIV_INTL_BOUND) {
        return Ok(cached);
    }
    let fid = vm.new_builtin_closure(
        BuiltinClosure::IntlBoundFormat { formatter: oid, is_date: true },
        1,
    );
    set_priv_val(vm, oid, PRIV_INTL_BOUND, val_obj(fid));
    Ok(val_obj(fid))
}

fn intl_dtf_format_to_parts(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let opts = clone_date_opts(vm, this_val)?;
    let arg = arg_at(args, 0);
    let t = if arg.is_undef() { now_ms() } else { vm.to_number(arg)? };
    let parts = format_date_parts(&opts, t).map_err(|m| vm.err_range(m))?;
    Ok(parts_to_js_array(vm, parts))
}

fn intl_dtf_format_range(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let opts = clone_date_opts(vm, this_val)?;
    if arg_at(args, 0).is_undef() || arg_at(args, 1).is_undef() {
        return Err(vm.err_type("startDate and endDate are required"));
    }
    let t1 = vm.to_number(args[0])?;
    let t2 = vm.to_number(args[1])?;
    let s1: String = format_date_parts(&opts, t1).map_err(|m| vm.err_range(m))?.into_iter().map(|(_, v)| v).collect();
    let s2: String = format_date_parts(&opts, t2).map_err(|m| vm.err_range(m))?.into_iter().map(|(_, v)| v).collect();
    let out = if s1 == s2 { s1 } else { format!("{s1} \u{2013} {s2}") };
    Ok(vm.alloc_str_utf8(&out))
}

fn intl_dtf_resolved_options(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let opts = clone_date_opts(vm, this_val)?;
    let res = vm.new_ordinary();
    let loc_v = vm.alloc_str_utf8(&opts.locale);
    let cal_v = vm.alloc_str_utf8("gregory");
    let ns_v = vm.alloc_str_utf8("latn");
    let tz_str = if opts.time_zone == "Local" { "UTC" } else { opts.time_zone.as_str() };
    let tz_v = vm.alloc_str_utf8(tz_str);
    def_prop(vm, res, "locale", loc_v, PROP_DEFAULT);
    def_prop(vm, res, "calendar", cal_v, PROP_DEFAULT);
    def_prop(vm, res, "numberingSystem", ns_v, PROP_DEFAULT);
    def_prop(vm, res, "timeZone", tz_v, PROP_DEFAULT);
    if let Some(h12) = opts.hour12 {
        def_prop(vm, res, "hour12", val_bool(h12), PROP_DEFAULT);
    }
    for (k, v) in [
        ("weekday", &opts.weekday),
        ("year", &opts.year),
        ("month", &opts.month),
        ("day", &opts.day),
        ("hour", &opts.hour),
        ("minute", &opts.minute),
        ("second", &opts.second),
    ] {
        if !v.is_empty() {
            let sv = vm.alloc_str_utf8(v);
            def_prop(vm, res, k, sv, PROP_DEFAULT);
        }
    }
    Ok(val_obj(res))
}

fn read_generic_tag(vm: &Vm, this_val: Val, expected_prefix: &str) -> Option<String> {
    let oid = this_val.as_obj()?;
    match &vm.obj(oid).kind {
        ObjectKind::IntlGeneric(s) if s.starts_with(expected_prefix) => {
            Some(s[expected_prefix.len()..].to_string())
        }
        _ => None,
    }
}

fn intl_generic_resolved(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let payload = this_val.as_obj().and_then(|oid| match &vm.obj(oid).kind {
        ObjectKind::IntlGeneric(s) => Some((**s).clone()),
        _ => None,
    });
    let Some(payload) = payload else {
        return Err(vm.err_type("Invalid Intl receiver"));
    };
    let res = vm.new_ordinary();
    for pair in payload.split(';').skip(1) {
        if let Some((k, v)) = pair.split_once('=') {
            if v == "true" || v == "false" {
                def_prop(vm, res, k, val_bool(v == "true"), PROP_DEFAULT);
            } else {
                let sv = vm.alloc_str_utf8(v);
                def_prop(vm, res, k, sv, PROP_DEFAULT);
            }
        }
    }
    Ok(val_obj(res))
}

fn intl_pr_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Intl.PluralRules requires 'new'"));
    }
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    let ty = get_opt_str(vm, opts, "type")?.unwrap_or_else(|| "cardinal".to_string());
    if !matches!(ty.as_str(), "cardinal" | "ordinal") {
        return Err(vm.err_range("Invalid PluralRules type"));
    }
    let proto = intl_ctor_proto(vm, new_target, "PluralRules")?;
    let state = format!("PR;locale={locale};type={ty}");
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::IntlGeneric(Box::new(state))))))
}

fn intl_pr_select(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(rest) = read_generic_tag(vm, this_val, "PR;") else {
        return Err(vm.err_type("Receiver is not an Intl.PluralRules"));
    };
    let is_ord = rest.contains("type=ordinal");
    let n = vm.to_number(arg_at(args, 0))?;
    if !n.is_finite() {
        return Ok(vm.alloc_str_utf8("other"));
    }
    let cat = if is_ord {
        let i = (n.abs().trunc() as i64) % 100;
        if (11..=13).contains(&i) || n.fract() != 0.0 {
            "other"
        } else {
            match i % 10 {
                1 => "one",
                2 => "two",
                3 => "few",
                _ => "other",
            }
        }
    } else if n.abs() == 1.0 && n.fract() == 0.0 {
        "one"
    } else {
        "other"
    };
    Ok(vm.alloc_str_utf8(cat))
}

fn intl_rtf_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Intl.RelativeTimeFormat requires 'new'"));
    }
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    let style = get_opt_str(vm, opts, "style")?.unwrap_or_else(|| "long".to_string());
    let numeric = get_opt_str(vm, opts, "numeric")?.unwrap_or_else(|| "always".to_string());
    if !matches!(style.as_str(), "long" | "short" | "narrow") || !matches!(numeric.as_str(), "always" | "auto") {
        return Err(vm.err_range("Invalid RelativeTimeFormat option"));
    }
    let proto = intl_ctor_proto(vm, new_target, "RelativeTimeFormat")?;
    let state = format!("RTF;locale={locale};style={style};numeric={numeric};numberingSystem=latn");
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::IntlGeneric(Box::new(state))))))
}

fn build_rtf_parts(vm: &mut Vm, this_val: Val, args: &[Val]) -> Result<Vec<(&'static str, String)>, Val> {
    let Some(rest) = read_generic_tag(vm, this_val, "RTF;") else {
        return Err(vm.err_type("Receiver is not an Intl.RelativeTimeFormat"));
    };
    let is_auto = rest.contains("numeric=auto");
    let n = vm.to_number(arg_at(args, 0))?;
    if !n.is_finite() {
        return Err(vm.err_range("Value need to be finite number for Intl.RelativeTimeFormat.prototype.format()"));
    }
    let unit_raw = vm.to_rust_string(arg_at(args, 1))?;
    let unit = unit_raw.strip_suffix('s').unwrap_or(&unit_raw);
    if !matches!(unit, "year" | "quarter" | "month" | "week" | "day" | "hour" | "minute" | "second") {
        return Err(vm.err_range(&format!("Invalid unit argument: {unit_raw}")));
    }
    if is_auto && unit == "day" && (n == -1.0 || n == 0.0 || n == 1.0) {
        let word = if n == -1.0 { "yesterday" } else if n == 0.0 { "today" } else { "tomorrow" };
        return Ok(vec![("literal", word.to_string())]);
    }
    let abs = n.abs();
    let num_str = format_js_number(abs);
    let plural = if abs == 1.0 { unit.to_string() } else { format!("{unit}s") };
    if n.is_sign_negative() {
        Ok(vec![("integer", num_str), ("literal", format!(" {plural} ago"))])
    } else {
        Ok(vec![("literal", "in ".to_string()), ("integer", num_str), ("literal", format!(" {plural}"))])
    }
}

fn intl_rtf_format(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let s: String = build_rtf_parts(vm, this_val, args)?.into_iter().map(|(_, v)| v).collect();
    Ok(vm.alloc_str_utf8(&s))
}

fn intl_rtf_format_to_parts(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let parts = build_rtf_parts(vm, this_val, args)?;
    Ok(parts_to_js_array(vm, parts))
}

fn intl_col_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    let sensitivity = get_opt_str(vm, opts, "sensitivity")?.unwrap_or_else(|| "variant".to_string());
    let numeric_v = get_opt_prop(vm, opts, "numeric")?;
    let numeric = if numeric_v.is_undef() { false } else { vm.to_boolean(numeric_v) };
    let proto = intl_ctor_proto(vm, new_target, "Collator")?;
    let state = format!("COL;locale={locale};usage=sort;sensitivity={sensitivity};numeric={numeric};collation=default");
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::IntlGeneric(Box::new(state))))))
}

fn intl_col_compare(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let sa = vm.to_rust_string(arg_at(args, 0))?;
    let sb = vm.to_rust_string(arg_at(args, 1))?;
    let ci = read_generic_tag(vm, this_val, "COL;")
        .is_some_and(|r| r.contains("sensitivity=base") || r.contains("sensitivity=accent"));
    let ord = if ci {
        sa.to_lowercase().cmp(&sb.to_lowercase())
    } else {
        sa.to_lowercase().cmp(&sb.to_lowercase()).then_with(|| sa.cmp(&sb))
    };
    let n = match ord {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    };
    Ok(val_num(n))
}

fn intl_lf_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Intl.ListFormat requires 'new'"));
    }
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    let ty = get_opt_str(vm, opts, "type")?.unwrap_or_else(|| "conjunction".to_string());
    let style = get_opt_str(vm, opts, "style")?.unwrap_or_else(|| "long".to_string());
    if !matches!(ty.as_str(), "conjunction" | "disjunction" | "unit") || !matches!(style.as_str(), "long" | "short" | "narrow") {
        return Err(vm.err_range("Invalid ListFormat option"));
    }
    let proto = intl_ctor_proto(vm, new_target, "ListFormat")?;
    let state = format!("LF;locale={locale};type={ty};style={style}");
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::IntlGeneric(Box::new(state))))))
}

fn build_lf_parts(vm: &mut Vm, this_val: Val, args: &[Val]) -> Result<Vec<(&'static str, String)>, Val> {
    let Some(rest) = read_generic_tag(vm, this_val, "LF;") else {
        return Err(vm.err_type("Receiver is not an Intl.ListFormat"));
    };
    let is_disj = rest.contains("type=disjunction");
    let is_unit = rest.contains("type=unit");
    let arg = arg_at(args, 0);
    if arg.is_undef() {
        return Ok(Vec::new());
    }
    let raw_items = vm.iterate_to_vec(arg)?;
    let mut items = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        let Some(sid) = item.as_str() else {
            return Err(vm.err_type("Iterable yielded non-string in Intl.ListFormat"));
        };
        items.push(String::from_utf16_lossy(vm.get_str(sid)));
    }
    let mut parts = Vec::new();
    match items.len() {
        0 => {}
        1 => parts.push(("element", items.into_iter().next().unwrap())),
        2 => {
            let joiner = if is_unit { ", " } else if is_disj { " or " } else { " and " };
            let mut it = items.into_iter();
            parts.push(("element", it.next().unwrap()));
            parts.push(("literal", joiner.to_string()));
            parts.push(("element", it.next().unwrap()));
        }
        n => {
            let last_joiner = if is_unit { ", " } else if is_disj { ", or " } else { ", and " };
            for (i, s) in items.into_iter().enumerate() {
                if i > 0 {
                    parts.push(("literal", if i + 1 == n { last_joiner } else { ", " }.to_string()));
                }
                parts.push(("element", s));
            }
        }
    }
    Ok(parts)
}

fn intl_lf_format(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let s: String = build_lf_parts(vm, this_val, args)?.into_iter().map(|(_, v)| v).collect();
    Ok(vm.alloc_str_utf8(&s))
}

fn intl_lf_format_to_parts(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let parts = build_lf_parts(vm, this_val, args)?;
    Ok(parts_to_js_array(vm, parts))
}

fn intl_seg_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Intl.Segmenter requires 'new'"));
    }
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    let gran = get_opt_str(vm, opts, "granularity")?.unwrap_or_else(|| "grapheme".to_string());
    if !matches!(gran.as_str(), "grapheme" | "word" | "sentence") {
        return Err(vm.err_range("Invalid granularity"));
    }
    let proto = intl_ctor_proto(vm, new_target, "Segmenter")?;
    let state = format!("SEG;locale={locale};granularity={gran}");
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::IntlGeneric(Box::new(state))))))
}

fn intl_seg_segment(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(rest) = read_generic_tag(vm, this_val, "SEG;") else {
        return Err(vm.err_type("Receiver is not an Intl.Segmenter"));
    };
    let is_word = rest.contains("granularity=word");
    let is_sent = rest.contains("granularity=sentence");
    let input_val = vm.to_string_val(arg_at(args, 0))?;
    let input_str = vm.to_rust_string(input_val)?;

    let mut items = Vec::new();
    let seg_atom = vm.atoms.intern_str("segment");
    let idx_atom = vm.atoms.intern_str("index");
    let inp_atom = vm.atoms.intern_str("input");
    let wl_atom = vm.atoms.intern_str("isWordLike");

    let mut utf16_idx = 0usize;
    if is_word {
        let mut chars = input_str.chars().peekable();
        while let Some(c) = chars.next() {
            let mut chunk = String::new();
            chunk.push(c);
            let word_like = c.is_alphanumeric();
            while let Some(&nx) = chars.peek() {
                if word_like && (nx.is_alphanumeric() || nx == '\'' || nx == '_') {
                    chunk.push(chars.next().unwrap());
                } else {
                    break;
                }
            }
            let len16 = chunk.encode_utf16().count();
            let o = vm.new_ordinary();
            let sv = vm.alloc_str_utf8(&chunk);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(seg_atom), PropSlot::Data(sv), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(idx_atom), PropSlot::Data(val_num(utf16_idx as f64)), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(inp_atom), PropSlot::Data(input_val), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(wl_atom), PropSlot::Data(val_bool(word_like)), PROP_DEFAULT);
            items.push(val_obj(o));
            utf16_idx += len16;
        }
    } else if is_sent {
        let mut cur = String::new();
        for c in input_str.chars() {
            cur.push(c);
            if matches!(c, '.' | '!' | '?' | '\n') {
                let len16 = cur.encode_utf16().count();
                let o = vm.new_ordinary();
                let sv = vm.alloc_str_utf8(&cur);
                vm.obj_mut(o).upsert_own_prop(PropKey::Atom(seg_atom), PropSlot::Data(sv), PROP_DEFAULT);
                vm.obj_mut(o).upsert_own_prop(PropKey::Atom(idx_atom), PropSlot::Data(val_num(utf16_idx as f64)), PROP_DEFAULT);
                vm.obj_mut(o).upsert_own_prop(PropKey::Atom(inp_atom), PropSlot::Data(input_val), PROP_DEFAULT);
                items.push(val_obj(o));
                utf16_idx += len16;
                cur.clear();
            }
        }
        if !cur.is_empty() {
            let o = vm.new_ordinary();
            let sv = vm.alloc_str_utf8(&cur);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(seg_atom), PropSlot::Data(sv), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(idx_atom), PropSlot::Data(val_num(utf16_idx as f64)), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(inp_atom), PropSlot::Data(input_val), PROP_DEFAULT);
            items.push(val_obj(o));
        }
    } else {
        for c in input_str.chars() {
            let mut buf = [0u16; 2];
            let slice = c.encode_utf16(&mut buf);
            let sv = vm.alloc_str_utf16(slice);
            let o = vm.new_ordinary();
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(seg_atom), PropSlot::Data(sv), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(idx_atom), PropSlot::Data(val_num(utf16_idx as f64)), PROP_DEFAULT);
            vm.obj_mut(o).upsert_own_prop(PropKey::Atom(inp_atom), PropSlot::Data(input_val), PROP_DEFAULT);
            items.push(val_obj(o));
            utf16_idx += slice.len();
        }
    }

    let arr = vm.new_array(items);
    let segments = vm.new_ordinary();
    set_priv_val(vm, segments, PRIV_INTL_BOUND, val_obj(arr));
    def_method(vm, segments, "containing", 1, intl_segments_containing);
    let iter_fn = vm.new_native_fn("[Symbol.iterator]", 0, intl_segments_iter, false);
    def_sym_prop(vm, segments, SYM_ITERATOR, val_obj(iter_fn), PROP_METHOD);
    Ok(val_obj(segments))
}

fn intl_segments_iter(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Invalid Segments receiver"));
    };
    let Some(arr_v) = get_priv_val(vm, oid, PRIV_INTL_BOUND) else {
        return Err(vm.err_type("Invalid Segments receiver"));
    };
    let iter_m = vm.get_prop_key(arr_v, PropKey::Sym(SYM_ITERATOR))?;
    vm.call_val(iter_m, arr_v, &[])
}

fn intl_segments_containing(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Invalid Segments receiver"));
    };
    let Some(arr_v) = get_priv_val(vm, oid, PRIV_INTL_BOUND) else {
        return Err(vm.err_type("Invalid Segments receiver"));
    };
    let n = vm.to_number(arg_at(args, 0))?;
    if !n.is_finite() || n.trunc() < 0.0 {
        return Ok(VAL_UNDEFINED);
    }
    let target_idx = n.trunc() as usize;
    let items = vm.extract_dense_array(arr_v);
    let idx_atom = vm.atoms.intern_str("index");
    let seg_atom = vm.atoms.intern_str("segment");
    for item in items {
        let start = vm.get_prop_atom(item, idx_atom)?.as_num().unwrap_or(0.0) as usize;
        let seg_v = vm.get_prop_atom(item, seg_atom)?;
        let len = seg_v.as_str().map(|s| vm.get_str(s).len()).unwrap_or(0);
        if target_idx >= start && target_idx < start + len {
            return Ok(item);
        }
    }
    Ok(VAL_UNDEFINED)
}

fn intl_dn_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("Constructor Intl.DisplayNames requires 'new'"));
    }
    let locale = primary_locale(vm, arg_at(args, 0))?;
    let opts = arg_at(args, 1);
    if opts.is_nullish() {
        return Err(vm.err_type("Options object is required for Intl.DisplayNames"));
    }
    let Some(ty) = get_opt_str(vm, opts, "type")? else {
        return Err(vm.err_type("type option is required for Intl.DisplayNames"));
    };
    if !matches!(ty.as_str(), "language" | "region" | "script" | "currency" | "calendar" | "dateTimeField") {
        return Err(vm.err_range(&format!("Invalid DisplayNames type: {ty}")));
    }
    let style = get_opt_str(vm, opts, "style")?.unwrap_or_else(|| "long".to_string());
    let fallback = get_opt_str(vm, opts, "fallback")?.unwrap_or_else(|| "code".to_string());
    let proto = intl_ctor_proto(vm, new_target, "DisplayNames")?;
    let state = format!("DN;locale={locale};style={style};type={ty};fallback={fallback}");
    Ok(val_obj(vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::IntlGeneric(Box::new(state))))))
}

fn intl_dn_of(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    if read_generic_tag(vm, this_val, "DN;").is_none() {
        return Err(vm.err_type("Receiver is not an Intl.DisplayNames"));
    }
    let code = vm.to_rust_string(arg_at(args, 0))?;
    let mapped = match code.as_str() {
        "en" | "en-US" => "English",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "zh" => "Chinese",
        "ja" => "Japanese",
        "US" => "United States",
        "GB" => "United Kingdom",
        "CN" => "China",
        "JP" => "Japan",
        "USD" => "US Dollar",
        "EUR" => "Euro",
        "GBP" => "British Pound",
        "JPY" => "Japanese Yen",
        _ => code.as_str(),
    };
    Ok(vm.alloc_str_utf8(mapped))
}

fn extract_buffer_bytes(vm: &Vm, val: Val) -> Option<Vec<u8>> {
    let oid = val.as_obj()?;
    match &vm.obj(oid).kind {
        ObjectKind::ArrayBuffer(bid) | ObjectKind::SharedArrayBuffer(bid) => {
            let buf = vm.buffers.get(*bid as usize)?.as_ref()?;
            if buf.detached {
                return None;
            }
            Some(buf.as_bytes().to_vec())
        }
        ObjectKind::TypedArray(ta) => {
            let buf = vm.buffers.get(ta.buf as usize)?.as_ref()?;
            if buf.detached {
                return None;
            }
            let byte_len = ta.len.checked_mul(ta.kind.elem_size())?;
            let end = ta.byte_offset.checked_add(byte_len)?;
            let slice = buf.as_bytes();
            if end > slice.len() {
                return None;
            }
            Some(slice[ta.byte_offset..end].to_vec())
        }
        ObjectKind::DataView(dv) => {
            let buf = vm.buffers.get(dv.buf as usize)?.as_ref()?;
            if buf.detached {
                return None;
            }
            let end = dv.byte_offset.checked_add(dv.byte_len)?;
            let slice = buf.as_bytes();
            if end > slice.len() {
                return None;
            }
            Some(slice[dv.byte_offset..end].to_vec())
        }
        _ => None,
    }
}

fn read_uleb128(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let mut result: u32 = 0;
    let mut shift: u32 = 0;
    for i in 0..5 {
        let b = *bytes.get(*pos)?;
        *pos += 1;
        if i == 4 && (b & 0xf0) != 0 {
            return None;
        }
        result |= ((b & 0x7f) as u32) << shift;
        if (b & 0x80) == 0 {
            return Some(result);
        }
        shift += 7;
    }
    None
}

fn read_wasm_name<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<&'a str> {
    let len = read_uleb128(bytes, pos)? as usize;
    let end = pos.checked_add(len)?;
    let s = std::str::from_utf8(bytes.get(*pos..end)?).ok()?;
    *pos = end;
    Some(s)
}

struct WasmParsed {
    exports: Vec<(String, &'static str)>,
    imports: Vec<(String, String, &'static str)>,
    customs: Vec<(String, Vec<u8>)>,
}

fn parse_wasm_binary(bytes: &[u8]) -> Option<WasmParsed> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || bytes[4..8] != [1, 0, 0, 0] {
        return None;
    }
    let mut pos = 8usize;
    let mut last_non_custom = 0u8;
    let mut exports = Vec::new();
    let mut imports = Vec::new();
    let mut customs = Vec::new();
    while pos < bytes.len() {
        let sec_id = bytes[pos];
        pos += 1;
        if sec_id > 12 {
            return None;
        }
        if sec_id != 0 {
            let order = match sec_id {
                12 => 9,
                10 => 10,
                11 => 11,
                x => x,
            };
            if order <= last_non_custom {
                return None;
            }
            last_non_custom = order;
        }
        let sec_len = read_uleb128(bytes, &mut pos)? as usize;
        let sec_end = pos.checked_add(sec_len)?;
        if sec_end > bytes.len() {
            return None;
        }
        let sec_slice = &bytes[..sec_end];
        let mut cur = pos;
        if sec_id == 0 {
            let name = read_wasm_name(sec_slice, &mut cur)?;
            customs.push((name.to_string(), sec_slice[cur..].to_vec()));
        } else if sec_id == 2 {
            let count = read_uleb128(sec_slice, &mut cur)?;
            for _ in 0..count {
                let m = read_wasm_name(sec_slice, &mut cur)?.to_string();
                let nm = read_wasm_name(sec_slice, &mut cur)?.to_string();
                let kind_b = *sec_slice.get(cur)?;
                cur += 1;
                let kind_s = match kind_b {
                    0 => {
                        read_uleb128(sec_slice, &mut cur)?;
                        "function"
                    }
                    1 => {
                        cur = cur.checked_add(1)?;
                        let flags = *sec_slice.get(cur)?;
                        cur += 1;
                        read_uleb128(sec_slice, &mut cur)?;
                        if (flags & 1) != 0 {
                            read_uleb128(sec_slice, &mut cur)?;
                        }
                        "table"
                    }
                    2 => {
                        let flags = *sec_slice.get(cur)?;
                        cur += 1;
                        read_uleb128(sec_slice, &mut cur)?;
                        if (flags & 1) != 0 {
                            read_uleb128(sec_slice, &mut cur)?;
                        }
                        "memory"
                    }
                    3 => {
                        cur = cur.checked_add(2)?;
                        if cur > sec_end {
                            return None;
                        }
                        "global"
                    }
                    _ => return None,
                };
                if cur > sec_end {
                    return None;
                }
                imports.push((m, nm, kind_s));
            }
        } else if sec_id == 7 {
            let count = read_uleb128(sec_slice, &mut cur)?;
            for _ in 0..count {
                let nm = read_wasm_name(sec_slice, &mut cur)?.to_string();
                let kind_b = *sec_slice.get(cur)?;
                cur += 1;
                read_uleb128(sec_slice, &mut cur)?;
                let kind_s = match kind_b {
                    0 => "function",
                    1 => "table",
                    2 => "memory",
                    3 => "global",
                    _ => return None,
                };
                exports.push((nm, kind_s));
            }
        }
        pos = sec_end;
    }
    Some(WasmParsed { exports, imports, customs })
}

fn get_wasm_ns(vm: &mut Vm) -> Result<Val, Val> {
    let a = vm.atoms.intern_str("WebAssembly");
    vm.get_prop_atom(val_obj(vm.global), a)
}

fn get_wasm_ctor_proto(vm: &mut Vm, new_target: Val, prop: &str) -> Result<(Val, ObjId), Val> {
    let ns = get_wasm_ns(vm)?;
    let a = vm.atoms.intern_str(prop);
    let ctor = vm.get_prop_atom(ns, a)?;
    let def_proto = vm
        .get_prop_atom(ctor, ATOM_PROTOTYPE)?
        .as_obj()
        .unwrap_or(vm.intrinsics.object_proto);
    let proto = if !new_target.is_undef() && new_target.as_obj() != ctor.as_obj() {
        vm.get_prop_atom(new_target, ATOM_PROTOTYPE)?.as_obj().unwrap_or(def_proto)
    } else {
        def_proto
    };
    Ok((ctor, proto))
}

fn make_wasm_error(vm: &mut Vm, kind_name: &str, msg: &str) -> Val {
    let proto = get_wasm_ctor_proto(vm, VAL_UNDEFINED, kind_name)
        .map(|(_, p)| p)
        .unwrap_or(vm.intrinsics.error_proto);
    let mut o = JsObject::new(Some(proto), ObjectKind::Error(ErrKind::Error));
    let msg_v = vm.alloc_str_utf8(msg);
    o.upsert_own_prop(PropKey::Atom(ATOM_MESSAGE), PropSlot::Data(msg_v), PROP_METHOD);
    let stack = vm.capture_stack_trace(kind_name, msg);
    let stack_v = vm.alloc_str_utf8(&stack);
    o.upsert_own_prop(PropKey::Atom(ATOM_STACK), PropSlot::Data(stack_v), PROP_METHOD);
    val_obj(vm.alloc_obj(o))
}

fn wasm_promise_resolve(vm: &mut Vm, val: Val) -> Result<Val, Val> {
    let pctor = val_obj(vm.intrinsics.promise_ctor);
    let resolve_atom = vm.atoms.intern_str("resolve");
    if let Ok(rfn) = vm.get_prop_atom(pctor, resolve_atom) {
        if vm.is_callable(rfn) {
            return vm.call_val(rfn, pctor, &[val]);
        }
    }
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.promise_proto),
        ObjectKind::Promise(Box::new(PromiseData {
            state: PromiseState::Fulfilled(val),
            reactions: Vec::new(),
            handled: true,
        })),
    ))))
}

fn wasm_promise_reject(vm: &mut Vm, err: Val) -> Result<Val, Val> {
    let pctor = val_obj(vm.intrinsics.promise_ctor);
    let reject_atom = vm.atoms.intern_str("reject");
    if let Ok(rfn) = vm.get_prop_atom(pctor, reject_atom) {
        if vm.is_callable(rfn) {
            return vm.call_val(rfn, pctor, &[err]);
        }
    }
    Ok(val_obj(vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.promise_proto),
        ObjectKind::Promise(Box::new(PromiseData {
            state: PromiseState::Rejected(err),
            reactions: Vec::new(),
            handled: true,
        })),
    ))))
}

fn make_wasm_err_ctor(vm: &mut Vm, name: &str, ctor_fn: NativeFnPtr) -> ObjId {
    let mut proto_obj = JsObject::new(Some(vm.intrinsics.error_proto), ObjectKind::Ordinary);
    let name_v = vm.alloc_str_utf8(name);
    proto_obj.upsert_own_prop(PropKey::Atom(ATOM_NAME), PropSlot::Data(name_v), PROP_METHOD);
    proto_obj.upsert_own_prop(PropKey::Atom(ATOM_MESSAGE), PropSlot::Data(val_str(0)), PROP_METHOD);
    let proto = vm.alloc_obj(proto_obj);
    let ctor = vm.new_native_fn(name, 1, ctor_fn, true);
    let err_ctor = vm.intrinsics.error_ctor;
    vm.obj_mut(ctor).set_proto(Some(err_ctor));
    link_ctor_proto(vm, ctor, proto);
    ctor
}

fn wasm_err_ctor_common(vm: &mut Vm, kind_name: &str, args: &[Val], new_target: Val) -> Result<Val, Val> {
    let (_, proto) = get_wasm_ctor_proto(vm, new_target, kind_name)?;
    let mut o = JsObject::new(Some(proto), ObjectKind::Error(ErrKind::Error));
    let msg_arg = arg_at(args, 0);
    let msg_str = if !msg_arg.is_undef() {
        let s = vm.to_string_val(msg_arg)?;
        o.upsert_own_prop(PropKey::Atom(ATOM_MESSAGE), PropSlot::Data(s), PROP_METHOD);
        vm.to_rust_string(s)?
    } else {
        String::new()
    };
    let stack = vm.capture_stack_trace(kind_name, &msg_str);
    let stack_v = vm.alloc_str_utf8(&stack);
    o.upsert_own_prop(PropKey::Atom(ATOM_STACK), PropSlot::Data(stack_v), PROP_METHOD);
    let oid = vm.alloc_obj(o);
    let opts = arg_at(args, 1);
    if let Some(opt_oid) = opts.as_obj() {
        let cause_k = vm.alloc_str_utf8("cause");
        if vm.has_property(opt_oid, cause_k)? {
            let c = vm.get_prop_atom(opts, ATOM_CAUSE)?;
            vm.obj_mut(oid).upsert_own_prop(PropKey::Atom(ATOM_CAUSE), PropSlot::Data(c), PROP_METHOD);
        }
    }
    Ok(val_obj(oid))
}

fn wasm_compile_err_ctor(vm: &mut Vm, _t: Val, args: &[Val], nt: Val) -> Result<Val, Val> {
    wasm_err_ctor_common(vm, "CompileError", args, nt)
}
fn wasm_link_err_ctor(vm: &mut Vm, _t: Val, args: &[Val], nt: Val) -> Result<Val, Val> {
    wasm_err_ctor_common(vm, "LinkError", args, nt)
}
fn wasm_runtime_err_ctor(vm: &mut Vm, _t: Val, args: &[Val], nt: Val) -> Result<Val, Val> {
    wasm_err_ctor_common(vm, "RuntimeError", args, nt)
}

fn init_wasm(vm: &mut Vm) {
    let wasm = vm.new_ordinary();
    set_to_string_tag(vm, wasm, "WebAssembly");

    def_method(vm, wasm, "validate", 1, wasm_validate);
    def_method(vm, wasm, "compile", 1, wasm_compile);
    def_method(vm, wasm, "instantiate", 1, wasm_instantiate);
    def_method(vm, wasm, "compileStreaming", 1, wasm_compile_streaming);
    def_method(vm, wasm, "instantiateStreaming", 1, wasm_instantiate_streaming);

    let mod_proto = vm.new_ordinary();
    let mod_ctor = vm.new_native_fn("Module", 1, wasm_module_ctor, true);
    link_ctor_proto(vm, mod_ctor, mod_proto);
    set_to_string_tag(vm, mod_proto, "WebAssembly.Module");
    def_method(vm, mod_ctor, "exports", 1, wasm_module_exports);
    def_method(vm, mod_ctor, "imports", 1, wasm_module_imports);
    def_method(vm, mod_ctor, "customSections", 2, wasm_module_custom_sections);
    def_prop(vm, wasm, "Module", val_obj(mod_ctor), PROP_METHOD);

    let inst_proto = vm.new_ordinary();
    let inst_ctor = vm.new_native_fn("Instance", 1, wasm_instance_ctor, true);
    link_ctor_proto(vm, inst_ctor, inst_proto);
    set_to_string_tag(vm, inst_proto, "WebAssembly.Instance");
    def_getter(vm, inst_proto, "exports", "get exports", wasm_instance_get_exports);
    def_prop(vm, wasm, "Instance", val_obj(inst_ctor), PROP_METHOD);

    let mem_proto = vm.new_ordinary();
    let mem_ctor = vm.new_native_fn("Memory", 1, wasm_memory_ctor, true);
    link_ctor_proto(vm, mem_ctor, mem_proto);
    set_to_string_tag(vm, mem_proto, "WebAssembly.Memory");
    def_getter(vm, mem_proto, "buffer", "get buffer", wasm_memory_get_buffer);
    def_method(vm, mem_proto, "grow", 1, wasm_memory_grow);
    def_prop(vm, wasm, "Memory", val_obj(mem_ctor), PROP_METHOD);

    let tbl_proto = vm.new_ordinary();
    let tbl_ctor = vm.new_native_fn("Table", 1, wasm_table_ctor, true);
    link_ctor_proto(vm, tbl_ctor, tbl_proto);
    set_to_string_tag(vm, tbl_proto, "WebAssembly.Table");
    def_getter(vm, tbl_proto, "length", "get length", wasm_table_get_length);
    def_method(vm, tbl_proto, "get", 1, wasm_table_get);
    def_method(vm, tbl_proto, "set", 1, wasm_table_set);
    def_method(vm, tbl_proto, "grow", 1, wasm_table_grow);
    def_prop(vm, wasm, "Table", val_obj(tbl_ctor), PROP_METHOD);

    let glob_proto = vm.new_ordinary();
    let glob_ctor = vm.new_native_fn("Global", 1, wasm_global_ctor, true);
    link_ctor_proto(vm, glob_ctor, glob_proto);
    set_to_string_tag(vm, glob_proto, "WebAssembly.Global");
    def_accessor(vm, glob_proto, "value", "get value", wasm_global_get_val, "set value", wasm_global_set_val);
    def_method(vm, glob_proto, "valueOf", 0, wasm_global_get_val);
    def_prop(vm, wasm, "Global", val_obj(glob_ctor), PROP_METHOD);

    let ce = make_wasm_err_ctor(vm, "CompileError", wasm_compile_err_ctor);
    let le = make_wasm_err_ctor(vm, "LinkError", wasm_link_err_ctor);
    let re = make_wasm_err_ctor(vm, "RuntimeError", wasm_runtime_err_ctor);
    def_prop(vm, wasm, "CompileError", val_obj(ce), PROP_METHOD);
    def_prop(vm, wasm, "LinkError", val_obj(le), PROP_METHOD);
    def_prop(vm, wasm, "RuntimeError", val_obj(re), PROP_METHOD);

    def_prop(vm, vm.global, "WebAssembly", val_obj(wasm), PROP_METHOD);
}

fn alloc_array_buffer_val(vm: &mut Vm, bytes: &[u8]) -> Val {
    let bid = vm.alloc_buffer(AlignedBuffer::from_slice(bytes));
    let ab = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.arraybuffer_proto),
        ObjectKind::ArrayBuffer(bid),
    ));
    val_obj(ab)
}

fn compile_wasm_module_obj(vm: &mut Vm, src: Val, new_target: Val) -> Result<ObjId, Val> {
    let Some(bytes) = extract_buffer_bytes(vm, src) else {
        return Err(vm.err_type("WebAssembly buffer source must be an ArrayBuffer or view"));
    };
    if parse_wasm_binary(&bytes).is_none() {
        return Err(make_wasm_error(vm, "CompileError", "WebAssembly.Module: invalid Wasm binary"));
    }
    let (_, proto) = get_wasm_ctor_proto(vm, new_target, "Module")?;
    let ab_val = alloc_array_buffer_val(vm, &bytes);
    let mod_oid = vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary));
    set_priv_val(vm, mod_oid, PRIV_WASM_MODULE, ab_val);
    Ok(mod_oid)
}

fn instantiate_wasm_module_obj(vm: &mut Vm, mod_oid: ObjId, import_obj: Val, new_target: Val) -> Result<ObjId, Val> {
    let Some(ab_val) = get_priv_val(vm, mod_oid, PRIV_WASM_MODULE) else {
        return Err(vm.err_type("Argument 0 must be a WebAssembly.Module"));
    };
    if !import_obj.is_undef() && !import_obj.is_obj() {
        return Err(vm.err_type("Argument 1 must be an object or undefined"));
    }
    let bytes = extract_buffer_bytes(vm, ab_val).unwrap_or_default();
    let parsed = parse_wasm_binary(&bytes).ok_or_else(|| make_wasm_error(vm, "CompileError", "Invalid module"))?;

    if !parsed.imports.is_empty() && import_obj.is_undef() {
        return Err(vm.err_type("WebAssembly.Instance: importObject required when module has imports"));
    }
    for (m_name, f_name, kind) in &parsed.imports {
        let m_atom = vm.atoms.intern_str(m_name);
        let mod_ns = vm.get_prop_atom(import_obj, m_atom)?;
        if !mod_ns.is_obj() {
            return Err(vm.err_type("WebAssembly.Instance: import module is not an object"));
        }
        let f_atom = vm.atoms.intern_str(f_name);
        let v = vm.get_prop_atom(mod_ns, f_atom)?;
        if *kind == "function" && !vm.is_callable(v) {
            return Err(make_wasm_error(vm, "LinkError", "Imported function is not callable"));
        }
    }

    let exports_oid = vm.alloc_obj(JsObject::new(None, ObjectKind::Ordinary));
    for (name, kind) in &parsed.exports {
        let export_val = match *kind {
            "function" => {
                let fid = vm.new_native_fn(name, 0, wasm_exported_noop, false);
                val_obj(fid)
            }
            "memory" => {
                let (_, mproto) = get_wasm_ctor_proto(vm, VAL_UNDEFINED, "Memory")?;
                let bid = vm.alloc_buffer(AlignedBuffer::new(65536));
                let ab = vm.alloc_obj(JsObject::new(Some(vm.intrinsics.arraybuffer_proto), ObjectKind::ArrayBuffer(bid)));
                let m = vm.alloc_obj(JsObject::new(Some(mproto), ObjectKind::Ordinary));
                set_priv_val(vm, m, PRIV_WASM_MEM_BUF, val_obj(ab));
                set_priv_val(vm, m, PRIV_WASM_MEM_MAX, val_num(65536.0));
                val_obj(m)
            }
            _ => VAL_UNDEFINED,
        };
        let atom = vm.atoms.intern_str(name);
        vm.obj_mut(exports_oid).upsert_own_prop(
            PropKey::Atom(atom),
            PropSlot::Data(export_val),
            PROP_ENUMERABLE,
        );
    }
    vm.obj_mut(exports_oid).extensible = false;

    let (_, proto) = get_wasm_ctor_proto(vm, new_target, "Instance")?;
    let inst_oid = vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary));
    set_priv_val(vm, inst_oid, PRIV_WASM_INSTANCE, val_obj(exports_oid));
    Ok(inst_oid)
}

fn wasm_exported_noop(_vm: &mut Vm, _this: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    Ok(VAL_UNDEFINED)
}

fn wasm_validate(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(bytes) = extract_buffer_bytes(vm, arg_at(args, 0)) else {
        return Err(vm.err_type("WebAssembly.validate: Argument 0 must be a buffer source"));
    };
    Ok(val_bool(parse_wasm_binary(&bytes).is_some()))
}

fn wasm_compile(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    match compile_wasm_module_obj(vm, arg_at(args, 0), VAL_UNDEFINED) {
        Ok(mod_oid) => wasm_promise_resolve(vm, val_obj(mod_oid)),
        Err(e) => wasm_promise_reject(vm, e),
    }
}

fn wasm_instantiate(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let first = arg_at(args, 0);
    let imports = arg_at(args, 1);
    if let Some(oid) = first.as_obj() {
        if get_priv_val(vm, oid, PRIV_WASM_MODULE).is_some() {
            return match instantiate_wasm_module_obj(vm, oid, imports, VAL_UNDEFINED) {
                Ok(inst_oid) => wasm_promise_resolve(vm, val_obj(inst_oid)),
                Err(e) => wasm_promise_reject(vm, e),
            };
        }
    }
    let res: Result<Val, Val> = (|| {
        let mod_oid = compile_wasm_module_obj(vm, first, VAL_UNDEFINED)?;
        let inst_oid = instantiate_wasm_module_obj(vm, mod_oid, imports, VAL_UNDEFINED)?;
        let pair = vm.new_ordinary();
        def_prop(vm, pair, "module", val_obj(mod_oid), PROP_DEFAULT);
        def_prop(vm, pair, "instance", val_obj(inst_oid), PROP_DEFAULT);
        Ok(val_obj(pair))
    })();
    match res {
        Ok(v) => wasm_promise_resolve(vm, v),
        Err(e) => wasm_promise_reject(vm, e),
    }
}

fn wasm_compile_streaming(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let src = arg_at(args, 0);
    if extract_buffer_bytes(vm, src).is_some() {
        return wasm_compile(vm, VAL_UNDEFINED, args, VAL_UNDEFINED);
    }
    let err = make_wasm_error(vm, "CompileError", "WebAssembly.compileStreaming: unsupported response source");
    wasm_promise_reject(vm, err)
}

fn wasm_instantiate_streaming(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let src = arg_at(args, 0);
    if extract_buffer_bytes(vm, src).is_some() {
        return wasm_instantiate(vm, VAL_UNDEFINED, args, VAL_UNDEFINED);
    }
    let err = make_wasm_error(vm, "CompileError", "WebAssembly.instantiateStreaming: unsupported response source");
    wasm_promise_reject(vm, err)
}

fn wasm_module_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("WebAssembly.Module must be invoked with 'new'"));
    }
    let oid = compile_wasm_module_obj(vm, arg_at(args, 0), new_target)?;
    Ok(val_obj(oid))
}

fn get_module_parsed(vm: &mut Vm, val: Val) -> Result<WasmParsed, Val> {
    let Some(oid) = val.as_obj() else {
        return Err(vm.err_type("Argument 0 must be a WebAssembly.Module"));
    };
    let Some(ab_v) = get_priv_val(vm, oid, PRIV_WASM_MODULE) else {
        return Err(vm.err_type("Argument 0 must be a WebAssembly.Module"));
    };
    let bytes = extract_buffer_bytes(vm, ab_v).unwrap_or_default();
    parse_wasm_binary(&bytes).ok_or_else(|| vm.err_type("Corrupt WebAssembly.Module"))
}

fn wasm_module_exports(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let parsed = get_module_parsed(vm, arg_at(args, 0))?;
    let mut list = Vec::with_capacity(parsed.exports.len());
    for (nm, kind) in parsed.exports {
        let o = vm.new_ordinary();
        let nv = vm.alloc_str_utf8(&nm);
        let kv = vm.alloc_str_utf8(kind);
        def_prop(vm, o, "name", nv, PROP_DEFAULT);
        def_prop(vm, o, "kind", kv, PROP_DEFAULT);
        list.push(val_obj(o));
    }
    Ok(val_obj(vm.new_array(list)))
}

fn wasm_module_imports(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let parsed = get_module_parsed(vm, arg_at(args, 0))?;
    let mut list = Vec::with_capacity(parsed.imports.len());
    for (m, nm, kind) in parsed.imports {
        let o = vm.new_ordinary();
        let mv = vm.alloc_str_utf8(&m);
        let nv = vm.alloc_str_utf8(&nm);
        let kv = vm.alloc_str_utf8(kind);
        def_prop(vm, o, "module", mv, PROP_DEFAULT);
        def_prop(vm, o, "name", nv, PROP_DEFAULT);
        def_prop(vm, o, "kind", kv, PROP_DEFAULT);
        list.push(val_obj(o));
    }
    Ok(val_obj(vm.new_array(list)))
}

fn wasm_module_custom_sections(vm: &mut Vm, _this: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let parsed = get_module_parsed(vm, arg_at(args, 0))?;
    if args.len() < 2 {
        return Err(vm.err_type("WebAssembly.Module.customSections requires 2 arguments"));
    }
    let target = vm.to_rust_string(args[1])?;
    let mut list = Vec::new();
    for (nm, payload) in parsed.customs {
        if nm == target {
            list.push(alloc_array_buffer_val(vm, &payload));
        }
    }
    Ok(val_obj(vm.new_array(list)))
}

fn wasm_instance_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("WebAssembly.Instance must be invoked with 'new'"));
    }
    let Some(mod_oid) = arg_at(args, 0).as_obj() else {
        return Err(vm.err_type("Argument 0 must be a WebAssembly.Module"));
    };
    let inst = instantiate_wasm_module_obj(vm, mod_oid, arg_at(args, 1), new_target)?;
    Ok(val_obj(inst))
}

fn wasm_instance_get_exports(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Instance"));
    };
    get_priv_val(vm, oid, PRIV_WASM_INSTANCE)
        .ok_or_else(|| vm.err_type("Receiver is not a WebAssembly.Instance"))
}

fn read_wasm_u32_limit(vm: &mut Vm, desc: Val, prop: &str, required: bool) -> Result<Option<usize>, Val> {
    let v = get_opt_prop(vm, desc, prop)?;
    if v.is_undef() {
        if required {
            return Err(vm.err_type(&format!("Descriptor property '{prop}' is required")));
        }
        return Ok(None);
    }
    let n = vm.to_number(v)?;
    if !n.is_finite() || n < 0.0 || n > (u32::MAX as f64) {
        return Err(vm.err_type(&format!("Invalid WebAssembly limit for '{prop}'")));
    }
    Ok(Some(n.trunc() as usize))
}

fn wasm_memory_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("WebAssembly.Memory must be invoked with 'new'"));
    }
    let desc = arg_at(args, 0);
    if !desc.is_obj() {
        return Err(vm.err_type("WebAssembly.Memory descriptor must be an object"));
    }
    let initial = match read_wasm_u32_limit(vm, desc, "initial", false)? {
        Some(v) => v,
        None => read_wasm_u32_limit(vm, desc, "minimum", true)?.unwrap(),
    };
    let maximum = read_wasm_u32_limit(vm, desc, "maximum", false)?;
    if initial > 65536 {
        return Err(vm.err_range("WebAssembly.Memory initial size exceeds 65536 pages"));
    }
    if let Some(mx) = maximum {
        if mx > 65536 || mx < initial {
            return Err(vm.err_range("WebAssembly.Memory maximum size is out of range"));
        }
    }
    let (_, proto) = get_wasm_ctor_proto(vm, new_target, "Memory")?;
    let bid = vm.alloc_buffer(AlignedBuffer::new(initial * 65536));
    let ab = vm.alloc_obj(JsObject::new(
        Some(vm.intrinsics.arraybuffer_proto),
        ObjectKind::ArrayBuffer(bid),
    ));
    let mem = vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary));
    set_priv_val(vm, mem, PRIV_WASM_MEM_BUF, val_obj(ab));
    set_priv_val(vm, mem, PRIV_WASM_MEM_MAX, val_num(maximum.unwrap_or(65536) as f64));
    Ok(val_obj(mem))
}

fn wasm_memory_get_buffer(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Memory"));
    };
    get_priv_val(vm, oid, PRIV_WASM_MEM_BUF)
        .ok_or_else(|| vm.err_type("Receiver is not a WebAssembly.Memory"))
}

fn wasm_memory_grow(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Memory"));
    };
    let Some(ab_v) = get_priv_val(vm, oid, PRIV_WASM_MEM_BUF) else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Memory"));
    };
    let max_pages = get_priv_val(vm, oid, PRIV_WASM_MEM_MAX)
        .and_then(|v| v.as_num())
        .unwrap_or(65536.0) as usize;
    let dn = vm.to_number(arg_at(args, 0))?;
    if !dn.is_finite() || dn < 0.0 || dn > 65536.0 {
        return Err(vm.err_range("Invalid WebAssembly.Memory.grow delta"));
    }
    let delta = dn.trunc() as usize;
    let ab_oid = ab_v.as_obj().unwrap();
    let old_bid = match vm.obj(ab_oid).kind {
        ObjectKind::ArrayBuffer(b) => Some(b),
        _ => None,
    };
    let Some(old_bid) = old_bid else {
        return Err(vm.err_type("Corrupt WebAssembly.Memory buffer"));
    };
    let old_bytes = vm.buffers[old_bid as usize].as_ref().map(|b| b.byte_len).unwrap_or(0);
    let old_pages = old_bytes / 65536;
    let new_pages = old_pages.saturating_add(delta);
    if new_pages > max_pages || new_pages > 65536 {
        return Err(vm.err_range("WebAssembly.Memory.grow exceeds maximum pages"));
    }
    if delta > 0 {
        let mut new_buf = AlignedBuffer::new(new_pages * 65536);
        if let Some(Some(old_b)) = vm.buffers.get_mut(old_bid as usize) {
            let detached = old_b.detach();
            new_buf.as_bytes_mut()[..detached.byte_len].copy_from_slice(detached.as_bytes());
        }
        let new_bid = vm.alloc_buffer(new_buf);
        let new_ab = vm.alloc_obj(JsObject::new(
            Some(vm.intrinsics.arraybuffer_proto),
            ObjectKind::ArrayBuffer(new_bid),
        ));
        set_priv_val(vm, oid, PRIV_WASM_MEM_BUF, val_obj(new_ab));
    }
    Ok(val_num(old_pages as f64))
}

fn wasm_table_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("WebAssembly.Table must be invoked with 'new'"));
    }
    let desc = arg_at(args, 0);
    if !desc.is_obj() {
        return Err(vm.err_type("WebAssembly.Table descriptor must be an object"));
    }
    let elem = get_opt_str(vm, desc, "element")?.unwrap_or_default();
    if !matches!(elem.as_str(), "anyfunc" | "funcref" | "externref") {
        return Err(vm.err_type("WebAssembly.Table element must be 'anyfunc', 'funcref', or 'externref'"));
    }
    let initial = match read_wasm_u32_limit(vm, desc, "initial", false)? {
        Some(v) => v,
        None => read_wasm_u32_limit(vm, desc, "minimum", true)?.unwrap(),
    };
    let maximum = read_wasm_u32_limit(vm, desc, "maximum", false)?;
    if initial > 10_000_000 || maximum.is_some_and(|mx| mx < initial) {
        return Err(vm.err_range("WebAssembly.Table size out of range"));
    }
    let fill = if args.len() > 1 { args[1] } else { VAL_NULL };
    let (_, proto) = get_wasm_ctor_proto(vm, new_target, "Table")?;
    let arr = vm.new_array(vec![fill; initial]);
    let tbl = vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary));
    set_priv_val(vm, tbl, PRIV_WASM_TBL_ELEMS, val_obj(arr));
    set_priv_val(vm, tbl, PRIV_WASM_TBL_MAX, val_num(maximum.unwrap_or(10_000_000) as f64));
    Ok(val_obj(tbl))
}

fn wasm_table_get_length(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    let Some(arr_v) = get_priv_val(vm, oid, PRIV_WASM_TBL_ELEMS) else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    vm.get_prop_atom(arr_v, ATOM_LENGTH)
}

fn wasm_table_get(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    let Some(arr_v) = get_priv_val(vm, oid, PRIV_WASM_TBL_ELEMS) else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    if args.is_empty() {
        return Err(vm.err_type("WebAssembly.Table.prototype.get requires 1 argument"));
    }
    let idx_n = vm.to_number(args[0])?;
    let len = vm.get_prop_atom(arr_v, ATOM_LENGTH)?.as_num().unwrap_or(0.0) as usize;
    if !idx_n.is_finite() || idx_n < 0.0 || (idx_n.trunc() as usize) >= len {
        return Err(vm.err_range("WebAssembly.Table.get index out of bounds"));
    }
    vm.get_index_with_receiver(arr_v, idx_n.trunc() as u32, arr_v)
}

fn wasm_table_set(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    let Some(arr_v) = get_priv_val(vm, oid, PRIV_WASM_TBL_ELEMS) else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    if args.is_empty() {
        return Err(vm.err_type("WebAssembly.Table.prototype.set requires at least 1 argument"));
    }
    let idx_n = vm.to_number(args[0])?;
    let len = vm.get_prop_atom(arr_v, ATOM_LENGTH)?.as_num().unwrap_or(0.0) as usize;
    if !idx_n.is_finite() || idx_n < 0.0 || (idx_n.trunc() as usize) >= len {
        return Err(vm.err_range("WebAssembly.Table.set index out of bounds"));
    }
    let v = if args.len() > 1 { args[1] } else { VAL_NULL };
    vm.set_index_with_receiver(arr_v, idx_n.trunc() as u32, v, arr_v, true)?;
    Ok(VAL_UNDEFINED)
}

fn wasm_table_grow(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    let Some(arr_v) = get_priv_val(vm, oid, PRIV_WASM_TBL_ELEMS) else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Table"));
    };
    let max_len = get_priv_val(vm, oid, PRIV_WASM_TBL_MAX)
        .and_then(|v| v.as_num())
        .unwrap_or(10_000_000.0) as usize;
    let dn = vm.to_number(arg_at(args, 0))?;
    if !dn.is_finite() || dn < 0.0 {
        return Err(vm.err_range("Invalid WebAssembly.Table.grow delta"));
    }
    let delta = dn.trunc() as usize;
    let fill = if args.len() > 1 { args[1] } else { VAL_NULL };
    let arr_oid = arr_v.as_obj().unwrap();
    let old_len = vm.obj(arr_oid).elements().len();
    let new_len = old_len.saturating_add(delta);
    if new_len > max_len {
        return Err(vm.err_range("WebAssembly.Table.grow exceeds maximum"));
    }
    let o = vm.obj_mut(arr_oid);
    o.elements_mut().resize(new_len, fill);
    if let ObjectKind::Array { len } = &mut o.kind {
        *len = new_len as u32;
    }
    Ok(val_num(old_len as f64))
}

fn wasm_global_ctor(vm: &mut Vm, _this: Val, args: &[Val], new_target: Val) -> Result<Val, Val> {
    if new_target.is_undef() {
        return Err(vm.err_type("WebAssembly.Global must be invoked with 'new'"));
    }
    let desc = arg_at(args, 0);
    if !desc.is_obj() {
        return Err(vm.err_type("WebAssembly.Global descriptor must be an object"));
    }
    let val_ty = get_opt_str(vm, desc, "value")?.unwrap_or_default();
    let mut_prop = get_opt_prop(vm, desc, "mutable")?;
    let is_mut = !mut_prop.is_undef() && vm.to_boolean(mut_prop);
    let raw_v = arg_at(args, 1);
    let coerced = match val_ty.as_str() {
        "i32" => val_num(vm.to_int32(if raw_v.is_undef() { val_num(0.0) } else { raw_v })? as f64),
        "f32" => val_num(vm.to_number(if raw_v.is_undef() { val_num(0.0) } else { raw_v })? as f32 as f64),
        "f64" => val_num(vm.to_number(if raw_v.is_undef() { val_num(0.0) } else { raw_v })?),
        "i64" => {
            if raw_v.is_undef() {
                val_bigint(0)
            } else {
                let bi = vm.to_bigint_val(raw_v)?;
                vm.alloc_bigint_arc(bi)
            }
        }
        "externref" => raw_v,
        "anyfunc" | "funcref" => if raw_v.is_undef() { VAL_NULL } else { raw_v },
        _ => return Err(vm.err_type("Invalid WebAssembly.Global value type")),
    };
    let (_, proto) = get_wasm_ctor_proto(vm, new_target, "Global")?;
    let g = vm.alloc_obj(JsObject::new(Some(proto), ObjectKind::Ordinary));
    set_priv_val(vm, g, PRIV_WASM_GLOB_VAL, coerced);
    set_priv_val(vm, g, PRIV_WASM_GLOB_MUT, val_bool(is_mut));
    Ok(val_obj(g))
}

fn wasm_global_get_val(vm: &mut Vm, this_val: Val, _args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Global"));
    };
    get_priv_val(vm, oid, PRIV_WASM_GLOB_VAL)
        .ok_or_else(|| vm.err_type("Receiver is not a WebAssembly.Global"))
}

fn wasm_global_set_val(vm: &mut Vm, this_val: Val, args: &[Val], _nt: Val) -> Result<Val, Val> {
    let Some(oid) = this_val.as_obj() else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Global"));
    };
    let Some(mut_v) = get_priv_val(vm, oid, PRIV_WASM_GLOB_MUT) else {
        return Err(vm.err_type("Receiver is not a WebAssembly.Global"));
    };
    if mut_v != VAL_TRUE {
        return Err(vm.err_type("Cannot set value of an immutable WebAssembly.Global"));
    }
    if args.is_empty() {
        return Err(vm.err_type("WebAssembly.Global value setter requires 1 argument"));
    }
    set_priv_val(vm, oid, PRIV_WASM_GLOB_VAL, args[0]);
    Ok(VAL_UNDEFINED)
}
