//! `ArrayBuffer` and `TypedArray` view allocation, indexed access, `subarray`, `set`, and `fill`.
//!
//! Preserves shared `ArrayBuffer` windows (`byte_offset`, `byte_len`, `elem_len`) across
//! constructor buffer views and derived `.subarray(...)` views, and supports TypedArray,
//! ordinary Array, and array-like sources in `TypedArray.prototype.set` including overlapping
//! same-buffer copies.

use crate::object::{array_get, array_len, get_prop_result, to_int32, value_to_number};
use crate::string::{heap_string_to_rust, js_str_to_f64};
use crate::vm::Vm;
use ibex_heap::{
    ArrayBufferCell, CellHeader, CellKind, FLAG_AB_RESIZABLE, FLAG_EXTERNAL, FLAG_TA_AUTO_LEN,
    OutOfMemory, TypedArrayCell, TypedArrayKind,
};
use ibex_value::{HeapPtr32, Value};

#[inline]
pub const fn typed_array_elem_size(kind: TypedArrayKind) -> usize {
    match kind {
        TypedArrayKind::Uint8 | TypedArrayKind::Int8 | TypedArrayKind::Uint8Clamped => 1,
        TypedArrayKind::Int16 | TypedArrayKind::Uint16 => 2,
        TypedArrayKind::Int32 | TypedArrayKind::Uint32 | TypedArrayKind::Float32 => 4,
        TypedArrayKind::Float64 | TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => 8,
    }
}

#[inline]
pub const fn is_bigint_typed_array(kind: TypedArrayKind) -> bool {
    matches!(kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64)
}

#[inline]
pub const fn typed_array_kind_from_u16(aux: u16) -> Option<TypedArrayKind> {
    match aux {
        0 => Some(TypedArrayKind::Uint8),
        1 => Some(TypedArrayKind::Int8),
        2 => Some(TypedArrayKind::Uint8Clamped),
        3 => Some(TypedArrayKind::Int16),
        4 => Some(TypedArrayKind::Uint16),
        5 => Some(TypedArrayKind::Int32),
        6 => Some(TypedArrayKind::Uint32),
        7 => Some(TypedArrayKind::Float32),
        8 => Some(TypedArrayKind::Float64),
        9 => Some(TypedArrayKind::BigInt64),
        10 => Some(TypedArrayKind::BigUint64),
        _ => None,
    }
}

#[inline]
pub fn proto_for_kind(vm: &mut Vm, kind: TypedArrayKind) -> HeapPtr32 {
    match kind {
        TypedArrayKind::Uint8 => vm.roots.intrinsics.uint8_array_proto,
        TypedArrayKind::Int32 => vm.roots.intrinsics.int32_array_proto,
        TypedArrayKind::Float64 => vm.roots.intrinsics.float64_array_proto,
        other => {
            let key = format!("\0#ta_p_{}", other as u16);
            let atom = vm.roots.atoms.intern(&key);
            let abp = vm.roots.intrinsics.array_buffer_proto;
            let hdr = unsafe { *(vm.heap.ptr_to_raw(abp) as *const CellHeader) };
            if let Some(desc) = vm.shapes.lookup(hdr.extra, atom) {
                let v = crate::object::read_own_slot(vm, abp, desc.slot);
                if let Some(p) = v.as_ptr().filter(|_| v.is_object()) {
                    return p;
                }
            }
            vm.roots.intrinsics.uint8_array_proto
        }
    }
}

pub fn alloc_array_buffer(vm: &mut Vm, byte_len: usize) -> Result<HeapPtr32, OutOfMemory> {
    if vm.heap.is_poisoned() || byte_len > vm.heap.max_heap_bytes {
        vm.heap.poison();
        return Err(OutOfMemory);
    }
    let data = vec![0u8; byte_len].into_boxed_slice();
    alloc_array_buffer_from_box(vm, data)
}

/// Allocate an `ArrayBufferCell` adopting an existing caller-owned `Box<[u8]>` with zero copies.
///
pub fn alloc_array_buffer_from_box(vm: &mut Vm, data: Box<[u8]>) -> Result<HeapPtr32, OutOfMemory> {
    let byte_len = data.len();
    if vm.heap.is_poisoned() || byte_len > vm.heap.max_heap_bytes {
        vm.heap.poison();
        return Err(OutOfMemory);
    }
    vm.sync_heap_from_state();
    let prev_gcs = vm.heap.minor_gcs + vm.heap.major_gcs;
    let (ext_id, data_ptr) = vm.heap.alloc_external_gc(data, &mut vm.roots)?;
    if vm.heap.minor_gcs + vm.heap.major_gcs != prev_gcs {
        vm.shapes.bump_proto_epoch();
    }
    vm.sync_state_from_heap();
    let ptr = vm.alloc_gc(core::mem::size_of::<ArrayBufferCell>())?;
    unsafe {
        let ab = vm.heap.ptr_to_raw(ptr) as *mut ArrayBufferCell;
        (*ab).header = CellHeader::new(CellKind::ArrayBuffer, FLAG_EXTERNAL, 0, byte_len as u32);
        (*ab).ext_id = ext_id;
        (*ab).pad = 0;
        (*ab).data_ptr = data_ptr;
    }
    Ok(ptr)
}

/// Allocate a resizable `ArrayBufferCell` backed by `max_byte_len` bytes, initially `byte_len`.
pub fn alloc_resizable_array_buffer(
    vm: &mut Vm,
    byte_len: usize,
    max_byte_len: usize,
) -> Result<HeapPtr32, OutOfMemory> {
    if vm.heap.is_poisoned() || max_byte_len > vm.heap.max_heap_bytes || byte_len > max_byte_len {
        vm.heap.poison();
        return Err(OutOfMemory);
    }
    let data = vec![0u8; max_byte_len].into_boxed_slice();
    let ptr = alloc_array_buffer_from_box(vm, data)?;
    unsafe {
        let ab = vm.heap.ptr_to_raw(ptr) as *mut ArrayBufferCell;
        (*ab).header = CellHeader::new(
            CellKind::ArrayBuffer,
            FLAG_EXTERNAL | FLAG_AB_RESIZABLE,
            0,
            byte_len as u32,
        );
        (*ab).pad = max_byte_len as u32;
    }
    Ok(ptr)
}

#[inline(always)]
pub fn is_array_buffer_resizable(ab: &ArrayBufferCell) -> bool {
    (ab.header.flags() & FLAG_AB_RESIZABLE) != 0
}

