//! Safe generic ES2024 `Array.prototype.*` implementations.
//!
//! Preserves zero-overhead `ArrayCell` fast paths when `this` is a genuine `CellKind::Array`
//! while safely handling arbitrary array-like receivers (`Date`, plain `Object`, `Error`,
//! `TypedArray`, `Proxy`, `String`, primitives, and `null`/`undefined`) without unsafe casts
//! or unguarded huge-length loops.

use crate::array::{
    alloc_array, array_delete, array_get, array_has, array_len, array_pop, array_push, array_set,
    array_set_length,
};
use crate::object::{delete_prop_by_atom, get_prop_result, js_strict_eq, put_prop_with_ic};
use crate::string::value_to_bool;
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, ElementsKind};
use ibex_value::{HeapPtr32, Value};

pub const MAX_SAFE_INT: u64 = 9_007_199_254_740_991;

#[inline]
pub fn is_array_cell(vm: &Vm, val: Value) -> Option<HeapPtr32> {
    let ptr = val.as_ptr().filter(|_| val.is_object())?;
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    (hdr.kind() == Some(CellKind::Array)).then_some(ptr)
}

#[inline]
fn cell_kind(vm: &Vm, val: Value) -> Option<CellKind> {
    let ptr = val.as_ptr().filter(|_| val.is_object())?;
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    hdr.kind()
}

#[inline]
fn charge_loop_fuel(vm: &mut Vm, step: u64) -> Result<(), Value> {
    if (step & 1023) == 1023 {
        vm.charge_runtime_fuel(1024).map_err(|_| Value::UNDEFINED)?;
    }
    Ok(())
}

#[inline]
pub fn require_coercible(vm: &mut Vm, this_val: Value, method: &str) -> Result<Value, Value> {
    if this_val.is_object() {
        return Ok(this_val);
    }
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error(&format!(
            "Array.prototype.{method} called on null or undefined"
        )));
    }
    crate::func_meta::box_primitive(vm, this_val, None)
}

/// ES2024 `LengthOfArrayLike(obj)`.
pub fn to_length(vm: &mut Vm, obj: Value) -> Result<u64, Value> {
    if let Some(ptr) = is_array_cell(vm, obj) {
        return Ok(array_len(vm, ptr) as u64);
    }
    if obj.is_string() {
        let s = vm.format_value(obj);
        return Ok(s.encode_utf16().count() as u64);
    }
    if cell_kind(vm, obj) == Some(CellKind::TypedArray) {
        let ptr = obj.as_ptr().unwrap();
        if crate::object::aux_props_of(vm, ptr).is_null() && vm.shapes.proto_epoch <= 4 {
            let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::TypedArrayCell) };
            return Ok(crate::typed_array::typed_array_effective_len(vm, ta) as u64);
        }
    }
    let lv = get_prop_result(vm, obj, vm.wk.length, None)?;
    let n = crate::coerce::to_number(vm, lv)?;
    if n.is_nan() || n <= 0.0 {
        Ok(0)
    } else if n.is_infinite() {
        Ok(MAX_SAFE_INT)
    } else {
        Ok((n.trunc() as u64).min(MAX_SAFE_INT))
    }
}

pub fn elem_has(vm: &mut Vm, obj: Value, idx: u64) -> Result<bool, Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && idx <= u32::MAX as u64
        && array_has(vm, ptr, idx as usize)
    {
        return Ok(true);
    }
    if obj.is_string() {
        let s = vm.format_value(obj);
        return Ok(idx < s.encode_utf16().count() as u64);
    }
    if cell_kind(vm, obj) == Some(CellKind::TypedArray) {
        let ptr = obj.as_ptr().unwrap();
        let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::TypedArrayCell) };
        return Ok(idx < crate::typed_array::typed_array_effective_len(vm, ta) as u64);
    }
    if crate::func_meta::boxed_string_index(vm, obj, idx).is_some() {
        return Ok(true);
    }
    let idx_s = idx.to_string();
    if let Some(atom) = vm.roots.atoms.lookup(&idx_s) {
        return crate::proxy::has_prop_result(vm, obj, atom);
    }
    if obj.is_object() {
        let mut cur = obj.as_ptr().unwrap();
        for _ in 0..64 {
            if cur.is_null() {
                return Ok(false);
            }
            let hdr = unsafe { *(vm.heap.ptr_to_raw(cur) as *const CellHeader) };
            match hdr.kind() {
                Some(CellKind::Proxy) => {
                    let atom = vm.roots.atoms.intern(&idx_s);
                    return crate::proxy::proxy_has(vm, cur, atom);
                }
                Some(CellKind::Array) => {
                    if idx <= u32::MAX as u64 && array_has(vm, cur, idx as usize) {
                        return Ok(true);
                    }
                    cur = unsafe {
                        (*(vm.heap.ptr_to_raw(cur) as *const ibex_heap::ArrayCell)).proto
                    };
                }
                Some(CellKind::TypedArray) => {
                    return Ok(
                        crate::typed_array::valid_ta_integer_index(vm, cur, idx as f64).is_some(),
                    );
                }
                Some(CellKind::Object) => {
                    let value = Value::from_object(cur);
                    if crate::func_meta::boxed_string_index(vm, value, idx).is_some() {
                        return Ok(true);
                    }
                    cur = crate::object::prototype_of(vm, value);
                }
                _ => cur = crate::object::prototype_of(vm, Value::from_object(cur)),
            }
        }
        if !cur.is_null() {
            let atom = vm.roots.atoms.intern(&idx_s);
            return crate::proxy::has_prop_result(vm, obj, atom);
        }
    }
    Ok(false)
}

