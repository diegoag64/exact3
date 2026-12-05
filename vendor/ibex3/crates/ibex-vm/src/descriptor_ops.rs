/// Parse canonical ECMAScript array index (`0 .. 2^32 - 2`, no leading zeros except `"0"`).
#[inline]
pub fn parse_array_index_str(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 10 || !b[0].is_ascii_digit() {
        return None;
    }
    if b.len() > 1 && b[0] == b'0' {
        return None;
    }
    let u = s.parse::<u32>().ok()?;
    if u < u32::MAX { Some(u) } else { None }
}

/// Sort own property keys in ECMAScript `OrdinaryOwnPropertyKeys` order:
/// canonical array indices ascending first, then non-index string keys in insertion order,
/// then Symbol keys in insertion order.
pub fn order_own_prop_keys(atoms: &AtomTable, keys: Vec<(u32, PropDesc)>) -> Vec<(u32, PropDesc)> {
    let needs_sort = keys.iter().any(|&(atom, _)| {
        let s = atoms.get_str(atom);
        let b = s.as_bytes();
        (!b.is_empty() && b[0].is_ascii_digit()) || parse_symbol_prop_key(s).is_some()
    });
    if !needs_sort {
        return keys;
    }
    let mut indices: Vec<(u32, (u32, PropDesc))> = Vec::new();
    let mut strings: Vec<(u32, PropDesc)> = Vec::with_capacity(keys.len());
    let mut syms: Vec<(u32, PropDesc)> = Vec::new();
    for pair in keys {
        let s = atoms.get_str(pair.0);
        if let Some(idx) = parse_array_index_str(s) {
            indices.push((idx, pair));
        } else if parse_symbol_prop_key(s).is_some() {
            syms.push(pair);
        } else {
            strings.push(pair);
        }
    }
    indices.sort_by_key(|&(idx, _)| idx);
    let mut out = Vec::with_capacity(indices.len() + strings.len() + syms.len());
    out.extend(indices.into_iter().map(|(_, p)| p));
    out.extend(strings);
    out.extend(syms);
    out
}

fn push_kv_item(
    vm: &mut Vm,
    arr_root: usize,
    mode: u8,
    key_name: &str,
    val: Value,
) -> Result<(), Value> {
    let vr = vm.push_root(val);
    let item = match mode {
        0 => {
            let sp = vm
                .alloc_str(key_name)
                .map_err(|_| vm.make_range_error("oom"))?;
            Value::from_string(sp)
        }
        1 => vm.root_at(vr),
        _ => {
            let pair = alloc_array(vm, 2, ElementsKind::PackedValues)
                .map_err(|_| vm.make_range_error("oom"))?;
            let pr = vm.push_root(Value::from_object(pair));
            let sp = vm
                .alloc_str(key_name)
                .map_err(|_| vm.make_range_error("oom"))?;
            let p_live = vm.root_at(pr).as_ptr().unwrap();
            let _ = array_push(vm, p_live, Value::from_string(sp));
            let p_live = vm.root_at(pr).as_ptr().unwrap();
            let v_live = vm.root_at(vr);
            let _ = array_push(vm, p_live, v_live);
            let out_pair = vm.root_at(pr);
            vm.pop_roots(pr);
            out_pair
        }
    };
    vm.pop_roots(vr);
    let arr_live = vm.root_at(arr_root).as_ptr().unwrap();
    array_push(vm, arr_live, item)
        .map(|_| ())
        .map_err(|_| vm.make_range_error("oom"))
}

fn push_aux_kv_items(vm: &mut Vm, saved: usize, arr_r: usize, mode: u8) -> Result<(), Value> {
    let props = crate::object::aux_props_of(vm, vm.root_at(saved).as_ptr().unwrap());
    if props.is_null() {
        return Ok(());
    }
    let ps = unsafe {
        (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
            .header
            .extra
    };
    let keys = order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps));
    for (atom, desc) in keys {
        if (desc.attrs & PROP_ENUMERABLE) == 0 || is_hidden_prop_key(vm.roots.atoms.get_str(atom)) {
            continue;
        }
        let name = vm.roots.atoms.get_str(atom).to_owned();
        let val = if mode != 0 {
            let host_v = vm.root_at(saved);
            let p_live = crate::object::aux_props_of(vm, host_v.as_ptr().unwrap());
            read_own_prop_value(vm, host_v, p_live, desc)?
        } else {
            Value::UNDEFINED
        };
        push_kv_item(vm, arr_r, mode, &name, val)?;
    }
    Ok(())
}

