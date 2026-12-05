//! ECMAScript property descriptors, accessor pair cells (`get`/`set`), object integrity
//! (`seal`/`freeze`/`preventExtensions`), and `OrdinaryOwnPropertyKeys` enumeration.

use crate::collections::{
    is_hidden_prop_key, is_internal_hidden_key, parse_symbol_prop_key, prop_key_to_atom,
    same_value, to_property_key_atom,
};
use crate::object::{
    alloc_array, alloc_object_with_proto, array_get, array_has, array_len, array_push, array_set,
    array_set_length, ensure_aux_props, get_prop_result, has_prop_by_atom, put_own_prop_unchecked,
    read_own_slot, value_to_array_index, write_own_slot,
};
use crate::shape::{
    PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_ENUMERABLE, PROP_WRITABLE, PropDesc, SHAPE_FLAG_FROZEN,
    SHAPE_FLAG_HAS_ACCESSOR, SHAPE_FLAG_NON_EXTENSIBLE, SHAPE_FLAG_SEALED,
};
use crate::string::{AtomTable, value_to_bool};
use crate::vm::Vm;
use ibex_heap::{
    ArrayCell, CellHeader, CellKind, ClosureCell, ElementsKind, FLAG_FROZEN, NativeFnCell,
    ObjectCell, OutOfMemory, SmallValueArrayCell, sv_array_size,
};
use ibex_value::{HeapPtr32, SmallValue, Value};

pub use crate::proxy::is_callable;

/// Allocate a GC-traced 2-slot `SmallValueArrayCell` holding `[getter, setter]`.
pub fn alloc_accessor_pair(
    vm: &mut Vm,
    getter: Value,
    setter: Value,
) -> Result<Value, OutOfMemory> {
    let saved = vm.push_root(getter);
    vm.push_root(setter);
    let pair = vm.alloc_gc(sv_array_size(2))?;
    unsafe {
        let raw = vm.heap.ptr_to_raw(pair);
        let cell = raw as *mut SmallValueArrayCell;
        (*cell).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, 2);
        (*cell).len = 2;
        (*cell).pad = 0;
        let elems = core::slice::from_raw_parts_mut(
            raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
            2,
        );
        elems[0] = SmallValue::UNDEFINED;
        elems[1] = SmallValue::UNDEFINED;
    }
    let pr = vm.push_root(Value::from_cell(pair));
    let g_sv = vm.pack_small_value(vm.root_at(saved))?;
    let pair_live = vm.root_at(pr).as_ptr().unwrap();
    unsafe {
        let raw = vm.heap.ptr_to_raw(pair_live);
        *(raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue) = g_sv;
    }
    vm.heap.write_barrier_sv(pair_live, g_sv);
    let s_sv = vm.pack_small_value(vm.root_at(saved + 1))?;
    let pair_live = vm.root_at(pr).as_ptr().unwrap();
    unsafe {
        let raw = vm.heap.ptr_to_raw(pair_live);
        *(raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue).add(1) = s_sv;
    }
    vm.heap.write_barrier_sv(pair_live, s_sv);
    let out = vm.root_at(pr);
    vm.pop_roots(saved);
    Ok(out)
}

#[inline]
pub fn read_accessor_pair(vm: &Vm, slot_val: Value) -> (Value, Value) {
    let Some(ptr) = slot_val.as_ptr() else {
        return (Value::UNDEFINED, Value::UNDEFINED);
    };
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::SmallValueArray) {
        return (Value::UNDEFINED, Value::UNDEFINED);
    }
    let (sv0, sv1) = unsafe {
        let elems = raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue;
        (*elems, *elems.add(1))
    };
    let g = if sv0 == SmallValue::EMPTY {
        Value::UNDEFINED
    } else {
        vm.unpack_small_value(sv0)
    };
    let s = if sv1 == SmallValue::EMPTY {
        Value::UNDEFINED
    } else {
        vm.unpack_small_value(sv1)
    };
    (g, s)
}

pub fn invoke_getter(vm: &mut Vm, receiver: Value, slot_val: Value) -> Result<Value, Value> {
    let (getter, _) = read_accessor_pair(vm, slot_val);
    if getter.is_undefined() {
        return Ok(Value::UNDEFINED);
    }
    vm.call_value(getter, receiver, &[])
}

pub fn invoke_setter(
    vm: &mut Vm,
    receiver: Value,
    slot_val: Value,
    val: Value,
) -> Result<(), Value> {
    let (_, setter) = read_accessor_pair(vm, slot_val);
    if setter.is_undefined() {
        return Err(vm.make_type_error("Cannot set property which has only a getter"));
    }
    vm.call_value(setter, receiver, &[val])?;
    Ok(())
}

pub fn read_own_prop_value(
    vm: &mut Vm,
    receiver: Value,
    obj_ptr: HeapPtr32,
    desc: PropDesc,
) -> Result<Value, Value> {
    let slot_val = read_own_slot(vm, obj_ptr, desc.slot);
    if (desc.attrs & PROP_ACCESSOR) != 0 {
        invoke_getter(vm, receiver, slot_val)
    } else {
        Ok(slot_val)
    }
}

// ============================================================================
// Object integrity: freeze, seal, preventExtensions, isFrozen, isSealed
// ============================================================================