#[inline(always)]
pub fn array_buffer_max_byte_len(ab: &ArrayBufferCell) -> usize {
    if ab.data_ptr.is_null() {
        0
    } else if is_array_buffer_resizable(ab) {
        ab.pad as usize
    } else {
        ab.header.extra as usize
    }
}

/// Allocate a `TypedArrayCell` viewing `ab_ptr[byte_offset .. byte_offset + elem_len * elem_size]`.
pub fn alloc_typed_array_view(
    vm: &mut Vm,
    kind: TypedArrayKind,
    ab_ptr: HeapPtr32,
    byte_offset: usize,
    elem_len: usize,
) -> Result<HeapPtr32, OutOfMemory> {
    alloc_typed_array_view_ex(vm, kind, ab_ptr, byte_offset, elem_len, false)
}

/// Allocate a `TypedArrayCell` with optional length-tracking (`auto_len`) for resizable buffers.
pub fn alloc_typed_array_view_ex(
    vm: &mut Vm,
    kind: TypedArrayKind,
    ab_ptr: HeapPtr32,
    byte_offset: usize,
    elem_len: usize,
    auto_len: bool,
) -> Result<HeapPtr32, OutOfMemory> {
    let elem_size = typed_array_elem_size(kind);
    let byte_len = elem_len.checked_mul(elem_size).ok_or(OutOfMemory)?;
    let saved = vm.push_root(Value::from_object(ab_ptr));
    let ta = vm.alloc_gc(core::mem::size_of::<TypedArrayCell>())?;
    let ab_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    let base_ptr = unsafe {
        let ab = vm.heap.ptr_to_raw(ab_live) as *mut ArrayBufferCell;
        let views = (*ab).header.aux().saturating_add(1);
        (*ab).header = CellHeader::new(
            CellKind::ArrayBuffer,
            (*ab).header.flags(),
            views,
            (*ab).header.extra,
        );
        (*ab).data_ptr
    };
    let data_ptr = if base_ptr.is_null() {
        core::ptr::null_mut()
    } else if byte_offset == 0 {
        base_ptr
    } else {
        unsafe { base_ptr.add(byte_offset) }
    };
    let proto = proto_for_kind(vm, kind);
    let ta_flags = if auto_len { FLAG_TA_AUTO_LEN } else { 0 };
    unsafe {
        let cell = vm.heap.ptr_to_raw(ta) as *mut TypedArrayCell;
        (*cell).header =
            CellHeader::new(CellKind::TypedArray, ta_flags, kind as u16, elem_len as u32);
        (*cell).buffer = ab_live;
        (*cell).byte_offset = byte_offset as u32;
        (*cell).byte_len = byte_len as u32;
        (*cell).proto = proto;
        (*cell).data_ptr = data_ptr;
    }
    vm.heap.write_barrier_ptr(ta, ab_live);
    Ok(ta)
}

pub fn alloc_typed_array(
    vm: &mut Vm,
    kind: TypedArrayKind,
    elem_len: usize,
) -> Result<HeapPtr32, OutOfMemory> {
    let elem_size = typed_array_elem_size(kind);
    let byte_len = elem_len.checked_mul(elem_size).ok_or(OutOfMemory)?;
    let ab = alloc_array_buffer(vm, byte_len)?;
    alloc_typed_array_view(vm, kind, ab, 0, elem_len)
}

#[inline(always)]
pub fn is_typed_array_detached(vm: &Vm, ta: &TypedArrayCell) -> bool {
    if ta.data_ptr.is_null() {
        return true;
    }
    if !ta.buffer.is_null() {
        let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
        if ab.data_ptr.is_null() {
            return true;
        }
        let ab_len = ab.header.extra as usize;
        if (ta.header.flags() & FLAG_TA_AUTO_LEN) != 0 {
            return (ta.byte_offset as usize) > ab_len;
        }
        return (ta.byte_offset as usize).saturating_add(ta.byte_len as usize) > ab_len;
    }
    false
}

#[inline(always)]
pub fn typed_array_effective_len(vm: &Vm, ta: &TypedArrayCell) -> usize {
    if is_typed_array_detached(vm, ta) {
        return 0;
    }
    if (ta.header.flags() & FLAG_TA_AUTO_LEN) != 0 && !ta.buffer.is_null() {
        let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
        let ab_len = ab.header.extra as usize;
        let off = ta.byte_offset as usize;
        if off > ab_len {
            return 0;
        }
        let elem_size = typed_array_kind_from_u16(ta.header.aux())
            .map(typed_array_elem_size)
            .unwrap_or(1);
        return (ab_len - off) / elem_size;
    }
    ta.header.extra as usize
}

#[inline(always)]
pub fn typed_array_effective_byte_len(vm: &Vm, ta: &TypedArrayCell) -> usize {
    let elem_size = typed_array_kind_from_u16(ta.header.aux())
        .map(typed_array_elem_size)
        .unwrap_or(1);
    typed_array_effective_len(vm, ta) * elem_size
}

#[inline]
pub fn typed_array_get_f64(vm: &Vm, ta_ptr: HeapPtr32, idx: usize) -> f64 {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return f64::NAN;
    }
    unsafe {
        match ta.header.aux() {
            0 | 2 => *ta.data_ptr.add(idx) as f64,
            1 => *(ta.data_ptr.add(idx) as *const i8) as f64,
            3 => core::ptr::read_unaligned((ta.data_ptr as *const i16).add(idx)) as f64,
            4 => core::ptr::read_unaligned((ta.data_ptr as *const u16).add(idx)) as f64,
            5 => core::ptr::read_unaligned((ta.data_ptr as *const i32).add(idx)) as f64,
            6 => core::ptr::read_unaligned((ta.data_ptr as *const u32).add(idx)) as f64,
            7 => core::ptr::read_unaligned((ta.data_ptr as *const f32).add(idx)) as f64,
            8 => core::ptr::read_unaligned((ta.data_ptr as *const f64).add(idx)),
            _ => f64::NAN,
        }
    }
}

#[inline]
pub fn typed_array_get(vm: &Vm, ta_ptr: HeapPtr32, idx: usize) -> Value {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return Value::UNDEFINED;
    }
    Value::from_f64(typed_array_get_f64(vm, ta_ptr, idx))
}

