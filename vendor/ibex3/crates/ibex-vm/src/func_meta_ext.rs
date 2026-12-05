/// Extract the unboxed primitive from a `new Boolean`/`Number`/`String` wrapper object.
pub fn unbox_primitive(vm: &Vm, val: Value) -> Option<Value> {
    if !val.is_object() {
        return None;
    }
    let ptr = val.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return None;
    }
    let k_atom = vm.roots.atoms.lookup(PRIM_BOX_KEY)?;
    let desc = vm.shapes.lookup(hdr.extra, k_atom)?;
    Some(crate::object::read_own_slot(vm, ptr, desc.slot))
}

/// The native UTF-16 indices of a boxed string, excluding its ordinary properties.
pub(crate) fn boxed_string_indices(
    vm: &Vm,
    obj: Value,
) -> Option<(HeapPtr32, std::ops::Range<u64>)> {
    let primitive = unbox_primitive(vm, obj)?;
    let string = primitive.as_ptr().filter(|_| primitive.is_string())?;
    let (_, _, len, _) = unsafe { crate::string::string_parts(vm.heap.cage_base(), string) };
    Some((string, 0..u64::from(len)))
}

fn boxed_string_position(vm: &Vm, obj: Value, index: u64) -> Option<(HeapPtr32, bool)> {
    let (string, indices) = boxed_string_indices(vm, obj)?;
    Some((string, indices.contains(&index)))
}

pub(crate) fn boxed_string_index(vm: &Vm, obj: Value, index: u64) -> Option<HeapPtr32> {
    let (string, in_bounds) = boxed_string_position(vm, obj, index)?;
    in_bounds.then_some(string)
}

pub(crate) fn boxed_string_key(
    vm: &Vm,
    obj: Value,
    atom: u32,
) -> Option<(Option<HeapPtr32>, usize)> {
    let index = crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))?;
    let (string, in_bounds) = boxed_string_position(vm, obj, u64::from(index))?;
    Some((in_bounds.then_some(string), index as usize))
}

pub(crate) fn boxed_string_atom(vm: &Vm, obj: Value, atom: u32) -> Option<(HeapPtr32, usize)> {
    let (string, index) = boxed_string_key(vm, obj, atom)?;
    Some((string?, index))
}

/// Read the auxiliary `props` `ObjectCell` pointer from a non-Object cell, if any.
#[inline]
pub fn aux_props_of(vm: &Vm, ptr: HeapPtr32) -> HeapPtr32 {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    match hdr.kind() {
        Some(CellKind::NativeFn) => unsafe { (*(raw as *const NativeFnCell)).props },
        Some(CellKind::Closure) => unsafe { (*(raw as *const ClosureCell)).props },
        Some(CellKind::Array) => unsafe { (*(raw as *const ibex_heap::ArrayCell)).props },
        Some(CellKind::RegExp) => unsafe { (*(raw as *const ibex_heap::RegExpCell)).props },
        Some(CellKind::Map | CellKind::Set | CellKind::WeakMap | CellKind::WeakSet) => unsafe {
            (*(raw as *const ibex_heap::CollectionCell)).props
        },
        Some(CellKind::WeakRef) => unsafe { (*(raw as *const ibex_heap::WeakRefCell)).props },
        Some(CellKind::TypedArray | CellKind::Promise | CellKind::ArrayBuffer) => {
            if !hdr.has_exotic_props() || vm.roots.exotic_props.is_null() {
                HeapPtr32::NULL
            } else {
                crate::collections::map_get(vm, vm.roots.exotic_props, Value::from_object(ptr))
                    .and_then(|v| v.as_ptr().filter(|_| v.is_object()))
                    .unwrap_or(HeapPtr32::NULL)
            }
        }
        _ => HeapPtr32::NULL,
    }
}