/// GC-stress-safe shared implementation for `Object.keys` (`mode = 0`), `Object.values` (`1`),
/// and `Object.entries` (`2`) using ECMAScript `OrdinaryOwnPropertyKeys` ordering.
pub fn builtin_object_keys_values_entries(
    vm: &mut Vm,
    target: Value,
    mode: u8,
) -> Result<Value, Value> {
    if target.is_null() || target.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    if crate::proxy::is_proxy(vm, target) {
        return crate::proxy::proxy_keys_values_entries(vm, target, mode);
    }
    let saved = vm.push_root(target);
    let arr = alloc_array(vm, 4, ElementsKind::PackedValues)
        .map_err(|_| vm.make_range_error("out of memory"))?;
    let arr_r = vm.push_root(Value::from_object(arr));
    let target_live = vm.root_at(saved);
    if target_live.is_string() {
        let s = unsafe {
            crate::string::heap_string_to_rust(vm.heap.cage_base(), target_live.as_ptr().unwrap())
        };
        let units: Vec<u16> = s.encode_utf16().collect();
        for (i, u) in units.into_iter().enumerate() {
            let v = if mode != 0 {
                let ch = String::from_utf16_lossy(&[u]);
                let p = vm.alloc_str(&ch).map_err(|_| vm.make_range_error("oom"))?;
                Value::from_string(p)
            } else {
                Value::UNDEFINED
            };
            push_kv_item(vm, arr_r, mode, &i.to_string(), v)?;
        }
        let res = vm.root_at(arr_r);
        vm.pop_roots(saved);
        return Ok(res);
    }
    if !target_live.is_object() {
        let res = vm.root_at(arr_r);
        vm.pop_roots(saved);
        return Ok(res);
    }
    let ptr = target_live.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    match hdr.kind() {
        Some(CellKind::Object) => {
            let keys = order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(hdr.extra));
            if let Some((_, indices)) = crate::func_meta::boxed_string_indices(vm, target_live) {
                for i in indices {
                    vm.charge_runtime_fuel(1).map_err(|_| Value::UNDEFINED)?;
                    let val = if mode == 0 {
                        Value::UNDEFINED
                    } else {
                        let target = vm.root_at(saved);
                        crate::array_generic::elem_get(vm, target, i)?
                    };
                    push_kv_item(vm, arr_r, mode, &i.to_string(), val)?;
                }
            }
            for (atom, desc) in keys {
                if (desc.attrs & PROP_ENUMERABLE) == 0
                    || is_hidden_prop_key(vm.roots.atoms.get_str(atom))
                {
                    continue;
                }
                let name = vm.roots.atoms.get_str(atom).to_owned();
                let val = if mode != 0 {
                    let obj_v = vm.root_at(saved);
                    let obj_p = obj_v.as_ptr().unwrap();
                    read_own_prop_value(vm, obj_v, obj_p, desc)?
                } else {
                    Value::UNDEFINED
                };
                push_kv_item(vm, arr_r, mode, &name, val)?;
            }
        }
        Some(CellKind::Array) => {
            let len = array_len(vm, ptr);
            for i in 0..len {
                let arr_p = vm.root_at(saved).as_ptr().unwrap();
                if !array_has(vm, arr_p, i) {
                    continue;
                }
                let val = if mode != 0 {
                    array_get(vm, arr_p, i)
                } else {
                    Value::UNDEFINED
                };
                push_kv_item(vm, arr_r, mode, &i.to_string(), val)?;
            }
            let props = unsafe {
                (*(vm.heap.ptr_to_raw(vm.root_at(saved).as_ptr().unwrap()) as *const ArrayCell))
                    .props
            };
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                let keys = order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps));
                for (atom, desc) in keys {
                    if (desc.attrs & PROP_ENUMERABLE) == 0
                        || is_hidden_prop_key(vm.roots.atoms.get_str(atom))
                    {
                        continue;
                    }
                    let name = vm.roots.atoms.get_str(atom).to_owned();
                    let val = if mode != 0 {
                        let arr_v = vm.root_at(saved);
                        let p_live = unsafe {
                            (*(vm.heap.ptr_to_raw(arr_v.as_ptr().unwrap()) as *const ArrayCell))
                                .props
                        };
                        read_own_prop_value(vm, arr_v, p_live, desc)?
                    } else {
                        Value::UNDEFINED
                    };
                    push_kv_item(vm, arr_r, mode, &name, val)?;
                }
            }
        }
        Some(CellKind::TypedArray) => {
            let len = {
                let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::TypedArrayCell) };
                if crate::typed_array::is_typed_array_detached(vm, ta) {
                    0
                } else {
                    crate::typed_array::typed_array_effective_len(vm, ta)
                }
            };
            for i in 0..len {
                let val = if mode != 0 {
                    crate::typed_array::typed_array_get_val(
                        vm,
                        vm.root_at(saved).as_ptr().unwrap(),
                        i,
                    )?
                } else {
                    Value::UNDEFINED
                };
                push_kv_item(vm, arr_r, mode, &i.to_string(), val)?;
            }
            push_aux_kv_items(vm, saved, arr_r, mode)?;
        }
        Some(
            CellKind::Closure
            | CellKind::NativeFn
            | CellKind::RegExp
            | CellKind::Map
            | CellKind::Set
            | CellKind::WeakMap
            | CellKind::WeakSet
            | CellKind::WeakRef
            | CellKind::Promise
            | CellKind::ArrayBuffer,
        ) => {
            push_aux_kv_items(vm, saved, arr_r, mode)?;
        }
        _ => {}
    }
    let res = vm.root_at(arr_r);
    vm.pop_roots(saved);
    Ok(res)
}