#[inline]
pub fn typed_array_set_f64(vm: &Vm, ta_ptr: HeapPtr32, idx: usize, n: f64) {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return;
    }
    unsafe {
        match ta.header.aux() {
            0 => *ta.data_ptr.add(idx) = to_int32(n) as u8,
            1 => *(ta.data_ptr.add(idx) as *mut i8) = to_int32(n) as i8,
            2 => *ta.data_ptr.add(idx) = n.clamp(0.0, 255.0).round_ties_even() as u8,
            3 => core::ptr::write_unaligned((ta.data_ptr as *mut i16).add(idx), to_int32(n) as i16),
            4 => core::ptr::write_unaligned((ta.data_ptr as *mut u16).add(idx), to_int32(n) as u16),
            5 => core::ptr::write_unaligned((ta.data_ptr as *mut i32).add(idx), to_int32(n)),
            6 => core::ptr::write_unaligned((ta.data_ptr as *mut u32).add(idx), to_int32(n) as u32),
            7 => core::ptr::write_unaligned((ta.data_ptr as *mut f32).add(idx), n as f32),
            8 => core::ptr::write_unaligned((ta.data_ptr as *mut f64).add(idx), n),
            _ => {}
        }
    }
}

#[inline]
pub fn typed_array_set(vm: &Vm, ta_ptr: HeapPtr32, idx: usize, val: Value) {
    let n = value_to_number(vm, val);
    typed_array_set_f64(vm, ta_ptr, idx, n);
}

/// Full ES2024 TypedArray indexed read (returns `BigInt` for `BigInt64`/`BigUint64`, `Number` otherwise).
pub fn typed_array_get_val(vm: &mut Vm, ta_ptr: HeapPtr32, idx: usize) -> Result<Value, Value> {
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell) };
    if idx >= typed_array_effective_len(vm, ta) {
        return Ok(Value::UNDEFINED);
    }
    let aux = ta.header.aux();
    match aux {
        9 => {
            let v = unsafe { core::ptr::read_unaligned((ta.data_ptr as *const i64).add(idx)) };
            crate::bigint::alloc_bigint(vm, &crate::bigint::BigIntVal::from_i64(v))
                .map_err(|_| vm.make_range_error("Out of memory"))
        }
        10 => {
            let v = unsafe { core::ptr::read_unaligned((ta.data_ptr as *const u64).add(idx)) };
            crate::bigint::alloc_bigint(vm, &crate::bigint::BigIntVal::from_u64(v))
                .map_err(|_| vm.make_range_error("Out of memory"))
        }
        _ => Ok(Value::from_f64(typed_array_get_f64(vm, ta_ptr, idx))),
    }
}

fn value_to_bigint_bits(vm: &mut Vm, val: Value) -> Result<u64, Value> {
    let prim = crate::coerce::to_primitive(vm, val, crate::coerce::PrimHint::Number)?;
    if prim.is_bigint() {
        let bi = crate::bigint::read_bigint(vm, prim.as_ptr().unwrap());
        let lo = bi.limbs.first().copied().unwrap_or(0) as u64;
        let hi = bi.limbs.get(1).copied().unwrap_or(0) as u64;
        let mag = lo | (hi << 32);
        return Ok(if bi.neg { mag.wrapping_neg() } else { mag });
    }
    if prim.is_bool() {
        return Ok(u64::from(prim == Value::TRUE));
    }
    if prim.is_string() {
        let s = unsafe { heap_string_to_rust(vm.heap.cage_base(), prim.as_ptr().unwrap()) };
        if let Ok(bi) = crate::bigint::BigIntVal::parse_str(&s) {
            let lo = bi.limbs.first().copied().unwrap_or(0) as u64;
            let hi = bi.limbs.get(1).copied().unwrap_or(0) as u64;
            let mag = lo | (hi << 32);
            return Ok(if bi.neg { mag.wrapping_neg() } else { mag });
        }
        return Err(vm.make_syntax_error("Cannot convert string to a BigInt"));
    }
    Err(vm.make_type_error("Cannot convert value to a BigInt"))
}

