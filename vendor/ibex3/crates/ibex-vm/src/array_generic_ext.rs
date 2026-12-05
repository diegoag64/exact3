/// ES2024 `ArraySpeciesCreate(originalArray, length)`.
pub fn array_species_create(vm: &mut Vm, orig: Value, len: u64) -> Result<Value, Value> {
    if !is_array_value(vm, orig)? {
        if len > u32::MAX as u64 {
            return Err(vm.make_range_error("Invalid array length"));
        }
        let arr = alloc_array(vm, (len as usize).min(64), ElementsKind::HoleyValues)
            .map_err(|_| vm.make_range_error("Out of memory"))?;
        array_set_length(vm, arr, len as u32);
        return Ok(Value::from_object(arr));
    }
    let mut scope = vm.root_scope();
    let h_orig = scope.root(orig);
    let a_ctor = scope.vm_ref().wk.constructor;
    let c = get_prop_result(scope.vm(), orig, a_ctor, None)?;
    let ctor = if c.is_undefined() {
        None
    } else if !c.is_object() {
        return Err(scope
            .vm()
            .make_type_error("Array constructor is not an object"));
    } else {
        let h_c = scope.root(c);
        let sk = crate::collections::symbol_to_prop_key(crate::collections::SYM_SPECIES);
        let a_sp = scope.vm().roots.atoms.intern(&sk);
        let cv = scope.get(h_c);
        let s = get_prop_result(scope.vm(), cv, a_sp, None)?;
        if s.is_undefined() || s.is_null() {
            None
        } else if !crate::func_meta::is_constructor_value(scope.vm_ref(), s) {
            return Err(scope
                .vm()
                .make_type_error("Array Symbol.species is not a constructor"));
        } else {
            Some(s)
        }
    };
    let _ = h_orig;
    if let Some(species) = ctor {
        if species.as_ptr() == Some(scope.vm_ref().roots.intrinsics.array_ctor) {
            if len > u32::MAX as u64 {
                return Err(scope.vm().make_range_error("Invalid array length"));
            }
            let arr = alloc_array(
                scope.vm(),
                (len as usize).min(64),
                ElementsKind::HoleyValues,
            )
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            array_set_length(scope.vm(), arr, len as u32);
            return Ok(Value::from_object(arr));
        }
        return crate::func_meta::construct_value(
            scope.vm(),
            species,
            species,
            &[Value::from_f64(len as f64)],
        );
    }
    if len > u32::MAX as u64 {
        return Err(scope.vm().make_range_error("Invalid array length"));
    }
    let arr = alloc_array(
        scope.vm(),
        (len as usize).min(64),
        ElementsKind::HoleyValues,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    array_set_length(scope.vm(), arr, len as u32);
    Ok(Value::from_object(arr))
}

/// ES2024 `CreateDataPropertyOrThrow(O, P, V)` for an array/species index `idx`.
pub fn create_data_property_or_throw(
    vm: &mut Vm,
    obj: Value,
    idx: u64,
    val: Value,
) -> Result<(), Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && crate::object::aux_props_of(vm, ptr).is_null()
        && idx < u32::MAX as u64
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if !hdr.is_frozen_cell() && crate::descriptor::is_object_extensible(vm, ptr) {
            return array_set(vm, ptr, idx as usize, val)
                .map_err(|_| vm.make_range_error("Out of memory"));
        }
    }
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let h_val = scope.root(val);
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let desc = crate::object::alloc_object_with_proto(scope.vm(), op, 4)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_desc = scope.root(Value::from_object(desc));
    let a_v = scope.vm().roots.atoms.intern("value");
    let a_w = scope.vm().roots.atoms.intern("writable");
    let a_e = scope.vm().roots.atoms.intern("enumerable");
    let a_c = scope.vm().roots.atoms.intern("configurable");
    let vv = scope.get(h_val);
    let dp = scope.get_ptr(h_desc);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), dp, a_v, vv);
    let dp = scope.get_ptr(h_desc);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), dp, a_w, Value::TRUE);
    let dp = scope.get_ptr(h_desc);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), dp, a_e, Value::TRUE);
    let dp = scope.get_ptr(h_desc);
    let _ = crate::object::put_own_prop_unchecked(scope.vm(), dp, a_c, Value::TRUE);
    let key_s = scope
        .vm()
        .alloc_str(&idx.to_string())
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let ov = scope.get(h_obj);
    let dv = scope.get(h_desc);
    let _ =
        crate::descriptor::builtin_define_property(scope.vm(), ov, Value::from_string(key_s), dv)?;
    Ok(())
}

fn set_array_length_or_throw(vm: &mut Vm, obj: Value, len: u64) -> Result<(), Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && crate::object::aux_props_of(vm, ptr).is_null()
        && len <= u32::MAX as u64
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if !hdr.is_frozen_cell() {
            array_set_length(vm, ptr, len as u32);
            return Ok(());
        }
    }
    let a_len = vm.wk.length;
    put_prop_with_ic(vm, obj, a_len, Value::from_f64(len as f64), None)
}