/// Ensure a non-Object cell with an auxiliary `props` slot has an `ObjectCell` allocated.
pub fn ensure_aux_props(vm: &mut Vm, fn_ptr: HeapPtr32) -> Result<HeapPtr32, OutOfMemory> {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(fn_ptr) as *const CellHeader) };
    let supported = matches!(
        hdr.kind(),
        Some(
            CellKind::NativeFn
                | CellKind::Closure
                | CellKind::Array
                | CellKind::RegExp
                | CellKind::Map
                | CellKind::Set
                | CellKind::WeakMap
                | CellKind::WeakSet
                | CellKind::WeakRef
                | CellKind::TypedArray
                | CellKind::Promise
                | CellKind::ArrayBuffer
        )
    );
    if !supported {
        return Ok(HeapPtr32::NULL);
    }
    let existing = aux_props_of(vm, fn_ptr);
    if !existing.is_null() {
        return Ok(existing);
    }
    if hdr.is_frozen_cell() {
        return Ok(HeapPtr32::NULL);
    }
    let mut scope = vm.root_scope();
    let h_fn = scope.root(Value::from_object(fn_ptr));
    if matches!(
        hdr.kind(),
        Some(CellKind::TypedArray | CellKind::Promise | CellKind::ArrayBuffer)
    ) {
        if scope.vm_ref().roots.exotic_props.is_null() {
            let wp = scope.vm_ref().roots.intrinsics.weakmap_proto;
            let wm = crate::collections::alloc_collection(scope.vm(), CellKind::WeakMap, wp)?;
            scope.vm().roots.exotic_props = wm;
        }
        let props = alloc_object_with_proto(scope.vm(), HeapPtr32::NULL, 4)?;
        let h_p = scope.root(Value::from_object(props));
        let wm = scope.vm_ref().roots.exotic_props;
        let k = scope.get(h_fn);
        let pv = scope.get(h_p);
        crate::collections::map_set(scope.vm(), wm, k, pv, true)?;
        let fn_live = scope.get_ptr(h_fn);
        let p_live = scope.get_ptr(h_p);
        unsafe {
            (*(scope.vm().heap.ptr_to_raw(fn_live) as *mut CellHeader)).meta |=
                ibex_heap::FLAG_EXOTIC_PROPS;
        }
        return Ok(p_live);
    }
    let props = alloc_object_with_proto(scope.vm(), HeapPtr32::NULL, 4)?;
    let fn_live = scope.get_ptr(h_fn);
    let vm = scope.vm();
    unsafe {
        let raw = vm.heap.ptr_to_raw(fn_live);
        match hdr.kind() {
            Some(CellKind::NativeFn) => (*(raw as *mut NativeFnCell)).props = props,
            Some(CellKind::Closure) => (*(raw as *mut ClosureCell)).props = props,
            Some(CellKind::Array) => (*(raw as *mut ibex_heap::ArrayCell)).props = props,
            Some(CellKind::RegExp) => (*(raw as *mut ibex_heap::RegExpCell)).props = props,
            Some(CellKind::Map | CellKind::Set | CellKind::WeakMap | CellKind::WeakSet) => {
                (*(raw as *mut ibex_heap::CollectionCell)).props = props
            }
            Some(CellKind::WeakRef) => (*(raw as *mut ibex_heap::WeakRefCell)).props = props,
            _ => {}
        }
    }
    vm.heap.write_barrier_ptr(fn_live, props);
    Ok(props)
}

