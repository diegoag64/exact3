//! Complete ES2024 `%TypedArray%`, `%TypedArray%.prototype`, all 11 concrete TypedArray
//! constructors (`Int8Array`..`BigUint64Array`), and `ArrayBuffer.prototype` methods/getters.

use crate::builtins::BuiltinId;
use crate::collections::{SYM_ITERATOR, SYM_SPECIES, SYM_TO_STRING_TAG, symbol_to_prop_key};
use crate::descriptor::alloc_accessor_pair;
use crate::func_meta::put_own_prop_with_attrs;
use crate::object::{
    alloc_native_fn, alloc_object_with_proto, get_prop_result, js_strict_eq, set_prototype_of,
};
use crate::proxy::is_callable;
use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::string::value_to_bool;
use crate::typed_array::{
    alloc_array_buffer, alloc_resizable_array_buffer, array_buffer_max_byte_len,
    is_array_buffer_resizable, is_bigint_typed_array, is_typed_array_detached, parse_ta_index,
    typed_array_effective_byte_len, typed_array_effective_len, typed_array_elem_size,
    typed_array_get_val, typed_array_kind_from_u16, typed_array_set_val,
};
use crate::vm::Vm;
use ibex_heap::{
    ArrayBufferCell, CellHeader, CellKind, OutOfMemory, TypedArrayCell, TypedArrayKind,
};
use ibex_value::{HeapPtr32, Value};

// Bound-cap tags for `BuiltinId::TypedArrayProtoOp`
pub const TA_GET_BUFFER: u32 = 1;
pub const TA_GET_BYTE_LENGTH: u32 = 2;
pub const TA_GET_BYTE_OFFSET: u32 = 3;
pub const TA_GET_LENGTH: u32 = 4;
pub const TA_GET_TO_STRING_TAG: u32 = 5;
pub const TA_AT: u32 = 10;
pub const TA_COPY_WITHIN: u32 = 11;
pub const TA_EVERY: u32 = 12;
pub const TA_SOME: u32 = 13;
pub const TA_FILTER: u32 = 14;
pub const TA_FIND: u32 = 15;
pub const TA_FIND_INDEX: u32 = 16;
pub const TA_FIND_LAST: u32 = 17;
pub const TA_FIND_LAST_INDEX: u32 = 18;
pub const TA_FOR_EACH: u32 = 19;
pub const TA_INCLUDES: u32 = 20;
pub const TA_INDEX_OF: u32 = 21;
pub const TA_LAST_INDEX_OF: u32 = 22;
pub const TA_JOIN: u32 = 23;
pub const TA_MAP: u32 = 24;
pub const TA_REDUCE: u32 = 25;
pub const TA_REDUCE_RIGHT: u32 = 26;
pub const TA_REVERSE: u32 = 27;
pub const TA_SORT: u32 = 28;
pub const TA_KEYS: u32 = 29;
pub const TA_VALUES: u32 = 30;
pub const TA_ENTRIES: u32 = 31;
pub const TA_TO_LOCALE_STRING: u32 = 32;
pub const TA_GET_SPECIES: u32 = 33;

// Bound-cap tags for `BuiltinId::ArrayBufferProtoOp`
pub const AB_GET_BYTE_LENGTH: u32 = 1;
pub const AB_GET_DETACHED: u32 = 2;
pub const AB_SLICE: u32 = 3;
pub const AB_GET_SPECIES: u32 = 4;
pub const AB_GET_RESIZABLE: u32 = 5;
pub const AB_GET_MAX_BYTE_LENGTH: u32 = 6;
pub const AB_RESIZE: u32 = 7;
pub const AB_TRANSFER: u32 = 8;
pub const AB_TRANSFER_FIXED: u32 = 9;

fn kind_name(kind: TypedArrayKind) -> &'static str {
    match kind {
        TypedArrayKind::Uint8 => "Uint8Array",
        TypedArrayKind::Int8 => "Int8Array",
        TypedArrayKind::Uint8Clamped => "Uint8ClampedArray",
        TypedArrayKind::Int16 => "Int16Array",
        TypedArrayKind::Uint16 => "Uint16Array",
        TypedArrayKind::Int32 => "Int32Array",
        TypedArrayKind::Uint32 => "Uint32Array",
        TypedArrayKind::Float32 => "Float32Array",
        TypedArrayKind::Float64 => "Float64Array",
        TypedArrayKind::BigInt64 => "BigInt64Array",
        TypedArrayKind::BigUint64 => "BigUint64Array",
    }
}

fn def_getter(
    vm: &mut Vm,
    target: HeapPtr32,
    prop_name: &str,
    fn_name: &str,
    bid: BuiltinId,
    cap: u32,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let getter = alloc_native_fn(vm, bid as u32, fn_name, cap)?;
    let r_g = vm.push_root(Value::from_object(getter));
    let pair = alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
    let atom = vm.roots.atoms.intern(prop_name);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    let res = put_own_prop_with_attrs(vm, t_live, atom, pair, PROP_ACCESSOR | PROP_CONFIGURABLE);
    vm.pop_roots(saved);
    res
}

fn def_ta_op(
    vm: &mut Vm,
    target: HeapPtr32,
    name: &str,
    bid: BuiltinId,
    cap: u32,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let f = alloc_native_fn(vm, bid as u32, name, cap)?;
    let atom = vm.roots.atoms.intern(name);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    let res = put_own_prop_with_attrs(
        vm,
        t_live,
        atom,
        Value::from_object(f),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    );
    vm.pop_roots(saved);
    res
}