pub fn elem_get(vm: &mut Vm, obj: Value, idx: u64) -> Result<Value, Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && crate::object::aux_props_of(vm, ptr).is_null()
        && idx <= u32::MAX as u64
        && array_has(vm, ptr, idx as usize)
    {
        return Ok(array_get(vm, ptr, idx as usize));
    }
    if obj.is_string() {
        let s = vm.format_value(obj);
        let units: Vec<u16> = s.encode_utf16().collect();
        if (idx as usize) < units.len() {
            let ch = String::from_utf16_lossy(&units[idx as usize..idx as usize + 1]);
            let sp = vm
                .alloc_str(&ch)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            return Ok(Value::from_string(sp));
        }
        return Ok(Value::UNDEFINED);
    }
    if cell_kind(vm, obj) == Some(CellKind::TypedArray) {
        let ptr = obj.as_ptr().unwrap();
        return crate::typed_array::typed_array_get_val(vm, ptr, idx as usize);
    }
    let atom = vm.roots.atoms.intern(&idx.to_string());
    get_prop_result(vm, obj, atom, None)
}

#[inline]
fn array_proto_has_accessor(vm: &Vm) -> bool {
    let ap = vm.roots.intrinsics.array_proto;
    let sh = unsafe {
        (*(vm.heap.ptr_to_raw(ap) as *const ibex_heap::ObjectCell))
            .header
            .extra
    };
    (vm.shapes.get(sh).flags & crate::shape::SHAPE_FLAG_HAS_ACCESSOR) != 0
}

pub fn elem_set(vm: &mut Vm, obj: Value, idx: u64, val: Value) -> Result<(), Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && crate::object::aux_props_of(vm, ptr).is_null()
        && idx < u32::MAX as u64
        && !array_proto_has_accessor(vm)
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if !hdr.is_frozen_cell() && crate::descriptor::is_object_extensible(vm, ptr) {
            return array_set(vm, ptr, idx as usize, val)
                .map_err(|_| vm.make_range_error("Out of memory"));
        }
    }
    if !obj.is_object() {
        return Err(vm.make_type_error("Cannot assign to property on non-object"));
    }
    if cell_kind(vm, obj) == Some(CellKind::TypedArray) {
        let ptr = obj.as_ptr().unwrap();
        return crate::typed_array::typed_array_set_val(vm, ptr, idx as usize, val);
    }
    let atom = vm.roots.atoms.intern(&idx.to_string());
    put_prop_with_ic(vm, obj, atom, val, None)
}

pub fn elem_delete(vm: &mut Vm, obj: Value, idx: u64) -> Result<(), Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && crate::object::aux_props_of(vm, ptr).is_null()
        && idx <= u32::MAX as u64
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if hdr.is_frozen_cell() {
            return Err(vm.make_type_error("Cannot delete property of frozen array"));
        }
        array_delete(vm, ptr, idx as usize).map_err(|_| vm.make_range_error("Out of memory"))?;
        return Ok(());
    }
    if !obj.is_object() {
        return Err(vm.make_type_error("Cannot delete property on non-object"));
    }
    let atom = vm.roots.atoms.intern(&idx.to_string());
    let ok = if crate::collections::is_proxy(vm, obj) {
        crate::collections::proxy_delete(vm, obj.as_ptr().unwrap(), atom)?
    } else {
        delete_prop_by_atom(vm, obj, atom)
    };
    if !ok {
        return Err(vm.make_type_error("Cannot delete non-configurable property"));
    }
    Ok(())
}

pub fn set_length_prop(vm: &mut Vm, obj: Value, new_len: u64) -> Result<(), Value> {
    if let Some(ptr) = is_array_cell(vm, obj)
        && crate::object::aux_props_of(vm, ptr).is_null()
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if !hdr.is_frozen_cell() {
            if new_len > u32::MAX as u64 {
                return Err(vm.make_range_error("Invalid array length"));
            }
            array_set_length(vm, ptr, new_len as u32);
            return Ok(());
        }
    }
    if !obj.is_object() {
        return Err(vm.make_type_error("Cannot assign length on non-object"));
    }
    put_prop_with_ic(vm, obj, vm.wk.length, Value::from_f64(new_len as f64), None)
}

fn clamp_rel_u64(n: f64, len: u64) -> u64 {
    if n.is_nan() {
        0
    } else if n.is_infinite() {
        if n.is_sign_negative() { 0 } else { len }
    } else {
        let k = n.trunc();
        if k < 0.0 {
            let adj = (len as f64) + k;
            if adj <= 0.0 { 0 } else { adj as u64 }
        } else {
            (k as u64).min(len)
        }
    }
}

pub fn builtin_array_push(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let this_val = require_coercible(scope.vm(), this_val, "push")?;
    let h_this = scope.root(this_val);
    let mut len = to_length(scope.vm(), this_val)?;
    if len.saturating_add(args.len() as u64) > MAX_SAFE_INT {
        return Err(scope.vm().make_type_error("Array length exceeds 2^53 - 1"));
    }
    if let Some(ptr) = is_array_cell(scope.vm_ref(), scope.get(h_this))
        && len + (args.len() as u64) <= u32::MAX as u64
        && crate::object::aux_props_of(scope.vm_ref(), ptr).is_null()
        && !array_proto_has_accessor(scope.vm_ref())
        && !unsafe { *(scope.vm_ref().heap.ptr_to_raw(ptr) as *const CellHeader) }.is_frozen_cell()
    {
        let mut new_len = array_len(scope.vm_ref(), ptr);
        for i in 0..args.len() {
            let a = scope.get_ptr(h_this);
            let v = scope.slice_get(h_args, i);
            new_len = array_push(scope.vm(), a, v)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        }
        return Ok(Value::from_f64(new_len as f64));
    }
    for i in 0..args.len() {
        let tv = scope.get(h_this);
        let v = scope.slice_get(h_args, i);
        elem_set(scope.vm(), tv, len, v)?;
        len += 1;
    }
    let tv = scope.get(h_this);
    set_length_prop(scope.vm(), tv, len)?;
    Ok(Value::from_f64(len as f64))
}

