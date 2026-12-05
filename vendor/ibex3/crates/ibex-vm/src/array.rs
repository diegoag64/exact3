//! `ElementsKind` arrays (`PackedDouble`, `PackedValues`, `HoleyValues`), hole-safe length
//! transitions, element deletion, and `Array.prototype.copyWithin`.
//!
//! Invariant: whenever an array has `ElementsKind::PackedDouble`, `da.len == arr.header.extra`
//! and every index `0..len` is present. Growing length or deleting elements transitions to
//! `ElementsKind::HoleyValues` where holes are represented by `SmallValue::EMPTY` (distinct
//! from explicitly stored `SmallValue::UNDEFINED`).

use crate::vm::Vm;
use ibex_heap::{
    ArrayCell, CellHeader, CellKind, DoubleArrayCell, ElementsKind, OutOfMemory,
    SmallValueArrayCell, double_array_size, sv_array_size,
};
use ibex_value::{HeapPtr32, SmallValue, Value};

pub fn alloc_array(
    vm: &mut Vm,
    initial_cap: usize,
    kind: ElementsKind,
) -> Result<HeapPtr32, OutOfMemory> {
    let cap = initial_cap.max(4) as u32;
    let storage = match kind {
        ElementsKind::PackedDouble => {
            let p = vm.alloc_gc(double_array_size(cap))?;
            unsafe {
                let raw = vm.heap.ptr_to_raw(p);
                let c = raw as *mut DoubleArrayCell;
                (*c).header = CellHeader::new(CellKind::DoubleArray, 0, 0, cap);
                (*c).len = 0;
                (*c).pad = 0;
            }
            p
        }
        _ => {
            let p = vm.alloc_gc(sv_array_size(cap))?;
            unsafe {
                let raw = vm.heap.ptr_to_raw(p);
                let c = raw as *mut SmallValueArrayCell;
                (*c).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, cap);
                (*c).len = 0;
                (*c).pad = 0;
                let elems = core::slice::from_raw_parts_mut(
                    raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
                    cap as usize,
                );
                elems.fill(SmallValue::EMPTY);
            }
            p
        }
    };
    let saved = vm.push_root(Value::from_cell(storage));
    let arr = vm.alloc_gc(core::mem::size_of::<ArrayCell>())?;
    let storage_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    let aproto = vm.roots.intrinsics.array_proto;
    unsafe {
        let cell = vm.heap.ptr_to_raw(arr) as *mut ArrayCell;
        (*cell).header = CellHeader::new(CellKind::Array, 0, kind as u16, 0);
        (*cell).proto = aproto;
        (*cell).storage = storage_live;
        (*cell).props = HeapPtr32::NULL;
        (*cell).shape_id = vm.shapes.root_shape_id();
    }
    Ok(arr)
}

#[inline]
pub fn array_len(vm: &Vm, arr_ptr: HeapPtr32) -> usize {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(arr_ptr) as *const CellHeader) };
    hdr.extra as usize
}

#[inline]
pub fn array_has(vm: &Vm, arr_ptr: HeapPtr32, idx: usize) -> bool {
    let raw = vm.heap.ptr_to_raw(arr_ptr);
    let arr = unsafe { &*(raw as *const ArrayCell) };
    let len = arr.header.extra as usize;
    if idx >= len || arr.storage.is_null() {
        return false;
    }
    let st_raw = vm.heap.ptr_to_raw(arr.storage);
    if arr.header.aux() == (ElementsKind::PackedDouble as u16) {
        let da = unsafe { &*(st_raw as *const DoubleArrayCell) };
        idx < da.len as usize
    } else {
        let sva = unsafe { &*(st_raw as *const SmallValueArrayCell) };
        if idx >= sva.len as usize {
            return false;
        }
        let sv = unsafe {
            *(st_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue).add(idx)
        };
        sv != SmallValue::EMPTY
    }
}