/// Wire `%TypedArray%`, `%TypedArray%.prototype`, all 11 TypedArray constructors/prototypes,
/// and `ArrayBuffer.prototype` accessors & methods.
pub fn init_typed_array_intrinsics(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let ta_proto = alloc_object_with_proto(vm, op, 40)?;
    let r_tap = vm.push_root(Value::from_object(ta_proto));

    let ta_ctor = alloc_native_fn(vm, BuiltinId::TypedArrayBaseCtor as u32, "TypedArray", 0)?;
    let r_tac = vm.push_root(Value::from_object(ta_ctor));

    let a_proto = vm.wk.prototype;
    let a_ctor = vm.roots.atoms.intern("constructor");
    let tap_v = vm.root_at(r_tap);
    put_own_prop_with_attrs(vm, vm.root_at(r_tac).as_ptr().unwrap(), a_proto, tap_v, 0)?;
    let tac_v = vm.root_at(r_tac);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_tap).as_ptr().unwrap(),
        a_ctor,
        tac_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;

    // %TypedArray% static methods & @@species
    let species_key = symbol_to_prop_key(SYM_SPECIES);
    def_getter(
        vm,
        vm.root_at(r_tac).as_ptr().unwrap(),
        &species_key,
        "get [Symbol.species]",
        BuiltinId::TypedArrayProtoOp,
        TA_GET_SPECIES,
    )?;
    def_ta_op(
        vm,
        vm.root_at(r_tac).as_ptr().unwrap(),
        "from",
        BuiltinId::TypedArrayFrom,
        0,
    )?;
    def_ta_op(
        vm,
        vm.root_at(r_tac).as_ptr().unwrap(),
        "of",
        BuiltinId::TypedArrayOf,
        0,
    )?;

    // %TypedArray%.prototype getters
    let tag_key = symbol_to_prop_key(SYM_TO_STRING_TAG);
    for (prop, fn_n, cap) in [
        ("buffer", "get buffer", TA_GET_BUFFER),
        ("byteLength", "get byteLength", TA_GET_BYTE_LENGTH),
        ("byteOffset", "get byteOffset", TA_GET_BYTE_OFFSET),
        ("length", "get length", TA_GET_LENGTH),
        (
            tag_key.as_str(),
            "get [Symbol.toStringTag]",
            TA_GET_TO_STRING_TAG,
        ),
    ] {
        let p = vm.root_at(r_tap).as_ptr().unwrap();
        def_getter(vm, p, prop, fn_n, BuiltinId::TypedArrayProtoOp, cap)?;
    }

    // %TypedArray%.prototype.toString === Array.prototype.toString per ES2024 23.2.3.30.
    {
        let a_ts = vm.roots.atoms.intern("toString");
        let arr_ts = crate::object::get_prop_by_atom(
            vm,
            Value::from_object(vm.roots.intrinsics.array_proto),
            a_ts,
        );
        let tap = vm.root_at(r_tap).as_ptr().unwrap();
        put_own_prop_with_attrs(vm, tap, a_ts, arr_ts, PROP_WRITABLE | PROP_CONFIGURABLE)?;
    }
    // %TypedArray%.prototype methods
    for (name, bid, cap) in [
        ("fill", BuiltinId::TypedArrayFill, 0),
        ("subarray", BuiltinId::TypedArraySubarray, 0),
        ("set", BuiltinId::TypedArraySet, 0),
        ("slice", BuiltinId::TypedArraySlice, 0),
        ("toSorted", BuiltinId::TypedArrayToSorted, 0),
        ("toReversed", BuiltinId::TypedArrayToReversed, 0),
        ("with", BuiltinId::TypedArrayWith, 0),
        ("at", BuiltinId::TypedArrayProtoOp, TA_AT),
        ("copyWithin", BuiltinId::TypedArrayProtoOp, TA_COPY_WITHIN),
        ("every", BuiltinId::TypedArrayProtoOp, TA_EVERY),
        ("some", BuiltinId::TypedArrayProtoOp, TA_SOME),
        ("filter", BuiltinId::TypedArrayProtoOp, TA_FILTER),
        ("find", BuiltinId::TypedArrayProtoOp, TA_FIND),
        ("findIndex", BuiltinId::TypedArrayProtoOp, TA_FIND_INDEX),
        ("findLast", BuiltinId::TypedArrayProtoOp, TA_FIND_LAST),
        (
            "findLastIndex",
            BuiltinId::TypedArrayProtoOp,
            TA_FIND_LAST_INDEX,
        ),
        ("forEach", BuiltinId::TypedArrayProtoOp, TA_FOR_EACH),
        ("includes", BuiltinId::TypedArrayProtoOp, TA_INCLUDES),
        ("indexOf", BuiltinId::TypedArrayProtoOp, TA_INDEX_OF),
        (
            "lastIndexOf",
            BuiltinId::TypedArrayProtoOp,
            TA_LAST_INDEX_OF,
        ),
        ("join", BuiltinId::TypedArrayProtoOp, TA_JOIN),
        ("map", BuiltinId::TypedArrayProtoOp, TA_MAP),
        ("reduce", BuiltinId::TypedArrayProtoOp, TA_REDUCE),
        ("reduceRight", BuiltinId::TypedArrayProtoOp, TA_REDUCE_RIGHT),
        ("reverse", BuiltinId::TypedArrayProtoOp, TA_REVERSE),
        ("sort", BuiltinId::TypedArrayProtoOp, TA_SORT),
        ("keys", BuiltinId::TypedArrayProtoOp, TA_KEYS),
        ("values", BuiltinId::TypedArrayProtoOp, TA_VALUES),
        ("entries", BuiltinId::TypedArrayProtoOp, TA_ENTRIES),
        (
            "toLocaleString",
            BuiltinId::TypedArrayProtoOp,
            TA_TO_LOCALE_STRING,
        ),
        ("toString", BuiltinId::ArrayToString, 0),
    ] {
        let p = vm.root_at(r_tap).as_ptr().unwrap();
        def_ta_op(vm, p, name, bid, cap)?;
    }
    let iter_key = symbol_to_prop_key(SYM_ITERATOR);
    let a_values = vm.roots.atoms.intern("values");
    let tap_live = vm.root_at(r_tap);
    let values_fn = crate::object::get_prop_by_atom(vm, tap_live, a_values);
    let a_iter = vm.roots.atoms.intern(&iter_key);
    let tap_p = vm.root_at(r_tap).as_ptr().unwrap();
    put_own_prop_with_attrs(
        vm,
        tap_p,
        a_iter,
        values_fn,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;

    // Link existing 3 intrinsic TypedArray prototypes (`Uint8Array`, `Int32Array`, `Float64Array`)
    // to inherit from `%TypedArray%.prototype`.
    let tap_p = vm.root_at(r_tap).as_ptr().unwrap();
    let _ = set_prototype_of(vm, vm.roots.intrinsics.uint8_array_proto, tap_p);
    let tap_p = vm.root_at(r_tap).as_ptr().unwrap();
    let _ = set_prototype_of(vm, vm.roots.intrinsics.int32_array_proto, tap_p);
    let tap_p = vm.root_at(r_tap).as_ptr().unwrap();
    let _ = set_prototype_of(vm, vm.roots.intrinsics.float64_array_proto, tap_p);

    // Wire all 11 concrete TypedArray constructors & their distinct prototypes.
    let specs: [(&str, BuiltinId, TypedArrayKind); 11] = [
        (
            "Uint8Array",
            BuiltinId::Uint8ArrayCtor,
            TypedArrayKind::Uint8,
        ),
        ("Int8Array", BuiltinId::Int8ArrayCtor, TypedArrayKind::Int8),
        (
            "Uint8ClampedArray",
            BuiltinId::Uint8ClampedArrayCtor,
            TypedArrayKind::Uint8Clamped,
        ),
        (
            "Int16Array",
            BuiltinId::Int16ArrayCtor,
            TypedArrayKind::Int16,
        ),
        (
            "Uint16Array",
            BuiltinId::Uint16ArrayCtor,
            TypedArrayKind::Uint16,
        ),
        (
            "Int32Array",
            BuiltinId::Int32ArrayCtor,
            TypedArrayKind::Int32,
        ),
        (
            "Uint32Array",
            BuiltinId::Uint32ArrayCtor,
            TypedArrayKind::Uint32,
        ),
        (
            "Float32Array",
            BuiltinId::Float32ArrayCtor,
            TypedArrayKind::Float32,
        ),
        (
            "Float64Array",
            BuiltinId::Float64ArrayCtor,
            TypedArrayKind::Float64,
        ),
        (
            "BigInt64Array",
            BuiltinId::BigInt64ArrayCtor,
            TypedArrayKind::BigInt64,
        ),
        (
            "BigUint64Array",
            BuiltinId::BigUint64ArrayCtor,
            TypedArrayKind::BigUint64,
        ),
    ];

    let a_bpe = vm.roots.atoms.intern("BYTES_PER_ELEMENT");
    for (name, ctor_bid, kind) in specs {
        let tap_p = vm.root_at(r_tap).as_ptr().unwrap();
        let proto = match kind {
            TypedArrayKind::Uint8 => vm.roots.intrinsics.uint8_array_proto,
            TypedArrayKind::Int32 => vm.roots.intrinsics.int32_array_proto,
            TypedArrayKind::Float64 => vm.roots.intrinsics.float64_array_proto,
            _ => alloc_object_with_proto(vm, tap_p, 4)?,
        };
        let r_p = vm.push_root(Value::from_object(proto));
        let ctor = alloc_native_fn(vm, ctor_bid as u32, name, 0)?;
        let r_c = vm.push_root(Value::from_object(ctor));
        // Ctor.[[Prototype]] = %TypedArray%
        let tac_p = vm.root_at(r_tac).as_ptr().unwrap();
        let _ = set_prototype_of(vm, vm.root_at(r_c).as_ptr().unwrap(), tac_p);

        let bpe = Value::from_f64(typed_array_elem_size(kind) as f64);
        let c_p = vm.root_at(r_c).as_ptr().unwrap();
        let p_v = vm.root_at(r_p);
        put_own_prop_with_attrs(vm, c_p, a_proto, p_v, 0)?;
        put_own_prop_with_attrs(vm, vm.root_at(r_c).as_ptr().unwrap(), a_bpe, bpe, 0)?;

        let c_v = vm.root_at(r_c);
        put_own_prop_with_attrs(
            vm,
            vm.root_at(r_p).as_ptr().unwrap(),
            a_ctor,
            c_v,
            PROP_WRITABLE | PROP_CONFIGURABLE,
        )?;
        put_own_prop_with_attrs(vm, vm.root_at(r_p).as_ptr().unwrap(), a_bpe, bpe, 0)?;

        // Register intrinsic shortcuts & hidden per-kind prototype/ctor table on `array_buffer_proto`.
        let c_ptr = vm.root_at(r_c).as_ptr().unwrap();
        let ctor_slot_key = format!("\0#ta_c_{}", kind as u16);
        let ctor_slot_atom = vm.roots.atoms.intern(&ctor_slot_key);
        let abp = vm.roots.intrinsics.array_buffer_proto;
        let c_v_slot = vm.root_at(r_c);
        put_own_prop_with_attrs(vm, abp, ctor_slot_atom, c_v_slot, 0)?;
        match kind {
            TypedArrayKind::Uint8 => vm.roots.intrinsics.uint8_array_ctor = c_ptr,
            TypedArrayKind::Int32 => vm.roots.intrinsics.int32_array_ctor = c_ptr,
            TypedArrayKind::Float64 => vm.roots.intrinsics.float64_array_ctor = c_ptr,
            _ => {
                let slot_key = format!("\0#ta_p_{}", kind as u16);
                let slot_atom = vm.roots.atoms.intern(&slot_key);
                let abp = vm.roots.intrinsics.array_buffer_proto;
                let p_v = vm.root_at(r_p);
                put_own_prop_with_attrs(vm, abp, slot_atom, p_v, 0)?;
            }
        }
        let g_atom = vm.roots.atoms.intern(name);
        let g_obj = vm.roots.intrinsics.global_obj;
        let c_v = vm.root_at(r_c);
        put_own_prop_with_attrs(vm, g_obj, g_atom, c_v, PROP_WRITABLE | PROP_CONFIGURABLE)?;
        vm.pop_roots(r_p);
    }

    // Wire `ArrayBuffer.prototype` (`byteLength`, `detached`, `resizable`, `maxByteLength`, `slice`, `resize`, `transfer`, `transferToFixedLength`, `[Symbol.toStringTag]`)
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_getter(
        vm,
        abp,
        "byteLength",
        "get byteLength",
        BuiltinId::ArrayBufferProtoOp,
        AB_GET_BYTE_LENGTH,
    )?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_getter(
        vm,
        abp,
        "detached",
        "get detached",
        BuiltinId::ArrayBufferProtoOp,
        AB_GET_DETACHED,
    )?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_getter(
        vm,
        abp,
        "resizable",
        "get resizable",
        BuiltinId::ArrayBufferProtoOp,
        AB_GET_RESIZABLE,
    )?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_getter(
        vm,
        abp,
        "maxByteLength",
        "get maxByteLength",
        BuiltinId::ArrayBufferProtoOp,
        AB_GET_MAX_BYTE_LENGTH,
    )?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_ta_op(vm, abp, "slice", BuiltinId::ArrayBufferProtoOp, AB_SLICE)?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_ta_op(vm, abp, "resize", BuiltinId::ArrayBufferProtoOp, AB_RESIZE)?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_ta_op(
        vm,
        abp,
        "transfer",
        BuiltinId::ArrayBufferProtoOp,
        AB_TRANSFER,
    )?;
    let abp = vm.roots.intrinsics.array_buffer_proto;
    def_ta_op(
        vm,
        abp,
        "transferToFixedLength",
        BuiltinId::ArrayBufferProtoOp,
        AB_TRANSFER_FIXED,
    )?;
    let ab_tag = vm.alloc_ascii(b"ArrayBuffer")?;
    let a_tag = vm.roots.atoms.intern(&tag_key);
    let abp = vm.roots.intrinsics.array_buffer_proto;
    put_own_prop_with_attrs(
        vm,
        abp,
        a_tag,
        Value::from_string(ab_tag),
        PROP_CONFIGURABLE,
    )?;

    vm.pop_roots(r_tap);
    Ok(())
}