pub fn builtin_array_pop(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let this_val = require_coercible(vm, this_val, "pop")?;
    if let Some(ptr) = is_array_cell(vm, this_val)
        && crate::object::aux_props_of(vm, ptr).is_null()
        && !array_proto_has_accessor(vm)
        && !unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) }.is_frozen_cell()
    {
        let l = array_len(vm, ptr);
        if l == 0 || array_has(vm, ptr, l - 1) {
            return Ok(array_pop(vm, ptr));
        }
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len == 0 {
        let tv = scope.get(h_this);
        set_length_prop(scope.vm(), tv, 0)?;
        return Ok(Value::UNDEFINED);
    }
    let new_len = len - 1;
    let tv = scope.get(h_this);
    let elem = elem_get(scope.vm(), tv, new_len)?;
    let h_elem = scope.root(elem);
    let tv = scope.get(h_this);
    elem_delete(scope.vm(), tv, new_len)?;
    let tv = scope.get(h_this);
    set_length_prop(scope.vm(), tv, new_len)?;
    Ok(scope.get(h_elem))
}

pub fn builtin_array_shift(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let this_val = require_coercible(vm, this_val, "shift")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len == 0 {
        let tv = scope.get(h_this);
        set_length_prop(scope.vm(), tv, 0)?;
        return Ok(Value::UNDEFINED);
    }
    let tv = scope.get(h_this);
    let first = elem_get(scope.vm(), tv, 0)?;
    let h_first = scope.root(first);
    for i in 1..len {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        if elem_has(scope.vm(), tv, i)? {
            let tv = scope.get(h_this);
            let v = elem_get(scope.vm(), tv, i)?;
            let tv = scope.get(h_this);
            elem_set(scope.vm(), tv, i - 1, v)?;
        } else {
            let tv = scope.get(h_this);
            elem_delete(scope.vm(), tv, i - 1)?;
        }
    }
    let tv = scope.get(h_this);
    elem_delete(scope.vm(), tv, len - 1)?;
    let tv = scope.get(h_this);
    set_length_prop(scope.vm(), tv, len - 1)?;
    Ok(scope.get(h_first))
}

pub fn builtin_array_unshift(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let this_val = require_coercible(scope.vm(), this_val, "unshift")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let arg_count = args.len() as u64;
    if arg_count > 0 {
        if len.saturating_add(arg_count) > MAX_SAFE_INT {
            return Err(scope.vm().make_type_error("Array length exceeds 2^53 - 1"));
        }
        let mut k = len;
        let mut step = 0u64;
        while k > 0 {
            charge_loop_fuel(scope.vm(), step)?;
            step += 1;
            let from = k - 1;
            let to = from + arg_count;
            let tv = scope.get(h_this);
            if elem_has(scope.vm(), tv, from)? {
                let tv = scope.get(h_this);
                let v = elem_get(scope.vm(), tv, from)?;
                let tv = scope.get(h_this);
                elem_set(scope.vm(), tv, to, v)?;
            } else {
                let tv = scope.get(h_this);
                elem_delete(scope.vm(), tv, to)?;
            }
            k -= 1;
        }
        for j in 0..args.len() {
            let tv = scope.get(h_this);
            let v = scope.slice_get(h_args, j);
            elem_set(scope.vm(), tv, j as u64, v)?;
        }
    }
    let new_len = len + arg_count;
    let tv = scope.get(h_this);
    set_length_prop(scope.vm(), tv, new_len)?;
    Ok(Value::from_f64(new_len as f64))
}

pub fn builtin_array_slice(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_arg0 = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_arg1 = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(scope.vm(), this_val, "slice")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let a0 = scope.get(h_arg0);
    let start = if a0.is_undefined() {
        0
    } else {
        clamp_rel_u64(crate::coerce::to_number(scope.vm(), a0)?, len)
    };
    let a1 = scope.get(h_arg1);
    let end = if a1.is_undefined() {
        len
    } else {
        clamp_rel_u64(crate::coerce::to_number(scope.vm(), a1)?, len)
    };
    let count = end.saturating_sub(start);
    let tv0 = scope.get(h_this);
    let out_val = array_species_create(scope.vm(), tv0, count)?;
    let h_out = scope.root(out_val);
    let mut n = 0u64;
    for i in 0..count {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        let src_i = start + i;
        if elem_has(scope.vm(), tv, src_i)? {
            let tv = scope.get(h_this);
            let v = elem_get(scope.vm(), tv, src_i)?;
            let ov = scope.get(h_out);
            create_data_property_or_throw(scope.vm(), ov, n, v)?;
        }
        n += 1;
    }
    let ov = scope.get(h_out);
    set_array_length_or_throw(scope.vm(), ov, n)?;
    Ok(scope.get(h_out))
}

