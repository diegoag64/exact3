/// Annex B `Object.prototype.{__defineGetter__, __defineSetter__, __lookupGetter__, __lookupSetter__}`
pub fn builtin_legacy_accessor_proto(
    vm: &mut Vm,
    id: BuiltinId,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let key = args.first().copied().unwrap_or(Value::UNDEFINED);
    let fn_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_key = scope.root(key);
    let h_fn = scope.root(fn_arg);
    match id {
        BuiltinId::ObjectDefineGetter | BuiltinId::ObjectDefineSetter => {
            if !is_callable(scope.vm_ref(), scope.get(h_fn)) {
                return Err(scope.vm().make_type_error("Accessor must be a function"));
            }
            let op = scope.vm_ref().roots.intrinsics.object_proto;
            let desc = alloc_object_with_proto(scope.vm(), op, 4)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_desc = scope.root(Value::from_object(desc));
            let a_acc = scope
                .vm()
                .roots
                .atoms
                .intern(if id == BuiltinId::ObjectDefineGetter {
                    "get"
                } else {
                    "set"
                });
            let a_enum = scope.vm().roots.atoms.intern("enumerable");
            let a_cfg = scope.vm().roots.atoms.intern("configurable");
            let (dp, fv) = (scope.get_ptr(h_desc), scope.get(h_fn));
            let _ = put_own_prop_unchecked(scope.vm(), dp, a_acc, fv);
            let dp = scope.get_ptr(h_desc);
            let _ = put_own_prop_unchecked(scope.vm(), dp, a_enum, Value::TRUE);
            let dp = scope.get_ptr(h_desc);
            let _ = put_own_prop_unchecked(scope.vm(), dp, a_cfg, Value::TRUE);
            let (tv, kv, dv) = (scope.get(h_this), scope.get(h_key), scope.get(h_desc));
            crate::descriptor::builtin_define_property(scope.vm(), tv, kv, dv)?;
            Ok(Value::UNDEFINED)
        }
        BuiltinId::ObjectLookupGetter | BuiltinId::ObjectLookupSetter => {
            let is_get = id == BuiltinId::ObjectLookupGetter;
            let kv = scope.get(h_key);
            let k_atom = crate::collections::to_property_key_atom(scope.vm(), kv)?;
            let k_name = scope.vm().roots.atoms.get_str(k_atom).to_owned();
            let k_prim = if let Some(sym) = crate::collections::parse_symbol_prop_key(&k_name) {
                Value::from_symbol(sym)
            } else {
                let sp = scope
                    .vm()
                    .alloc_str(&k_name)
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                Value::from_string(sp)
            };
            let h_kprim = scope.root(k_prim);
            let mut cur = scope.get(h_this);
            let a_acc = scope
                .vm()
                .roots
                .atoms
                .intern(if is_get { "get" } else { "set" });
            for _ in 0..64 {
                if !cur.is_object() {
                    break;
                }
                let h_cur = scope.root(cur);
                let kp = scope.get(h_kprim);
                let desc =
                    crate::descriptor::builtin_get_own_property_descriptor(scope.vm(), cur, kp)?;
                if desc.is_object() {
                    return Ok(get_prop_by_atom(scope.vm(), desc, a_acc));
                }
                let cv = scope.get(h_cur);
                let next = if crate::proxy::is_proxy(scope.vm_ref(), cv) {
                    crate::proxy::proxy_get_prototype_of(scope.vm(), cv.as_ptr().unwrap())?
                } else {
                    let p = prototype_of(scope.vm_ref(), cv);
                    if p.is_null() {
                        Value::NULL
                    } else {
                        Value::from_object(p)
                    }
                };
                if !next.is_object() {
                    break;
                }
                cur = next;
            }
            Ok(Value::UNDEFINED)
        }
        _ => Ok(Value::UNDEFINED),
    }
}

