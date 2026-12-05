/// Set property `atom` on `receiver`, respecting `immutable_prototype` / `frozen` capability invariants
/// (override-safe on derived objects!) and optionally populating a 4-entry `Pic4`.
pub fn put_prop_with_ic(
    vm: &mut Vm,
    receiver: Value,
    atom: u32,
    val: Value,
    pic: Option<&mut Pic4>,
) -> Result<(), Value> {
    if !receiver.is_object() {
        return Err(vm.make_type_error("cannot set property on non-object"));
    }
    if vm.sync_atom_aux_bytes().is_err() {
        return Err(vm.make_range_error("out of memory"));
    }
    let ptr = receiver.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    match hdr.kind() {
        Some(CellKind::Object) => {
            let pic = match crate::func_meta::boxed_string_key(vm, receiver, atom) {
                Some((Some(_), _)) => {
                    return Err(vm.make_type_error("cannot assign to read-only property"));
                }
                Some((None, _)) => None,
                None => pic,
            };
            let shape_id = hdr.extra;
            if let Some(desc) = vm.shapes.lookup(shape_id, atom) {
                if (desc.attrs & PROP_ACCESSOR) != 0 {
                    let slot_val = read_own_slot(vm, ptr, desc.slot);
                    return crate::descriptor::invoke_setter(vm, receiver, slot_val, val);
                }
                if hdr.is_frozen_cell()
                    || vm.shapes.is_frozen(shape_id)
                    || vm.shapes.is_immutable_proto(shape_id)
                {
                    return Err(
                        vm.make_type_error("cannot mutate frozen or immutable intrinsic object")
                    );
                }
                if (desc.attrs & PROP_WRITABLE) == 0 {
                    return Err(vm.make_type_error("cannot assign to read-only property"));
                }
                let inline_cap = hdr.aux();
                if atom != vm.wk.proto_key
                    && let Some(p) = pic
                {
                    let kind = if desc.slot < inline_cap {
                        PIC_OWN_INLINE
                    } else {
                        PIC_OWN_OVERFLOW
                    };
                    let slot = if desc.slot < inline_cap {
                        desc.slot as u32
                    } else {
                        (desc.slot - inline_cap) as u32
                    };
                    insert_pic(
                        p,
                        PicEntry {
                            shape_id,
                            aux_u32: if kind == PIC_OWN_OVERFLOW {
                                inline_cap as u32
                            } else {
                                0
                            },
                            slot,
                            kind_epoch: PicEntry::pack_kind_epoch(kind, 0),
                        },
                    );
                }
                write_own_slot(vm, ptr, desc.slot, val)
                    .map_err(|_| vm.make_range_error("out of memory"))?;
                return Ok(());
            }

            // Walk prototype chain for inherited accessors, `__proto__`, or Proxy prototypes.
            let proto = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ObjectCell)).proto };
            if let Some(res) = crate::proxy_ops::walk_proto_set(vm, proto, receiver, atom, val) {
                return res;
            }

            if hdr.is_frozen_cell()
                || vm.shapes.is_frozen(shape_id)
                || vm.shapes.is_immutable_proto(shape_id)
            {
                return Err(
                    vm.make_type_error("cannot mutate frozen or immutable intrinsic object")
                );
            }
            if vm.shapes.is_non_extensible(shape_id) {
                return Err(vm.make_type_error("Cannot add property, object is not extensible"));
            }

            // Override-safe `[[Set]]`: adding an own property on a mutable derived object whose
            // prototype has `immutable_prototype` SUCCEEDS by creating an own shadowing property!
            let inline_cap = hdr.aux();
            let is_proto = vm.shapes.is_proto(shape_id);
            if !vm.shapes.is_dict(shape_id)
                && let Some((new_shape, slot)) =
                    vm.shapes.transition_add(shape_id, atom, PROP_DEFAULT)
            {
                let saved = vm.push_root(receiver);
                write_own_slot(vm, ptr, slot, val)
                    .map_err(|_| vm.make_range_error("out of memory"))?;
                let obj_live = vm.root_at(saved).as_ptr().unwrap();
                vm.pop_roots(saved);
                unsafe {
                    (*(vm.heap.ptr_to_raw(obj_live) as *mut ObjectCell))
                        .header
                        .extra = new_shape;
                }
                if is_proto {
                    vm.shapes.bump_proto_epoch();
                    vm.sync_epoch_and_caches();
                } else if atom != vm.wk.proto_key
                    && let Some(p) = pic
                    && slot < inline_cap
                {
                    insert_pic(
                        p,
                        PicEntry {
                            shape_id,
                            aux_u32: new_shape,
                            slot: slot as u32,
                            kind_epoch: PicEntry::pack_kind_epoch(PIC_ADD_INLINE, 0),
                        },
                    );
                }
                return Ok(());
            }
            put_own_prop_unchecked(vm, ptr, atom, val)
                .map_err(|_| vm.make_range_error("out of memory"))
        }
        Some(CellKind::Array) => {
            if hdr.is_frozen_cell() {
                return Err(vm.make_type_error("cannot mutate frozen array"));
            }
            if atom == vm.wk.length {
                return crate::es_extras::array_assign_length(vm, receiver, val);
            }
            let props = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ArrayCell)).props };
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if let Some(desc) = vm.shapes.lookup(ps, atom) {
                    if (desc.attrs & PROP_ACCESSOR) != 0 {
                        let slot_val = read_own_slot(vm, props, desc.slot);
                        return crate::descriptor::invoke_setter(vm, receiver, slot_val, val);
                    }
                    if (desc.attrs & PROP_WRITABLE) == 0 {
                        return Err(vm.make_type_error("cannot assign to read-only property"));
                    }
                    return write_own_slot(vm, props, desc.slot, val)
                        .map_err(|_| vm.make_range_error("out of memory"));
                }
                if vm.shapes.is_non_extensible(ps) {
                    return Err(vm.make_type_error("Cannot add property, object is not extensible"));
                }
            }
            if let Some(idx) =
                crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))
            {
                if !array_has(vm, ptr, idx as usize) {
                    let mut p = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ArrayCell)).proto };
                    while !p.is_null() {
                        let ph = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
                        if ph.kind() == Some(CellKind::Object) {
                            if let Some(desc) = vm.shapes.lookup(ph.extra, atom) {
                                if (desc.attrs & PROP_ACCESSOR) != 0 {
                                    let sv = read_own_slot(vm, p, desc.slot);
                                    return crate::descriptor::invoke_setter(vm, receiver, sv, val);
                                }
                                break;
                            }
                            p = unsafe { (*(vm.heap.ptr_to_raw(p) as *const ObjectCell)).proto };
                        } else {
                            break;
                        }
                    }
                }
                if !props.is_null() {
                    let ps = unsafe {
                        (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                            .header
                            .extra
                    };
                    if idx >= hdr.extra
                        && vm
                            .shapes
                            .lookup(ps, vm.wk.length)
                            .is_some_and(|d| (d.attrs & PROP_WRITABLE) == 0)
                    {
                        return Err(
                            vm.make_type_error("Cannot add array element, length is not writable")
                        );
                    }
                }
                return array_set(vm, ptr, idx as usize, val)
                    .map_err(|_| vm.make_range_error("out of memory"));
            }
            if atom == vm.wk.proto_key {
                if val.is_null() {
                    return set_prototype_of(vm, ptr, HeapPtr32::NULL);
                } else if val.is_object() {
                    return set_prototype_of(vm, ptr, val.as_ptr().unwrap());
                } else {
                    return Ok(());
                }
            }
            put_own_prop_unchecked(vm, ptr, atom, val)
                .map_err(|_| vm.make_range_error("out of memory"))
        }
        Some(CellKind::NativeFn) => {
            if hdr.is_frozen_cell() {
                if ptr == vm.roots.intrinsics.error_ctor
                    && vm.roots.atoms.get_str(atom) == "stackTraceLimit"
                {
                    return Ok(());
                }
                return Err(vm.make_type_error("cannot mutate frozen function"));
            }
            let props = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const NativeFnCell)).props };
            if !props.is_null() {
                let sh = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.is_frozen(sh) || vm.shapes.is_immutable_proto(sh) {
                    return Err(vm.make_type_error("cannot mutate frozen intrinsic function"));
                }
                if let Some(desc) = vm.shapes.lookup(sh, atom) {
                    if (desc.attrs & PROP_ACCESSOR) != 0 {
                        let slot_val = read_own_slot(vm, props, desc.slot);
                        return crate::descriptor::invoke_setter(vm, receiver, slot_val, val);
                    }
                    if (desc.attrs & PROP_WRITABLE) == 0 {
                        return Err(vm.make_type_error("cannot assign to read-only property"));
                    }
                } else {
                    crate::func_meta::check_fn_write_guard(vm, ptr, CellKind::NativeFn, atom)?;
                    let fp = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const NativeFnCell)).proto };
                    if let Some(res) = crate::proxy_ops::walk_proto_set(vm, fp, receiver, atom, val)
                    {
                        return res;
                    }
                }
            } else {
                crate::func_meta::check_fn_write_guard(vm, ptr, CellKind::NativeFn, atom)?;
                let fp = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const NativeFnCell)).proto };
                if let Some(res) = crate::proxy_ops::walk_proto_set(vm, fp, receiver, atom, val) {
                    return res;
                }
            }
            if atom == vm.wk.proto_key {
                if val.is_null() {
                    return set_prototype_of(vm, ptr, HeapPtr32::NULL);
                } else if val.is_object() {
                    return set_prototype_of(vm, ptr, val.as_ptr().unwrap());
                } else {
                    return Ok(());
                }
            }
            put_own_prop_unchecked(vm, ptr, atom, val)
                .map_err(|_| vm.make_range_error("out of memory"))
        }
        Some(CellKind::Closure) => {
            if hdr.is_frozen_cell() {
                return Err(vm.make_type_error("cannot mutate frozen function"));
            }
            let props = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ClosureCell)).props };
            if !props.is_null() {
                let sh = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if let Some(desc) = vm.shapes.lookup(sh, atom) {
                    if (desc.attrs & PROP_ACCESSOR) != 0 {
                        let slot_val = read_own_slot(vm, props, desc.slot);
                        return crate::descriptor::invoke_setter(vm, receiver, slot_val, val);
                    }
                    if (desc.attrs & PROP_WRITABLE) == 0 {
                        return Err(vm.make_type_error("cannot assign to read-only property"));
                    }
                } else if atom != vm.wk.proto_key {
                    let saved = vm.push_root(receiver);
                    let r_val = vm.push_root(val);
                    let guard =
                        crate::func_meta::check_fn_write_guard(vm, ptr, CellKind::Closure, atom);
                    let recv_live = vm.root_at(saved);
                    let ptr_live = recv_live.as_ptr().unwrap();
                    let val_live = vm.root_at(r_val);
                    vm.pop_roots(saved);
                    guard?;
                    let fp =
                        unsafe { (*(vm.heap.ptr_to_raw(ptr_live) as *const ClosureCell)).proto };
                    if let Some(res) =
                        crate::proxy_ops::walk_proto_set(vm, fp, recv_live, atom, val_live)
                    {
                        return res;
                    }
                    return put_own_prop_unchecked(vm, ptr_live, atom, val_live)
                        .map_err(|_| vm.make_range_error("out of memory"));
                }
            } else if atom != vm.wk.proto_key {
                let saved = vm.push_root(receiver);
                let r_val = vm.push_root(val);
                let guard =
                    crate::func_meta::check_fn_write_guard(vm, ptr, CellKind::Closure, atom);
                let recv_live = vm.root_at(saved);
                let ptr_live = recv_live.as_ptr().unwrap();
                let val_live = vm.root_at(r_val);
                vm.pop_roots(saved);
                guard?;
                let fp = unsafe { (*(vm.heap.ptr_to_raw(ptr_live) as *const ClosureCell)).proto };
                if let Some(res) =
                    crate::proxy_ops::walk_proto_set(vm, fp, recv_live, atom, val_live)
                {
                    return res;
                }
                return put_own_prop_unchecked(vm, ptr_live, atom, val_live)
                    .map_err(|_| vm.make_range_error("out of memory"));
            }
            if atom == vm.wk.proto_key {
                if val.is_null() {
                    return set_prototype_of(vm, ptr, HeapPtr32::NULL);
                } else if val.is_object() {
                    return set_prototype_of(vm, ptr, val.as_ptr().unwrap());
                } else {
                    return Ok(());
                }
            }
            put_own_prop_unchecked(vm, ptr, atom, val)
                .map_err(|_| vm.make_range_error("out of memory"))
        }
        Some(CellKind::TypedArray) => {
            let key_str = vm.roots.atoms.get_str(atom).to_owned();
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(&key_str) {
                let saved = vm.push_root(receiver);
                let r_v = vm.push_root(val);
                let kind = crate::typed_array::typed_array_kind_from_u16(hdr.aux())
                    .unwrap_or(ibex_heap::TypedArrayKind::Uint8);
                let coerced = if crate::typed_array::is_bigint_typed_array(kind) {
                    crate::coerce::to_bigint(vm, vm.root_at(r_v))
                } else {
                    crate::coerce::to_number(vm, vm.root_at(r_v)).map(Value::from_f64)
                };
                let cv = match coerced {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                let ptr_live = vm.root_at(saved).as_ptr().unwrap();
                vm.pop_roots(saved);
                if let Some(idx) = crate::typed_array::valid_ta_integer_index(vm, ptr_live, n) {
                    crate::typed_array::typed_array_set_val(vm, ptr_live, idx, cv)?;
                }
                return Ok(());
            }
            crate::func_meta::put_exotic_aux_prop(vm, receiver, ptr, hdr, atom, val)
        }
        Some(
            CellKind::RegExp
            | CellKind::Map
            | CellKind::Set
            | CellKind::WeakMap
            | CellKind::WeakSet
            | CellKind::WeakRef
            | CellKind::Promise
            | CellKind::ArrayBuffer,
        ) => crate::func_meta::put_exotic_aux_prop(vm, receiver, ptr, hdr, atom, val),
        Some(CellKind::Proxy) => {
            let ok = crate::collections::proxy_set(vm, ptr, atom, val, receiver)?;
            if ok {
                Ok(())
            } else {
                Err(vm.make_type_error("'set' on proxy: trap returned falsish"))
            }
        }
        _ => {
            if hdr.is_frozen_cell() {
                return Err(vm.make_type_error("cannot mutate frozen object"));
            }
            Ok(())
        }
    }
}