/// Resolve `TypedArrayKind` from a constructor `Value` (for inherited `%TypedArray%.from`/`of`).
pub fn kind_from_ctor(vm: &Vm, ctor: Value) -> Option<TypedArrayKind> {
    if !ctor.is_object() {
        return None;
    }
    let ptr = ctor.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::NativeFn) {
        return None;
    }
    match BuiltinId::from_u32(hdr.extra) {
        BuiltinId::Uint8ArrayCtor => Some(TypedArrayKind::Uint8),
        BuiltinId::Int8ArrayCtor => Some(TypedArrayKind::Int8),
        BuiltinId::Uint8ClampedArrayCtor => Some(TypedArrayKind::Uint8Clamped),
        BuiltinId::Int16ArrayCtor => Some(TypedArrayKind::Int16),
        BuiltinId::Uint16ArrayCtor => Some(TypedArrayKind::Uint16),
        BuiltinId::Int32ArrayCtor => Some(TypedArrayKind::Int32),
        BuiltinId::Uint32ArrayCtor => Some(TypedArrayKind::Uint32),
        BuiltinId::Float32ArrayCtor => Some(TypedArrayKind::Float32),
        BuiltinId::Float64ArrayCtor => Some(TypedArrayKind::Float64),
        BuiltinId::BigInt64ArrayCtor => Some(TypedArrayKind::BigInt64),
        BuiltinId::BigUint64ArrayCtor => Some(TypedArrayKind::BigUint64),
        _ => None,
    }
}