/// Delete an array element at `idx`, creating a hole (`SmallValue::EMPTY`) without shrinking `length`.
pub fn array_delete(vm: &mut Vm, arr_ptr: HeapPtr32, idx: usize) -> Result<bool, OutOfMemory> {
    let (kind, len) = unsafe {
        let arr = &*(vm.heap.ptr_to_raw(arr_ptr) as *const ArrayCell);
        (arr.header.aux(), arr.header.extra as usize)
    };
    if idx >= len {
        return Ok(true);
    }
    let saved = vm.push_root(Value::from_object(arr_ptr));
    if kind == (ElementsKind::PackedDouble as u16) {
        array_transition_double_to_values(vm, arr_ptr, ElementsKind::HoleyValues, len)?;
    }
    let arr_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    unsafe {
        let arr = &mut *(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell);
        arr.header = CellHeader::new(
            CellKind::Array,
            0,
            ElementsKind::HoleyValues as u16,
            arr.header.extra,
        );
        if !arr.storage.is_null() {
            let st_raw = vm.heap.ptr_to_raw(arr.storage);
            let sva = &*(st_raw as *const SmallValueArrayCell);
            if idx < sva.len as usize {
                *(st_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue)
                    .add(idx) = SmallValue::EMPTY;
            }
        }
    }
    Ok(true)
}

#[inline]
pub fn array_get(vm: &Vm, arr_ptr: HeapPtr32, idx: usize) -> Value {
    let raw = vm.heap.ptr_to_raw(arr_ptr);
    let arr = unsafe { &*(raw as *const ArrayCell) };
    let len = arr.header.extra as usize;
    if idx >= len || arr.storage.is_null() {
        return Value::UNDEFINED;
    }
    let st_raw = vm.heap.ptr_to_raw(arr.storage);
    match arr.header.aux() {
        0 => {
            let da = unsafe { &*(st_raw as *const DoubleArrayCell) };
            if idx >= da.len as usize {
                return Value::UNDEFINED;
            }
            let d = unsafe {
                *(st_raw.add(core::mem::size_of::<DoubleArrayCell>()) as *const f64).add(idx)
            };
            Value::from_f64(d)
        }
        _ => {
            let sva = unsafe { &*(st_raw as *const SmallValueArrayCell) };
            if idx >= sva.len as usize {
                return Value::UNDEFINED;
            }
            let sv = unsafe {
                *(st_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue)
                    .add(idx)
            };
            if sv == SmallValue::EMPTY {
                Value::UNDEFINED
            } else {
                vm.unpack_small_value(sv)
            }
        }
    }
}

fn array_transition_double_to_values(
    vm: &mut Vm,
    arr_ptr: HeapPtr32,
    new_kind: ElementsKind,
    min_cap: usize,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(arr_ptr));
    let (old_len, old_cap) = unsafe {
        let arr = &*(vm.heap.ptr_to_raw(arr_ptr) as *const ArrayCell);
        let da = &*(vm.heap.ptr_to_raw(arr.storage) as *const DoubleArrayCell);
        (da.len as usize, da.header.extra as usize)
    };
    let cap = old_cap.max(min_cap).max(4) as u32;
    let new_st = vm.alloc_gc(sv_array_size(cap))?;
    vm.push_root(Value::from_cell(new_st));
    unsafe {
        let dst_raw = vm.heap.ptr_to_raw(new_st);
        let dst = dst_raw as *mut SmallValueArrayCell;
        (*dst).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, cap);
        (*dst).len = old_len as u32;
        (*dst).pad = 0;
        let dst_elems = core::slice::from_raw_parts_mut(
            dst_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
            cap as usize,
        );
        dst_elems.fill(SmallValue::EMPTY);
    }
    for i in 0..old_len {
        let d = unsafe {
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            let arr = &*(vm.heap.ptr_to_raw(arr_live) as *const ArrayCell);
            let src_raw = vm.heap.ptr_to_raw(arr.storage);
            *(src_raw.add(core::mem::size_of::<DoubleArrayCell>()) as *const f64).add(i)
        };
        let sv = vm.pack_small_value(Value::from_f64(d))?;
        let st_live = vm.root_at(saved + 1).as_ptr().unwrap();
        unsafe {
            let dst_raw = vm.heap.ptr_to_raw(st_live);
            *(dst_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue).add(i) =
                sv;
        }
        vm.heap.write_barrier_sv(st_live, sv);
    }
    let arr_live = vm.root_at(saved).as_ptr().unwrap();
    let st_live = vm.root_at(saved + 1).as_ptr().unwrap();
    unsafe {
        let arr = &mut *(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell);
        arr.header = CellHeader::new(CellKind::Array, 0, new_kind as u16, arr.header.extra);
        arr.storage = st_live;
    }
    vm.heap.write_barrier_ptr(arr_live, st_live);
    vm.pop_roots(saved);
    Ok(())
}

/// The first index `array_set` stores as a property of the array instead of in its elements;
/// `array_get` reads elements only.
pub const DENSE_INDEX_LIMIT: usize = 1_000_000;