/// Full ES2024 TypedArray indexed write (coerces via `ToBigInt` for BigInt64/BigUint64,
/// `ToNumber` otherwise, re-checking bounds after coercion).
pub fn typed_array_set_val(
    vm: &mut Vm,
    ta_ptr: HeapPtr32,
    idx: usize,
    val: Value,
) -> Result<(), Value> {
    let aux = unsafe {
        (*(vm.heap.ptr_to_raw(ta_ptr) as *const TypedArrayCell))
            .header
            .aux()
    };
    let saved = vm.push_root(Value::from_object(ta_ptr));
    if aux == 9 || aux == 10 {
        let bits = match value_to_bigint_bits(vm, val) {
            Ok(b) => b,
            Err(e) => {
                vm.pop_roots(saved);
                return Err(e);
            }
        };
        let ta_live = vm.root_at(saved).as_ptr().unwrap();
        vm.pop_roots(saved);
        let ta = unsafe { &*(vm.heap.ptr_to_raw(ta_live) as *const TypedArrayCell) };
        if idx < typed_array_effective_len(vm, ta) {
            unsafe {
                core::ptr::write_unaligned((ta.data_ptr as *mut u64).add(idx), bits);
            }
        }
        return Ok(());
    }
    let n = match crate::coerce::to_number(vm, val) {
        Ok(n) => n,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let ta_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    typed_array_set_f64(vm, ta_live, idx, n);
    Ok(())
}

pub fn parse_ta_index(vm: &mut Vm, v: Value, msg: &str) -> Result<usize, Value> {
    if v.is_undefined() {
        return Ok(0);
    }
    let n = crate::coerce::to_number(vm, v)?;
    if n.is_nan() || n == 0.0 {
        return Ok(0);
    }
    let t = n.trunc();
    if !t.is_finite() || t < 0.0 || t > (u32::MAX as f64) {
        return Err(vm.make_range_error(msg));
    }
    Ok(t as usize)
}

/// ECMA-262 §7.1.21 `CanonicalNumericIndexString(argument)`.
pub fn canonical_numeric_index_string(s: &str) -> Option<f64> {
    if s == "-0" {
        return Some(-0.0);
    }
    let first = *s.as_bytes().first()?;
    if !(first.is_ascii_digit() || first == b'-' || first == b'N' || first == b'I') {
        return None;
    }
    let n = js_str_to_f64(s);
    if crate::string::js_f64_to_string(n) == s {
        Some(n)
    } else {
        None
    }
}

/// ECMA-262 `IsValidIntegerIndex(O, index)`.
pub fn valid_ta_integer_index(vm: &Vm, ptr: HeapPtr32, n: f64) -> Option<usize> {
    if !n.is_finite() || n.fract() != 0.0 || n < 0.0 || (n == 0.0 && n.is_sign_negative()) {
        return None;
    }
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
    if is_typed_array_detached(vm, ta) {
        return None;
    }
    let len = typed_array_effective_len(vm, ta);
    let idx = n as u64;
    if idx < len as u64 {
        Some(idx as usize)
    } else {
        None
    }
}

fn relative_index(vm: &mut Vm, arg: Option<Value>, default: i64, len: i64) -> Result<i64, Value> {
    let Some(v) = arg else {
        return Ok(default);
    };
    if v.is_undefined() {
        return Ok(default);
    }
    let n = crate::coerce::to_number(vm, v)?;
    if n.is_nan() {
        return Ok(0);
    }
    if n.is_infinite() {
        return Ok(if n.is_sign_negative() { 0 } else { len });
    }
    let k = n.trunc() as i64;
    Ok(if k < 0 { (len + k).max(0) } else { k.min(len) })
}

fn to_length_usize(n: f64) -> usize {
    if n.is_nan() || n <= 0.0 {
        0
    } else if !n.is_finite() || n > (u32::MAX as f64) {
        u32::MAX as usize
    } else {
        n.trunc() as usize
    }
}

/// Construct a `TypedArray` from a length, `ArrayBuffer` (+ optional `byteOffset`, `length`),
/// another `TypedArray`, an `Array`, or an array-like object.
pub fn alloc_ta_from_arg(
    vm: &mut Vm,
    kind: TypedArrayKind,
    args: &[Value],
) -> Result<Value, Value> {
    let first = args.first().copied().unwrap_or(Value::UNDEFINED);
    if first.is_object() {
        let ptr = first.as_ptr().unwrap();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::ArrayBuffer) => {
                let elem_size = typed_array_elem_size(kind);
                let mut scope = vm.root_scope();
                let h_buf = scope.root(first);
                let h_off = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
                let h_len = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
                let off_v = scope.get(h_off);
                let byte_offset = if off_v.is_undefined() {
                    0
                } else {
                    parse_ta_index(scope.vm(), off_v, "Invalid typed array offset")?
                };
                if !byte_offset.is_multiple_of(elem_size) {
                    return Err(scope.vm().make_range_error(
                        "start offset of TypedArray should be a multiple of element size",
                    ));
                }
                let len_v = scope.get(h_len);
                let has_explicit_len = !len_v.is_undefined();
                let explicit_len = if has_explicit_len {
                    parse_ta_index(scope.vm(), len_v, "Invalid typed array length")?
                } else {
                    0
                };
                let buf_ptr = scope.get_ptr(h_buf);
                let ab = unsafe {
                    &*(scope.vm_ref().heap.ptr_to_raw(buf_ptr) as *const ArrayBufferCell)
                };
                if ab.data_ptr.is_null() {
                    return Err(scope
                        .vm()
                        .make_type_error("Cannot construct TypedArray on detached ArrayBuffer"));
                }
                let buf_byte_len = ab.header.extra as usize;
                let resizable = is_array_buffer_resizable(ab);
                if byte_offset > buf_byte_len {
                    return Err(scope
                        .vm()
                        .make_range_error("Start offset is outside the bounds of the buffer"));
                }
                let (elem_len, auto_len) = if !has_explicit_len {
                    if resizable {
                        ((buf_byte_len - byte_offset) / elem_size, true)
                    } else {
                        let rem = buf_byte_len - byte_offset;
                        if !rem.is_multiple_of(elem_size) {
                            return Err(scope.vm().make_range_error(
                                "byte length of TypedArray should be a multiple of element size",
                            ));
                        }
                        (rem / elem_size, false)
                    }
                } else {
                    let end = explicit_len
                        .checked_mul(elem_size)
                        .and_then(|b| byte_offset.checked_add(b));
                    if end.is_none_or(|e| e > buf_byte_len) {
                        return Err(scope.vm().make_range_error("Invalid typed array length"));
                    }
                    (explicit_len, false)
                };
                let ta = alloc_typed_array_view_ex(
                    scope.vm(),
                    kind,
                    buf_ptr,
                    byte_offset,
                    elem_len,
                    auto_len,
                )
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                return Ok(Value::from_object(ta));
            }
            Some(CellKind::TypedArray) => {
                let src_kind =
                    typed_array_kind_from_u16(hdr.aux()).unwrap_or(TypedArrayKind::Uint8);
                if is_bigint_typed_array(src_kind) != is_bigint_typed_array(kind) {
                    return Err(vm.make_type_error(
                        "Cannot mix BigInt and other types in TypedArray constructor",
                    ));
                }
                let n = hdr.extra as usize;
                let saved = vm.push_root(first);
                let ta = alloc_typed_array(vm, kind, n)
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
                let tr = vm.push_root(Value::from_object(ta));
                for i in 0..n {
                    let src_live = vm.root_at(saved).as_ptr().unwrap();
                    let v = typed_array_get_val(vm, src_live, i)?;
                    let dst_live = vm.root_at(tr).as_ptr().unwrap();
                    typed_array_set_val(vm, dst_live, i, v)?;
                }
                let out = vm.root_at(tr);
                vm.pop_roots(saved);
                return Ok(out);
            }
            Some(CellKind::Array)
                if crate::object::aux_props_of(vm, ptr).is_null()
                    && vm.shapes.proto_epoch <= 4
                    && hdr.aux() == ibex_heap::ElementsKind::PackedDouble as u16 =>
            {
                let n = array_len(vm, ptr);
                let saved = vm.push_root(first);
                let ta = alloc_typed_array(vm, kind, n)
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
                let tr = vm.push_root(Value::from_object(ta));
                for i in 0..n {
                    let elem = array_get(vm, vm.root_at(saved).as_ptr().unwrap(), i);
                    let dst_live = vm.root_at(tr).as_ptr().unwrap();
                    typed_array_set_val(vm, dst_live, i, elem)?;
                }
                let out = vm.root_at(tr);
                vm.pop_roots(saved);
                return Ok(out);
            }
            _ => {
                let saved = vm.push_root(first);
                let iter_key =
                    crate::collections::symbol_to_prop_key(crate::collections::SYM_ITERATOR);
                let iter_atom = vm.roots.atoms.intern(&iter_key);
                let iter_fn = get_prop_result(vm, vm.root_at(saved), iter_atom, None)
                    .inspect_err(|_| vm.pop_roots(saved))?;
                if !iter_fn.is_undefined() && !iter_fn.is_null() {
                    if !crate::proxy::is_callable(vm, iter_fn) {
                        vm.pop_roots(saved);
                        return Err(vm.make_type_error("Symbol.iterator is not callable"));
                    }
                    let elems = match crate::collections::collect_iterable_with_method(
                        vm,
                        vm.root_at(saved),
                        iter_fn,
                    ) {
                        Ok(v) => v,
                        Err(e) => {
                            vm.pop_roots(saved);
                            return Err(e);
                        }
                    };
                    let mut scope = vm.root_scope();
                    let h_elems = scope.root_slice(&elems);
                    let ta = alloc_typed_array(scope.vm(), kind, elems.len())
                        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                    let h_ta = scope.root(Value::from_object(ta));
                    for i in 0..scope.slice_len(h_elems) {
                        let ev = scope.slice_get(h_elems, i);
                        let tp = scope.get_ptr(h_ta);
                        typed_array_set_val(scope.vm(), tp, i, ev)?;
                    }
                    let out = scope.get(h_ta);
                    drop(scope);
                    vm.pop_roots(saved);
                    return Ok(out);
                }
                let len_v = get_prop_result(vm, vm.root_at(saved), vm.wk.length, None)
                    .inspect_err(|_| vm.pop_roots(saved))?;
                let len_f =
                    crate::coerce::to_number(vm, len_v).inspect_err(|_| vm.pop_roots(saved))?;
                let n64 = if len_f.is_nan() || len_f <= 0.0 {
                    0u64
                } else if len_f.is_infinite() {
                    crate::array_generic::MAX_SAFE_INT
                } else {
                    (len_f.trunc() as u64).min(crate::array_generic::MAX_SAFE_INT)
                };
                let max_bytes = vm.heap.max_heap_bytes.min(u32::MAX as usize) as u64;
                let elem_size = typed_array_elem_size(kind) as u64;
                if n64.saturating_mul(elem_size) > max_bytes {
                    vm.pop_roots(saved);
                    return Err(vm.make_range_error("Invalid typed array length"));
                }
                let n = n64 as usize;
                let ta = alloc_typed_array(vm, kind, n).map_err(|_| {
                    vm.pop_roots(saved);
                    vm.make_range_error("Out of memory")
                })?;
                let tr = vm.push_root(Value::from_object(ta));
                for i in 0..n {
                    let atom = vm.roots.atoms.intern(&i.to_string());
                    let elem = get_prop_result(vm, vm.root_at(saved), atom, None)?;
                    let dst_live = vm.root_at(tr).as_ptr().unwrap();
                    typed_array_set_val(vm, dst_live, i, elem)?;
                }
                let out = vm.root_at(tr);
                vm.pop_roots(saved);
                return Ok(out);
            }
        }
    }
    let len = parse_ta_index(vm, first, "Invalid typed array length")?;
    let ta = alloc_typed_array(vm, kind, len).map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_object(ta))
}