pub fn builtin_array_splice(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let this_val = require_coercible(scope.vm(), this_val, "splice")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let start = if args.is_empty() {
        0
    } else {
        let a0 = scope.slice_get(h_args, 0);
        clamp_rel_u64(crate::coerce::to_number(scope.vm(), a0)?, len)
    };
    let del_count = if args.is_empty() {
        0
    } else if args.len() == 1 {
        len - start
    } else {
        let a1 = scope.slice_get(h_args, 1);
        let d = crate::coerce::to_number(scope.vm(), a1)?;
        if d.is_nan() || d <= 0.0 {
            0
        } else if d.is_infinite() {
            len - start
        } else {
            (d.trunc() as u64).min(len - start)
        }
    };
    let ins_count = args.len().saturating_sub(2) as u64;
    if (len - del_count).saturating_add(ins_count) > MAX_SAFE_INT {
        return Err(scope.vm().make_type_error("Array length exceeds 2^53 - 1"));
    }
    let tv0 = scope.get(h_this);
    let removed = array_species_create(scope.vm(), tv0, del_count)?;
    let h_rem = scope.root(removed);
    for i in 0..del_count {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        if elem_has(scope.vm(), tv, start + i)? {
            let tv = scope.get(h_this);
            let v = elem_get(scope.vm(), tv, start + i)?;
            let rv = scope.get(h_rem);
            create_data_property_or_throw(scope.vm(), rv, i, v)?;
        }
    }
    let rv = scope.get(h_rem);
    set_length_prop(scope.vm(), rv, del_count)?;
    if ins_count < del_count {
        for k in start..(len - del_count) {
            charge_loop_fuel(scope.vm(), k - start)?;
            let from = k + del_count;
            let to = k + ins_count;
            let tv = scope.get(h_this);
            if elem_has(scope.vm(), tv, from)? {
                let tv = scope.get(h_this);
                let v = elem_get(scope.vm(), tv, from)?;
                let tv = scope.get(h_this);
                elem_set(scope.vm(), tv, to, v)?;
            } else {
                let tv = scope.get(h_this);
                elem_delete(scope.vm(), tv, to)?;
            }
        }
        let mut k = len;
        let new_len = len - del_count + ins_count;
        while k > new_len {
            k -= 1;
            let tv = scope.get(h_this);
            elem_delete(scope.vm(), tv, k)?;
        }
    } else if ins_count > del_count {
        let mut k = len - del_count;
        let mut step = 0u64;
        while k > start {
            charge_loop_fuel(scope.vm(), step)?;
            step += 1;
            k -= 1;
            let from = k + del_count;
            let to = k + ins_count;
            let tv = scope.get(h_this);
            if elem_has(scope.vm(), tv, from)? {
                let tv = scope.get(h_this);
                let v = elem_get(scope.vm(), tv, from)?;
                let tv = scope.get(h_this);
                elem_set(scope.vm(), tv, to, v)?;
            } else {
                let tv = scope.get(h_this);
                elem_delete(scope.vm(), tv, to)?;
            }
        }
    }
    for j in 0..ins_count as usize {
        let tv = scope.get(h_this);
        let v = scope.slice_get(h_args, 2 + j);
        elem_set(scope.vm(), tv, start + (j as u64), v)?;
    }
    let tv = scope.get(h_this);
    set_length_prop(scope.vm(), tv, len - del_count + ins_count)?;
    Ok(scope.get(h_rem))
}

/// How deep `Array.prototype.join` calls nest on one VM, each entered through an element's
/// `toString`: past it a join throws `RangeError` instead of exhausting the native stack.
const MAX_JOIN_DEPTH: usize = 512;

/// Bytes of joined text appended per fuel unit charged.
const JOIN_BYTES_PER_FUEL: usize = 1024;

/// ES2024 `Array.prototype.join(separator)`.
pub fn builtin_array_join(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let sep = args.first().copied().unwrap_or(Value::UNDEFINED);
    join_receiver(vm, this_val, sep, false)
}

/// ES2024 `Array.prototype.toLocaleString()`: each element that is neither `undefined` nor
/// `null` is `ToString(Invoke(element, "toLocaleString"))`, joined by commas.
pub fn builtin_array_to_locale_string(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    join_receiver(vm, this_val, Value::UNDEFINED, true)
}

/// What the joins open on one VM share (`Vm::join`), cleared when its realm is reset.
#[derive(Default)]
pub(crate) struct JoinState {
    /// The root of each receiver being joined, pushed once its length and separator are read.
    receivers: Vec<usize>,
    /// Joins entered and not yet returned, counted before anything they call can enter another.
    calls: usize,
    /// UTF-16 units the joins entered and not yet returned have counted into their results.
    live_units: usize,
}

impl JoinState {
    pub(crate) fn clear(&mut self) {
        self.receivers.clear();
        self.calls = 0;
        self.live_units = 0;
    }
}

/// `join` and `toLocaleString`, which share their bounds: at most `MAX_JOIN_DEPTH` are open on
/// one VM, counted on entry, before the receiver's `length` and the separator are read, either
/// of which can enter another; a receiver this VM is already joining (an array that holds
/// itself, directly or through other arrays) joins to the empty string, checked after both are
/// read, as ECMA-262 orders them. The count and the receiver are released on every return.
fn join_receiver(vm: &mut Vm, this_val: Value, arg0: Value, locale: bool) -> Result<Value, Value> {
    if vm.join.calls == MAX_JOIN_DEPTH {
        return Err(vm.make_range_error("Maximum call stack size exceeded"));
    }
    vm.join.calls += 1;
    let joined = join_counted(vm, this_val, arg0, locale);
    vm.join.calls -= 1;
    joined
}

fn join_counted(vm: &mut Vm, this_val: Value, arg0: Value, locale: bool) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_arg0 = scope.root(arg0);
    let method = if locale { "toLocaleString" } else { "join" };
    let this_val = require_coercible(scope.vm(), this_val, method)?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let a0 = scope.get(h_arg0);
    let sep = if a0.is_undefined() {
        ",".to_owned()
    } else {
        crate::coerce::to_string_val(scope.vm(), a0)?
    };
    let receiver = scope.get(h_this);
    let vm = scope.vm();
    if vm.join.receivers.iter().any(|&r| vm.root_at(r) == receiver) {
        let empty = vm.get_empty_str().map_err(|_| join_heap_full(vm))?;
        return Ok(Value::from_string(empty));
    }
    let r_this = vm.push_root(receiver);
    vm.join.receivers.push(r_this);
    let mut units = 0;
    let joined = join_elements(vm, r_this, len, &sep, locale, &mut units);
    vm.join.live_units -= units;
    vm.join.receivers.pop();
    joined
}