pub fn array_set(
    vm: &mut Vm,
    arr_ptr: HeapPtr32,
    idx: usize,
    val: Value,
) -> Result<(), OutOfMemory> {
    let saved = vm.roots.handles.len();
    vm.push_root(Value::from_object(arr_ptr));
    vm.push_root(val);

    if idx >= DENSE_INDEX_LIMIT && idx < u32::MAX as usize {
        let p = crate::func_meta::ensure_aux_props(vm, arr_ptr)?;
        if !p.is_null() {
            let atom = vm.roots.atoms.intern(&idx.to_string());
            let v_live = vm.root_at(saved + 1);
            crate::object::put_own_prop_unchecked(vm, p, atom, v_live)?;
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            unsafe {
                let arr = &mut *(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell);
                if (idx as u32) + 1 > arr.header.extra {
                    arr.header.extra = (idx as u32) + 1;
                }
            }
        }
        vm.pop_roots(saved);
        return Ok(());
    }

    let (kind, cur_len) = unsafe {
        let arr = &*(vm.heap.ptr_to_raw(arr_ptr) as *const ArrayCell);
        (arr.header.aux(), arr.header.extra as usize)
    };

    if kind == (ElementsKind::PackedDouble as u16) {
        let da_len = unsafe {
            let st = (*(vm.heap.ptr_to_raw(arr_ptr) as *const ArrayCell)).storage;
            (*(vm.heap.ptr_to_raw(st) as *const DoubleArrayCell)).len as usize
        };
        if val.is_number() && idx <= cur_len && da_len == cur_len {
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            let st_ptr = unsafe { (*(vm.heap.ptr_to_raw(arr_live) as *const ArrayCell)).storage };
            let cap = unsafe {
                (*(vm.heap.ptr_to_raw(st_ptr) as *const DoubleArrayCell))
                    .header
                    .extra as usize
            };
            if idx >= cap {
                let new_cap = (idx + 1).next_power_of_two().max(4) as u32;
                let new_st = vm.alloc_gc(double_array_size(new_cap))?;
                let arr_live = vm.root_at(saved).as_ptr().unwrap();
                unsafe {
                    let old_st = (*(vm.heap.ptr_to_raw(arr_live) as *const ArrayCell)).storage;
                    let src_raw = vm.heap.ptr_to_raw(old_st);
                    let old_len = (*(src_raw as *const DoubleArrayCell)).len as usize;
                    let dst_raw = vm.heap.ptr_to_raw(new_st);
                    let dst = dst_raw as *mut DoubleArrayCell;
                    (*dst).header = CellHeader::new(CellKind::DoubleArray, 0, 0, new_cap);
                    (*dst).len = old_len as u32;
                    (*dst).pad = 0;
                    core::ptr::copy_nonoverlapping(
                        src_raw.add(core::mem::size_of::<DoubleArrayCell>()) as *const f64,
                        dst_raw.add(core::mem::size_of::<DoubleArrayCell>()) as *mut f64,
                        old_len,
                    );
                    (*(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell)).storage = new_st;
                }
                vm.heap.write_barrier_ptr(arr_live, new_st);
            }
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            unsafe {
                let arr = &mut *(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell);
                let st_raw = vm.heap.ptr_to_raw(arr.storage);
                let da = &mut *(st_raw as *mut DoubleArrayCell);
                *(st_raw.add(core::mem::size_of::<DoubleArrayCell>()) as *mut f64).add(idx) =
                    val.as_f64_unchecked();
                if idx >= da.len as usize {
                    da.len = (idx + 1) as u32;
                }
                if idx >= arr.header.extra as usize {
                    arr.header.extra = (idx + 1) as u32;
                }
            }
            vm.pop_roots(saved);
            return Ok(());
        } else {
            let new_kind = if idx > cur_len || da_len < cur_len {
                ElementsKind::HoleyValues
            } else {
                ElementsKind::PackedValues
            };
            array_transition_double_to_values(vm, arr_ptr, new_kind, idx + 1)?;
        }
    }

    // SmallValueArray path
    let arr_live = vm.root_at(saved).as_ptr().unwrap();
    let st_ptr = unsafe { (*(vm.heap.ptr_to_raw(arr_live) as *const ArrayCell)).storage };
    let cap = unsafe {
        (*(vm.heap.ptr_to_raw(st_ptr) as *const SmallValueArrayCell))
            .header
            .extra as usize
    };
    if idx >= cap {
        let new_cap = (idx + 1).next_power_of_two().max(4) as u32;
        let new_st = vm.alloc_gc(sv_array_size(new_cap))?;
        let arr_live = vm.root_at(saved).as_ptr().unwrap();
        unsafe {
            let old_st = (*(vm.heap.ptr_to_raw(arr_live) as *const ArrayCell)).storage;
            let src_raw = vm.heap.ptr_to_raw(old_st);
            let old_len = (*(src_raw as *const SmallValueArrayCell)).len as usize;
            let dst_raw = vm.heap.ptr_to_raw(new_st);
            let dst = dst_raw as *mut SmallValueArrayCell;
            (*dst).header = CellHeader::new(CellKind::SmallValueArray, 0, 0, new_cap);
            (*dst).len = old_len as u32;
            (*dst).pad = 0;
            let dst_elems = core::slice::from_raw_parts_mut(
                dst_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
                new_cap as usize,
            );
            dst_elems.fill(SmallValue::EMPTY);
            core::ptr::copy_nonoverlapping(
                src_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue,
                dst_elems.as_mut_ptr(),
                old_len,
            );
            (*(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell)).storage = new_st;
        }
        vm.heap.write_barrier_ptr(arr_live, new_st);
        if !vm.heap.is_nursery(new_st) {
            vm.heap.remember_container(new_st);
        }
    }

    let val_live = vm.root_at(saved + 1);
    let sv = vm.pack_small_value(val_live)?;
    let arr_live = vm.root_at(saved).as_ptr().unwrap();
    let st_ptr = unsafe { (*(vm.heap.ptr_to_raw(arr_live) as *const ArrayCell)).storage };
    unsafe {
        let arr = &mut *(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell);
        let st_raw = vm.heap.ptr_to_raw(st_ptr);
        let sva = &mut *(st_raw as *mut SmallValueArrayCell);
        *(st_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue).add(idx) = sv;
        if idx >= sva.len as usize {
            sva.len = (idx + 1) as u32;
        }
        if idx >= arr.header.extra as usize {
            if idx > arr.header.extra as usize {
                arr.header = CellHeader::new(
                    CellKind::Array,
                    0,
                    ElementsKind::HoleyValues as u16,
                    (idx + 1) as u32,
                );
            } else {
                arr.header.extra = (idx + 1) as u32;
            }
        }
    }
    vm.heap.write_barrier_sv(st_ptr, sv);
    vm.pop_roots(saved);
    Ok(())
}