pub fn has_prop_by_atom(vm: &Vm, receiver: Value, atom: u32) -> bool {
    if !receiver.is_object() {
        return false;
    }
    let mut cur = receiver.as_ptr().unwrap();
    while !cur.is_null() {
        let raw = vm.heap.ptr_to_raw(cur);
        let hdr = unsafe { *(raw as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Object) => {
                if vm.shapes.lookup(hdr.extra, atom).is_some()
                    || crate::func_meta::boxed_string_atom(vm, Value::from_object(cur), atom)
                        .is_some()
                {
                    return true;
                }
                if atom == vm.wk.proto_key && cur == vm.roots.intrinsics.object_proto {
                    return true;
                }
                cur = unsafe { (*(raw as *const ObjectCell)).proto };
            }
            Some(CellKind::Array) => {
                if atom == vm.wk.length {
                    return true;
                }
                if let Some(idx) =
                    crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))
                    && array_has(vm, cur, idx as usize)
                {
                    return true;
                }
                let arr = unsafe { &*(raw as *const ArrayCell) };
                if !arr.props.is_null() {
                    let ps = unsafe {
                        (*(vm.heap.ptr_to_raw(arr.props) as *const ObjectCell))
                            .header
                            .extra
                    };
                    if vm.shapes.lookup(ps, atom).is_some() {
                        return true;
                    }
                }
                cur = arr.proto;
            }
            Some(CellKind::Closure) => {
                if crate::func_meta::has_fn_own_prop(vm, cur, CellKind::Closure, atom) {
                    return true;
                }
                cur = unsafe { (*(raw as *const ClosureCell)).proto };
            }
            Some(CellKind::NativeFn) => {
                if crate::func_meta::has_fn_own_prop(vm, cur, CellKind::NativeFn, atom) {
                    return true;
                }
                cur = unsafe { (*(raw as *const NativeFnCell)).proto };
            }
            Some(kind) => match crate::func_meta::has_exotic_own_or_proto(vm, cur, kind, atom) {
                Ok(()) => return true,
                Err(next) => cur = next,
            },
            None => return false,
        }
    }
    false
}