/// The elements of the receiver at `r_this`, `undefined` and `null` as empty, with `sep`
/// between them. Before each element and the separator ahead of it are appended, the result's
/// UTF-16 units are counted, a string's from its header before any of it is copied: each unit
/// takes at least one heap byte, so once they pass the heap limit the result cannot be
/// allocated, and the join ends the turn (`Vm::memory_exhausted`) having copied at most the
/// heap limit's worth of text, counted with what every other open join holds. `units` is what
/// this join has counted into `JoinState::live_units`, for its caller to release. Each append
/// charges one fuel unit per `JOIN_BYTES_PER_FUEL`. With `locale`, each element is first
/// replaced by what its `toLocaleString` returns.
fn join_elements(
    vm: &mut Vm,
    r_this: usize,
    len: u64,
    sep: &str,
    locale: bool,
    units: &mut usize,
) -> Result<Value, Value> {
    let sep_units = sep.encode_utf16().count();
    let mut out = String::new();
    for i in 0..len {
        charge_loop_fuel(vm, i)?;
        let v = elem_get(vm, vm.root_at(r_this), i)?;
        let (heap, text) = if v.is_undefined() || v.is_null() {
            (None, String::new())
        } else {
            let v = if locale {
                invoke_to_locale_string(vm, v)?
            } else {
                v
            };
            let prim = if v.is_object() {
                crate::coerce::to_primitive(vm, v, crate::coerce::PrimHint::String)?
            } else {
                v
            };
            match prim.as_ptr().filter(|_| prim.is_string()) {
                Some(p) => (Some(p), String::new()),
                None => (None, crate::coerce::to_string_val(vm, prim)?),
            }
        };
        // Nothing allocates from here until the element is copied, so `heap` stays in place.
        let piece_units = match heap {
            Some(p) => unsafe { crate::string::string_parts(vm.heap.cage_base(), p).2 as usize },
            None => text.encode_utf16().count(),
        };
        let sep_here = if i > 0 { sep_units } else { 0 };
        join_reserve(vm, units, sep_here + piece_units)?;
        if i > 0 {
            out.push_str(sep);
        }
        match heap {
            Some(p) => unsafe { crate::string::push_heap_string(&mut out, vm.heap.cage_base(), p) },
            None => out.push_str(&text),
        }
    }
    let sp = vm.alloc_str(&out).map_err(|_| join_heap_full(vm))?;
    Ok(Value::from_string(sp))
}

/// `Invoke(v, "toLocaleString")`: a value whose method is not callable throws `TypeError`.
fn invoke_to_locale_string(vm: &mut Vm, v: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_v = scope.root(v);
    let atom = scope.vm().roots.atoms.intern("toLocaleString");
    let f = get_prop_result(scope.vm(), v, atom, None)?;
    if !crate::proxy::is_callable(scope.vm_ref(), f) {
        return Err(scope
            .vm()
            .make_type_error("toLocaleString is not a function"));
    }
    let v = scope.get(h_v);
    scope.vm().call_value(f, v, &[])
}

/// Count `more` UTF-16 units into this join's `units` and every open join's
/// `JoinState::live_units`, after charging fuel for them; once the open joins' units would pass
/// the heap limit the turn ends instead, and nothing is counted.
fn join_reserve(vm: &mut Vm, units: &mut usize, more: usize) -> Result<(), Value> {
    if vm.join.live_units.saturating_add(more) > vm.heap.max_heap_bytes {
        return Err(join_heap_full(vm));
    }
    vm.charge_runtime_fuel((more / JOIN_BYTES_PER_FUEL) as u64)
        .map_err(|_| Value::UNDEFINED)?;
    vm.join.live_units += more;
    *units += more;
    Ok(())
}

/// A join whose result the heap cannot hold ends the turn (`Vm::memory_exhausted`); it is not
/// a guest exception.
fn join_heap_full(vm: &mut Vm) -> Value {
    vm.state.status = crate::abi::DISPATCH_OOM;
    Value::UNDEFINED
}

