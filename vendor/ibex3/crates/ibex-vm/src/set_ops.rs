//! ES2024 `Set.prototype` set-algebra methods (`union`, `intersection`, `difference`,
//! `symmetricDifference`, `isSubsetOf`, `isSupersetOf`, `isDisjointFrom`).

use crate::collections::{alloc_collection, collection_size, set_add, set_delete, set_has};
use crate::object::get_prop_result;
use crate::proxy::is_callable;
use crate::string::value_to_bool;
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, CollectionCell, SmallValueArrayCell};
use ibex_value::{HeapPtr32, SmallValue, Value};

fn require_set(vm: &mut Vm, this_val: Value) -> Result<HeapPtr32, Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Set method called on non-Set"));
    }
    let ptr = this_val.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Set) {
        return Err(vm.make_type_error("Set method called on non-Set"));
    }
    Ok(ptr)
}

/// Snapshot current live values of a `Set` into a Vec (caller must root if GC can run).
fn set_snapshot_values(vm: &Vm, set_ptr: HeapPtr32) -> Vec<Value> {
    let entries = unsafe { (*(vm.heap.ptr_to_raw(set_ptr) as *const CollectionCell)).entries };
    if entries.is_null() {
        return Vec::new();
    }
    let raw = vm.heap.ptr_to_raw(entries);
    let len = unsafe { (*(raw as *const SmallValueArrayCell)).len as usize };
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let sv = unsafe {
            *((raw.add(core::mem::size_of::<SmallValueArrayCell>()) as *const SmallValue).add(i))
        };
        if sv != SmallValue::EMPTY {
            out.push(vm.unpack_small_value(sv));
        }
    }
    out
}