fn require_ta(vm: &mut Vm, this_val: Value) -> Result<(HeapPtr32, TypedArrayKind), Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Method called on non-TypedArray"));
    }
    let ptr = this_val.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::TypedArray) {
        return Err(vm.make_type_error("Method called on non-TypedArray"));
    }
    let kind = typed_array_kind_from_u16(hdr.aux()).unwrap_or(TypedArrayKind::Uint8);
    Ok((ptr, kind))
}

fn require_ta_not_detached(
    vm: &mut Vm,
    this_val: Value,
) -> Result<(HeapPtr32, TypedArrayKind, usize), Value> {
    let (ptr, kind) = require_ta(vm, this_val)?;
    let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
    if is_typed_array_detached(vm, ta) {
        return Err(vm.make_type_error("Cannot perform operation on a detached TypedArray"));
    }
    let len = typed_array_effective_len(vm, ta);
    Ok((ptr, kind, len))
}

fn rel_idx(vm: &mut Vm, arg: Option<Value>, default: i64, len: i64) -> Result<usize, Value> {
    let Some(v) = arg else {
        return Ok(default.clamp(0, len) as usize);
    };
    if v.is_undefined() {
        return Ok(default.clamp(0, len) as usize);
    }
    let n = crate::coerce::to_number(vm, v)?;
    if n.is_nan() {
        return Ok(0);
    }
    if n == f64::INFINITY {
        return Ok(len as usize);
    }
    if n == f64::NEG_INFINITY {
        return Ok(0);
    }
    let k = n.trunc() as i64;
    Ok(if k < 0 { (len + k).max(0) } else { k.min(len) } as usize)
}