/// Internal `ToNumeric` + optional `±1` step for `++` / `--` supporting both `Number` and `BigInt`.
pub fn builtin_internal_step_numeric(
    vm: &mut Vm,
    val: Value,
    delta: Value,
) -> Result<Value, Value> {
    let d = delta.as_f64().unwrap_or(0.0) as i64;
    match crate::coerce::to_numeric(vm, val)? {
        crate::coerce::NumericVal::Number(x) => {
            Ok(Value::from_f64(if d == 0 { x } else { x + d as f64 }))
        }
        crate::coerce::NumericVal::BigInt(x) => {
            let res = if d == 0 {
                x
            } else {
                x.add(&crate::bigint::BigIntVal::from_i64(d))
            };
            crate::bigint::alloc_bigint(vm, &res).map_err(|_| vm.make_range_error("Out of memory"))
        }
    }
}

/// Delete own property `atom` from `receiver` (ordinary, Array, Function, RegExp, Collection, WeakRef).
pub fn delete_prop_by_atom(vm: &mut Vm, receiver: Value, atom: u32) -> bool {
    if receiver.is_string() {
        if atom == vm.wk.length {
            return false;
        }
        if let Some(idx) = crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom)) {
            let s = unsafe {
                crate::string::heap_string_to_rust(vm.heap.cage_base(), receiver.as_ptr().unwrap())
            };
            if (idx as usize) < s.encode_utf16().count() {
                return false;
            }
        }
        return true;
    }
    if !receiver.is_object() {
        return true;
    }
    if crate::func_meta::boxed_string_atom(vm, receiver, atom).is_some() {
        return false;
    }
    let ptr = receiver.as_ptr().unwrap();
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.is_frozen_cell() && hdr.kind() != Some(CellKind::Object) {
        return false;
    }
    let obj_ptr = match hdr.kind() {
        Some(CellKind::Object) => ptr,
        Some(CellKind::Array) => {
            if atom == vm.wk.length {
                return false;
            }
            let props = crate::object::aux_props_of(vm, ptr);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ibex_heap::ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    props
                } else if let Some(idx) =
                    crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))
                {
                    let _ = crate::object::array_delete(vm, ptr, idx as usize);
                    return true;
                } else {
                    return true;
                }
            } else if let Some(idx) =
                crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))
            {
                let _ = crate::object::array_delete(vm, ptr, idx as usize);
                return true;
            } else {
                return true;
            }
        }
        Some(CellKind::Closure | CellKind::NativeFn) => {
            if !hdr.has_fn_meta_mat()
                && (atom == vm.wk.name || atom == vm.wk.length || atom == vm.wk.prototype)
            {
                let Ok(p) = crate::func_meta::materialize_fn_meta(vm, ptr) else {
                    return false;
                };
                if p.is_null() {
                    return true;
                }
                p
            } else {
                let props = crate::object::aux_props_of(vm, ptr);
                if props.is_null() {
                    return true;
                }
                props
            }
        }
        Some(CellKind::RegExp) => {
            if vm.roots.atoms.get_str(atom) == "lastIndex" {
                return false;
            }
            let p = crate::object::aux_props_of(vm, ptr);
            if p.is_null() {
                return true;
            }
            p
        }
        Some(CellKind::TypedArray) => {
            let s = vm.roots.atoms.get_str(atom);
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(s) {
                return crate::typed_array::valid_ta_integer_index(vm, ptr, n).is_none();
            }
            let p = crate::object::aux_props_of(vm, ptr);
            if p.is_null() {
                return true;
            }
            p
        }
        Some(
            CellKind::Map
            | CellKind::Set
            | CellKind::WeakMap
            | CellKind::WeakSet
            | CellKind::WeakRef
            | CellKind::Promise
            | CellKind::ArrayBuffer,
        ) => {
            let p = crate::object::aux_props_of(vm, ptr);
            if p.is_null() {
                return true;
            }
            p
        }
        _ => return true,
    };
    let shape_id = unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *const ibex_heap::ObjectCell))
            .header
            .extra
    };
    let Some(desc) = vm.shapes.lookup(shape_id, atom) else {
        return true;
    };
    if hdr.is_frozen_cell()
        || vm.shapes.is_frozen(shape_id)
        || vm.shapes.is_immutable_proto(shape_id)
    {
        return false;
    }
    if (desc.attrs & PROP_CONFIGURABLE) == 0 {
        return false;
    }
    let is_proto = vm.shapes.is_proto(shape_id);
    let keys = vm.shapes.own_keys_in_order(shape_id);
    let flags = vm.shapes.get(shape_id).flags;
    let dict_id = vm.shapes.new_dict_shape(flags);
    {
        let sh = vm.shapes.get_mut(dict_id);
        let map = sh.prop_map.as_mut().unwrap();
        let mut max_slot = 0u16;
        for (k, d) in keys {
            if k != atom {
                if d.slot >= max_slot {
                    max_slot = d.slot + 1;
                }
                map.insert(k, d);
            }
        }
        sh.prop_count = max_slot;
    }
    unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *mut ibex_heap::ObjectCell))
            .header
            .extra = dict_id;
    }
    let _ = crate::object::write_own_slot(vm, obj_ptr, desc.slot, Value::EMPTY);
    if is_proto {
        vm.shapes.bump_proto_epoch();
        vm.sync_epoch_and_caches();
    }
    true
}