/// `TypedArray.prototype.subarray(begin?, end?)` — returns a new view sharing the same buffer.
pub fn builtin_typed_array_subarray(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let Some(ptr) = this_val.as_ptr().filter(|_| this_val.is_object()) else {
        return Err(vm.make_type_error("TypedArray.prototype.subarray called on non-TypedArray"));
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::TypedArray) {
        return Err(vm.make_type_error("TypedArray.prototype.subarray called on non-TypedArray"));
    }
    let Some(kind) = typed_array_kind_from_u16(hdr.aux()) else {
        return Err(vm.make_type_error("Invalid TypedArray kind"));
    };
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_a0 = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_a1 = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let (src_len, src_byte_offset, src_buf, is_auto) = {
        let p = scope.get_ptr(h_this);
        let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
        let auto = (ta.header.meta & FLAG_TA_AUTO_LEN) != 0;
        if is_typed_array_detached(scope.vm_ref(), ta) {
            (0i64, ta.byte_offset as usize, ta.buffer, auto)
        } else {
            (
                typed_array_effective_len(scope.vm_ref(), ta) as i64,
                ta.byte_offset as usize,
                ta.buffer,
                auto,
            )
        }
    };
    let h_buf = scope.root(Value::from_object(src_buf));
    let a0 = scope.get(h_a0);
    let begin = relative_index(
        scope.vm(),
        if a0.is_undefined() { None } else { Some(a0) },
        0,
        src_len,
    )?;
    let a1 = scope.get(h_a1);
    let end_is_undef = a1.is_undefined();
    let end = if !end_is_undef {
        relative_index(scope.vm(), Some(a1), src_len, src_len)?
    } else {
        src_len
    };
    let elem_size = typed_array_elem_size(kind);
    let new_byte_offset =
        src_byte_offset.saturating_add((begin as usize).saturating_mul(elem_size));
    let this_v = scope.get(h_this);
    let buf_v = scope.get(h_buf);
    if is_auto && end_is_undef {
        crate::typed_array_proto::typed_array_species_create(
            scope.vm(),
            this_v,
            &[buf_v, Value::from_f64(new_byte_offset as f64)],
        )
    } else {
        let new_len = (end - begin).max(0) as usize;
        crate::typed_array_proto::typed_array_species_create(
            scope.vm(),
            this_v,
            &[
                buf_v,
                Value::from_f64(new_byte_offset as f64),
                Value::from_f64(new_len as f64),
            ],
        )
    }
}