pub fn freeze_object(vm: &mut Vm, ptr: HeapPtr32) {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    unsafe {
        (*(raw as *mut CellHeader)).meta |= FLAG_FROZEN;
    }
    match hdr.kind() {
        Some(CellKind::Object) => {
            let new_shape = vm.shapes.derive_with_attrs_cleared(
                hdr.extra,
                SHAPE_FLAG_FROZEN | SHAPE_FLAG_SEALED | SHAPE_FLAG_NON_EXTENSIBLE,
                PROP_WRITABLE | PROP_CONFIGURABLE,
            );
            unsafe {
                let obj = vm.heap.ptr_to_raw(ptr) as *mut ObjectCell;
                (*obj).header.extra = new_shape;
            }
            vm.shapes.bump_proto_epoch();
            vm.sync_epoch_and_caches();
        }
        Some(CellKind::NativeFn) => {
            let props = unsafe { (*(raw as *const NativeFnCell)).props };
            if !props.is_null() {
                freeze_object(vm, props);
            }
        }
        Some(CellKind::Closure) => {
            let props = unsafe { (*(raw as *const ClosureCell)).props };
            if !props.is_null() {
                freeze_object(vm, props);
            }
        }
        Some(CellKind::Array) => {
            let props = unsafe { (*(raw as *const ArrayCell)).props };
            if !props.is_null() {
                freeze_object(vm, props);
            }
        }
        _ => {}
    }
}

pub use crate::es_extras::{is_object_extensible, prevent_extensions, seal_object};

pub fn is_object_sealed(vm: &Vm, ptr: HeapPtr32) -> bool {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.is_frozen_cell() {
        return true;
    }
    if hdr.kind() != Some(CellKind::Object) {
        return false;
    }
    let sh = hdr.extra;
    if !vm.shapes.is_non_extensible(sh) {
        return false;
    }
    if vm.shapes.is_sealed(sh) {
        return true;
    }
    for (atom, desc) in vm.shapes.own_keys_in_order(sh) {
        if is_internal_hidden_key(vm.roots.atoms.get_str(atom)) {
            continue;
        }
        if (desc.attrs & PROP_CONFIGURABLE) != 0 {
            return false;
        }
    }
    true
}

pub fn is_object_frozen(vm: &Vm, ptr: HeapPtr32) -> bool {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.is_frozen_cell() {
        return true;
    }
    if hdr.kind() != Some(CellKind::Object) {
        return false;
    }
    let sh = hdr.extra;
    if !vm.shapes.is_non_extensible(sh) {
        return false;
    }
    if vm.shapes.is_frozen(sh) {
        return true;
    }
    for (atom, desc) in vm.shapes.own_keys_in_order(sh) {
        if is_internal_hidden_key(vm.roots.atoms.get_str(atom)) {
            continue;
        }
        if (desc.attrs & PROP_CONFIGURABLE) != 0 {
            return false;
        }
        if (desc.attrs & PROP_ACCESSOR) == 0 && (desc.attrs & PROP_WRITABLE) != 0 {
            return false;
        }
    }
    true
}

// ============================================================================
// Object.defineProperty & Object.getOwnPropertyDescriptor
// ============================================================================

struct ParsedDesc {
    has_value: bool,
    value: Value,
    has_writable: bool,
    writable: bool,
    has_enumerable: bool,
    enumerable: bool,
    has_configurable: bool,
    configurable: bool,
    has_get: bool,
    get: Value,
    has_set: bool,
    set: Value,
}

impl ParsedDesc {
    fn is_accessor(&self) -> bool {
        self.has_get || self.has_set
    }
    fn is_data(&self) -> bool {
        self.has_value || self.has_writable
    }
    fn is_generic(&self) -> bool {
        !self.is_accessor() && !self.is_data()
    }
}