/// Dispatch all `BuiltinId::TypedArrayProtoOp` getters & methods.
pub fn dispatch_ta_proto_op(
    vm: &mut Vm,
    op: u32,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if op == TA_GET_SPECIES {
        return Ok(this_val);
    }
    if op == TA_GET_TO_STRING_TAG {
        if !this_val.is_object() {
            return Ok(Value::UNDEFINED);
        }
        let ptr = this_val.as_ptr().unwrap();
        let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
        if hdr.kind() != Some(CellKind::TypedArray) {
            return Ok(Value::UNDEFINED);
        }
        let kind = typed_array_kind_from_u16(hdr.aux()).unwrap_or(TypedArrayKind::Uint8);
        let s = vm
            .alloc_ascii(kind_name(kind).as_bytes())
            .map_err(|_| vm.make_range_error("Out of memory"))?;
        return Ok(Value::from_string(s));
    }
    if matches!(
        op,
        TA_GET_BUFFER | TA_GET_BYTE_LENGTH | TA_GET_BYTE_OFFSET | TA_GET_LENGTH
    ) {
        let (ptr, _) = require_ta(vm, this_val)?;
        let ta = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) };
        let detached = is_typed_array_detached(vm, ta);
        return Ok(match op {
            TA_GET_BUFFER => Value::from_object(ta.buffer),
            TA_GET_BYTE_LENGTH => Value::from_f64(if detached {
                0.0
            } else {
                typed_array_effective_byte_len(vm, ta) as f64
            }),
            TA_GET_BYTE_OFFSET => {
                Value::from_f64(if detached { 0.0 } else { ta.byte_offset as f64 })
            }
            _ => Value::from_f64(if detached {
                0.0
            } else {
                typed_array_effective_len(vm, ta) as f64
            }),
        });
    }

    let (ptr, kind, len) = require_ta_not_detached(vm, this_val)?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(Value::from_object(ptr));
    let h_args = scope.root_slice(args);

    match op {
        TA_AT => {
            let arg0 = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            let n = crate::coerce::to_number(scope.vm(), arg0)?;
            let k = if n.is_nan() {
                0i64
            } else if n.is_infinite() {
                return Ok(Value::UNDEFINED);
            } else {
                n.trunc() as i64
            };
            let idx = if k < 0 { len as i64 + k } else { k };
            if idx < 0 || idx >= len as i64 {
                return Ok(Value::UNDEFINED);
            }
            let p = scope.get_ptr(h_this);
            typed_array_get_val(scope.vm(), p, idx as usize)
        }
        TA_COPY_WITHIN => {
            let a0 = scope.slice_get_opt(h_args, 0);
            let a1 = scope.slice_get_opt(h_args, 1);
            let a2 = scope.slice_get_opt(h_args, 2);
            let to = rel_idx(scope.vm(), a0, 0, len as i64)?;
            let from = rel_idx(scope.vm(), a1, 0, len as i64)?;
            let end = rel_idx(scope.vm(), a2, len as i64, len as i64)?;
            let p = scope.get_ptr(h_this);
            let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
            if is_typed_array_detached(scope.vm_ref(), ta) {
                return Err(scope.vm().make_type_error("TypedArray buffer detached"));
            }
            let cur_len = typed_array_effective_len(scope.vm_ref(), ta);
            let count = end
                .saturating_sub(from)
                .min(len.saturating_sub(to))
                .min(cur_len.saturating_sub(from))
                .min(cur_len.saturating_sub(to));
            if count > 0 {
                let es = typed_array_elem_size(kind);
                unsafe {
                    core::ptr::copy(
                        ta.data_ptr.add(from * es),
                        ta.data_ptr.add(to * es),
                        count * es,
                    );
                }
            }
            Ok(scope.get(h_this))
        }
        TA_EVERY | TA_SOME | TA_FOR_EACH | TA_FIND | TA_FIND_INDEX | TA_FIND_LAST
        | TA_FIND_LAST_INDEX => {
            let cb = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            if !is_callable(scope.vm_ref(), cb) {
                return Err(scope.vm().make_type_error("Callback is not a function"));
            }
            let h_cb = scope.root(cb);
            let this_arg = scope.slice_get_opt(h_args, 1).unwrap_or(Value::UNDEFINED);
            let h_ta = scope.root(this_arg);
            let reverse = matches!(op, TA_FIND_LAST | TA_FIND_LAST_INDEX);
            for step in 0..len {
                let i = if reverse { len - 1 - step } else { step };
                let p = scope.get_ptr(h_this);
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                let h_el = scope.root(elem);
                let (cb_v, ta_v, this_v) = (scope.get(h_cb), scope.get(h_ta), scope.get(h_this));
                let r = scope.vm().call_value(
                    cb_v,
                    ta_v,
                    &[elem, Value::from_f64(i as f64), this_v],
                )?;
                let truthy = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), r) };
                match op {
                    TA_EVERY if !truthy => return Ok(Value::FALSE),
                    TA_SOME if truthy => return Ok(Value::TRUE),
                    TA_FIND | TA_FIND_LAST if truthy => return Ok(scope.get(h_el)),
                    TA_FIND_INDEX | TA_FIND_LAST_INDEX if truthy => {
                        return Ok(Value::from_f64(i as f64));
                    }
                    _ => {}
                }
            }
            Ok(match op {
                TA_EVERY => Value::TRUE,
                TA_SOME => Value::FALSE,
                TA_FIND_INDEX | TA_FIND_LAST_INDEX => Value::from_f64(-1.0),
                _ => Value::UNDEFINED,
            })
        }
        TA_FILTER => {
            let cb = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            if !is_callable(scope.vm_ref(), cb) {
                return Err(scope.vm().make_type_error("Callback is not a function"));
            }
            let h_cb = scope.root(cb);
            let this_arg = scope.slice_get_opt(h_args, 1).unwrap_or(Value::UNDEFINED);
            let h_ta = scope.root(this_arg);
            let mut kept = Vec::new();
            for i in 0..len {
                let p = scope.get_ptr(h_this);
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                let h_el = scope.root(elem);
                let (cb_v, ta_v, this_v) = (scope.get(h_cb), scope.get(h_ta), scope.get(h_this));
                let r = scope.vm().call_value(
                    cb_v,
                    ta_v,
                    &[elem, Value::from_f64(i as f64), this_v],
                )?;
                if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), r) } {
                    kept.push(h_el);
                }
            }
            let this_v = scope.get(h_this);
            let out = typed_array_species_create(
                scope.vm(),
                this_v,
                &[Value::from_f64(kept.len() as f64)],
            )?;
            let h_out = scope.root(out);
            for (i, h_el) in kept.into_iter().enumerate() {
                let v = scope.get(h_el);
                let op_p = scope.get_ptr(h_out);
                typed_array_set_val(scope.vm(), op_p, i, v)?;
            }
            Ok(scope.get(h_out))
        }
        TA_MAP => {
            let cb = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            if !is_callable(scope.vm_ref(), cb) {
                return Err(scope.vm().make_type_error("Callback is not a function"));
            }
            let h_cb = scope.root(cb);
            let this_arg = scope.slice_get_opt(h_args, 1).unwrap_or(Value::UNDEFINED);
            let h_ta = scope.root(this_arg);
            let this_v = scope.get(h_this);
            let out =
                typed_array_species_create(scope.vm(), this_v, &[Value::from_f64(len as f64)])?;
            let h_out = scope.root(out);
            for i in 0..len {
                let p = scope.get_ptr(h_this);
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                let (cb_v, ta_v, this_v) = (scope.get(h_cb), scope.get(h_ta), scope.get(h_this));
                let mapped = scope.vm().call_value(
                    cb_v,
                    ta_v,
                    &[elem, Value::from_f64(i as f64), this_v],
                )?;
                let op_p = scope.get_ptr(h_out);
                typed_array_set_val(scope.vm(), op_p, i, mapped)?;
            }
            Ok(scope.get(h_out))
        }
        TA_REDUCE | TA_REDUCE_RIGHT => {
            let cb = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            if !is_callable(scope.vm_ref(), cb) {
                return Err(scope.vm().make_type_error("Callback is not a function"));
            }
            let h_cb = scope.root(cb);
            let has_init = scope.slice_len(h_args) >= 2;
            if len == 0 && !has_init {
                return Err(scope
                    .vm()
                    .make_type_error("Reduce of empty TypedArray with no initial value"));
            }
            let reverse = op == TA_REDUCE_RIGHT;
            let (init_val, start_step) = if has_init {
                (scope.slice_get(h_args, 1), 0usize)
            } else {
                let first_idx = if reverse { len - 1 } else { 0 };
                let p = scope.get_ptr(h_this);
                (typed_array_get_val(scope.vm(), p, first_idx)?, 1usize)
            };
            let h_acc = scope.root(init_val);
            for step in start_step..len {
                let i = if reverse { len - 1 - step } else { step };
                let p = scope.get_ptr(h_this);
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                let (cb_v, acc_v, this_v) = (scope.get(h_cb), scope.get(h_acc), scope.get(h_this));
                let next = scope.vm().call_value(
                    cb_v,
                    Value::UNDEFINED,
                    &[acc_v, elem, Value::from_f64(i as f64), this_v],
                )?;
                scope.set(h_acc, next);
            }
            Ok(scope.get(h_acc))
        }
        TA_INCLUDES | TA_INDEX_OF => {
            if len == 0 {
                return Ok(if op == TA_INCLUDES {
                    Value::FALSE
                } else {
                    Value::from_f64(-1.0)
                });
            }
            let search = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            let h_search = scope.root(search);
            let from_arg = scope.slice_get_opt(h_args, 1);
            let from = rel_idx(scope.vm(), from_arg, 0, len as i64)?;
            for i in from..len {
                let p = scope.get_ptr(h_this);
                if op == TA_INDEX_OF {
                    let ta_r =
                        unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
                    if i >= typed_array_effective_len(scope.vm_ref(), ta_r) {
                        continue;
                    }
                }
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                let sv = scope.get(h_search);
                let eq = if op == TA_INCLUDES {
                    crate::collections::same_value_zero(scope.vm_ref(), elem, sv)
                } else {
                    js_strict_eq(scope.vm_ref(), elem, sv)
                };
                if eq {
                    return Ok(if op == TA_INCLUDES {
                        Value::TRUE
                    } else {
                        Value::from_f64(i as f64)
                    });
                }
            }
            Ok(if op == TA_INCLUDES {
                Value::FALSE
            } else {
                Value::from_f64(-1.0)
            })
        }
        TA_LAST_INDEX_OF => {
            if len == 0 {
                return Ok(Value::from_f64(-1.0));
            }
            let search = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            let h_search = scope.root(search);
            let k_signed: i64 = if scope.slice_len(h_args) >= 2 {
                let fv = scope.slice_get(h_args, 1);
                let n = crate::coerce::to_number(scope.vm(), fv)?;
                if n.is_nan() {
                    0
                } else if n == f64::INFINITY {
                    (len - 1) as i64
                } else if n == f64::NEG_INFINITY {
                    return Ok(Value::from_f64(-1.0));
                } else {
                    let t = n.trunc() as i64;
                    if t >= 0 {
                        t.min((len - 1) as i64)
                    } else {
                        len as i64 + t
                    }
                }
            } else {
                (len - 1) as i64
            };
            if k_signed < 0 {
                return Ok(Value::from_f64(-1.0));
            }
            for i in (0..=k_signed as usize).rev() {
                let p = scope.get_ptr(h_this);
                let ta_r =
                    unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
                if i >= typed_array_effective_len(scope.vm_ref(), ta_r) {
                    continue;
                }
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                let sv = scope.get(h_search);
                if js_strict_eq(scope.vm_ref(), elem, sv) {
                    return Ok(Value::from_f64(i as f64));
                }
            }
            Ok(Value::from_f64(-1.0))
        }
        TA_JOIN => {
            let sep = match scope.slice_get_opt(h_args, 0) {
                Some(v) if !v.is_undefined() => crate::coerce::to_string_val(scope.vm(), v)?,
                _ => ",".to_owned(),
            };
            let mut out = String::new();
            for i in 0..len {
                if i > 0 {
                    out.push_str(&sep);
                }
                let p = scope.get_ptr(h_this);
                let cur_len = {
                    let ta =
                        unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
                    typed_array_effective_len(scope.vm_ref(), ta)
                };
                if i < cur_len {
                    let elem = typed_array_get_val(scope.vm(), p, i)?;
                    if !elem.is_undefined() && !elem.is_null() {
                        out.push_str(&crate::coerce::to_string_val(scope.vm(), elem)?);
                    }
                }
            }
            let sp = scope
                .vm()
                .alloc_str(&out)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        TA_TO_LOCALE_STRING => {
            let a_tls = scope.vm().roots.atoms.intern("toLocaleString");
            let mut out = String::new();
            for i in 0..len {
                if i > 0 {
                    out.push(',');
                }
                let p = scope.get_ptr(h_this);
                let cur_len = {
                    let ta =
                        unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
                    typed_array_effective_len(scope.vm_ref(), ta)
                };
                if i >= cur_len {
                    continue;
                }
                let elem = typed_array_get_val(scope.vm(), p, i)?;
                if elem.is_undefined() || elem.is_null() {
                    continue;
                }
                let h_el = scope.root(elem);
                let tls_fn = get_prop_result(scope.vm(), elem, a_tls, None)?;
                let el_v = scope.get(h_el);
                let mut call_args = Vec::with_capacity(scope.slice_len(h_args));
                for j in 0..scope.slice_len(h_args) {
                    call_args.push(scope.slice_get(h_args, j));
                }
                let res = scope.vm().call_value(tls_fn, el_v, &call_args)?;
                out.push_str(&crate::coerce::to_string_val(scope.vm(), res)?);
            }
            let sp = scope
                .vm()
                .alloc_str(&out)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        TA_REVERSE => {
            let p = scope.get_ptr(h_this);
            let ta = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(p) as *const TypedArrayCell) };
            let es = typed_array_elem_size(kind);
            let mut tmp = [0u8; 8];
            for i in 0..(len / 2) {
                let j = len - 1 - i;
                unsafe {
                    core::ptr::copy_nonoverlapping(ta.data_ptr.add(i * es), tmp.as_mut_ptr(), es);
                    core::ptr::copy_nonoverlapping(
                        ta.data_ptr.add(j * es),
                        ta.data_ptr.add(i * es),
                        es,
                    );
                    core::ptr::copy_nonoverlapping(tmp.as_ptr(), ta.data_ptr.add(j * es), es);
                }
            }
            Ok(scope.get(h_this))
        }
        TA_SORT => {
            let cmp = scope.slice_get_opt(h_args, 0).unwrap_or(Value::UNDEFINED);
            if !cmp.is_undefined() && !is_callable(scope.vm_ref(), cmp) {
                return Err(scope.vm().make_type_error(
                    "The comparison function must be either a function or undefined",
                ));
            }
            let h_cmp = scope.root(cmp);
            let mut vals = Vec::with_capacity(len);
            for i in 0..len {
                let p = scope.get_ptr(h_this);
                vals.push(typed_array_get_val(scope.vm(), p, i)?);
            }
            let h_vals = scope.root_slice(&vals);
            let mut order: Vec<usize> = (0..len).collect();
            if cmp.is_undefined() {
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
                // Stable merge sort with JS comparator
                let mut scratch = vec![0usize; len];
                let mut width = 1usize;
                while width < len {
                    let mut left = 0usize;
                    while left < len {
                        let mid = (left + width).min(len);
                        let right = (left + 2 * width).min(len);
                        let (mut l, mut r, mut out_i) = (left, mid, left);
                        while l < mid && r < right {
                            let va = scope.slice_get(h_vals, order[l]);
                            let vb = scope.slice_get(h_vals, order[r]);
                            let cf = scope.get(h_cmp);
                            let res = scope.vm().call_value(cf, Value::UNDEFINED, &[va, vb])?;
                            let n = crate::coerce::to_number(scope.vm(), res)?;
                            if n > 0.0 {
                                scratch[out_i] = order[r];
                                r += 1;
                            } else {
                                scratch[out_i] = order[l];
                                l += 1;
                            }
                            out_i += 1;
                        }
                        while l < mid {
                            scratch[out_i] = order[l];
                            l += 1;
                            out_i += 1;
                        }
                        while r < right {
                            scratch[out_i] = order[r];
                            r += 1;
                            out_i += 1;
                        }
                        order[left..right].copy_from_slice(&scratch[left..right]);
                        left += 2 * width;
                    }
                    width *= 2;
                }
            }
            for (dst_i, &src_i) in order.iter().enumerate() {
                let v = scope.slice_get(h_vals, src_i);
                let p = scope.get_ptr(h_this);
                typed_array_set_val(scope.vm(), p, dst_i, v)?;
            }
            Ok(scope.get(h_this))
        }
        TA_KEYS | TA_VALUES | TA_ENTRIES => {
            let iter_kind = match op {
                TA_KEYS => crate::vm::IterKind::ArrayKeys,
                TA_VALUES => crate::vm::IterKind::ArrayValues,
                _ => crate::vm::IterKind::ArrayEntries,
            };
            let tv = scope.get(h_this);
            crate::collections::make_iterator_obj(scope.vm(), iter_kind, tv)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

/// Dispatch `ArrayBuffer.prototype` getters and `slice`.
pub fn dispatch_ab_proto_op(
    vm: &mut Vm,
    op: u32,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if op == AB_GET_SPECIES {
        return Ok(this_val);
    }
    if !this_val.is_object() {
        return Err(vm.make_type_error("Method called on non-ArrayBuffer"));
    }
    let ptr = this_val.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::ArrayBuffer) {
        return Err(vm.make_type_error("Method called on non-ArrayBuffer"));
    }
    let ab = unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const ArrayBufferCell) };
    let detached = ab.data_ptr.is_null();
    match op {
        AB_GET_BYTE_LENGTH => Ok(Value::from_f64(if detached {
            0.0
        } else {
            hdr.extra as f64
        })),
        AB_GET_DETACHED => Ok(Value::from_bool(detached)),
        AB_GET_RESIZABLE => Ok(Value::from_bool(is_array_buffer_resizable(ab))),
        AB_GET_MAX_BYTE_LENGTH => Ok(Value::from_f64(array_buffer_max_byte_len(ab) as f64)),
        AB_RESIZE => {
            if !is_array_buffer_resizable(ab) {
                return Err(vm.make_type_error("ArrayBuffer is not resizable"));
            }
            let saved = vm.push_root(this_val);
            let new_len = parse_ta_index(
                vm,
                args.first().copied().unwrap_or(Value::UNDEFINED),
                "Invalid ArrayBuffer resize length",
            )
            .inspect_err(|_| vm.pop_roots(saved))?;
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            vm.pop_roots(saved);
            let ab_mut = unsafe { &mut *(vm.heap.ptr_to_raw(p_live) as *mut ArrayBufferCell) };
            if ab_mut.data_ptr.is_null() {
                return Err(vm.make_type_error("Cannot resize a detached ArrayBuffer"));
            }
            let max_len = ab_mut.pad as usize;
            if new_len > max_len {
                return Err(vm.make_range_error("ArrayBuffer resize length exceeds maxByteLength"));
            }
            let old_len = ab_mut.header.extra as usize;
            if new_len < old_len {
                unsafe {
                    core::ptr::write_bytes(ab_mut.data_ptr.add(new_len), 0, old_len - new_len);
                }
            }
            ab_mut.header.extra = new_len as u32;
            Ok(Value::UNDEFINED)
        }
        AB_TRANSFER | AB_TRANSFER_FIXED => {
            let preserve_resizable = op == AB_TRANSFER;
            let saved = vm.push_root(this_val);
            let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
            let new_len_opt = if arg0.is_undefined() {
                None
            } else {
                Some(
                    parse_ta_index(vm, arg0, "Invalid ArrayBuffer transfer length")
                        .inspect_err(|_| vm.pop_roots(saved))?,
                )
            };
            let p_live = vm.root_at(saved).as_ptr().unwrap();
            let (is_det, old_len, was_resiz, old_max) = unsafe {
                let c = &*(vm.heap.ptr_to_raw(p_live) as *const ArrayBufferCell);
                (
                    c.data_ptr.is_null(),
                    c.header.extra as usize,
                    is_array_buffer_resizable(c),
                    c.pad as usize,
                )
            };
            if is_det {
                vm.pop_roots(saved);
                return Err(vm.make_type_error("Cannot transfer a detached ArrayBuffer"));
            }
            let new_len = new_len_opt.unwrap_or(old_len);
            let new_ab = if preserve_resizable && was_resiz {
                if new_len > old_max {
                    vm.pop_roots(saved);
                    return Err(vm.make_range_error("Transfer byte length exceeds maxByteLength"));
                }
                alloc_resizable_array_buffer(vm, new_len, old_max)
            } else {
                alloc_array_buffer(vm, new_len)
            }
            .map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("Out of memory")
            })?;
            let src_ptr = vm.root_at(saved).as_ptr().unwrap();
            vm.pop_roots(saved);
            let copy_len = old_len.min(new_len);
            if copy_len > 0 {
                unsafe {
                    let src_ab = &*(vm.heap.ptr_to_raw(src_ptr) as *const ArrayBufferCell);
                    let dst_ab = &*(vm.heap.ptr_to_raw(new_ab) as *const ArrayBufferCell);
                    if !src_ab.data_ptr.is_null() && !dst_ab.data_ptr.is_null() {
                        core::ptr::copy_nonoverlapping(src_ab.data_ptr, dst_ab.data_ptr, copy_len);
                    }
                }
            }
            let _ = vm.detach_array_buffer(Value::from_object(src_ptr));
            Ok(Value::from_object(new_ab))
        }
        AB_SLICE => {
            if detached {
                return Err(vm.make_type_error("Cannot slice a detached ArrayBuffer"));
            }
            let len = hdr.extra as i64;
            let mut scope = vm.root_scope();
            let h_this = scope.root(this_val);
            let h_a0 = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
            let h_a1 = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
            let a0 = if args.is_empty() {
                None
            } else {
                Some(scope.get(h_a0))
            };
            let start = rel_idx(scope.vm(), a0, 0, len)?;
            let a1 = if args.len() < 2 {
                None
            } else {
                Some(scope.get(h_a1))
            };
            let end = rel_idx(scope.vm(), a1, len, len)?;
            let new_len = end.saturating_sub(start);
            let def_ctor = Value::from_object(scope.vm_ref().roots.intrinsics.array_buffer_ctor);
            let tv = scope.get(h_this);
            let ctor = crate::promise_comb::species_constructor(scope.vm(), tv, def_ctor)?;
            let out_val =
                if ctor == Value::from_object(scope.vm_ref().roots.intrinsics.array_buffer_ctor) {
                    let p = alloc_array_buffer(scope.vm(), new_len)
                        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
                    Value::from_object(p)
                } else {
                    crate::func_meta::construct_value(
                        scope.vm(),
                        ctor,
                        ctor,
                        &[Value::from_f64(new_len as f64)],
                    )?
                };
            let h_out = scope.root(out_val);
            let Some(out_ab) = out_val.as_ptr().filter(|_| out_val.is_object()) else {
                return Err(scope
                    .vm()
                    .make_type_error("Species constructor did not return an ArrayBuffer"));
            };
            let out_hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(out_ab) as *const CellHeader) };
            if out_hdr.kind() != Some(CellKind::ArrayBuffer) {
                return Err(scope
                    .vm()
                    .make_type_error("Species constructor did not return an ArrayBuffer"));
            }
            let dst_ab =
                unsafe { &*(scope.vm_ref().heap.ptr_to_raw(out_ab) as *const ArrayBufferCell) };
            if dst_ab.data_ptr.is_null() {
                return Err(scope
                    .vm()
                    .make_type_error("Species constructor returned a detached ArrayBuffer"));
            }
            let src_ptr = scope.get_ptr(h_this);
            if out_ab == src_ptr {
                return Err(scope
                    .vm()
                    .make_type_error("Species constructor returned the same ArrayBuffer"));
            }
            if (dst_ab.header.extra as usize) < new_len {
                return Err(scope.vm().make_type_error(
                    "Species constructor returned an ArrayBuffer that is too small",
                ));
            }
            let src_ab =
                unsafe { &*(scope.vm_ref().heap.ptr_to_raw(src_ptr) as *const ArrayBufferCell) };
            if src_ab.data_ptr.is_null() {
                return Err(scope
                    .vm()
                    .make_type_error("Cannot slice a detached ArrayBuffer"));
            }
            let cur_src_len = src_ab.header.extra as usize;
            let avail = cur_src_len.saturating_sub(start);
            let copy_len = new_len.min(avail);
            if copy_len > 0 {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        src_ab.data_ptr.add(start),
                        dst_ab.data_ptr,
                        copy_len,
                    );
                }
            }
            Ok(scope.get(h_out))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