/// Check if an `ArrayCell` has its `length` marked non-writable in `arr.props`.
#[inline]
pub fn array_length_is_non_writable(vm: &Vm, arr_ptr: HeapPtr32) -> bool {
    let props = crate::object::aux_props_of(vm, arr_ptr);
    if props.is_null() {
        return false;
    }
    let ps = unsafe {
        (*(vm.heap.ptr_to_raw(props) as *const ibex_heap::ObjectCell))
            .header
            .extra
    };
    vm.shapes
        .lookup(ps, vm.wk.length)
        .is_some_and(|d| (d.attrs & crate::shape::PROP_WRITABLE) == 0)
}

/// Shrink an array to `new_len`, enforcing ES2024 `ArraySetLength` non-configurable element checks.
/// Returns `Ok(())` on full shrink, or `Err(TypeError)` after partial shrink to `max_nc + 1`.
pub fn array_shrink_checked(vm: &mut Vm, arr_ptr: HeapPtr32, new_len: u32) -> Result<(), Value> {
    let old_len = crate::object::array_len(vm, arr_ptr) as u32;
    if new_len >= old_len {
        crate::object::array_set_length(vm, arr_ptr, new_len);
        return Ok(());
    }
    let props = crate::object::aux_props_of(vm, arr_ptr);
    if props.is_null() {
        crate::object::array_set_length(vm, arr_ptr, new_len);
        return Ok(());
    }
    let ps = unsafe {
        (*(vm.heap.ptr_to_raw(props) as *const ibex_heap::ObjectCell))
            .header
            .extra
    };
    let keys = vm.shapes.own_keys_in_order(ps);
    let mut high_indices: Vec<(u32, u32, bool)> = Vec::new();
    for (atom, desc) in keys {
        if let Some(idx) = crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))
            && idx >= new_len
        {
            high_indices.push((idx, atom, (desc.attrs & PROP_CONFIGURABLE) != 0));
        }
    }
    high_indices.sort_by_key(|a| std::cmp::Reverse(a.0));
    let saved = vm.push_root(Value::from_object(arr_ptr));
    for (idx, atom, configurable) in high_indices {
        if !configurable {
            let live = vm.root_at(saved).as_ptr().unwrap();
            crate::object::array_set_length(vm, live, idx + 1);
            vm.pop_roots(saved);
            return Err(vm.make_type_error("Cannot redefine property: length"));
        }
        let live_v = vm.root_at(saved);
        let _ = delete_prop_by_atom(vm, live_v, atom);
    }
    let live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    crate::object::array_set_length(vm, live, new_len);
    Ok(())
}

/// ES2024 `arr.length = val` assignment with `ToUint32`/`ToNumber`, non-writable, and non-configurable checks.
pub fn array_assign_length(vm: &mut Vm, receiver: Value, val: Value) -> Result<(), Value> {
    let saved = vm.push_root(receiver);
    let r_val = vm.push_root(val);
    let n = crate::coerce::to_number(vm, vm.root_at(r_val)).inspect_err(|_| vm.pop_roots(saved))?;
    if !n.is_finite() || n < 0.0 || (n as u32 as f64) != n {
        vm.pop_roots(saved);
        return Err(vm.make_range_error("Invalid array length"));
    }
    let new_len = n as u32;
    let arr_live = vm.root_at(saved).as_ptr().unwrap();
    if array_length_is_non_writable(vm, arr_live) {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Cannot assign to read only property 'length'"));
    }
    let res = array_shrink_checked(vm, arr_live, new_len);
    vm.pop_roots(saved);
    res
}