pub use crate::es_extras::delete_prop_by_atom;

#[inline]
fn insert_pic(pic: &mut Pic4, entry: PicEntry) {
    for e in &mut pic.entries {
        if e.shape_id == entry.shape_id || e.shape_id == 0 {
            *e = entry;
            return;
        }
    }
    // 4-entry PIC full: leave first 4 shapes cached (megamorphic falls through cleanly).
}

// ============================================================================
// JS Coercions & Equality
// ============================================================================

#[inline(always)]
pub fn to_int32(n: f64) -> i32 {
    crate::simd::to_int32(n)
}

#[inline]
pub fn value_to_number(vm: &Vm, v: Value) -> f64 {
    if let Some(n) = v.as_f64() {
        return n;
    }
    if v.is_undefined() {
        return f64::NAN;
    }
    if v.is_null() {
        return 0.0;
    }
    if let Some(b) = v.as_bool() {
        return if b { 1.0 } else { 0.0 };
    }
    if v.is_string() {
        let s = unsafe { heap_string_to_rust(vm.heap.cage_base(), v.as_ptr().unwrap()) };
        return js_str_to_f64(&s);
    }
    f64::NAN
}

#[inline]
pub fn js_strict_eq(vm: &Vm, a: Value, b: Value) -> bool {
    if a.is_number() && b.is_number() {
        return a.as_f64_unchecked() == b.as_f64_unchecked();
    }
    if a.raw() == b.raw() {
        return true;
    }
    if a.is_string() && b.is_string() {
        return unsafe {
            heap_strings_equal(
                vm.heap.cage_base(),
                a.as_ptr().unwrap(),
                b.as_ptr().unwrap(),
            )
        };
    }
    if a.is_bigint() && b.is_bigint() {
        return crate::bigint::bigint_eq(vm, a.as_ptr().unwrap(), b.as_ptr().unwrap());
    }
    false
}