/// Generic ES2024 `%TypedArray%.from(source, mapfn?, thisArg?)` supporting subclasses & custom ctors.
pub fn builtin_ta_from_generic(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if !crate::func_meta::is_constructor_value(vm, this_val) {
        return Err(vm.make_type_error("TypedArray.from requires a constructor"));
    }
    let source = args.first().copied().unwrap_or(Value::UNDEFINED);
    let mapfn = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let this_arg = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let has_map = !mapfn.is_undefined();
    if has_map && !is_callable(vm, mapfn) {
        return Err(vm.make_type_error("TypedArray.from mapfn is not callable"));
    }
    let mut scope = vm.root_scope();
    let h_ctor = scope.root(this_val);
    let h_src = scope.root(source);
    let h_map = scope.root(mapfn);
    let h_ta = scope.root(this_arg);
    let iter_key = symbol_to_prop_key(SYM_ITERATOR);
    let a_iter = scope.vm().roots.atoms.intern(&iter_key);
    let src_v = scope.get(h_src);
    let iter_m = if src_v.is_null() || src_v.is_undefined() {
        return Err(scope
            .vm()
            .make_type_error("Cannot convert undefined or null to object"));
    } else {
        crate::object::get_prop_result(scope.vm(), src_v, a_iter, None)?
    };
    let elems = if !iter_m.is_undefined() && !iter_m.is_null() {
        let sv = scope.get(h_src);
        crate::collections::collect_iterable_with_method(scope.vm(), sv, iter_m)?
    } else {
        let sv = scope.get(h_src);
        let len = crate::array_generic::to_length(scope.vm(), sv)? as usize;
        let mut out = Vec::with_capacity(len.min(1024));
        for i in 0..len {
            let sv = scope.get(h_src);
            out.push(crate::array_generic::elem_get(scope.vm(), sv, i as u64)?);
        }
        out
    };
    let h_elems = scope.root_slice(&elems);
    let len = scope.slice_len(h_elems);
    let ctor = scope.get(h_ctor);
    let target =
        crate::func_meta::construct_value(scope.vm(), ctor, ctor, &[Value::from_f64(len as f64)])?;
    let h_tgt = scope.root(target);
    let (tp, _) = require_ta(scope.vm(), target)?;
    let ta_ref = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(tp) as *const TypedArrayCell) };
    if is_typed_array_detached(scope.vm_ref(), ta_ref)
        || typed_array_effective_len(scope.vm_ref(), ta_ref) < len
    {
        return Err(scope
            .vm()
            .make_type_error("TypedArray constructor returned too small or detached buffer"));
    }
    for i in 0..len {
        let mut v = scope.slice_get(h_elems, i);
        if has_map {
            let (mf, ta) = (scope.get(h_map), scope.get(h_ta));
            v = scope
                .vm()
                .call_value(mf, ta, &[v, Value::from_f64(i as f64)])?;
        }
        let tp = scope.get_ptr(h_tgt);
        typed_array_set_val(scope.vm(), tp, i, v)?;
    }
    Ok(scope.get(h_tgt))
}