pub fn array_push(vm: &mut Vm, arr_ptr: HeapPtr32, val: Value) -> Result<usize, OutOfMemory> {
    let idx = array_len(vm, arr_ptr);
    array_set(vm, arr_ptr, idx, val)?;
    Ok(idx + 1)
}

pub fn array_pop(vm: &mut Vm, arr_ptr: HeapPtr32) -> Value {
    let len = array_len(vm, arr_ptr);
    if len == 0 {
        return Value::UNDEFINED;
    }
    let val = array_get(vm, arr_ptr, len - 1);
    array_set_length(vm, arr_ptr, (len - 1) as u32);
    val
}

pub fn array_set_length(vm: &mut Vm, arr_ptr: HeapPtr32, new_len: u32) {
    let (kind, old_len) = unsafe {
        let arr = &*(vm.heap.ptr_to_raw(arr_ptr) as *const ArrayCell);
        (arr.header.aux(), arr.header.extra)
    };
    if new_len > old_len {
        if kind == (ElementsKind::PackedDouble as u16) {
            let saved = vm.push_root(Value::from_object(arr_ptr));
            let _ = array_transition_double_to_values(
                vm,
                arr_ptr,
                ElementsKind::HoleyValues,
                old_len as usize,
            );
            let arr_live = vm.root_at(saved).as_ptr().unwrap();
            vm.pop_roots(saved);
            unsafe {
                (*(vm.heap.ptr_to_raw(arr_live) as *mut ArrayCell))
                    .header
                    .extra = new_len;
            }
            return;
        }
        unsafe {
            let arr = &mut *(vm.heap.ptr_to_raw(arr_ptr) as *mut ArrayCell);
            arr.header = CellHeader::new(
                CellKind::Array,
                0,
                ElementsKind::HoleyValues as u16,
                new_len,
            );
        }
        return;
    }
    unsafe {
        let arr = &mut *(vm.heap.ptr_to_raw(arr_ptr) as *mut ArrayCell);
        arr.header.extra = new_len;
        if !arr.storage.is_null() {
            let st_raw = vm.heap.ptr_to_raw(arr.storage);
            if arr.header.aux() == (ElementsKind::PackedDouble as u16) {
                let da = &mut *(st_raw as *mut DoubleArrayCell);
                if da.len > new_len {
                    da.len = new_len;
                }
            } else {
                let sva = &mut *(st_raw as *mut SmallValueArrayCell);
                let cap = sva.header.extra;
                if sva.len > new_len {
                    let elems = core::slice::from_raw_parts_mut(
                        st_raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *mut SmallValue,
                        cap as usize,
                    );
                    for s in &mut elems[new_len as usize..sva.len as usize] {
                        *s = SmallValue::EMPTY;
                    }
                    sva.len = new_len;
                }
            }
        }
    }
}