pub fn js_abstract_eq(vm: &Vm, a: Value, b: Value) -> bool {
    if (a.is_null() && b.is_undefined()) || (a.is_undefined() && b.is_null()) {
        return true;
    }
    if a.is_number() && b.is_number() {
        return a.as_f64_unchecked() == b.as_f64_unchecked();
    }
    if a.is_string() && b.is_string() {
        return unsafe {
            heap_strings_equal(
                vm.heap.cage_base(),
                a.as_ptr().unwrap(),
                b.as_ptr().unwrap(),
            )
        };
    }
    if a.is_bigint() && b.is_bigint() {
        return crate::bigint::bigint_eq(vm, a.as_ptr().unwrap(), b.as_ptr().unwrap());
    }
    if a.is_bigint() && b.is_number() {
        return crate::bigint::read_bigint(vm, a.as_ptr().unwrap()).cmp_f64(b.as_f64_unchecked())
            == Some(core::cmp::Ordering::Equal);
    }
    if a.is_number() && b.is_bigint() {
        return crate::bigint::read_bigint(vm, b.as_ptr().unwrap()).cmp_f64(a.as_f64_unchecked())
            == Some(core::cmp::Ordering::Equal);
    }
    if a.raw() == b.raw() {
        return true;
    }
    if a.is_bool() {
        let an = if a.as_bool().unwrap() { 1.0 } else { 0.0 };
        return js_abstract_eq(vm, Value::from_f64(an), b);
    }
    if b.is_bool() {
        let bn = if b.as_bool().unwrap() { 1.0 } else { 0.0 };
        return js_abstract_eq(vm, a, Value::from_f64(bn));
    }
    if a.is_number() && b.is_string() {
        return a.as_f64_unchecked() == value_to_number(vm, b);
    }
    if a.is_string() && b.is_number() {
        return value_to_number(vm, a) == b.as_f64_unchecked();
    }
    false
}

/// Convert any `Value` to an array index if it is a canonical `0..u32::MAX` integer or numeric string.
#[inline]
pub fn value_to_array_index(vm: &Vm, key: Value) -> Option<usize> {
    if let Some(n) = key.as_f64() {
        if n >= 0.0 && n < (u32::MAX as f64) {
            let u = n as u32;
            if (u as f64) == n {
                return Some(u as usize);
            }
        }
        return None;
    }
    if key.is_string() {
        let (raw, is_tb, _, _) =
            unsafe { crate::string::string_parts(vm.heap.cage_base(), key.as_ptr().unwrap()) };
        if !is_tb && !raw.is_empty() && raw.len() <= 10 && raw[0].is_ascii_digit() {
            if raw.len() > 1 && raw[0] == b'0' {
                return None;
            }
            if let Ok(s) = core::str::from_utf8(raw)
                && let Ok(u) = s.parse::<u32>()
                && u < u32::MAX
            {
                return Some(u as usize);
            }
        }
    }
    None
}