/// `TypedArray.prototype.set(source, offset = 0)` — supports TypedArrays (including overlapping
/// same-buffer views and cross-type conversions), ordinary Arrays, and array-like objects.
pub fn builtin_typed_array_set(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let Some(dst) = this_val.as_ptr().filter(|_| this_val.is_object()) else {
        return Err(vm.make_type_error("TypedArray.prototype.set called on non-TypedArray"));
    };
    let dst_hdr = unsafe { *(vm.heap.ptr_to_raw(dst) as *const CellHeader) };
    if dst_hdr.kind() != Some(CellKind::TypedArray) {
        return Err(vm.make_type_error("TypedArray.prototype.set called on non-TypedArray"));
    }
    let Some(dst_kind) = typed_array_kind_from_u16(dst_hdr.aux()) else {
        return Err(vm.make_type_error("Invalid TypedArray kind"));
    };
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_src = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_off = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let offset_arg = scope.get(h_off);
    let offset = if offset_arg.is_undefined() {
        0usize
    } else {
        let n = crate::coerce::to_number(scope.vm(), offset_arg)?;
        let t = n.trunc();
        if n.is_nan() || t == 0.0 {
            0usize
        } else if !t.is_finite() || t < 0.0 || t > (usize::MAX as f64) {
            return Err(scope.vm().make_range_error("offset is out of bounds"));
        } else {
            t as usize
        }
    };
    let dst_live = scope.get_ptr(h_this);
    let dst_len = {
        let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(dst_live) as *const TypedArrayCell) };
        if is_typed_array_detached(scope.vm_ref(), ta) {
            return Err(scope
                .vm()
                .make_type_error("Cannot perform TypedArray.prototype.set on a detached buffer"));
        }
        typed_array_effective_len(scope.vm_ref(), ta)
    };
    let source = scope.get(h_src);
    if source.is_null() || source.is_undefined() {
        return Err(scope
            .vm()
            .make_type_error("Cannot convert undefined or null to object"));
    }
    if source.is_object() {
        let src = source.as_ptr().unwrap();
        let src_hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(src) as *const CellHeader) };
        if src_hdr.kind() == Some(CellKind::TypedArray) {
            let src_kind =
                typed_array_kind_from_u16(src_hdr.aux()).unwrap_or(TypedArrayKind::Uint8);
            let src_len = {
                let ta =
                    unsafe { &*(scope.vm_ref().heap.ptr_to_raw(src) as *const TypedArrayCell) };
                if is_typed_array_detached(scope.vm_ref(), ta) {
                    return Err(scope.vm().make_type_error(
                        "Cannot perform TypedArray.prototype.set from a detached buffer",
                    ));
                }
                typed_array_effective_len(scope.vm_ref(), ta)
            };
            if offset > dst_len || src_len > dst_len - offset {
                return Err(scope.vm().make_range_error("offset is out of bounds"));
            }
            if is_bigint_typed_array(src_kind) != is_bigint_typed_array(dst_kind) {
                return Err(scope
                    .vm()
                    .make_type_error("Cannot mix BigInt and other TypedArray types"));
            }
            if src_len == 0 {
                return Ok(Value::UNDEFINED);
            }
            let (s_aux, s_buf, s_data, d_aux, d_buf, d_data) = unsafe {
                let s = &*(scope.vm_ref().heap.ptr_to_raw(src) as *const TypedArrayCell);
                let d = &*(scope.vm_ref().heap.ptr_to_raw(dst_live) as *const TypedArrayCell);
                (
                    s.header.aux(),
                    s.buffer,
                    s.data_ptr,
                    d.header.aux(),
                    d.buffer,
                    d.data_ptr,
                )
            };
            if s_aux == d_aux {
                let elem_size = typed_array_elem_size(dst_kind);
                unsafe {
                    core::ptr::copy(s_data, d_data.add(offset * elem_size), src_len * elem_size);
                }
            } else if s_buf == d_buf {
                let mut tmp = Vec::with_capacity(src_len);
                for i in 0..src_len {
                    let sp = scope.get_ptr(h_src);
                    tmp.push(typed_array_get_val(scope.vm(), sp, i)?);
                }
                let h_tmp = scope.root_slice(&tmp);
                for i in 0..src_len {
                    let v = scope.slice_get(h_tmp, i);
                    let dp = scope.get_ptr(h_this);
                    typed_array_set_val(scope.vm(), dp, offset + i, v)?;
                }
            } else {
                for i in 0..src_len {
                    let sp = scope.get_ptr(h_src);
                    let v = typed_array_get_val(scope.vm(), sp, i)?;
                    let dp = scope.get_ptr(h_this);
                    typed_array_set_val(scope.vm(), dp, offset + i, v)?;
                }
            }
            return Ok(Value::UNDEFINED);
        }
    }
    let src_v = scope.get(h_src);
    let src_len = crate::array_generic::to_length(scope.vm(), src_v)? as usize;
    if offset > dst_len || src_len > dst_len - offset {
        return Err(scope.vm().make_range_error("offset is out of bounds"));
    }
    for i in 0..src_len {
        let sv = scope.get(h_src);
        let v = crate::array_generic::elem_get(scope.vm(), sv, i as u64)?;
        let dp = scope.get_ptr(h_this);
        typed_array_set_val(scope.vm(), dp, offset + i, v)?;
    }
    Ok(Value::UNDEFINED)
}

/// `TypedArray.prototype.fill(value, start?, end?)` per ES2024 §23.2.3.8.
pub fn builtin_typed_array_fill(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let (_ptr, kind, len) = require_typed_array(vm, this_val, "fill")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_val = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_start = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let h_end = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
    let raw_val = scope.get(h_val);
    let coerced = if is_bigint_typed_array(kind) {
        crate::coerce::to_bigint(scope.vm(), raw_val)?
    } else {
        Value::from_f64(crate::coerce::to_number(scope.vm(), raw_val)?)
    };
    let h_coerced = scope.root(coerced);
    let s_arg = scope.get(h_start);
    let start = relative_index(
        scope.vm(),
        if s_arg.is_undefined() {
            None
        } else {
            Some(s_arg)
        },
        0,
        len as i64,
    )? as usize;
    let e_arg = scope.get(h_end);
    let end = relative_index(
        scope.vm(),
        if e_arg.is_undefined() {
            None
        } else {
            Some(e_arg)
        },
        len as i64,
        len as i64,
    )? as usize;
    let ptr = scope.get_ptr(h_this);
    let cur_len = {
        let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
        if is_typed_array_detached(scope.vm_ref(), ta) {
            return Err(scope
                .vm()
                .make_type_error("TypedArray buffer detached during fill"));
        }
        typed_array_effective_len(scope.vm_ref(), ta)
    };
    let final_end = end.min(cur_len);
    if start < final_end {
        let cv = scope.get(h_coerced);
        if kind == TypedArrayKind::Uint8 {
            let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
            let b = to_int32(cv.as_f64().unwrap_or(0.0)) as u8;
            unsafe { core::ptr::write_bytes(ta.data_ptr.add(start), b, final_end - start) };
        } else {
            for i in start..final_end {
                let p = scope.get_ptr(h_this);
                typed_array_set_val(scope.vm(), p, i, cv)?;
            }
        }
    }
    Ok(scope.get(h_this))
}