/// Generic ES2024 `%TypedArray%.of(...items)` supporting subclasses & custom ctors.
pub fn builtin_ta_of_generic(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    if !crate::func_meta::is_constructor_value(vm, this_val) {
        return Err(vm.make_type_error("TypedArray.of requires a constructor"));
    }
    let mut scope = vm.root_scope();
    let h_ctor = scope.root(this_val);
    let h_args = scope.root_slice(args);
    let len = scope.slice_len(h_args);
    let ctor = scope.get(h_ctor);
    let target =
        crate::func_meta::construct_value(scope.vm(), ctor, ctor, &[Value::from_f64(len as f64)])?;
    let h_tgt = scope.root(target);
    let (tp, _) = require_ta(scope.vm(), target)?;
    let ta_ref = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(tp) as *const TypedArrayCell) };
    if is_typed_array_detached(scope.vm_ref(), ta_ref)
        || typed_array_effective_len(scope.vm_ref(), ta_ref) < len
    {
        return Err(scope
            .vm()
            .make_type_error("TypedArray constructor returned too small or detached buffer"));
    }
    for i in 0..len {
        let v = scope.slice_get(h_args, i);
        let tp = scope.get_ptr(h_tgt);
        typed_array_set_val(scope.vm(), tp, i, v)?;
    }
    Ok(scope.get(h_tgt))
}