/// `Array.prototype.copyWithin(target, start = 0, end = this.length)` — generic ES2024.
pub fn builtin_array_copy_within(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("Array.prototype.copyWithin called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let obj = if this_val.is_object() {
        this_val
    } else {
        crate::func_meta::box_primitive(scope.vm(), this_val, None)?
    };
    let h_obj = scope.root(obj);
    let len = crate::array_generic::to_length(scope.vm(), obj)?;
    let to_arg = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
    let mut to = clamp_rel_u64(crate::coerce::to_number(scope.vm(), to_arg)?, len);
    let from_arg = scope.slice_get_opt(h_args, 1).unwrap_or(Value::UNDEFINED);
    let mut from = clamp_rel_u64(crate::coerce::to_number(scope.vm(), from_arg)?, len);
    let end_arg = scope.slice_get_opt(h_args, 2).unwrap_or(Value::UNDEFINED);
    let end = if end_arg.is_undefined() {
        len
    } else {
        clamp_rel_u64(crate::coerce::to_number(scope.vm(), end_arg)?, len)
    };
    let mut count = end.saturating_sub(from).min(len.saturating_sub(to));
    let backwards = from < to && to < from.saturating_add(count);
    if backwards {
        from = from.saturating_add(count - 1);
        to = to.saturating_add(count - 1);
    }
    let mut step = 0u64;
    while count > 0 {
        if (step & 1023) == 1023 {
            scope
                .vm()
                .charge_runtime_fuel(1024)
                .map_err(|_| Value::UNDEFINED)?;
        }
        let o = scope.get(h_obj);
        if crate::array_generic::elem_has(scope.vm(), o, from)? {
            let o = scope.get(h_obj);
            let v = crate::array_generic::elem_get(scope.vm(), o, from)?;
            let o = scope.get(h_obj);
            crate::array_generic::elem_set(scope.vm(), o, to, v)?;
        } else {
            let o = scope.get(h_obj);
            crate::array_generic::elem_delete(scope.vm(), o, to)?;
        }
        if backwards {
            from = from.saturating_sub(1);
            to = to.saturating_sub(1);
        } else {
            from += 1;
            to += 1;
        }
        count -= 1;
        step += 1;
    }
    Ok(scope.get(h_obj))
}

/// `Array.prototype.fill(value, start = 0, end = this.length)` — generic ES2024.
pub fn builtin_array_fill(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("Array.prototype.fill called on null or undefined"));
    }
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let obj = if this_val.is_object() {
        this_val
    } else {
        crate::func_meta::box_primitive(scope.vm(), this_val, None)?
    };
    let h_obj = scope.root(obj);
    let len = crate::array_generic::to_length(scope.vm(), obj)?;
    let start_arg = scope.slice_get_opt(h_args, 1).unwrap_or(Value::UNDEFINED);
    let start = if start_arg.is_undefined() {
        0
    } else {
        clamp_rel_u64(crate::coerce::to_number(scope.vm(), start_arg)?, len)
    };
    let end_arg = scope.slice_get_opt(h_args, 2).unwrap_or(Value::UNDEFINED);
    let end = if end_arg.is_undefined() {
        len
    } else {
        clamp_rel_u64(crate::coerce::to_number(scope.vm(), end_arg)?, len)
    };
    let mut k = start;
    let mut step = 0u64;
    while k < end {
        if (step & 1023) == 1023 {
            scope
                .vm()
                .charge_runtime_fuel(1024)
                .map_err(|_| Value::UNDEFINED)?;
        }
        let o = scope.get(h_obj);
        let v = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
        crate::array_generic::elem_set(scope.vm(), o, k, v)?;
        k += 1;
        step += 1;
    }
    Ok(scope.get(h_obj))
}