fn require_typed_array(
    vm: &mut Vm,
    this_val: Value,
    method: &str,
) -> Result<(HeapPtr32, TypedArrayKind, usize), Value> {
    let Some(ptr) = this_val.as_ptr().filter(|_| this_val.is_object()) else {
        return Err(vm.make_type_error(&format!(
            "TypedArray.prototype.{method} called on non-TypedArray"
        )));
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::TypedArray) {
        return Err(vm.make_type_error(&format!(
            "TypedArray.prototype.{method} called on non-TypedArray"
        )));
    }
    let Some(kind) = typed_array_kind_from_u16(hdr.aux()) else {
        return Err(vm.make_type_error("Invalid TypedArray kind"));
    };
    let len = unsafe {
        let ta = &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell);
        if is_typed_array_detached(vm, ta) {
            return Err(
                vm.make_type_error("Cannot perform TypedArray operation on a detached ArrayBuffer")
            );
        }
        typed_array_effective_len(vm, ta)
    };
    Ok((ptr, kind, len))
}

/// `TypedArray.prototype.slice(start?, end?)` — returns a newly allocated TypedArray copy via Species.
pub fn builtin_typed_array_slice(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let (_ptr, src_kind, len) = require_typed_array(vm, this_val, "slice")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_a0 = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_a1 = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let a0 = scope.get(h_a0);
    let begin = relative_index(
        scope.vm(),
        if a0.is_undefined() { None } else { Some(a0) },
        0,
        len as i64,
    )?;
    let a1 = scope.get(h_a1);
    let end = relative_index(
        scope.vm(),
        if a1.is_undefined() { None } else { Some(a1) },
        len as i64,
        len as i64,
    )?;
    let count = (end - begin).max(0) as usize;
    let this_v = scope.get(h_this);
    let out = crate::typed_array_proto::typed_array_species_create(
        scope.vm(),
        this_v,
        &[Value::from_f64(count as f64)],
    )?;
    let h_out = scope.root(out);
    if count > 0 {
        let src_live = scope.get_ptr(h_this);
        let dst_live = scope.get_ptr(h_out);
        let (src_det, src_cur_len) = unsafe {
            let ta = &*(scope.vm_ref().heap.ptr_to_raw(src_live) as *const TypedArrayCell);
            (
                is_typed_array_detached(scope.vm_ref(), ta),
                typed_array_effective_len(scope.vm_ref(), ta),
            )
        };
        if src_det {
            return Err(scope
                .vm()
                .make_type_error("TypedArray buffer detached during slice"));
        }
        let dst_hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(dst_live) as *const CellHeader) };
        let dst_kind = typed_array_kind_from_u16(dst_hdr.aux()).unwrap_or(TypedArrayKind::Uint8);
        if is_bigint_typed_array(src_kind) != is_bigint_typed_array(dst_kind) {
            return Err(scope
                .vm()
                .make_type_error("Cannot mix BigInt and other TypedArray types"));
        }
        let copy_n = count.min(src_cur_len.saturating_sub(begin as usize));
        for i in 0..copy_n {
            let sp = scope.get_ptr(h_this);
            let v = typed_array_get_val(scope.vm(), sp, begin as usize + i)?;
            let dp = scope.get_ptr(h_out);
            typed_array_set_val(scope.vm(), dp, i, v)?;
        }
    }
    Ok(scope.get(h_out))
}

/// `TypedArray.prototype.toReversed()` — ES2023 non-mutating reversed TypedArray copy.
pub fn builtin_typed_array_to_reversed(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let (_ptr, kind, len) = require_typed_array(vm, this_val, "toReversed")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let out = alloc_typed_array(scope.vm(), kind, len)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..len {
        let sp = scope.get_ptr(h_this);
        let v = typed_array_get_val(scope.vm(), sp, len - 1 - i)?;
        let dp = scope.get_ptr(h_out);
        typed_array_set_val(scope.vm(), dp, i, v)?;
    }
    Ok(scope.get(h_out))
}

/// `TypedArray.prototype.with(index, value)` — ES2023 non-mutating replacement.
pub fn builtin_typed_array_with(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let (_ptr, kind, len) = require_typed_array(vm, this_val, "with")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_idx = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_val = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let idx_v = scope.get(h_idx);
    let rel_n = crate::coerce::to_number(scope.vm(), idx_v)?;
    let raw_v = scope.get(h_val);
    let coerced = if is_bigint_typed_array(kind) {
        crate::coerce::to_bigint(scope.vm(), raw_v)?
    } else {
        Value::from_f64(crate::coerce::to_number(scope.vm(), raw_v)?)
    };
    let h_cv = scope.root(coerced);
    if rel_n.is_infinite() {
        return Err(scope.vm().make_range_error("Invalid index"));
    }
    let rel = if rel_n.is_nan() {
        0i64
    } else {
        rel_n.trunc() as i64
    };
    let actual = if rel >= 0 { rel } else { len as i64 + rel };
    let sp0 = scope.get_ptr(h_this);
    let cur_len = {
        let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(sp0) as *const TypedArrayCell) };
        if is_typed_array_detached(scope.vm_ref(), ta) {
            0usize
        } else {
            typed_array_effective_len(scope.vm_ref(), ta)
        }
    };
    if actual < 0 || actual >= len as i64 || actual >= cur_len as i64 {
        return Err(scope.vm().make_range_error("Invalid index"));
    }
    let out = alloc_typed_array(scope.vm(), kind, len)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..len {
        let v = if i == actual as usize {
            scope.get(h_cv)
        } else {
            let sp = scope.get_ptr(h_this);
            typed_array_get_val(scope.vm(), sp, i)?
        };
        let dp = scope.get_ptr(h_out);
        typed_array_set_val(scope.vm(), dp, i, v)?;
    }
    Ok(scope.get(h_out))
}