fn parse_descriptor(vm: &mut Vm, desc_root: usize) -> Result<ParsedDesc, Value> {
    let a_enum = vm.roots.atoms.intern("enumerable");
    let a_cfg = vm.roots.atoms.intern("configurable");
    let a_val = vm.roots.atoms.intern("value");
    let a_writ = vm.roots.atoms.intern("writable");
    let a_get = vm.roots.atoms.intern("get");
    let a_set = vm.roots.atoms.intern("set");

    let has_enumerable = has_prop_by_atom(vm, vm.root_at(desc_root), a_enum);
    let enumerable = if has_enumerable {
        let v = get_prop_result(vm, vm.root_at(desc_root), a_enum, None)?;
        unsafe { value_to_bool(vm.heap.cage_base(), v) }
    } else {
        false
    };
    let has_configurable = has_prop_by_atom(vm, vm.root_at(desc_root), a_cfg);
    let configurable = if has_configurable {
        let v = get_prop_result(vm, vm.root_at(desc_root), a_cfg, None)?;
        unsafe { value_to_bool(vm.heap.cage_base(), v) }
    } else {
        false
    };
    let has_value = has_prop_by_atom(vm, vm.root_at(desc_root), a_val);
    let value = if has_value {
        get_prop_result(vm, vm.root_at(desc_root), a_val, None)?
    } else {
        Value::UNDEFINED
    };
    let val_r = vm.push_root(value);
    let has_writable = has_prop_by_atom(vm, vm.root_at(desc_root), a_writ);
    let writable = if has_writable {
        let v = get_prop_result(vm, vm.root_at(desc_root), a_writ, None)?;
        unsafe { value_to_bool(vm.heap.cage_base(), v) }
    } else {
        false
    };
    let has_get = has_prop_by_atom(vm, vm.root_at(desc_root), a_get);
    let get = if has_get {
        let g = get_prop_result(vm, vm.root_at(desc_root), a_get, None)?;
        if !g.is_undefined() && !is_callable(vm, g) {
            vm.pop_roots(val_r);
            return Err(vm.make_type_error("Getter must be a function"));
        }
        g
    } else {
        Value::UNDEFINED
    };
    let get_r = vm.push_root(get);
    let has_set = has_prop_by_atom(vm, vm.root_at(desc_root), a_set);
    let set = if has_set {
        let s = get_prop_result(vm, vm.root_at(desc_root), a_set, None)?;
        if !s.is_undefined() && !is_callable(vm, s) {
            vm.pop_roots(val_r);
            return Err(vm.make_type_error("Setter must be a function"));
        }
        s
    } else {
        Value::UNDEFINED
    };
    let pd = ParsedDesc {
        has_value,
        value: vm.root_at(val_r),
        has_writable,
        writable,
        has_enumerable,
        enumerable,
        has_configurable,
        configurable,
        has_get,
        get: vm.root_at(get_r),
        has_set,
        set,
    };
    vm.pop_roots(val_r);
    if pd.is_accessor() && pd.is_data() {
        return Err(vm.make_type_error(
            "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute",
        ));
    }
    Ok(pd)
}

/// Clear all `PIC_ADD_INLINE` entries across loaded functions (called when an accessor is
/// installed on a prototype so derived objects cannot bypass the inherited setter via PIC).
pub fn invalidate_add_ics(vm: &mut Vm) {
    for m in &mut vm.modules {
        for pic_slice in &mut m.ics_storage {
            for pic in pic_slice.iter_mut() {
                for e in &mut pic.entries {
                    if (e.kind_epoch & 0xff) == crate::abi::PIC_ADD_INLINE {
                        e.shape_id = 0;
                        e.kind_epoch = 0;
                    }
                }
            }
        }
    }
}

fn add_own_prop_with_attrs(
    vm: &mut Vm,
    obj_root: usize,
    atom: u32,
    attrs: u8,
    slot_val: Value,
) -> Result<(), Value> {
    let val_r = vm.push_root(slot_val);
    let obj_ptr = vm.root_at(obj_root).as_ptr().unwrap();
    let shape_id = unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *const ObjectCell))
            .header
            .extra
    };
    let is_proto = vm.shapes.is_proto(shape_id);
    if vm.shapes.is_dict(shape_id) {
        let slot = vm.shapes.get(shape_id).prop_count;
        {
            let sh = vm.shapes.get_mut(shape_id);
            sh.prop_count += 1;
            if (attrs & PROP_ACCESSOR) != 0 {
                sh.flags |= SHAPE_FLAG_HAS_ACCESSOR;
            }
            if let Some(ref mut map) = sh.prop_map {
                map.insert(atom, PropDesc { slot, attrs });
            }
        }
        write_own_slot(vm, obj_ptr, slot, vm.root_at(val_r))
            .map_err(|_| vm.make_range_error("Out of memory"))?;
    } else if let Some((new_shape, slot)) = vm.shapes.transition_add(shape_id, atom, attrs) {
        write_own_slot(vm, obj_ptr, slot, vm.root_at(val_r))
            .map_err(|_| vm.make_range_error("Out of memory"))?;
        let obj_live = vm.root_at(obj_root).as_ptr().unwrap();
        unsafe {
            (*(vm.heap.ptr_to_raw(obj_live) as *mut ObjectCell))
                .header
                .extra = new_shape;
        }
    } else {
        let keys = vm.shapes.own_keys_in_order(shape_id);
        let mut flags = vm.shapes.get(shape_id).flags;
        if (attrs & PROP_ACCESSOR) != 0 {
            flags |= SHAPE_FLAG_HAS_ACCESSOR;
        }
        let dict_id = vm.shapes.new_dict_shape(flags);
        let mut next_slot = 0u16;
        {
            let sh = vm.shapes.get_mut(dict_id);
            let map = sh.prop_map.as_mut().unwrap();
            for (k, d) in keys {
                if d.slot >= next_slot {
                    next_slot = d.slot + 1;
                }
                map.insert(k, d);
            }
            map.insert(
                atom,
                PropDesc {
                    slot: next_slot,
                    attrs,
                },
            );
            sh.prop_count = next_slot + 1;
        }
        write_own_slot(vm, obj_ptr, next_slot, vm.root_at(val_r))
            .map_err(|_| vm.make_range_error("Out of memory"))?;
        let obj_live = vm.root_at(obj_root).as_ptr().unwrap();
        unsafe {
            (*(vm.heap.ptr_to_raw(obj_live) as *mut ObjectCell))
                .header
                .extra = dict_id;
        }
    }
    vm.pop_roots(val_r);
    if is_proto {
        vm.shapes.bump_proto_epoch();
        vm.sync_epoch_and_caches();
        if (attrs & PROP_ACCESSOR) != 0 {
            invalidate_add_ics(vm);
        }
    }
    Ok(())
}