/// Collect all own keys (strings + symbols, respecting Proxy `ownKeys`) for `Object.defineProperties` / `getOwnPropertyDescriptors`.
fn collect_all_own_keys(vm: &mut Vm, obj: Value) -> Result<Vec<Value>, Value> {
    if crate::proxy::is_proxy(vm, obj) {
        let arr = crate::proxy::proxy_own_keys(vm, obj.as_ptr().unwrap())?;
        let mut scope = vm.root_scope();
        let h_a = scope.root(arr);
        let len = crate::object::array_len(scope.vm_ref(), scope.get_ptr(h_a));
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            out.push(crate::object::array_get(
                scope.vm_ref(),
                scope.get_ptr(h_a),
                i,
            ));
        }
        return Ok(out);
    }
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let names = crate::descriptor::collect_own_property_names(scope.vm_ref(), obj);
    let mut handles = Vec::with_capacity(names.len());
    for name in names {
        let sp = scope
            .vm()
            .alloc_str(&name)
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        handles.push(scope.root(Value::from_string(sp)));
    }
    // No JS heap allocations occur below before returning `out`.
    let mut out: Vec<Value> = handles.into_iter().map(|h| scope.get(h)).collect();
    let obj_live = scope.get(h_obj);
    if obj_live.is_object() {
        let ptr = obj_live.as_ptr().unwrap();
        let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(ptr) as *const CellHeader) };
        let props_ptr = if hdr.kind() == Some(CellKind::Object) {
            ptr
        } else {
            crate::object::aux_props_of(scope.vm_ref(), ptr)
        };
        if !props_ptr.is_null() {
            let sh = unsafe {
                (*(scope.vm_ref().heap.ptr_to_raw(props_ptr) as *const ibex_heap::ObjectCell))
                    .header
                    .extra
            };
            let keys = scope.vm_ref().shapes.own_keys_in_order(sh);
            for (atom, _) in keys {
                if let Some(sym) = crate::collections::parse_symbol_prop_key(
                    scope.vm_ref().roots.atoms.get_str(atom),
                ) {
                    out.push(Value::from_symbol(sym));
                }
            }
        }
    }
    Ok(out)
}

/// `Object.defineProperties(obj, props)` per ES2024 20.1.2.3.
pub fn builtin_define_properties(vm: &mut Vm, obj: Value, props: Value) -> Result<Value, Value> {
    if !obj.is_object() {
        return Err(vm.make_type_error("Object.defineProperties called on non-object"));
    }
    if props.is_null() || props.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    if props.is_string() {
        let s = unsafe {
            crate::string::heap_string_to_rust(vm.heap.cage_base(), props.as_ptr().unwrap())
        };
        if !s.is_empty() {
            return Err(vm.make_type_error("Property description must be an object"));
        }
        return Ok(obj);
    }
    if !props.is_object() {
        return Ok(obj);
    }
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let h_props = scope.root(props);
    let keys = collect_all_own_keys(scope.vm(), props)?;
    let h_keys = scope.root_slice(&keys);
    let a_en = scope.vm().roots.atoms.intern("enumerable");
    let mut pairs = Vec::new();
    for i in 0..scope.slice_len(h_keys) {
        let kv = scope.slice_get(h_keys, i);
        let pv = scope.get(h_props);
        let own_d = crate::descriptor::builtin_get_own_property_descriptor(scope.vm(), pv, kv)?;
        if own_d.is_undefined() {
            continue;
        }
        let en = crate::object::get_prop_by_atom(scope.vm(), own_d, a_en);
        if en == Value::FALSE {
            continue;
        }
        let kv = scope.slice_get(h_keys, i);
        let atom = crate::collections::prop_key_to_atom(scope.vm(), kv);
        let pv = scope.get(h_props);
        let desc_obj = get_prop_result(scope.vm(), pv, atom, None)?;
        if !desc_obj.is_object() {
            return Err(scope
                .vm()
                .make_type_error("Property description must be an object"));
        }
        let h_desc = scope.root(desc_obj);
        pairs.push((i, h_desc));
    }
    for (key_idx, h_desc) in pairs {
        let ov = scope.get(h_obj);
        let kv = scope.slice_get(h_keys, key_idx);
        let dv = scope.get(h_desc);
        crate::descriptor::builtin_define_property(scope.vm(), ov, kv, dv)?;
    }
    Ok(scope.get(h_obj))
}