/// `TypedArray.prototype.toSorted(compareFn?)` — ES2023 non-mutating numeric or comparator sort.
pub fn builtin_typed_array_to_sorted(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let cmp_fn = args.first().copied().unwrap_or(Value::UNDEFINED);
    if !cmp_fn.is_undefined() && !crate::proxy::is_callable(vm, cmp_fn) {
        return Err(
            vm.make_type_error("The comparison function must be either a function or undefined")
        );
    }
    let (_ptr, kind, len) = require_typed_array(vm, this_val, "toSorted")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_cmp = scope.root(cmp_fn);
    let mut vals = Vec::with_capacity(len);
    for i in 0..len {
        let sp = scope.get_ptr(h_this);
        vals.push(typed_array_get_val(scope.vm(), sp, i)?);
    }
    let h_vals = scope.root_slice(&vals);
    let mut order: Vec<usize> = (0..len).collect();
    if cmp_fn.is_undefined() {
        if is_bigint_typed_array(kind) {
            order.sort_by(|&a, &b| {
                let va = scope.slice_get(h_vals, a);
                let vb = scope.slice_get(h_vals, b);
                crate::bigint::bigint_cmp(
                    scope.vm_ref(),
                    va.as_ptr().unwrap(),
                    vb.as_ptr().unwrap(),
                )
            });
        } else {
            order.sort_by(|&a, &b| {
                let fa = scope.slice_get(h_vals, a).as_f64().unwrap_or(f64::NAN);
                let fb = scope.slice_get(h_vals, b).as_f64().unwrap_or(f64::NAN);
                match (fa.is_nan(), fb.is_nan()) {
                    (true, true) => core::cmp::Ordering::Equal,
                    (true, false) => core::cmp::Ordering::Greater,
                    (false, true) => core::cmp::Ordering::Less,
                    (false, false) => {
                        if fa == 0.0 && fb == 0.0 {
                            fa.is_sign_positive().cmp(&fb.is_sign_positive())
                        } else {
                            fa.partial_cmp(&fb).unwrap_or(core::cmp::Ordering::Equal)
                        }
                    }
                }
            });
        }
    } else {
        for i in 1..len {
            let mut j = i;
            while j > 0 {
                let cb = scope.get(h_cmp);
                let va = scope.slice_get(h_vals, order[j - 1]);
                let vb = scope.slice_get(h_vals, order[j]);
                let r = scope.vm().call_value(cb, Value::UNDEFINED, &[va, vb])?;
                let cn = crate::coerce::to_number(scope.vm(), r)?;
                if cn > 0.0 {
                    order.swap(j - 1, j);
                    j -= 1;
                } else {
                    break;
                }
            }
        }
    }
    let out = alloc_typed_array(scope.vm(), kind, len)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    for (dst_i, &src_i) in order.iter().enumerate() {
        let v = scope.slice_get(h_vals, src_i);
        let dp = scope.get_ptr(h_out);
        typed_array_set_val(scope.vm(), dp, dst_i, v)?;
    }
    Ok(scope.get(h_out))
}

/// `TypedArray.from(source, mapFn?, thisArg?)`.
pub fn builtin_typed_array_from(
    vm: &mut Vm,
    kind: TypedArrayKind,
    args: &[Value],
) -> Result<Value, Value> {
    let src = args.first().copied().unwrap_or(Value::UNDEFINED);
    let map_fn = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let this_arg = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    if !map_fn.is_undefined() && !crate::proxy::is_callable(vm, map_fn) {
        return Err(vm.make_type_error("TypedArray.from mapFn is not a function"));
    }
    let saved = vm.push_root(src);
    let r_map = vm.push_root(map_fn);
    let r_this = vm.push_root(this_arg);
    let items: Vec<Value> = if src.is_object() {
        let ptr = src.as_ptr().unwrap();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Array) => {
                let n = array_len(vm, ptr);
                let mut v = Vec::with_capacity(n);
                for i in 0..n {
                    v.push(array_get(vm, vm.root_at(saved).as_ptr().unwrap(), i));
                }
                v
            }
            Some(CellKind::TypedArray) => {
                let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
                let n = typed_array_effective_len(vm, ta);
                let mut v = Vec::with_capacity(n);
                for i in 0..n {
                    v.push(typed_array_get(vm, vm.root_at(saved).as_ptr().unwrap(), i));
                }
                v
            }
            _ => {
                let len_v = get_prop_result(vm, vm.root_at(saved), vm.wk.length, None)
                    .inspect_err(|_| vm.pop_roots(saved))?;
                let n = to_length_usize(value_to_number(vm, len_v));
                let mut v = Vec::with_capacity(n);
                for i in 0..n {
                    let atom = vm.roots.atoms.intern(&i.to_string());
                    let elem = get_prop_result(vm, vm.root_at(saved), atom, None)
                        .inspect_err(|_| vm.pop_roots(saved))?;
                    v.push(elem);
                }
                v
            }
        }
    } else if src.is_string() {
        let s = unsafe { heap_string_to_rust(vm.heap.cage_base(), src.as_ptr().unwrap()) };
        let mut v = Vec::new();
        for ch in s.chars() {
            let cs = vm.alloc_str(&ch.to_string()).map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("Out of memory")
            })?;
            v.push(Value::from_string(cs));
        }
        v
    } else {
        vm.pop_roots(saved);
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    };
    let n = items.len();
    let item_base = vm.roots.handles.len();
    for &v in &items {
        vm.push_root(v);
    }
    let ta = alloc_typed_array(vm, kind, n).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let r_out = vm.push_root(Value::from_object(ta));
    for i in 0..n {
        let mut val = vm.root_at(item_base + i);
        let mf = vm.root_at(r_map);
        if !mf.is_undefined() {
            let th = vm.root_at(r_this);
            val = vm
                .call_value(mf, th, &[val, Value::from_f64(i as f64)])
                .inspect_err(|_| vm.pop_roots(saved))?;
        }
        let num = crate::coerce::to_number(vm, val).inspect_err(|_| vm.pop_roots(saved))?;
        typed_array_set_f64(vm, vm.root_at(r_out).as_ptr().unwrap(), i, num);
    }
    let res = vm.root_at(r_out);
    vm.pop_roots(saved);
    Ok(res)
}

/// `TypedArray.of(...items)`.
pub fn builtin_typed_array_of(
    vm: &mut Vm,
    kind: TypedArrayKind,
    args: &[Value],
) -> Result<Value, Value> {
    let saved = vm.roots.handles.len();
    for &v in args {
        vm.push_root(v);
    }
    let ta = alloc_typed_array(vm, kind, args.len()).map_err(|_| {
        vm.pop_roots(saved);
        vm.make_range_error("Out of memory")
    })?;
    let r_out = vm.push_root(Value::from_object(ta));
    for i in 0..args.len() {
        let num = crate::coerce::to_number(vm, vm.root_at(saved + i))
            .inspect_err(|_| vm.pop_roots(saved))?;
        typed_array_set_f64(vm, vm.root_at(r_out).as_ptr().unwrap(), i, num);
    }
    let res = vm.root_at(r_out);
    vm.pop_roots(saved);
    Ok(res)
}