pub fn builtin_define_property(
    vm: &mut Vm,
    obj: Value,
    key: Value,
    desc: Value,
) -> Result<Value, Value> {
    if !obj.is_object() {
        return Err(vm.make_type_error("Object.defineProperty called on non-object"));
    }
    let saved = vm.push_root(obj);
    vm.push_root(key);
    let desc_r = vm.push_root(desc);
    let atom = match to_property_key_atom(vm, vm.root_at(saved + 1)) {
        Ok(a) => a,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if !vm.root_at(desc_r).is_object() {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Property description must be an object"));
    }
    let pd = match parse_descriptor(vm, desc_r) {
        Ok(p) => p,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let val_r = vm.push_root(pd.value);
    let get_r = vm.push_root(pd.get);
    let set_r = vm.push_root(pd.set);

    let obj_live = vm.root_at(saved);
    let ptr = obj_live.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() == Some(CellKind::Proxy) {
        let (kv, dv) = (vm.root_at(saved + 1), vm.root_at(desc_r));
        let ok = crate::proxy::proxy_define_own_property(vm, ptr, kv, dv)
            .inspect_err(|_| vm.pop_roots(saved))?;
        let out = vm.root_at(saved);
        vm.pop_roots(saved);
        return if ok {
            Ok(out)
        } else {
            Err(vm.make_type_error("'defineProperty' on proxy returned falsish"))
        };
    }
    if vm.sync_atom_aux_bytes().is_err() {
        vm.pop_roots(saved);
        return Err(vm.make_range_error("Out of memory"));
    }

    if let Some((string, idx)) = crate::func_meta::boxed_string_atom(vm, obj_live, atom) {
        let compatible = if pd.is_accessor()
            || pd.configurable
            || pd.writable
            || (pd.has_enumerable && !pd.enumerable)
        {
            false
        } else if pd.has_value {
            let unit = crate::string_ops::string_get_index(vm, string, idx)
                .map_err(|_| vm.make_range_error("Out of memory"))
                .inspect_err(|_| vm.pop_roots(saved))?;
            unit.is_some_and(|v| crate::collections::same_value(vm, v, vm.root_at(val_r)))
        } else {
            true
        };
        let out = vm.root_at(saved);
        vm.pop_roots(saved);
        return if compatible {
            Ok(out)
        } else {
            Err(vm.make_type_error("Cannot redefine read-only string index"))
        };
    }

    let mut arr_new_min_len: Option<u32> = None;
    if hdr.kind() == Some(CellKind::Array) {
        if hdr.is_frozen_cell() {
            vm.pop_roots(saved);
            return Err(vm.make_type_error("Cannot define property, object is not extensible"));
        }
        if atom == vm.wk.length {
            let new_len_opt = if pd.has_value {
                let n1 = crate::coerce::to_number(vm, vm.root_at(val_r)).inspect_err(|_| {
                    vm.pop_roots(saved);
                })?;
                let nl = crate::object::to_int32(n1) as u32;
                let n2 = crate::coerce::to_number(vm, vm.root_at(val_r)).inspect_err(|_| {
                    vm.pop_roots(saved);
                })?;
                if !n2.is_finite() || n2 < 0.0 || (nl as f64) != n2 {
                    vm.pop_roots(saved);
                    return Err(vm.make_range_error("Invalid array length"));
                }
                Some(nl)
            } else {
                None
            };
            if pd.is_accessor() || pd.configurable || pd.enumerable {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot redefine property: length"));
            }
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            let old_len = array_len(vm, arr_live) as u32;
            let len_nw = crate::es_extras::array_length_is_non_writable(vm, arr_live);
            if len_nw && pd.has_writable && pd.writable {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot redefine property: length"));
            }
            let new_len = if let Some(nl) = new_len_opt {
                if len_nw && nl != old_len {
                    vm.pop_roots(saved);
                    return Err(vm.make_type_error("Cannot redefine property: length"));
                }
                nl
            } else {
                old_len
            };
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            let shrink_res = crate::es_extras::array_shrink_checked(vm, arr_live, new_len);
            if pd.has_writable && !pd.writable {
                let arr_live = vm.root_at(saved).as_ptr().unwrap();
                if let Ok(p) = ensure_aux_props(vm, arr_live)
                    && !p.is_null()
                {
                    let len_atom = vm.wk.length;
                    let _ = crate::func_meta::put_own_prop_with_attrs(
                        vm,
                        p,
                        len_atom,
                        Value::from_f64(array_len(vm, arr_live) as f64),
                        0,
                    );
                }
            }
            if let Err(e) = shrink_res {
                vm.pop_roots(saved);
                return Err(e);
            }
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            return Ok(out);
        }
        let atom_str = vm.roots.atoms.get_str(atom).to_owned();
        if let Some(idx) = parse_array_index_str(&atom_str) {
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            let old_len = array_len(vm, arr_live) as u32;
            if idx >= old_len && crate::es_extras::array_length_is_non_writable(vm, arr_live) {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot define array index, length is not writable"));
            }
            let props = crate::object::aux_props_of(vm, arr_live);
            let in_props = !props.is_null() && {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                vm.shapes.lookup(ps, atom).is_some()
            };
            let non_ext = !props.is_null() && {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                vm.shapes.is_non_extensible(ps)
            };
            let has_dense = array_has(vm, arr_live, idx as usize);
            let is_default_data =
                !pd.is_accessor() && pd.writable && pd.enumerable && pd.configurable;
            if !in_props && !has_dense && !non_ext && is_default_data {
                let v = vm.root_at(val_r);
                array_set(vm, arr_live, idx as usize, v)
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
                let out = vm.root_at(saved);
                vm.pop_roots(saved);
                return Ok(out);
            }
            // Seed existing dense element into `arr.props` so full descriptor validation runs cleanly.
            if !in_props && has_dense {
                let existing = array_get(vm, arr_live, idx as usize);
                let r_ex = vm.push_root(existing);
                let p = ensure_aux_props(vm, arr_live)
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
                let ex_v = vm.root_at(r_ex);
                vm.pop_roots(r_ex);
                let _ = crate::func_meta::put_own_prop_with_attrs(
                    vm,
                    p,
                    atom,
                    ex_v,
                    crate::shape::PROP_DEFAULT,
                );
                let arr_live = vm.root_at(saved).as_ptr().unwrap();
                let _ = crate::object::array_delete(vm, arr_live, idx as usize);
            }
            if idx >= old_len {
                arr_new_min_len = Some(idx + 1);
            }
        }
    }

    let target_ptr = match hdr.kind() {
        Some(CellKind::Object) => vm.root_at(saved).as_ptr().unwrap(),
        Some(CellKind::Closure | CellKind::NativeFn) => {
            let live_ptr = vm.root_at(saved).as_ptr().unwrap();
            let live_hdr = unsafe { *(vm.heap.ptr_to_raw(live_ptr) as *const CellHeader) };
            let p = if !live_hdr.has_fn_meta_mat()
                && (atom == vm.wk.name || atom == vm.wk.length || atom == vm.wk.prototype)
            {
                crate::func_meta::materialize_fn_meta(vm, live_ptr)
                    .map_err(|_| vm.make_range_error("Out of memory"))?
            } else {
                ensure_aux_props(vm, live_ptr).map_err(|_| vm.make_range_error("Out of memory"))?
            };
            if p.is_null() || (live_hdr.is_frozen_cell() && p.is_null()) {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot define property, object is not extensible"));
            }
            p
        }
        Some(CellKind::TypedArray) => {
            let atom_str = vm.roots.atoms.get_str(atom).to_owned();
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(&atom_str) {
                let ta_ptr = vm.root_at(saved).as_ptr().unwrap();
                let Some(idx) = crate::typed_array::valid_ta_integer_index(vm, ta_ptr, n) else {
                    vm.pop_roots(saved);
                    return Err(vm.make_type_error("Cannot define property on TypedArray index"));
                };
                if pd.is_accessor()
                    || (pd.has_configurable && !pd.configurable)
                    || (pd.has_enumerable && !pd.enumerable)
                    || (pd.has_writable && !pd.writable)
                {
                    vm.pop_roots(saved);
                    return Err(vm.make_type_error("Cannot redefine TypedArray element descriptor"));
                }
                if pd.has_value {
                    let v = vm.root_at(val_r);
                    crate::typed_array::typed_array_set_val(vm, ta_ptr, idx, v)
                        .inspect_err(|_| vm.pop_roots(saved))?;
                }
                let out = vm.root_at(saved);
                vm.pop_roots(saved);
                return Ok(out);
            }
            let live_ptr = vm.root_at(saved).as_ptr().unwrap();
            let p =
                ensure_aux_props(vm, live_ptr).map_err(|_| vm.make_range_error("Out of memory"))?;
            if p.is_null() {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot define property, object is not extensible"));
            }
            p
        }
        Some(
            CellKind::Array
            | CellKind::RegExp
            | CellKind::Map
            | CellKind::Set
            | CellKind::WeakMap
            | CellKind::WeakSet
            | CellKind::WeakRef
            | CellKind::Promise
            | CellKind::ArrayBuffer,
        ) => {
            if hdr.kind() == Some(CellKind::RegExp) && vm.roots.atoms.get_str(atom) == "lastIndex" {
                let re_live = vm.root_at(saved).as_ptr().unwrap();
                let re_hdr = unsafe { *(vm.heap.ptr_to_raw(re_live) as *const CellHeader) };
                let nw = re_hdr.has_re_lastindex_nw();
                if pd.is_accessor()
                    || pd.configurable
                    || pd.enumerable
                    || (nw && pd.has_writable && pd.writable)
                {
                    vm.pop_roots(saved);
                    return Err(vm.make_type_error("Cannot redefine property: lastIndex"));
                }
                if pd.has_value {
                    let v = vm.root_at(val_r);
                    if nw {
                        let cur = crate::regexp_js::get_regexp_prop(vm, re_live, atom)
                            .unwrap_or(Value::UNDEFINED);
                        if !same_value(vm, v, cur) {
                            vm.pop_roots(saved);
                            return Err(vm.make_type_error("Cannot redefine property: lastIndex"));
                        }
                    } else {
                        crate::regexp_js::set_regexp_last_index(vm, re_live, v)
                            .map_err(|_| vm.make_range_error("Out of memory"))?;
                    }
                }
                if pd.has_writable && !pd.writable {
                    let re_live = vm.root_at(saved).as_ptr().unwrap();
                    unsafe {
                        (*(vm.heap.ptr_to_raw(re_live) as *mut CellHeader)).meta |=
                            ibex_heap::FLAG_RE_LASTINDEX_NW;
                    }
                }
                let out = vm.root_at(saved);
                vm.pop_roots(saved);
                return Ok(out);
            }
            let live_ptr = vm.root_at(saved).as_ptr().unwrap();
            let live_hdr = unsafe { *(vm.heap.ptr_to_raw(live_ptr) as *const CellHeader) };
            let p =
                ensure_aux_props(vm, live_ptr).map_err(|_| vm.make_range_error("Out of memory"))?;
            if p.is_null() || (live_hdr.is_frozen_cell() && p.is_null()) {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot define property, object is not extensible"));
            }
            p
        }
        _ => {
            if hdr.is_frozen_cell() {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot define property, object is not extensible"));
            }
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            return Ok(out);
        }
    };
    let target_r = vm.push_root(Value::from_object(target_ptr));
    let shape_id = unsafe {
        (*(vm.heap.ptr_to_raw(target_ptr) as *const ObjectCell))
            .header
            .extra
    };
    let cur_opt = vm.shapes.lookup(shape_id, atom);

    match cur_opt {
        None => {
            if vm.shapes.is_non_extensible(shape_id) {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot define property, object is not extensible"));
            }
            let mut attrs = 0u8;
            if pd.enumerable {
                attrs |= PROP_ENUMERABLE;
            }
            if pd.configurable {
                attrs |= PROP_CONFIGURABLE;
            }
            let slot_val = if pd.is_accessor() {
                attrs |= PROP_ACCESSOR;
                alloc_accessor_pair(vm, vm.root_at(get_r), vm.root_at(set_r))
                    .map_err(|_| vm.make_range_error("Out of memory"))?
            } else {
                if pd.writable {
                    attrs |= PROP_WRITABLE;
                }
                vm.root_at(val_r)
            };
            add_own_prop_with_attrs(vm, target_r, atom, attrs, slot_val)?;
        }
        Some(cur) => {
            let cur_cfg = (cur.attrs & PROP_CONFIGURABLE) != 0;
            let cur_enum = (cur.attrs & PROP_ENUMERABLE) != 0;
            let cur_acc = (cur.attrs & PROP_ACCESSOR) != 0;
            let cur_writ = (cur.attrs & PROP_WRITABLE) != 0;
            let cur_slot_val = read_own_slot(vm, target_ptr, cur.slot);
            let (cur_g, cur_s) = if cur_acc {
                read_accessor_pair(vm, cur_slot_val)
            } else {
                (Value::UNDEFINED, Value::UNDEFINED)
            };

            if !cur_cfg {
                if pd.has_configurable && pd.configurable {
                    vm.pop_roots(saved);
                    return Err(vm.make_type_error("Cannot redefine property"));
                }
                if pd.has_enumerable && pd.enumerable != cur_enum {
                    vm.pop_roots(saved);
                    return Err(vm.make_type_error("Cannot redefine property"));
                }
                if !pd.is_generic() {
                    let want_acc = pd.is_accessor();
                    if cur_acc != want_acc {
                        vm.pop_roots(saved);
                        return Err(vm.make_type_error("Cannot redefine property"));
                    }
                    if cur_acc {
                        if pd.has_get && !same_value(vm, vm.root_at(get_r), cur_g) {
                            vm.pop_roots(saved);
                            return Err(vm.make_type_error("Cannot redefine property"));
                        }
                        if pd.has_set && !same_value(vm, vm.root_at(set_r), cur_s) {
                            vm.pop_roots(saved);
                            return Err(vm.make_type_error("Cannot redefine property"));
                        }
                    } else if !cur_writ {
                        if pd.has_writable && pd.writable {
                            vm.pop_roots(saved);
                            return Err(vm.make_type_error("Cannot redefine property"));
                        }
                        if pd.has_value && !same_value(vm, vm.root_at(val_r), cur_slot_val) {
                            vm.pop_roots(saved);
                            return Err(vm.make_type_error("Cannot redefine property"));
                        }
                    }
                }
            }

            let new_enum = if pd.has_enumerable {
                pd.enumerable
            } else {
                cur_enum
            };
            let new_cfg = if pd.has_configurable {
                pd.configurable
            } else {
                cur_cfg
            };
            let new_is_acc = if pd.is_generic() {
                cur_acc
            } else {
                pd.is_accessor()
            };
            let mut new_attrs = 0u8;
            if new_enum {
                new_attrs |= PROP_ENUMERABLE;
            }
            if new_cfg {
                new_attrs |= PROP_CONFIGURABLE;
            }

            let new_slot_val = if new_is_acc {
                new_attrs |= PROP_ACCESSOR;
                let ng = if cur_acc {
                    if pd.has_get { vm.root_at(get_r) } else { cur_g }
                } else if pd.has_get {
                    vm.root_at(get_r)
                } else {
                    Value::UNDEFINED
                };
                let ns = if cur_acc {
                    if pd.has_set { vm.root_at(set_r) } else { cur_s }
                } else if pd.has_set {
                    vm.root_at(set_r)
                } else {
                    Value::UNDEFINED
                };
                alloc_accessor_pair(vm, ng, ns).map_err(|_| vm.make_range_error("Out of memory"))?
            } else {
                let nw = if cur_acc || pd.has_writable {
                    pd.writable
                } else {
                    cur_writ
                };
                if nw {
                    new_attrs |= PROP_WRITABLE;
                }
                if pd.has_value {
                    vm.root_at(val_r)
                } else if cur_acc {
                    Value::UNDEFINED
                } else {
                    cur_slot_val
                }
            };

            let tgt_live = vm.root_at(target_r).as_ptr().unwrap();
            write_own_slot(vm, tgt_live, cur.slot, new_slot_val)
                .map_err(|_| vm.make_range_error("Out of memory"))?;

            let tgt_live = vm.root_at(target_r).as_ptr().unwrap();
            let cur_sh = unsafe {
                (*(vm.heap.ptr_to_raw(tgt_live) as *const ObjectCell))
                    .header
                    .extra
            };
            let is_proto = vm.shapes.is_proto(cur_sh);
            if new_attrs != cur.attrs {
                let extra = if new_is_acc {
                    SHAPE_FLAG_HAS_ACCESSOR
                } else {
                    0
                };
                let new_sh = vm
                    .shapes
                    .derive_with_updated_attr(cur_sh, atom, new_attrs, extra);
                unsafe {
                    (*(vm.heap.ptr_to_raw(tgt_live) as *mut ObjectCell))
                        .header
                        .extra = new_sh;
                }
                if is_proto {
                    vm.shapes.bump_proto_epoch();
                    vm.sync_epoch_and_caches();
                }
                if new_is_acc && is_proto {
                    invalidate_add_ics(vm);
                }
            } else if is_proto && new_is_acc {
                vm.shapes.bump_proto_epoch();
                vm.sync_epoch_and_caches();
                invalidate_add_ics(vm);
            }
        }
    }

    if let Some(min_len) = arr_new_min_len {
        let arr_live = vm.root_at(saved).as_ptr().unwrap();
        if (array_len(vm, arr_live) as u32) < min_len {
            array_set_length(vm, arr_live, min_len);
        }
    }

    let out = vm.root_at(saved);
    vm.pop_roots(saved);
    Ok(out)
}

pub(crate) fn make_data_desc_obj(
    vm: &mut Vm,
    val: Value,
    w: bool,
    e: bool,
    c: bool,
) -> Result<Value, Value> {
    let saved = vm.push_root(val);
    let op = vm.roots.intrinsics.object_proto;
    let d = alloc_object_with_proto(vm, op, 4).map_err(|_| vm.make_range_error("Out of memory"))?;
    let dr = vm.push_root(Value::from_object(d));
    let a_val = vm.roots.atoms.intern("value");
    let a_w = vm.roots.atoms.intern("writable");
    let a_e = vm.roots.atoms.intern("enumerable");
    let a_c = vm.roots.atoms.intern("configurable");
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_val,
        vm.root_at(saved),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_w,
        Value::from_bool(w),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_e,
        Value::from_bool(e),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_c,
        Value::from_bool(c),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    let out = vm.root_at(dr);
    vm.pop_roots(saved);
    Ok(out)
}

fn make_accessor_desc_obj(
    vm: &mut Vm,
    getter: Value,
    setter: Value,
    e: bool,
    c: bool,
) -> Result<Value, Value> {
    let saved = vm.push_root(getter);
    vm.push_root(setter);
    let op = vm.roots.intrinsics.object_proto;
    let d = alloc_object_with_proto(vm, op, 4).map_err(|_| vm.make_range_error("Out of memory"))?;
    let dr = vm.push_root(Value::from_object(d));
    let a_get = vm.roots.atoms.intern("get");
    let a_set = vm.roots.atoms.intern("set");
    let a_e = vm.roots.atoms.intern("enumerable");
    let a_c = vm.roots.atoms.intern("configurable");
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_get,
        vm.root_at(saved),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_set,
        vm.root_at(saved + 1),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_e,
        Value::from_bool(e),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(
        vm,
        vm.root_at(dr).as_ptr().unwrap(),
        a_c,
        Value::from_bool(c),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    let out = vm.root_at(dr);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn builtin_get_own_property_descriptor(
    vm: &mut Vm,
    obj: Value,
    key: Value,
) -> Result<Value, Value> {
    if obj.is_null() || obj.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let (obj, key) = if key.is_object() {
        let mut scope = vm.root_scope();
        let h_obj = scope.root(obj);
        let prim = crate::coerce::to_primitive(scope.vm(), key, crate::coerce::PrimHint::String)?;
        (scope.get(h_obj), prim)
    } else {
        (obj, key)
    };
    if obj.is_string() {
        if let Some(idx) = value_to_array_index(vm, key) {
            if let Ok(Some(ch)) =
                crate::string_ops::string_get_index(vm, obj.as_ptr().unwrap(), idx)
            {
                return make_data_desc_obj(vm, ch, false, true, false);
            }
            return Ok(Value::UNDEFINED);
        }
        let atom = prop_key_to_atom(vm, key);
        if atom == vm.wk.length {
            let s = unsafe {
                crate::string::heap_string_to_rust(vm.heap.cage_base(), obj.as_ptr().unwrap())
            };
            return make_data_desc_obj(
                vm,
                Value::from_f64(s.encode_utf16().count() as f64),
                false,
                false,
                false,
            );
        }
        return Ok(Value::UNDEFINED);
    }
    if !obj.is_object() {
        return Ok(Value::UNDEFINED);
    }
    let ptr = obj.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() == Some(CellKind::Proxy) {
        return crate::proxy::proxy_get_own_property_descriptor(vm, ptr, key);
    }
    let atom = prop_key_to_atom(vm, key);
    if let Some((string, idx)) = crate::func_meta::boxed_string_atom(vm, obj, atom) {
        let ch = crate::string_ops::string_get_index(vm, string, idx)
            .map_err(|_| vm.make_range_error("Out of memory"))?
            .unwrap_or(Value::UNDEFINED);
        return make_data_desc_obj(vm, ch, false, true, false);
    }
    let props_ptr = match hdr.kind() {
        Some(CellKind::Object) => ptr,
        Some(CellKind::Array) => {
            let atom = prop_key_to_atom(vm, key);
            if atom == vm.wk.length {
                let w = !crate::es_extras::array_length_is_non_writable(vm, ptr);
                return make_data_desc_obj(
                    vm,
                    Value::from_f64(array_len(vm, ptr) as f64),
                    w,
                    false,
                    false,
                );
            }
            let p = crate::object::aux_props_of(vm, ptr);
            if !p.is_null() {
                let ps = unsafe { (*(vm.heap.ptr_to_raw(p) as *const ObjectCell)).header.extra };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return descriptor_from_obj(vm, p, atom);
                }
            }
            if let Some(idx) = value_to_array_index(vm, key) {
                if array_has(vm, ptr, idx) {
                    let v = array_get(vm, ptr, idx);
                    return make_data_desc_obj(vm, v, true, true, true);
                }
                return Ok(Value::UNDEFINED);
            }
            return Ok(Value::UNDEFINED);
        }
        Some(CellKind::RegExp) => {
            let atom = prop_key_to_atom(vm, key);
            if vm.roots.atoms.get_str(atom) == "lastIndex" {
                let v =
                    crate::regexp_js::get_regexp_prop(vm, ptr, atom).unwrap_or(Value::UNDEFINED);
                return make_data_desc_obj(vm, v, !hdr.has_re_lastindex_nw(), false, false);
            }
            let p = crate::object::aux_props_of(vm, ptr);
            if p.is_null() {
                return Ok(Value::UNDEFINED);
            }
            p
        }
        Some(CellKind::TypedArray) => {
            let atom = prop_key_to_atom(vm, key);
            let s = vm.roots.atoms.get_str(atom).to_owned();
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(&s) {
                let Some(idx) = crate::typed_array::valid_ta_integer_index(vm, ptr, n) else {
                    return Ok(Value::UNDEFINED);
                };
                let v = crate::typed_array::typed_array_get_val(vm, ptr, idx)?;
                return make_data_desc_obj(vm, v, true, true, true);
            }
            let p = crate::object::aux_props_of(vm, ptr);
            if p.is_null() {
                return Ok(Value::UNDEFINED);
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
                return Ok(Value::UNDEFINED);
            }
            p
        }
        Some(kind @ (CellKind::Closure | CellKind::NativeFn)) => {
            let atom = prop_key_to_atom(vm, key);
            let p = crate::object::aux_props_of(vm, ptr);
            if !p.is_null() {
                let ps = unsafe { (*(vm.heap.ptr_to_raw(p) as *const ObjectCell)).header.extra };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return descriptor_from_obj(vm, p, atom);
                }
            }
            if let Some(d) = crate::func_meta::get_fn_own_descriptor(vm, ptr, kind, atom)? {
                return Ok(d);
            }
            return Ok(Value::UNDEFINED);
        }
        _ => return Ok(Value::UNDEFINED),
    };
    descriptor_from_obj(vm, props_ptr, atom)
}

fn descriptor_from_obj(vm: &mut Vm, props_ptr: HeapPtr32, atom: u32) -> Result<Value, Value> {
    let shape_id = unsafe {
        (*(vm.heap.ptr_to_raw(props_ptr) as *const ObjectCell))
            .header
            .extra
    };
    let Some(desc) = vm.shapes.lookup(shape_id, atom) else {
        return Ok(Value::UNDEFINED);
    };
    let slot_val = read_own_slot(vm, props_ptr, desc.slot);
    let e = (desc.attrs & PROP_ENUMERABLE) != 0;
    let c = (desc.attrs & PROP_CONFIGURABLE) != 0;
    if (desc.attrs & PROP_ACCESSOR) != 0 {
        let (g, s) = read_accessor_pair(vm, slot_val);
        make_accessor_desc_obj(vm, g, s, e, c)
    } else {
        let w = (desc.attrs & PROP_WRITABLE) != 0;
        make_data_desc_obj(vm, slot_val, w, e, c)
    }
}

// ============================================================================
// OrdinaryOwnPropertyKeys ordering & shared own-key / hasOwn helpers
// ============================================================================

include!("descriptor_ops.rs");