#[inline]
fn clamp_rel_u64(n: f64, len: u64) -> u64 {
    if n.is_nan() {
        0
    } else if n.is_infinite() {
        if n.is_sign_negative() { 0 } else { len }
    } else {
        let t = n.trunc();
        if t < 0.0 {
            let neg = (-t) as u64;
            len.saturating_sub(neg)
        } else {
            (t as u64).min(len)
        }
    }
}

/// `Array.prototype.toSpliced(start, deleteCount, ...items)` — ES2023 non-mutating splice.
pub fn builtin_array_to_spliced(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let obj = crate::array_generic::require_coercible(scope.vm(), this_val, "toSpliced")?;
    let h_obj = scope.root(obj);
    let len = crate::array_generic::to_length(scope.vm(), obj)?;
    let actual_start = if scope.slice_len(h_args) == 0 {
        0u64
    } else {
        let a0 = scope.slice_get(h_args, 0);
        let n = crate::coerce::to_number(scope.vm(), a0)?;
        clamp_rel_u64(n, len)
    };
    let insert_count = scope.slice_len(h_args).saturating_sub(2) as u64;
    let skip_count = if scope.slice_len(h_args) == 0 {
        0u64
    } else if scope.slice_len(h_args) == 1 {
        len.saturating_sub(actual_start)
    } else {
        let a1 = scope.slice_get(h_args, 1);
        let n = crate::coerce::to_number(scope.vm(), a1)?;
        let rem = len.saturating_sub(actual_start);
        if n.is_nan() || n <= 0.0 {
            0
        } else if n.is_infinite() {
            rem
        } else {
            (n.trunc() as u64).min(rem)
        }
    };
    let new_len = len.saturating_sub(skip_count).saturating_add(insert_count);
    if new_len > crate::array_generic::MAX_SAFE_INT {
        return Err(scope.vm().make_type_error("Invalid array length"));
    }
    if new_len >= (1u64 << 32) {
        return Err(scope.vm().make_range_error("Invalid array length"));
    }
    let out = alloc_array(
        scope.vm(),
        (new_len as usize).clamp(4, 1024),
        ElementsKind::PackedValues,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..actual_start {
        let atom = scope.vm().roots.atoms.intern(&i.to_string());
        let src = scope.get(h_obj);
        let v = crate::object::get_prop_result(scope.vm(), src, atom, None)?;
        let op = scope.get_ptr(h_out);
        array_push(scope.vm(), op, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    for j in 0..(insert_count as usize) {
        let v = scope.slice_get(h_args, 2 + j);
        let op = scope.get_ptr(h_out);
        array_push(scope.vm(), op, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    for i in (actual_start + skip_count)..len {
        let atom = scope.vm().roots.atoms.intern(&i.to_string());
        let src = scope.get(h_obj);
        let v = crate::object::get_prop_result(scope.vm(), src, atom, None)?;
        let op = scope.get_ptr(h_out);
        array_push(scope.vm(), op, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    Ok(scope.get(h_out))
}

/// `Array.prototype.with(index, value)` — ES2023 non-mutating element replacement.
pub fn builtin_array_with(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_idx = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_val = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let obj = crate::array_generic::require_coercible(scope.vm(), this_val, "with")?;
    let h_obj = scope.root(obj);
    let len = crate::array_generic::to_length(scope.vm(), obj)? as i64;
    let idx_v = scope.get(h_idx);
    let rel_n = crate::coerce::to_number(scope.vm(), idx_v)?;
    if rel_n.is_infinite() {
        return Err(scope.vm().make_range_error("Invalid index"));
    }
    let rel = if rel_n.is_nan() {
        0i64
    } else {
        rel_n.trunc() as i64
    };
    let actual = if rel >= 0 { rel } else { len + rel };
    if actual < 0 || actual >= len {
        return Err(scope.vm().make_range_error("Invalid index"));
    }
    if len > u32::MAX as i64 {
        return Err(scope.vm().make_range_error("Invalid array length"));
    }
    let actual = actual as usize;
    let out = alloc_array(
        scope.vm(),
        (len as usize).clamp(4, 1024),
        ElementsKind::PackedValues,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..(len as usize) {
        let v = if i == actual {
            scope.get(h_val)
        } else {
            let atom = scope.vm().roots.atoms.intern(&i.to_string());
            let src = scope.get(h_obj);
            crate::object::get_prop_result(scope.vm(), src, atom, None)?
        };
        let op = scope.get_ptr(h_out);
        array_push(scope.vm(), op, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    Ok(scope.get(h_out))
}