/// ES2024 `Array.prototype.concat(...items)` with `ArraySpeciesCreate`, `IsConcatSpreadable`, and `CreateDataPropertyOrThrow`.
pub fn array_concat(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("Array.prototype.concat called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let this_obj = if this_val.is_object() {
        this_val
    } else {
        crate::func_meta::box_primitive(scope.vm(), this_val, None)?
    };
    let h_tobj = scope.root(this_obj);
    let out_val = array_species_create(scope.vm(), this_obj, 0)?;
    let h_out = scope.root(out_val);
    let sym_sp =
        crate::collections::symbol_to_prop_key(crate::collections::SYM_IS_CONCAT_SPREADABLE);
    let a_sp = scope.vm().roots.atoms.intern(&sym_sp);
    let total_items = 1 + scope.slice_len(h_args);
    let mut out_len: u64 = 0;
    for item_i in 0..total_items {
        let item = if item_i == 0 {
            scope.get(h_tobj)
        } else {
            scope.slice_get(h_args, item_i - 1)
        };
        let h_item = scope.root(item);
        let spreadable = if !item.is_object() {
            false
        } else {
            let sp_v = get_prop_result(scope.vm(), item, a_sp, None)?;
            if !sp_v.is_undefined() {
                unsafe { crate::string::value_to_bool(scope.vm_ref().heap.cage_base(), sp_v) }
            } else {
                let iv = scope.get(h_item);
                is_array_value(scope.vm(), iv)?
            }
        };
        if spreadable {
            let iv = scope.get(h_item);
            let len = to_length(scope.vm(), iv)?;
            if out_len.saturating_add(len) > MAX_SAFE_INT {
                return Err(scope.vm().make_type_error("Invalid array length"));
            }
            for k in 0..len {
                charge_loop_fuel(scope.vm(), k)?;
                let iv = scope.get(h_item);
                if elem_has(scope.vm(), iv, k)? {
                    let iv = scope.get(h_item);
                    let v = elem_get(scope.vm(), iv, k)?;
                    let ov = scope.get(h_out);
                    create_data_property_or_throw(scope.vm(), ov, out_len, v)?;
                }
                out_len += 1;
            }
        } else {
            if out_len >= MAX_SAFE_INT {
                return Err(scope.vm().make_type_error("Invalid array length"));
            }
            let (ov, iv) = (scope.get(h_out), scope.get(h_item));
            create_data_property_or_throw(scope.vm(), ov, out_len, iv)?;
            out_len += 1;
        }
    }
    let ov = scope.get(h_out);
    set_array_length_or_throw(scope.vm(), ov, out_len)?;
    Ok(scope.get(h_out))
}

#[allow(clippy::too_many_arguments)]
fn flatten_into_array(
    vm: &mut Vm,
    target: Value,
    source: Value,
    source_len: u64,
    start: u64,
    depth: f64,
    mapper: Option<(Value, Value)>,
) -> Result<u64, Value> {
    let mut scope = vm.root_scope();
    let h_target = scope.root(target);
    let h_source = scope.root(source);
    let h_map = mapper.map(|(f, t)| (scope.root(f), scope.root(t)));
    let mut target_idx = start;
    for source_idx in 0..source_len {
        charge_loop_fuel(scope.vm(), source_idx)?;
        let sv = scope.get(h_source);
        if !elem_has(scope.vm(), sv, source_idx)? {
            continue;
        }
        let sv = scope.get(h_source);
        let mut elem = elem_get(scope.vm(), sv, source_idx)?;
        if let Some((h_fn, h_ta)) = h_map {
            let fv = scope.get(h_fn);
            let tav = scope.get(h_ta);
            let sv = scope.get(h_source);
            elem =
                scope
                    .vm()
                    .call_value(fv, tav, &[elem, Value::from_f64(source_idx as f64), sv])?;
        }
        let h_el = scope.root(elem);
        let should_flatten = if depth > 0.0 {
            let ev = scope.get(h_el);
            is_array_value(scope.vm(), ev)?
        } else {
            false
        };
        if should_flatten {
            let ev = scope.get(h_el);
            let el_len = to_length(scope.vm(), ev)?;
            let tv = scope.get(h_target);
            let ev = scope.get(h_el);
            let next_depth = if depth.is_infinite() {
                depth
            } else {
                depth - 1.0
            };
            target_idx =
                flatten_into_array(scope.vm(), tv, ev, el_len, target_idx, next_depth, None)?;
        } else {
            if target_idx >= MAX_SAFE_INT {
                return Err(scope.vm().make_type_error("Invalid array length"));
            }
            let tv = scope.get(h_target);
            let ev = scope.get(h_el);
            create_data_property_or_throw(scope.vm(), tv, target_idx, ev)?;
            target_idx += 1;
        }
    }
    Ok(target_idx)
}

/// ES2024 `Array.prototype.flat(depth?)`.
pub fn builtin_array_flat(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_d = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(scope.vm(), this_val, "flat")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let dv = scope.get(h_d);
    let depth = if dv.is_undefined() {
        1.0
    } else {
        let n = crate::coerce::to_number(scope.vm(), dv)?;
        if n.is_nan() || n <= 0.0 {
            0.0
        } else if n.is_infinite() {
            f64::INFINITY
        } else {
            n.trunc()
        }
    };
    let tv = scope.get(h_this);
    let out = array_species_create(scope.vm(), tv, 0)?;
    let h_out = scope.root(out);
    let tv = scope.get(h_this);
    flatten_into_array(scope.vm(), out, tv, len, 0, depth, None)?;
    Ok(scope.get(h_out))
}

/// ES2024 `Array.prototype.flatMap(mapperFunction, thisArg?)`.
pub fn builtin_array_flat_map(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_cb = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_ta = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(scope.vm(), this_val, "flatMap")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let cb = scope.get(h_cb);
    if !crate::proxy::is_callable(scope.vm_ref(), cb) {
        return Err(scope
            .vm()
            .make_type_error("flatMap callback is not a function"));
    }
    let tv = scope.get(h_this);
    let out = array_species_create(scope.vm(), tv, 0)?;
    let h_out = scope.root(out);
    let tv = scope.get(h_this);
    let cb = scope.get(h_cb);
    let ta = scope.get(h_ta);
    flatten_into_array(scope.vm(), out, tv, len, 0, 1.0, Some((cb, ta)))?;
    Ok(scope.get(h_out))
}