/// Lookup an own property on an auxiliary `props` `ObjectCell` (for `RegExp`, `Map`, `Set`, `WeakRef`).
pub fn get_aux_prop(
    vm: &mut Vm,
    receiver: Value,
    props: HeapPtr32,
    atom: u32,
) -> Option<Result<Value, Value>> {
    if props.is_null() {
        return None;
    }
    let sh = unsafe {
        (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
            .header
            .extra
    };
    let desc = vm.shapes.lookup(sh, atom)?;
    let slot_val = crate::object::read_own_slot(vm, props, desc.slot);
    if (desc.attrs & PROP_ACCESSOR) != 0 {
        Some(crate::descriptor::invoke_getter(vm, receiver, slot_val))
    } else {
        Some(Ok(slot_val))
    }
}

/// Write an own property on `RegExp`, `Map`, `Set`, `WeakMap`, `WeakSet`, or `WeakRef`.
pub fn put_exotic_aux_prop(
    vm: &mut Vm,
    receiver: Value,
    ptr: HeapPtr32,
    hdr: CellHeader,
    atom: u32,
    val: Value,
) -> Result<(), Value> {
    if hdr.is_frozen_cell() {
        return Err(vm.make_type_error("cannot mutate frozen object"));
    }
    if hdr.kind() == Some(CellKind::RegExp) && vm.roots.atoms.get_str(atom) == "lastIndex" {
        return crate::regexp_js::set_regexp_last_index_checked(vm, ptr, val);
    }
    let props = crate::object::aux_props_of(vm, ptr);
    if !props.is_null() {
        let sh = unsafe {
            (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                .header
                .extra
        };
        if let Some(desc) = vm.shapes.lookup(sh, atom) {
            if (desc.attrs & PROP_ACCESSOR) != 0 {
                let slot_val = crate::object::read_own_slot(vm, props, desc.slot);
                return crate::descriptor::invoke_setter(vm, receiver, slot_val, val);
            }
            if (desc.attrs & PROP_WRITABLE) == 0 {
                return Err(vm.make_type_error("cannot assign to read-only property"));
            }
        } else if vm.shapes.is_non_extensible(sh) {
            return Err(vm.make_type_error("Cannot add property, object is not extensible"));
        }
    }
    if atom == vm.wk.proto_key {
        if val.is_null() {
            return crate::object::set_prototype_of(vm, ptr, HeapPtr32::NULL);
        } else if val.is_object() {
            return crate::object::set_prototype_of(vm, ptr, val.as_ptr().unwrap());
        } else {
            return Ok(());
        }
    }
    // Check prototype chain for inherited accessors / read-only data properties before creating own prop.
    let mut walk = crate::object::prototype_of(vm, Value::from_object(ptr));
    let mut depth = 0u32;
    while !walk.is_null() && depth < 64 {
        depth += 1;
        let wh = unsafe { *(vm.heap.ptr_to_raw(walk) as *const CellHeader) };
        if wh.kind() == Some(CellKind::Object) {
            if let Some(desc) = vm.shapes.lookup(wh.extra, atom) {
                if (desc.attrs & PROP_ACCESSOR) != 0 {
                    let slot_val = crate::object::read_own_slot(vm, walk, desc.slot);
                    return crate::descriptor::invoke_setter(vm, receiver, slot_val, val);
                }
                if (desc.attrs & PROP_WRITABLE) == 0 {
                    return Err(vm.make_type_error("cannot assign to read-only property"));
                }
                break;
            }
        } else if wh.kind() == Some(CellKind::Proxy) {
            let ok = crate::collections::proxy_set(vm, walk, atom, val, receiver)?;
            return if ok {
                Ok(())
            } else {
                Err(vm.make_type_error("'set' on proxy: trap returned falsish"))
            };
        }
        walk = crate::object::prototype_of(vm, Value::from_object(walk));
    }
    crate::object::put_own_prop_unchecked(vm, ptr, atom, val)
        .map_err(|_| vm.make_range_error("out of memory"))
}

/// Checked `Object.hasOwn(O, P)` (`obj_first = true`) / `Object.prototype.hasOwnProperty(P)` (`obj_first = false`).
pub fn has_own_property_checked(
    vm: &mut Vm,
    target: Value,
    key: Value,
    obj_first: bool,
) -> Result<bool, Value> {
    if obj_first && (target.is_null() || target.is_undefined()) {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let (target, key) = if key.is_object() {
        let mut scope = vm.root_scope();
        let h_t = scope.root(target);
        let prim = crate::coerce::to_primitive(scope.vm(), key, crate::coerce::PrimHint::String)?;
        (scope.get(h_t), prim)
    } else {
        (target, key)
    };
    if !obj_first && (target.is_null() || target.is_undefined()) {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    if target.is_object() && crate::proxy::is_proxy(vm, target) {
        let d = crate::proxy::proxy_get_own_property_descriptor(vm, target.as_ptr().unwrap(), key)?;
        return Ok(!d.is_undefined());
    }
    Ok(has_own_property(vm, target, key))
}

/// Shared `Object.hasOwn` / `Object.prototype.hasOwnProperty` check.
pub fn has_own_property(vm: &mut Vm, target: Value, key: Value) -> bool {
    if target.is_string() {
        if let Some(idx) = crate::object::value_to_array_index(vm, key) {
            let s = unsafe {
                crate::string::heap_string_to_rust(vm.heap.cage_base(), target.as_ptr().unwrap())
            };
            return idx < s.encode_utf16().count();
        }
        return crate::collections::prop_key_to_atom(vm, key) == vm.wk.length;
    }
    if !target.is_object() {
        return false;
    }
    let ptr = target.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    match hdr.kind() {
        Some(CellKind::Object) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            vm.shapes.lookup(hdr.extra, atom).is_some()
                || boxed_string_atom(vm, target, atom).is_some()
        }
        Some(CellKind::Array) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            if atom == vm.wk.length {
                return true;
            }
            let props = aux_props_of(vm, ptr);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return true;
                }
            }
            if let Some(idx) = crate::object::value_to_array_index(vm, key) {
                return crate::object::array_has(vm, ptr, idx);
            }
            false
        }
        Some(CellKind::TypedArray) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            let s = vm.roots.atoms.get_str(atom);
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(s) {
                return crate::typed_array::valid_ta_integer_index(vm, ptr, n).is_some();
            }
            let props = aux_props_of(vm, ptr);
            !props.is_null() && {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                vm.shapes.lookup(ps, atom).is_some()
            }
        }
        Some(kind @ (CellKind::Closure | CellKind::NativeFn)) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            has_fn_own_prop(vm, ptr, kind, atom)
        }
        Some(CellKind::RegExp) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            if vm.roots.atoms.get_str(atom) == "lastIndex" {
                return true;
            }
            let props = aux_props_of(vm, ptr);
            !props.is_null() && {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                vm.shapes.lookup(ps, atom).is_some()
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
            let atom = crate::collections::prop_key_to_atom(vm, key);
            let props = aux_props_of(vm, ptr);
            !props.is_null() && {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                vm.shapes.lookup(ps, atom).is_some()
            }
        }
        _ => false,
    }
}

pub use crate::proxy_ops::property_is_enumerable;