/// ES2024 `GetSetRecord(obj)` -> `(size_f64, has_fn, keys_fn)`.
fn get_set_record(vm: &mut Vm, other: Value) -> Result<(f64, Value, Value), Value> {
    if !other.is_object() {
        return Err(vm.make_type_error("Set operation argument must be an object"));
    }
    let saved = vm.push_root(other);
    let a_size = vm.roots.atoms.intern("size");
    let raw_size = match get_prop_result(vm, vm.root_at(saved), a_size, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let num_size = match crate::coerce::to_number(vm, raw_size) {
        Ok(n) => n,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if num_size.is_nan() {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Set-like size is NaN"));
    }
    let int_size = if num_size.is_infinite() {
        num_size
    } else {
        num_size.trunc()
    };
    if int_size < 0.0 {
        vm.pop_roots(saved);
        return Err(vm.make_range_error("Set-like size must be non-negative"));
    }
    let a_has = vm.roots.atoms.intern("has");
    let has_fn = match get_prop_result(vm, vm.root_at(saved), a_has, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if !is_callable(vm, has_fn) {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Set-like has is not callable"));
    }
    let r_has = vm.push_root(has_fn);
    let a_keys = vm.roots.atoms.intern("keys");
    let keys_fn = match get_prop_result(vm, vm.root_at(saved), a_keys, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if !is_callable(vm, keys_fn) {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Set-like keys is not callable"));
    }
    let out_has = vm.root_at(r_has);
    vm.pop_roots(saved);
    Ok((int_size, out_has, keys_fn))
}

fn call_keys_iter(vm: &mut Vm, other: Value, keys_fn: Value) -> Result<(Value, Value), Value> {
    let saved = vm.push_root(other);
    let r_kf = vm.push_root(keys_fn);
    let iter = match vm.call_value(vm.root_at(r_kf), vm.root_at(saved), &[]) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if !iter.is_object() {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Set-like keys() did not return an object"));
    }
    let r_iter = vm.push_root(iter);
    let a_next = vm.roots.atoms.intern("next");
    let next_fn = match get_prop_result(vm, vm.root_at(r_iter), a_next, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if !is_callable(vm, next_fn) {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Iterator next is not callable"));
    }
    let out_iter = vm.root_at(r_iter);
    vm.pop_roots(saved);
    Ok((out_iter, next_fn))
}

fn step_keys_iter(vm: &mut Vm, iter: Value, next_fn: Value) -> Result<Option<Value>, Value> {
    let res = vm.call_value(next_fn, iter, &[])?;
    if !res.is_object() {
        return Err(vm.make_type_error("Iterator result is not an object"));
    }
    let saved = vm.push_root(res);
    let a_done = vm.roots.atoms.intern("done");
    let done_v = match get_prop_result(vm, vm.root_at(saved), a_done, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    if unsafe { value_to_bool(vm.heap.cage_base(), done_v) } {
        vm.pop_roots(saved);
        return Ok(None);
    }
    let a_val = vm.roots.atoms.intern("value");
    let val = match get_prop_result(vm, vm.root_at(saved), a_val, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    vm.pop_roots(saved);
    Ok(Some(val))
}

fn close_iter_quiet(vm: &mut Vm, iter: Value) {
    let saved = vm.push_root(iter);
    let a_ret = vm.roots.atoms.intern("return");
    if let Ok(ret_fn) = get_prop_result(vm, vm.root_at(saved), a_ret, None)
        && is_callable(vm, ret_fn)
    {
        let _ = vm.call_value(ret_fn, vm.root_at(saved), &[]);
    }
    vm.pop_roots(saved);
}

#[inline]
fn normalize_neg_zero(v: Value) -> Value {
    if v.as_f64() == Some(0.0) {
        Value::from_f64(0.0)
    } else {
        v
    }
}

fn clone_set_from_slice(vm: &mut Vm, snap: &[Value]) -> Result<HeapPtr32, Value> {
    let mut scope = vm.root_scope();
    let h_snap = scope.root_slice(snap);
    let sp = scope.vm_ref().roots.intrinsics.set_proto;
    let out = alloc_collection(scope.vm(), CellKind::Set, sp)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..scope.slice_len(h_snap) {
        let v = normalize_neg_zero(scope.slice_get(h_snap, i));
        let p = scope.get_ptr(h_out);
        set_add(scope.vm(), p, v, false)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    Ok(scope.get_ptr(h_out))
}

/// Dispatch all 7 ES2024 `Set.prototype` set-algebra methods (`op` 0..=6).
pub fn dispatch_set_algebra(
    vm: &mut Vm,
    op: u8,
    this_val: Value,
    other: Value,
) -> Result<Value, Value> {
    let set_ptr = require_set(vm, this_val)?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(Value::from_object(set_ptr));
    let h_other = scope.root(other);
    let (other_size, has_fn, keys_fn) = get_set_record(scope.vm(), other)?;
    let h_has = scope.root(has_fn);
    let h_keys = scope.root(keys_fn);

    match op {
        // 0: union
        0 => {
            let (other_v, keys_v) = (scope.get(h_other), scope.get(h_keys));
            let (iter, next_fn) = call_keys_iter(scope.vm(), other_v, keys_v)?;
            let h_iter = scope.root(iter);
            let h_next = scope.root(next_fn);
            let snap = set_snapshot_values(scope.vm_ref(), scope.get_ptr(h_this));
            let out = clone_set_from_slice(scope.vm(), &snap)?;
            let h_out = scope.root(Value::from_object(out));
            loop {
                let (iv, nv_fn) = (scope.get(h_iter), scope.get(h_next));
                let Some(v) = step_keys_iter(scope.vm(), iv, nv_fn)? else {
                    break;
                };
                let nv = normalize_neg_zero(v);
                let out_p = scope.get_ptr(h_out);
                set_add(scope.vm(), out_p, nv, false)
                    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            }
            Ok(scope.get(h_out))
        }
        // 1: intersection
        1 => {
            let sp = scope.vm_ref().roots.intrinsics.set_proto;
            let out = alloc_collection(scope.vm(), CellKind::Set, sp)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_out = scope.root(Value::from_object(out));
            let this_size = collection_size(scope.vm_ref(), scope.get_ptr(h_this)) as f64;
            if this_size <= other_size {
                let snap = set_snapshot_values(scope.vm_ref(), scope.get_ptr(h_this));
                let h_snap = scope.root_slice(&snap);
                for i in 0..scope.slice_len(h_snap) {
                    let v = scope.slice_get(h_snap, i);
                    let (hf, ov) = (scope.get(h_has), scope.get(h_other));
                    let in_other = scope.vm().call_value(hf, ov, &[v])?;
                    if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), in_other) } {
                        let v_live = normalize_neg_zero(scope.slice_get(h_snap, i));
                        let out_p = scope.get_ptr(h_out);
                        set_add(scope.vm(), out_p, v_live, false)
                            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                    }
                }
            } else {
                let (other_v, keys_v) = (scope.get(h_other), scope.get(h_keys));
                let (iter, next_fn) = call_keys_iter(scope.vm(), other_v, keys_v)?;
                let h_iter = scope.root(iter);
                let h_next = scope.root(next_fn);
                loop {
                    let (iv, nv_fn) = (scope.get(h_iter), scope.get(h_next));
                    let Some(v) = step_keys_iter(scope.vm(), iv, nv_fn)? else {
                        break;
                    };
                    let nv = normalize_neg_zero(v);
                    if set_has(scope.vm_ref(), scope.get_ptr(h_this), nv) {
                        let out_p = scope.get_ptr(h_out);
                        set_add(scope.vm(), out_p, nv, false)
                            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                    }
                }
            }
            Ok(scope.get(h_out))
        }
        // 2: difference
        2 => {
            let snap = set_snapshot_values(scope.vm_ref(), scope.get_ptr(h_this));
            let h_snap = scope.root_slice(&snap);
            let snap_vec = scope.slice_to_vec(h_snap);
            let out = clone_set_from_slice(scope.vm(), &snap_vec)?;
            let h_out = scope.root(Value::from_object(out));
            let this_size = scope.slice_len(h_snap) as f64;
            if this_size <= other_size {
                for i in 0..scope.slice_len(h_snap) {
                    let v = scope.slice_get(h_snap, i);
                    let (hf, ov) = (scope.get(h_has), scope.get(h_other));
                    let in_other = scope.vm().call_value(hf, ov, &[v])?;
                    if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), in_other) } {
                        let v_live = scope.slice_get(h_snap, i);
                        let out_p = scope.get_ptr(h_out);
                        let _ = set_delete(scope.vm(), out_p, v_live);
                    }
                }
            } else {
                let (other_v, keys_v) = (scope.get(h_other), scope.get(h_keys));
                let (iter, next_fn) = call_keys_iter(scope.vm(), other_v, keys_v)?;
                let h_iter = scope.root(iter);
                let h_next = scope.root(next_fn);
                loop {
                    let (iv, nv_fn) = (scope.get(h_iter), scope.get(h_next));
                    let Some(v) = step_keys_iter(scope.vm(), iv, nv_fn)? else {
                        break;
                    };
                    let out_p = scope.get_ptr(h_out);
                    let _ = set_delete(scope.vm(), out_p, v);
                }
            }
            Ok(scope.get(h_out))
        }
        // 3: symmetricDifference
        3 => {
            let (other_v, keys_v) = (scope.get(h_other), scope.get(h_keys));
            let (iter, next_fn) = call_keys_iter(scope.vm(), other_v, keys_v)?;
            let h_iter = scope.root(iter);
            let h_next = scope.root(next_fn);
            let snap = set_snapshot_values(scope.vm_ref(), scope.get_ptr(h_this));
            let out = clone_set_from_slice(scope.vm(), &snap)?;
            let h_out = scope.root(Value::from_object(out));
            loop {
                let (iv, nv_fn) = (scope.get(h_iter), scope.get(h_next));
                let Some(v) = step_keys_iter(scope.vm(), iv, nv_fn)? else {
                    break;
                };
                let nv = normalize_neg_zero(v);
                let in_this = set_has(scope.vm_ref(), scope.get_ptr(h_this), nv);
                let out_p = scope.get_ptr(h_out);
                if in_this {
                    let _ = set_delete(scope.vm(), out_p, nv);
                } else {
                    set_add(scope.vm(), out_p, nv, false)
                        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                }
            }
            Ok(scope.get(h_out))
        }
        // 4: isSubsetOf
        4 => {
            let this_size = collection_size(scope.vm_ref(), scope.get_ptr(h_this)) as f64;
            if this_size > other_size {
                return Ok(Value::FALSE);
            }
            let snap = set_snapshot_values(scope.vm_ref(), scope.get_ptr(h_this));
            let h_snap = scope.root_slice(&snap);
            for i in 0..scope.slice_len(h_snap) {
                let v = scope.slice_get(h_snap, i);
                let (hf, ov) = (scope.get(h_has), scope.get(h_other));
                let in_other = scope.vm().call_value(hf, ov, &[v])?;
                if !unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), in_other) } {
                    return Ok(Value::FALSE);
                }
            }
            Ok(Value::TRUE)
        }
        // 5: isSupersetOf
        5 => {
            let this_size = collection_size(scope.vm_ref(), scope.get_ptr(h_this)) as f64;
            if this_size < other_size {
                return Ok(Value::FALSE);
            }
            let (other_v, keys_v) = (scope.get(h_other), scope.get(h_keys));
            let (iter, next_fn) = call_keys_iter(scope.vm(), other_v, keys_v)?;
            let h_iter = scope.root(iter);
            let h_next = scope.root(next_fn);
            loop {
                let (iv, nv_fn) = (scope.get(h_iter), scope.get(h_next));
                let Some(v) = step_keys_iter(scope.vm(), iv, nv_fn)? else {
                    break;
                };
                if !set_has(scope.vm_ref(), scope.get_ptr(h_this), v) {
                    let iv2 = scope.get(h_iter);
                    close_iter_quiet(scope.vm(), iv2);
                    return Ok(Value::FALSE);
                }
            }
            Ok(Value::TRUE)
        }
        // 6: isDisjointFrom
        _ => {
            let this_size = collection_size(scope.vm_ref(), scope.get_ptr(h_this)) as f64;
            if this_size <= other_size {
                let snap = set_snapshot_values(scope.vm_ref(), scope.get_ptr(h_this));
                let h_snap = scope.root_slice(&snap);
                for i in 0..scope.slice_len(h_snap) {
                    let v = scope.slice_get(h_snap, i);
                    let (hf, ov) = (scope.get(h_has), scope.get(h_other));
                    let in_other = scope.vm().call_value(hf, ov, &[v])?;
                    if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), in_other) } {
                        return Ok(Value::FALSE);
                    }
                }
            } else {
                let (other_v, keys_v) = (scope.get(h_other), scope.get(h_keys));
                let (iter, next_fn) = call_keys_iter(scope.vm(), other_v, keys_v)?;
                let h_iter = scope.root(iter);
                let h_next = scope.root(next_fn);
                loop {
                    let (iv, nv_fn) = (scope.get(h_iter), scope.get(h_next));
                    let Some(v) = step_keys_iter(scope.vm(), iv, nv_fn)? else {
                        break;
                    };
                    if set_has(scope.vm_ref(), scope.get_ptr(h_this), v) {
                        let iv2 = scope.get(h_iter);
                        close_iter_quiet(scope.vm(), iv2);
                        return Ok(Value::FALSE);
                    }
                }
            }
            Ok(Value::TRUE)
        }
    }
}