pub fn builtin_array_index_of_or_includes(
    vm: &mut Vm,
    is_includes: bool,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_needle = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_from = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(
        scope.vm(),
        this_val,
        if is_includes { "includes" } else { "indexOf" },
    )?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len == 0 {
        return Ok(if is_includes {
            Value::FALSE
        } else {
            Value::from_f64(-1.0)
        });
    }
    let from_arg = scope.get(h_from);
    let start = if from_arg.is_undefined() {
        0
    } else {
        let n = crate::coerce::to_number(scope.vm(), from_arg)?;
        if n.is_nan() {
            0
        } else if n >= len as f64 {
            return Ok(if is_includes {
                Value::FALSE
            } else {
                Value::from_f64(-1.0)
            });
        } else if n < 0.0 {
            let k = (len as f64) + n.trunc();
            if k < 0.0 { 0 } else { k as u64 }
        } else {
            n.trunc() as u64
        }
    };
    for i in start..len {
        charge_loop_fuel(scope.vm(), i - start)?;
        let tv = scope.get(h_this);
        if !is_includes && !elem_has(scope.vm(), tv, i)? {
            continue;
        }
        let tv = scope.get(h_this);
        let v = elem_get(scope.vm(), tv, i)?;
        let needle = scope.get(h_needle);
        let eq = if is_includes && needle.is_number() && v.is_number() {
            let a = needle.as_f64_unchecked();
            let b = v.as_f64_unchecked();
            a == b || (a.is_nan() && b.is_nan())
        } else {
            js_strict_eq(scope.vm_ref(), v, needle)
        };
        if eq {
            return Ok(if is_includes {
                Value::TRUE
            } else {
                Value::from_f64(i as f64)
            });
        }
    }
    Ok(if is_includes {
        Value::FALSE
    } else {
        Value::from_f64(-1.0)
    })
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum IterOp {
    Map,
    Filter,
    ForEach,
    Some,
    Every,
    Find,
    FindIndex,
    FindLast,
    FindLastIndex,
}

pub fn builtin_array_iter(
    vm: &mut Vm,
    op: IterOp,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_cb = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_this_arg = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(scope.vm(), this_val, "iteration method")?;
    let h_arr = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if !crate::proxy::is_callable(scope.vm_ref(), scope.get(h_cb)) {
        return Err(scope.vm().make_type_error("callback is not a function"));
    }
    let h_out = match op {
        IterOp::Map => {
            let tv0 = scope.get(h_arr);
            let out = array_species_create(scope.vm(), tv0, len)?;
            Some(scope.root(out))
        }
        IterOp::Filter => {
            let tv0 = scope.get(h_arr);
            let out = array_species_create(scope.vm(), tv0, 0)?;
            Some(scope.root(out))
        }
        _ => None,
    };
    let skip_holes = matches!(
        op,
        IterOp::Map | IterOp::Filter | IterOp::ForEach | IterOp::Some | IterOp::Every
    );
    let reverse = matches!(op, IterOp::FindLast | IterOp::FindLastIndex);
    let mut filter_idx: u64 = 0;
    for step in 0..len {
        charge_loop_fuel(scope.vm(), step)?;
        let i = if reverse { len - 1 - step } else { step };
        let mut iter = scope.sub_scope();
        let arr_live = iter.get(h_arr);
        if skip_holes && !elem_has(iter.vm(), arr_live, i)? {
            continue;
        }
        let arr_live = iter.get(h_arr);
        let elem = elem_get(iter.vm(), arr_live, i)?;
        let h_elem = iter.root(elem);
        let cb_live = iter.get(h_cb);
        let this_arg = iter.get(h_this_arg);
        let arr_live = iter.get(h_arr);
        let r = iter.vm().call_value(
            cb_live,
            this_arg,
            &[elem, Value::from_f64(i as f64), arr_live],
        )?;
        let elem_live = iter.get(h_elem);
        let truthy = unsafe { value_to_bool(iter.vm_ref().heap.cage_base(), r) };
        match op {
            IterOp::Map => {
                let ov = iter.get(h_out.unwrap());
                create_data_property_or_throw(iter.vm(), ov, i, r)?;
            }
            IterOp::Filter if truthy => {
                let ov = iter.get(h_out.unwrap());
                create_data_property_or_throw(iter.vm(), ov, filter_idx, elem_live)?;
                filter_idx += 1;
            }
            IterOp::Some if truthy => return Ok(Value::TRUE),
            IterOp::Every if !truthy => return Ok(Value::FALSE),
            IterOp::Find | IterOp::FindLast if truthy => return Ok(elem_live),
            IterOp::FindIndex | IterOp::FindLastIndex if truthy => {
                return Ok(Value::from_f64(i as f64));
            }
            _ => {}
        }
    }
    Ok(match op {
        IterOp::Map | IterOp::Filter => scope.get(h_out.unwrap()),
        IterOp::Some => Value::FALSE,
        IterOp::Every => Value::TRUE,
        IterOp::FindIndex | IterOp::FindLastIndex => Value::from_f64(-1.0),
        IterOp::ForEach | IterOp::Find | IterOp::FindLast => Value::UNDEFINED,
    })
}

pub fn builtin_array_reduce(
    vm: &mut Vm,
    right: bool,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_cb = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_init = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(
        scope.vm(),
        this_val,
        if right { "reduceRight" } else { "reduce" },
    )?;
    let h_arr = scope.root(this_val);
    let has_init = args.len() >= 2;
    let len = to_length(scope.vm(), this_val)?;
    if !crate::proxy::is_callable(scope.vm_ref(), scope.get(h_cb)) {
        return Err(scope.vm().make_type_error("callback is not a function"));
    }
    let mut k: u64 = if right { len } else { 0 };
    let mut step = 0u64;
    let init_acc = if has_init {
        scope.get(h_init)
    } else {
        let mut found = None;
        while (right && k > 0) || (!right && k < len) {
            charge_loop_fuel(scope.vm(), step)?;
            step += 1;
            let idx = if right {
                k -= 1;
                k
            } else {
                let cur = k;
                k += 1;
                cur
            };
            let arr_live = scope.get(h_arr);
            if elem_has(scope.vm(), arr_live, idx)? {
                let arr_live = scope.get(h_arr);
                found = Some(elem_get(scope.vm(), arr_live, idx)?);
                break;
            }
        }
        match found {
            Some(v) => v,
            None => {
                return Err(scope
                    .vm()
                    .make_type_error("Reduce of empty array with no initial value"));
            }
        }
    };
    let h_acc = scope.root(init_acc);
    while (right && k > 0) || (!right && k < len) {
        charge_loop_fuel(scope.vm(), step)?;
        step += 1;
        let idx = if right {
            k -= 1;
            k
        } else {
            let cur = k;
            k += 1;
            cur
        };
        let arr_live = scope.get(h_arr);
        if !elem_has(scope.vm(), arr_live, idx)? {
            continue;
        }
        let arr_live = scope.get(h_arr);
        let elem = elem_get(scope.vm(), arr_live, idx)?;
        let cb_live = scope.get(h_cb);
        let acc_live = scope.get(h_acc);
        let arr_live = scope.get(h_arr);
        let r = scope.vm().call_value(
            cb_live,
            Value::UNDEFINED,
            &[acc_live, elem, Value::from_f64(idx as f64), arr_live],
        )?;
        scope.set(h_acc, r);
    }
    Ok(scope.get(h_acc))
}

pub fn builtin_array_reverse(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let this_val = require_coercible(vm, this_val, "reverse")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let mid = len / 2;
    for lower in 0..mid {
        charge_loop_fuel(scope.vm(), lower)?;
        let upper = len - 1 - lower;
        let tv = scope.get(h_this);
        let lower_exists = elem_has(scope.vm(), tv, lower)?;
        let lower_val = if lower_exists {
            let tv = scope.get(h_this);
            elem_get(scope.vm(), tv, lower)?
        } else {
            Value::UNDEFINED
        };
        let h_lo = scope.root(lower_val);
        let tv = scope.get(h_this);
        let upper_exists = elem_has(scope.vm(), tv, upper)?;
        let upper_val = if upper_exists {
            let tv = scope.get(h_this);
            elem_get(scope.vm(), tv, upper)?
        } else {
            Value::UNDEFINED
        };
        let h_hi = scope.root(upper_val);
        match (lower_exists, upper_exists) {
            (true, true) => {
                let tv = scope.get(h_this);
                let hi = scope.get(h_hi);
                elem_set(scope.vm(), tv, lower, hi)?;
                let tv = scope.get(h_this);
                let lo = scope.get(h_lo);
                elem_set(scope.vm(), tv, upper, lo)?;
            }
            (false, true) => {
                let tv = scope.get(h_this);
                let hi = scope.get(h_hi);
                elem_set(scope.vm(), tv, lower, hi)?;
                let tv = scope.get(h_this);
                elem_delete(scope.vm(), tv, upper)?;
            }
            (true, false) => {
                let tv = scope.get(h_this);
                elem_delete(scope.vm(), tv, lower)?;
                let tv = scope.get(h_this);
                let lo = scope.get(h_lo);
                elem_set(scope.vm(), tv, upper, lo)?;
            }
            (false, false) => {}
        }
    }
    Ok(scope.get(h_this))
}

pub fn builtin_array_at(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_idx = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(scope.vm(), this_val, "at")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    let idx_v = scope.get(h_idx);
    let n = crate::coerce::to_number(scope.vm(), idx_v)?;
    let rel = if n.is_nan() {
        0.0
    } else if n.is_infinite() {
        n
    } else {
        n.trunc()
    };
    let k = if rel >= 0.0 { rel } else { (len as f64) + rel };
    if k < 0.0 || k >= len as f64 {
        return Ok(Value::UNDEFINED);
    }
    let tv = scope.get(h_this);
    elem_get(scope.vm(), tv, k as u64)
}

pub use crate::proxy_ops::builtin_array_to_reversed;

pub fn builtin_array_to_sorted(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_cmp = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let this_val = require_coercible(scope.vm(), this_val, "toSorted")?;
    let h_this = scope.root(this_val);
    let cmp0 = scope.get(h_cmp);
    if !cmp0.is_undefined() && !crate::proxy::is_callable(scope.vm_ref(), cmp0) {
        return Err(scope
            .vm()
            .make_type_error("The comparison function must be either a function or undefined"));
    }
    let len = to_length(scope.vm(), this_val)?;
    if len > u32::MAX as u64 {
        return Err(scope.vm().make_range_error("Invalid array length"));
    }
    let out = alloc_array(
        scope.vm(),
        (len as usize).min(1024),
        ElementsKind::PackedValues,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..len {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        let v = elem_get(scope.vm(), tv, i)?;
        let o = scope.get_ptr(h_out);
        array_push(scope.vm(), o, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    let cloned = scope.get(h_out);
    let cmp = scope.get(h_cmp);
    crate::builtins::call_builtin(
        scope.vm(),
        crate::builtins::BuiltinId::ArraySort,
        cloned,
        &[cmp],
        0,
    )
}

/// What `Array.prototype.sort` without a comparator orders an element by: a rooted VM string
/// (the element itself, the string its `ToPrimitive` returns, or a `BigInt`'s text), so
/// repeated references to one long string are never copied to the host, or the short text of
/// a number, boolean, `null` or `undefined`. Keys compare by UTF-16 code unit.
enum SortKey<'vm> {
    Vm(crate::root::Handle<'vm>),
    Text(Vec<u16>),
}

fn sort_key_of<'vm>(
    scope: &mut crate::root::RootScope<'vm>,
    prim: Value,
) -> Result<SortKey<'vm>, Value> {
    if prim.is_string() {
        return Ok(SortKey::Vm(scope.root(prim)));
    }
    if prim.is_symbol() {
        return Err(scope
            .vm()
            .make_type_error("Cannot convert a Symbol value to a string"));
    }
    let text = scope.vm().format_primitive(prim);
    if !prim.is_bigint() {
        return Ok(SortKey::Text(text.encode_utf16().collect()));
    }
    let ptr = scope
        .vm()
        .alloc_str(&text)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(SortKey::Vm(scope.root(Value::from_string(ptr))))
}

fn sort_key_cmp(
    scope: &crate::root::RootScope<'_>,
    a: &SortKey<'_>,
    b: &SortKey<'_>,
) -> core::cmp::Ordering {
    use crate::string::{heap_string_cmp_units, heap_strings_cmp};
    let cage = scope.vm_ref().heap.cage_base();
    // SAFETY: each handle roots a heap string, and nothing allocates while keys are compared.
    unsafe {
        match (a, b) {
            (SortKey::Vm(x), SortKey::Vm(y)) => {
                heap_strings_cmp(cage, scope.get_ptr(*x), scope.get_ptr(*y))
            }
            (SortKey::Vm(x), SortKey::Text(y)) => heap_string_cmp_units(cage, scope.get_ptr(*x), y),
            (SortKey::Text(x), SortKey::Vm(y)) => {
                heap_string_cmp_units(cage, scope.get_ptr(*y), x).reverse()
            }
            (SortKey::Text(x), SortKey::Text(y)) => x.cmp(y),
        }
    }
}

pub fn builtin_array_sort(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !arg0.is_undefined() && !crate::proxy::is_callable(scope.vm_ref(), arg0) {
        return Err(scope
            .vm()
            .make_type_error("The comparison function must be either a function or undefined"));
    }
    let h_cmp = scope.root(arg0);
    let this_val = require_coercible(scope.vm(), this_val, "sort")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len <= 1 {
        return Ok(scope.get(h_this));
    }
    let len_usize = len.min(10_000_000) as usize;
    let mut elem_handles = Vec::with_capacity(len_usize.min(1024));
    let mut undef_count = 0usize;
    for i in 0..len {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        if !elem_has(scope.vm(), tv, i)? {
            continue;
        }
        let tv = scope.get(h_this);
        let v = elem_get(scope.vm(), tv, i)?;
        if v.is_undefined() {
            undef_count += 1;
        } else {
            elem_handles.push(scope.root(v));
        }
    }
    let item_count = elem_handles.len();
    if item_count > 1 {
        if scope.get(h_cmp).is_undefined() {
            let mut keys = Vec::with_capacity(item_count);
            for &h in &elem_handles {
                let v = scope.get(h);
                let key = if v.is_string() {
                    SortKey::Vm(h)
                } else {
                    let prim = crate::coerce::to_primitive(
                        scope.vm(),
                        v,
                        crate::coerce::PrimHint::String,
                    )?;
                    sort_key_of(&mut scope, prim)?
                };
                keys.push(key);
            }
            let mut order: Vec<usize> = (0..item_count).collect();
            order.sort_by(|&a, &b| sort_key_cmp(&scope, &keys[a], &keys[b]));
            let reordered: Vec<_> = order.into_iter().map(|idx| elem_handles[idx]).collect();
            elem_handles = reordered;
        } else {
            let mut order: Vec<usize> = (0..item_count).collect();
            let mut scratch = vec![0usize; item_count];
            let mut width = 1usize;
            while width < item_count {
                let mut left = 0usize;
                while left < item_count {
                    let mid = (left + width).min(item_count);
                    let right = (left + 2 * width).min(item_count);
                    let (mut i, mut j, mut k) = (left, mid, left);
                    while i < mid && j < right {
                        let a = scope.get(elem_handles[order[i]]);
                        let b = scope.get(elem_handles[order[j]]);
                        let cb = scope.get(h_cmp);
                        let cmp = scope.vm().call_value(cb, Value::UNDEFINED, &[a, b])?;
                        let n = crate::coerce::to_number(scope.vm(), cmp)?;
                        if n <= 0.0 || n.is_nan() {
                            scratch[k] = order[i];
                            i += 1;
                        } else {
                            scratch[k] = order[j];
                            j += 1;
                        }
                        k += 1;
                    }
                    while i < mid {
                        scratch[k] = order[i];
                        i += 1;
                        k += 1;
                    }
                    while j < right {
                        scratch[k] = order[j];
                        j += 1;
                        k += 1;
                    }
                    order[left..right].copy_from_slice(&scratch[left..right]);
                    left += 2 * width;
                }
                width *= 2;
            }
            let reordered: Vec<_> = order.into_iter().map(|idx| elem_handles[idx]).collect();
            elem_handles = reordered;
        }
    }
    for (i, &h) in elem_handles.iter().enumerate() {
        let tv = scope.get(h_this);
        let v = scope.get(h);
        elem_set(scope.vm(), tv, i as u64, v)?;
    }
    for i in item_count..(item_count + undef_count) {
        let tv = scope.get(h_this);
        elem_set(scope.vm(), tv, i as u64, Value::UNDEFINED)?;
    }
    for i in (item_count + undef_count) as u64..len {
        charge_loop_fuel(scope.vm(), i)?;
        let tv = scope.get(h_this);
        elem_delete(scope.vm(), tv, i)?;
    }
    Ok(scope.get(h_this))
}

/// ES2024 `Array.prototype.lastIndexOf(searchElement [, fromIndex])`.
pub fn array_last_index_of(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let search = args.first().copied().unwrap_or(Value::UNDEFINED);
    let h_search = scope.root(search);
    let has_from = args.len() >= 2;
    let from_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let h_from = scope.root(from_arg);
    let this_val = require_coercible(scope.vm(), this_val, "lastIndexOf")?;
    let h_this = scope.root(this_val);
    let len = to_length(scope.vm(), this_val)?;
    if len == 0 {
        return Ok(Value::from_f64(-1.0));
    }
    let k_signed: i64 = if has_from {
        let fv = scope.get(h_from);
        let n = crate::coerce::to_number(scope.vm(), fv)?;
        if n.is_nan() {
            0
        } else if n == f64::INFINITY {
            (len - 1) as i64
        } else if n == f64::NEG_INFINITY {
            return Ok(Value::from_f64(-1.0));
        } else {
            let t = n.trunc();
            if t >= 0.0 {
                (t.min((len - 1) as f64)) as i64
            } else {
                (len as f64 + t) as i64
            }
        }
    } else {
        (len - 1) as i64
    };
    if k_signed < 0 {
        return Ok(Value::from_f64(-1.0));
    }
    let mut k = k_signed as u64;
    let mut steps = 0u64;
    loop {
        charge_loop_fuel(scope.vm(), steps)?;
        steps += 1;
        let tv = scope.get(h_this);
        if elem_has(scope.vm(), tv, k)? {
            let tv2 = scope.get(h_this);
            let v = elem_get(scope.vm(), tv2, k)?;
            let sv = scope.get(h_search);
            if js_strict_eq(scope.vm_ref(), v, sv) {
                return Ok(Value::from_f64(k as f64));
            }
        }
        if k == 0 {
            break;
        }
        k -= 1;
    }
    Ok(Value::from_f64(-1.0))
}

/// ES2024 `Array.prototype.toString()`: calls `this.join()`, else `Object.prototype.toString.call(this)`.
pub fn array_to_string(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let saved = vm.push_root(this_val);
    let obj_val = if this_val.is_object() {
        this_val
    } else {
        match crate::func_meta::box_primitive(vm, this_val, None) {
            Ok(v) => v,
            Err(e) => {
                vm.pop_roots(saved);
                return Err(e);
            }
        }
    };
    let r_obj = vm.push_root(obj_val);
    let a_join = vm.roots.atoms.intern("join");
    let join_fn = match get_prop_result(vm, vm.root_at(r_obj), a_join, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let res = if crate::proxy::is_callable(vm, join_fn) {
        vm.call_value(join_fn, vm.root_at(r_obj), &[])
    } else {
        crate::builtins::call_builtin(
            vm,
            crate::builtins::BuiltinId::ObjectProtoToString,
            vm.root_at(r_obj),
            &[],
            0,
        )
    };
    vm.pop_roots(saved);
    res
}

/// Proxy-aware ES2024 `IsArray(arg)`.
pub fn is_array_value(vm: &mut Vm, mut val: Value) -> Result<bool, Value> {
    while val.is_object() {
        let ptr = val.as_ptr().unwrap();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Array) => return Ok(true),
            Some(CellKind::Proxy) => {
                let target =
                    unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::ProxyCell)).target };
                if target.is_null() {
                    return Err(vm.make_type_error("Cannot perform 'IsArray' on a revoked Proxy"));
                }
                val = Value::from_object(target);
            }
            _ => return Ok(false),
        }
    }
    Ok(false)
}

include!("array_generic_ext.rs");