/// `Object.getOwnPropertyDescriptors(obj)` per ES2024 20.1.2.9.
pub fn builtin_get_own_property_descriptors(vm: &mut Vm, obj: Value) -> Result<Value, Value> {
    if obj.is_null() || obj.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let out = alloc_object_with_proto(scope.vm(), op, 8)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    let ov = scope.get(h_obj);
    let keys = if ov.is_string() {
        let s = unsafe {
            crate::string::heap_string_to_rust(
                scope.vm_ref().heap.cage_base(),
                ov.as_ptr().unwrap(),
            )
        };
        let n = s.encode_utf16().count();
        let mut hs = Vec::with_capacity(n + 1);
        for i in 0..n {
            let sp = scope
                .vm()
                .alloc_str(&i.to_string())
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            hs.push(scope.root(Value::from_string(sp)));
        }
        let sp = scope
            .vm()
            .alloc_ascii(b"length")
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        hs.push(scope.root(Value::from_string(sp)));
        hs.into_iter().map(|h| scope.get(h)).collect()
    } else {
        collect_all_own_keys(scope.vm(), ov)?
    };
    let h_keys = scope.root_slice(&keys);
    for i in 0..scope.slice_len(h_keys) {
        let ov = scope.get(h_obj);
        let kv = scope.slice_get(h_keys, i);
        let desc = crate::descriptor::builtin_get_own_property_descriptor(scope.vm(), ov, kv)?;
        if !desc.is_undefined() {
            let kv = scope.slice_get(h_keys, i);
            let atom = crate::collections::prop_key_to_atom(scope.vm(), kv);
            let op = scope.get_ptr(h_out);
            put_own_prop_unchecked(scope.vm(), op, atom, desc)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        }
    }
    Ok(scope.get(h_out))
}

#[inline]
pub fn is_es_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'
            | '\u{000A}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// ES2024 `parseInt(string, radix)` (§19.2.5).
pub fn builtin_parse_int(vm: &mut Vm, arg0: Value, arg1: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_a1 = scope.root(arg1);
    let s = crate::coerce::to_string_val(scope.vm(), arg0)?;
    let r_val = scope.get(h_a1);
    let mut radix = if r_val.is_undefined() {
        0i32
    } else {
        crate::object::to_int32(crate::coerce::to_number(scope.vm(), r_val)?)
    };
    let trimmed = s.trim_start_matches(is_es_whitespace);
    let (neg, mut rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };
    let mut strip_prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return Ok(Value::NAN);
        }
        if radix != 16 {
            strip_prefix = false;
        }
    } else {
        radix = 10;
    }
    if strip_prefix && (rest.starts_with("0x") || rest.starts_with("0X")) {
        rest = &rest[2..];
        radix = 16;
    }
    let rad_u = radix as u32;
    let rad_f = radix as f64;
    let mut acc = 0.0f64;
    let mut count = 0usize;
    for ch in rest.chars() {
        let Some(d) = ch.to_digit(rad_u) else {
            break;
        };
        acc = acc * rad_f + (d as f64);
        count += 1;
    }
    if count == 0 {
        return Ok(Value::NAN);
    }
    Ok(Value::from_f64(if neg { -acc } else { acc }))
}