/// Look up the intrinsic concrete TypedArray constructor for `kind`.
pub fn default_ta_ctor(vm: &mut Vm, kind: TypedArrayKind) -> Value {
    match kind {
        TypedArrayKind::Uint8 => Value::from_object(vm.roots.intrinsics.uint8_array_ctor),
        TypedArrayKind::Int32 => Value::from_object(vm.roots.intrinsics.int32_array_ctor),
        TypedArrayKind::Float64 => Value::from_object(vm.roots.intrinsics.float64_array_ctor),
        _ => {
            let key = format!("\0#ta_c_{}", kind as u16);
            let atom = vm.roots.atoms.intern(&key);
            let abp = Value::from_object(vm.roots.intrinsics.array_buffer_proto);
            crate::object::get_prop_by_atom(vm, abp, atom)
        }
    }
}

/// ES2024 `TypedArraySpeciesCreate(exemplar, argumentList)` + `TypedArrayCreate`.
pub fn typed_array_species_create(
    vm: &mut Vm,
    exemplar: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let (_ep, kind) = require_ta(vm, exemplar)?;
    let mut scope = vm.root_scope();
    let h_ex = scope.root(exemplar);
    let h_args = scope.root_slice(args);
    let default_ctor = default_ta_ctor(scope.vm(), kind);
    let h_def = scope.root(default_ctor);
    let a_ctor = scope.vm_ref().wk.constructor;
    let ex_v = scope.get(h_ex);
    let c = crate::object::get_prop_result(scope.vm(), ex_v, a_ctor, None)?;
    let species = if c.is_undefined() {
        scope.get(h_def)
    } else if !c.is_object() {
        return Err(scope
            .vm()
            .make_type_error("TypedArray constructor property is not an object"));
    } else {
        let h_c = scope.root(c);
        let sk = symbol_to_prop_key(SYM_SPECIES);
        let a_sp = scope.vm().roots.atoms.intern(&sk);
        let cv = scope.get(h_c);
        let s = crate::object::get_prop_result(scope.vm(), cv, a_sp, None)?;
        if s.is_undefined() || s.is_null() {
            scope.get(h_def)
        } else if !crate::func_meta::is_constructor_value(scope.vm_ref(), s) {
            return Err(scope
                .vm()
                .make_type_error("TypedArray Symbol.species is not a constructor"));
        } else {
            s
        }
    };
    let h_sp = scope.root(species);
    let arg_vec = scope.slice_to_vec(h_args);
    let sp_v = scope.get(h_sp);
    let out = crate::func_meta::construct_value(scope.vm(), sp_v, sp_v, &arg_vec)?;
    let h_out = scope.root(out);
    let (out_p, _) = require_ta(scope.vm(), out)?;
    let ta_ref = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(out_p) as *const TypedArrayCell) };
    if is_typed_array_detached(scope.vm_ref(), ta_ref) {
        return Err(scope
            .vm()
            .make_type_error("TypedArray species constructor returned detached buffer"));
    }
    if arg_vec.len() == 1
        && let Some(req_len) = arg_vec[0].as_f64()
        && (typed_array_effective_len(scope.vm_ref(), ta_ref) as f64) < req_len
    {
        return Err(scope
            .vm()
            .make_type_error("Derived TypedArray constructor created a too small array"));
    }
    Ok(scope.get(h_out))
}