/// Shared own property names list (including non-enumerable) for `Object.getOwnPropertyNames`.
pub fn collect_own_property_names(vm: &Vm, target: Value) -> Vec<String> {
    let mut out = Vec::new();
    if !target.is_object() {
        return out;
    }
    let ptr = target.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    match hdr.kind() {
        Some(CellKind::Object) => {
            if let Some((_, indices)) = crate::func_meta::boxed_string_indices(vm, target) {
                out.extend(indices.map(|idx| idx.to_string()));
            }
            let keys = order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(hdr.extra));
            for (atom, _) in keys {
                let name = vm.roots.atoms.get_str(atom);
                if !is_hidden_prop_key(name) {
                    out.push(name.to_owned());
                }
            }
        }
        Some(CellKind::Array) => {
            let len = array_len(vm, ptr);
            for i in 0..len {
                if array_has(vm, ptr, i) {
                    out.push(i.to_string());
                }
            }
            out.push("length".to_owned());
            let props = crate::object::aux_props_of(vm, ptr);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                let keys = order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps));
                for (atom, _) in keys {
                    if atom == vm.wk.length {
                        continue;
                    }
                    let name = vm.roots.atoms.get_str(atom);
                    if !is_hidden_prop_key(name) {
                        out.push(name.to_owned());
                    }
                }
            }
        }
        Some(CellKind::TypedArray) => {
            let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::TypedArrayCell) };
            let len = if crate::typed_array::is_typed_array_detached(vm, ta) {
                0
            } else {
                crate::typed_array::typed_array_effective_len(vm, ta)
            };
            for i in 0..len {
                out.push(i.to_string());
            }
            let props = crate::object::aux_props_of(vm, ptr);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                for (atom, _) in
                    order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps))
                {
                    let name = vm.roots.atoms.get_str(atom);
                    if !is_hidden_prop_key(name) {
                        out.push(name.to_owned());
                    }
                }
            }
        }
        Some(kind @ (CellKind::Closure | CellKind::NativeFn)) => {
            crate::func_meta::collect_fn_own_names(vm, ptr, kind, &mut out);
        }
        Some(CellKind::RegExp) => {
            out.push("lastIndex".to_owned());
            let props = crate::object::aux_props_of(vm, ptr);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                for (atom, _) in
                    order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps))
                {
                    let name = vm.roots.atoms.get_str(atom);
                    if !is_hidden_prop_key(name) {
                        out.push(name.to_owned());
                    }
                }
            }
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
            let props = crate::object::aux_props_of(vm, ptr);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                for (atom, _) in
                    order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps))
                {
                    let name = vm.roots.atoms.get_str(atom);
                    if !is_hidden_prop_key(name) {
                        out.push(name.to_owned());
                    }
                }
            }
        }
        _ => {}
    }
    out
}

pub use crate::func_meta::{has_own_property, has_own_property_checked, property_is_enumerable};

pub use crate::es_extras::{builtin_define_properties, builtin_get_own_property_descriptors};