/// ES2024 `parseFloat(string)` (§19.2.4) parsing longest valid `StrDecimalLiteral` prefix.
pub fn builtin_parse_float(vm: &mut Vm, arg0: Value) -> Result<Value, Value> {
    let s = crate::coerce::to_string_val(vm, arg0)?;
    let t = s.trim_start_matches(is_es_whitespace);
    if t.is_empty() {
        return Ok(Value::NAN);
    }
    let bytes = t.as_bytes();
    let mut pos = 0usize;
    let neg = if bytes[0] == b'-' {
        pos = 1;
        true
    } else if bytes[0] == b'+' {
        pos = 1;
        false
    } else {
        false
    };
    if t[pos..].starts_with("Infinity") {
        return Ok(Value::from_f64(if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        }));
    }
    let int_start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    let has_int = pos > int_start;
    let mut has_frac = false;
    if pos < bytes.len() && bytes[pos] == b'.' {
        pos += 1;
        let frac_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
        has_frac = pos > frac_start;
    }
    if !has_int && !has_frac {
        return Ok(Value::NAN);
    }
    let mant_end = pos;
    if pos < bytes.len() && (bytes[pos] == b'e' || bytes[pos] == b'E') {
        let mut epos = pos + 1;
        if epos < bytes.len() && (bytes[epos] == b'+' || bytes[epos] == b'-') {
            epos += 1;
        }
        let exp_start = epos;
        while epos < bytes.len() && bytes[epos].is_ascii_digit() {
            epos += 1;
        }
        if epos > exp_start {
            pos = epos;
        } else {
            pos = mant_end;
        }
    }
    let slice = &t[..pos];
    let n = slice.parse::<f64>().unwrap_or(f64::NAN);
    Ok(Value::from_f64(if n == 0.0 && neg { -0.0 } else { n }))
}

/// Seal an ordinary or exotic object.
pub fn seal_object(vm: &mut Vm, ptr: HeapPtr32) {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    let obj_ptr = if hdr.kind() == Some(CellKind::Object) {
        ptr
    } else {
        match crate::func_meta::ensure_aux_props(vm, ptr) {
            Ok(p) if !p.is_null() => p,
            _ => return,
        }
    };
    let sh = unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *const ibex_heap::ObjectCell))
            .header
            .extra
    };
    let new_shape = vm.shapes.derive_with_attrs_cleared(
        sh,
        crate::shape::SHAPE_FLAG_SEALED | crate::shape::SHAPE_FLAG_NON_EXTENSIBLE,
        PROP_CONFIGURABLE,
    );
    unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *mut ibex_heap::ObjectCell))
            .header
            .extra = new_shape;
    }
    vm.shapes.bump_proto_epoch();
    vm.sync_epoch_and_caches();
}

/// Prevent extensions on ordinary or exotic objects; returns `false` for non-fixed-length TypedArrays.
pub fn prevent_extensions(vm: &mut Vm, ptr: HeapPtr32) -> bool {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() == Some(CellKind::TypedArray) {
        let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::TypedArrayCell) };
        let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ibex_heap::ArrayBufferCell) };
        if (ta.header.meta & ibex_heap::FLAG_TA_AUTO_LEN) != 0
            || crate::typed_array::is_array_buffer_resizable(ab)
        {
            return false;
        }
    }
    let obj_ptr = if hdr.kind() == Some(CellKind::Object) {
        ptr
    } else {
        match crate::func_meta::ensure_aux_props(vm, ptr) {
            Ok(p) if !p.is_null() => p,
            _ => return true,
        }
    };
    let sh = unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *const ibex_heap::ObjectCell))
            .header
            .extra
    };
    let new_shape =
        vm.shapes
            .derive_with_attrs_cleared(sh, crate::shape::SHAPE_FLAG_NON_EXTENSIBLE, 0);
    unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *mut ibex_heap::ObjectCell))
            .header
            .extra = new_shape;
    }
    vm.shapes.bump_proto_epoch();
    vm.sync_epoch_and_caches();
    true
}

/// Check `[[IsExtensible]]` on ordinary or exotic objects.
pub fn is_object_extensible(vm: &Vm, ptr: HeapPtr32) -> bool {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.is_frozen_cell() {
        return false;
    }
    if hdr.kind() == Some(CellKind::Object) {
        !vm.shapes.is_non_extensible(hdr.extra)
    } else {
        let p = crate::object::aux_props_of(vm, ptr);
        if p.is_null() {
            true
        } else {
            let ps = unsafe {
                (*(vm.heap.ptr_to_raw(p) as *const ibex_heap::ObjectCell))
                    .header
                    .extra
            };
            !vm.shapes.is_non_extensible(ps)
        }
    }
}
