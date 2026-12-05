//! ES2024 function metadata (`name`, `length`, `prototype.constructor`), `[[Construct]]`
//! validation, `Reflect.construct`, and fast attribute-aware own-property definition.

use crate::builtins::BuiltinId;
use crate::descriptor::{make_data_desc_obj, order_own_prop_keys, read_own_prop_value};
use crate::object::{
    alloc_array, alloc_object_with_proto, array_push, get_prop_by_atom, get_prop_result,
    write_own_slot,
};
use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::string::heap_string_to_rust;
use crate::vm::{BoundCallback, Vm};
use ibex_bc::{FN_FLAG_NON_CONSTRUCTIBLE, fn_meta_length};
use ibex_heap::{
    CellHeader, CellKind, ClosureCell, ElementsKind, FLAG_FN_META_MAT, NativeFnCell, ObjectCell,
    OutOfMemory, ProxyCell,
};
use ibex_value::{HeapPtr32, Value};

/// Fast direct own-property writer with explicit `PROP_*` attributes (zero descriptor-object
/// allocation; safe on `ObjectCell`, `ClosureCell`, `NativeFnCell`, and `ArrayCell`).
pub fn put_own_prop_with_attrs(
    vm: &mut Vm,
    target_ptr: HeapPtr32,
    atom: u32,
    val: Value,
    attrs: u8,
) -> Result<(), OutOfMemory> {
    let mut scope = vm.root_scope();
    let h_tgt = scope.root(Value::from_object(target_ptr));
    let h_val = scope.root(val);
    let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(target_ptr) as *const CellHeader) };
    let obj_ptr = match hdr.kind() {
        Some(CellKind::Object) => target_ptr,
        Some(CellKind::Closure | CellKind::NativeFn | CellKind::Array) => {
            ensure_aux_props(scope.vm(), target_ptr)?
        }
        _ => return Ok(()),
    };
    if obj_ptr.is_null() {
        return Ok(());
    }
    let h_obj = scope.root(Value::from_object(obj_ptr));
    let val_live = scope.get(h_val);
    let vm = scope.vm();
    let shape_id = unsafe {
        (*(vm.heap.ptr_to_raw(obj_ptr) as *const ObjectCell))
            .header
            .extra
    };
    let is_proto = vm.shapes.is_proto(shape_id);
    if let Some(desc) = vm.shapes.lookup(shape_id, atom) {
        if desc.attrs != attrs {
            let new_shape = vm.shapes.derive_with_updated_attr(shape_id, atom, attrs, 0);
            unsafe {
                (*(vm.heap.ptr_to_raw(obj_ptr) as *mut ObjectCell))
                    .header
                    .extra = new_shape;
            }
        }
        write_own_slot(vm, obj_ptr, desc.slot, val_live)?;
        if is_proto {
            vm.shapes.bump_proto_epoch();
            vm.sync_epoch_and_caches();
        }
        return Ok(());
    }
    if vm.shapes.is_dict(shape_id) {
        let slot = vm.shapes.get(shape_id).prop_count;
        let sh = vm.shapes.get_mut(shape_id);
        sh.prop_count += 1;
        if let Some(ref mut map) = sh.prop_map {
            map.insert(atom, crate::shape::PropDesc { slot, attrs });
        }
        write_own_slot(vm, obj_ptr, slot, val_live)?;
        if is_proto {
            vm.shapes.bump_proto_epoch();
            vm.sync_epoch_and_caches();
        }
        return Ok(());
    }
    if let Some((new_shape, slot)) = vm.shapes.transition_add(shape_id, atom, attrs) {
        write_own_slot(vm, obj_ptr, slot, val_live)?;
        let obj_live = scope.get_ptr(h_obj);
        let vm = scope.vm();
        unsafe {
            (*(vm.heap.ptr_to_raw(obj_live) as *mut ObjectCell))
                .header
                .extra = new_shape;
        }
        if is_proto {
            vm.shapes.bump_proto_epoch();
            vm.sync_epoch_and_caches();
        }
        let _ = h_tgt;
        return Ok(());
    }
    let keys = vm.shapes.own_keys_in_order(shape_id);
    let flags = vm.shapes.get(shape_id).flags;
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
            crate::shape::PropDesc {
                slot: next_slot,
                attrs,
            },
        );
        sh.prop_count = next_slot + 1;
    }
    write_own_slot(vm, obj_ptr, next_slot, val_live)?;
    let obj_live = scope.get_ptr(h_obj);
    let vm = scope.vm();
    unsafe {
        (*(vm.heap.ptr_to_raw(obj_live) as *mut ObjectCell))
            .header
            .extra = dict_id;
    }
    if is_proto {
        vm.shapes.bump_proto_epoch();
        vm.sync_epoch_and_caches();
    }
    Ok(())
}

/// Returns `true` iff `bid` is an ECMAScript constructor callable via `new`.
#[inline]
pub fn is_constructible_builtin(bid: BuiltinId, bound_cap: u32) -> bool {
    match bid {
        BuiltinId::ObjectCtor
        | BuiltinId::ArrayCtor
        | BuiltinId::StringCtor
        | BuiltinId::NumberCtor
        | BuiltinId::BooleanCtor
        | BuiltinId::ErrorCtor
        | BuiltinId::TypeErrorCtor
        | BuiltinId::RangeErrorCtor
        | BuiltinId::ReferenceErrorCtor
        | BuiltinId::SyntaxErrorCtor
        | BuiltinId::EvalErrorCtor
        | BuiltinId::URIErrorCtor
        | BuiltinId::AggregateErrorCtor
        | BuiltinId::FunctionCtor
        | BuiltinId::ArrayBufferCtor
        | BuiltinId::DataViewCtor
        | BuiltinId::Uint8ArrayCtor
        | BuiltinId::Int32ArrayCtor
        | BuiltinId::Float64ArrayCtor
        | BuiltinId::Int8ArrayCtor
        | BuiltinId::Uint8ClampedArrayCtor
        | BuiltinId::Int16ArrayCtor
        | BuiltinId::Uint16ArrayCtor
        | BuiltinId::Uint32ArrayCtor
        | BuiltinId::Float32ArrayCtor
        | BuiltinId::BigInt64ArrayCtor
        | BuiltinId::BigUint64ArrayCtor
        | BuiltinId::TypedArrayBaseCtor
        | BuiltinId::RegExpCtor
        | BuiltinId::PromiseCtor
        | BuiltinId::MapCtor
        | BuiltinId::SetCtor
        | BuiltinId::WeakMapCtor
        | BuiltinId::WeakSetCtor
        | BuiltinId::WeakRefCtor
        | BuiltinId::ProxyCtor
        | BuiltinId::DateCtor
        | BuiltinId::InvokeHostCap
        | BuiltinId::InvokeExternalNative => true,
        #[cfg(feature = "intl")]
        BuiltinId::IntlNumberFormatCtor | BuiltinId::IntlDateTimeFormatCtor => true,
        BuiltinId::WebApi => matches!(bound_cap, 1 | 4 | 10 | 30 | 40),
        BuiltinId::IteratorHelperOp => bound_cap == crate::iterator_helpers::IH_CTOR,
        BuiltinId::DisposableOp => matches!(
            bound_cap,
            crate::es_extras::DISP_SYNC_CTOR
                | crate::es_extras::DISP_ASYNC_CTOR
                | crate::es_extras::DISP_SUPPRESSED_CTOR
        ),
        _ => false,
    }
}

/// ES2024 `.length` property of built-in functions.
pub fn builtin_arity(bid: BuiltinId) -> u8 {
    match bid {
        // 0-arg
        BuiltinId::Noop
        | BuiltinId::DateNow
        | BuiltinId::MathRandom
        | BuiltinId::ObjectProtoToString
        | BuiltinId::ObjectProtoToLocaleString
        | BuiltinId::ReturnThis
        | BuiltinId::ArrayPop
        | BuiltinId::ArrayShift
        | BuiltinId::ArrayReverse
        | BuiltinId::ArrayToReversed
        | BuiltinId::ArrayValues
        | BuiltinId::ArrayKeys
        | BuiltinId::ArrayEntries
        | BuiltinId::ArrayOf
        | BuiltinId::TypedArrayOf
        | BuiltinId::StringTrim
        | BuiltinId::StringTrimStart
        | BuiltinId::StringTrimEnd
        | BuiltinId::StringToLower
        | BuiltinId::StringToUpper
        | BuiltinId::StringIterator
        | BuiltinId::NumberToLocaleString
        | BuiltinId::BooleanToString
        | BuiltinId::FunctionToString
        | BuiltinId::ErrorToString
        | BuiltinId::RegExpToString
        | BuiltinId::BigIntToString
        | BuiltinId::SymbolCtor
        | BuiltinId::SymbolToString
        | BuiltinId::MapCtor
        | BuiltinId::MapClear
        | BuiltinId::MapKeys
        | BuiltinId::MapValues
        | BuiltinId::MapEntries
        | BuiltinId::SetCtor
        | BuiltinId::SetClear
        | BuiltinId::SetValues
        | BuiltinId::SetEntries
        | BuiltinId::WeakMapCtor
        | BuiltinId::WeakSetCtor
        | BuiltinId::WeakRefDeref
        | BuiltinId::PromiseWithResolvers
        | BuiltinId::ArrayFlat
        | BuiltinId::ArrayToLocaleString
        | BuiltinId::DateGetTime
        | BuiltinId::DateToISOString
        | BuiltinId::DateGetUtcFullYear
        | BuiltinId::DateGetUtcMonth
        | BuiltinId::DateGetUtcDate
        | BuiltinId::DateGetUtcDay
        | BuiltinId::DateGetUtcHours
        | BuiltinId::DateGetUtcMinutes
        | BuiltinId::DateGetUtcSeconds
        | BuiltinId::DateGetUtcMilliseconds
        | BuiltinId::DateGetFullYear
        | BuiltinId::DateGetMonth
        | BuiltinId::DateGetDate
        | BuiltinId::DateGetDay
        | BuiltinId::DateGetHours
        | BuiltinId::DateGetMinutes
        | BuiltinId::DateGetSeconds
        | BuiltinId::DateGetMilliseconds
        | BuiltinId::DateGetTimezoneOffset
        | BuiltinId::DateToUtcString
        | BuiltinId::DateToDateString
        | BuiltinId::DateToTimeString
        | BuiltinId::DateToString
        | BuiltinId::DateToJson
        | BuiltinId::DateToLocaleString
        | BuiltinId::DateToLocaleDateString
        | BuiltinId::DateToLocaleTimeString
        | BuiltinId::DataViewGetBuffer
        | BuiltinId::DataViewGetByteLength
        | BuiltinId::DataViewGetByteOffset
        | BuiltinId::TypedArrayToReversed
        | BuiltinId::BoxedPrimValueOf
        | BuiltinId::ArrayToString
        | BuiltinId::TypedArrayBaseCtor
        | BuiltinId::StringIsWellFormed
        | BuiltinId::StringToWellFormed => 0,

        // 2-arg
        BuiltinId::ParseInt
        | BuiltinId::ObjectAssign
        | BuiltinId::ObjectCreate
        | BuiltinId::ObjectHasOwn
        | BuiltinId::ObjectIs
        | BuiltinId::ObjectSetProto
        | BuiltinId::ObjectGetOwnPropDesc
        | BuiltinId::ObjectDefineProps
        | BuiltinId::ObjectGroupBy
        | BuiltinId::MapGroupBy
        | BuiltinId::BigIntAsIntN
        | BuiltinId::BigIntAsUintN
        | BuiltinId::ArraySlice
        | BuiltinId::ArraySplice
        | BuiltinId::ArrayToSpliced
        | BuiltinId::ArrayWith
        | BuiltinId::ArrayCopyWithin
        | BuiltinId::StringSlice
        | BuiltinId::StringSubstring
        | BuiltinId::StringReplace
        | BuiltinId::StringReplaceAll
        | BuiltinId::StringSplit
        | BuiltinId::MathMin
        | BuiltinId::MathMax
        | BuiltinId::MathPow
        | BuiltinId::MathImul
        | BuiltinId::MathAtan2
        | BuiltinId::MathHypot
        | BuiltinId::JsonParse
        | BuiltinId::FunctionApply
        | BuiltinId::ErrorCaptureStackTrace
        | BuiltinId::AggregateErrorCtor
        | BuiltinId::RegExpCtor
        | BuiltinId::PromiseThen
        | BuiltinId::MapSet
        | BuiltinId::WeakMapSet
        | BuiltinId::ProxyCtor
        | BuiltinId::ProxyRevocable
        | BuiltinId::ReflectGet
        | BuiltinId::ReflectHas
        | BuiltinId::ReflectDelete
        | BuiltinId::ReflectConstruct
        | BuiltinId::ReflectGetOwnPropDesc
        | BuiltinId::ReflectSetProto
        | BuiltinId::StringSubstr
        | BuiltinId::MapGetOrInsert
        | BuiltinId::MapGetOrInsertComputed
        | BuiltinId::WeakMapGetOrInsert
        | BuiltinId::WeakMapGetOrInsertComputed
        | BuiltinId::ObjectDefineGetter
        | BuiltinId::ObjectDefineSetter
        | BuiltinId::TypedArraySubarray
        | BuiltinId::TypedArraySlice
        | BuiltinId::TypedArrayWith
        | BuiltinId::DateSetUtcSeconds
        | BuiltinId::DateSetSeconds
        | BuiltinId::DateSetUtcMonth
        | BuiltinId::DateSetMonth
        | BuiltinId::DataViewSetInt8
        | BuiltinId::DataViewSetUint8
        | BuiltinId::DataViewSetInt16
        | BuiltinId::DataViewSetUint16
        | BuiltinId::DataViewSetInt32
        | BuiltinId::DataViewSetUint32
        | BuiltinId::DataViewSetFloat32
        | BuiltinId::DataViewSetFloat64
        | BuiltinId::DataViewSetBigInt64
        | BuiltinId::DataViewSetBigUint64 => 2,

        // 3-arg
        BuiltinId::ObjectDefineProp
        | BuiltinId::JsonStringify
        | BuiltinId::ReflectSet
        | BuiltinId::ReflectApply
        | BuiltinId::ReflectDefineProp
        | BuiltinId::Uint8ArrayCtor
        | BuiltinId::Int32ArrayCtor
        | BuiltinId::Float64ArrayCtor
        | BuiltinId::Int8ArrayCtor
        | BuiltinId::Uint8ClampedArrayCtor
        | BuiltinId::Int16ArrayCtor
        | BuiltinId::Uint16ArrayCtor
        | BuiltinId::Uint32ArrayCtor
        | BuiltinId::Float32ArrayCtor
        | BuiltinId::BigInt64ArrayCtor
        | BuiltinId::BigUint64ArrayCtor
        | BuiltinId::DateSetUtcMinutes
        | BuiltinId::DateSetMinutes
        | BuiltinId::DateSetUtcFullYear
        | BuiltinId::DateSetFullYear => 3,

        // 4-arg
        BuiltinId::DateSetUtcHours | BuiltinId::DateSetHours => 4,

        // 7-arg
        BuiltinId::DateCtor | BuiltinId::DateUtc => 7,

        // Default: 1-arg (most JS builtins)
        _ => 1,
    }
}

#[inline]
pub fn closure_is_constructible(vm: &Vm, ptr: HeapPtr32) -> bool {
    let (fn_id, mod_id) = unsafe {
        let cl = &*(vm.heap.ptr_to_raw(ptr) as *const ClosureCell);
        (cl.header.extra as usize, cl.module_id as usize)
    };
    vm.modules
        .get(mod_id)
        .and_then(|m| m.func_metas.get(fn_id))
        .is_none_or(|meta| (meta.flags & FN_FLAG_NON_CONSTRUCTIBLE) == 0)
}

/// ECMAScript `IsConstructor(argument)`.
pub fn is_constructor_value(vm: &Vm, val: Value) -> bool {
    let mut cur = val;
    for _ in 0..64 {
        if !cur.is_object() {
            return false;
        }
        let ptr = cur.as_ptr().unwrap();
        let raw = vm.heap.ptr_to_raw(ptr);
        let hdr = unsafe { *(raw as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Closure) => return closure_is_constructible(vm, ptr),
            Some(CellKind::NativeFn) => {
                let (extra, bound_cap) = unsafe {
                    let nf = &*(raw as *const NativeFnCell);
                    (nf.header.extra, nf.bound_cap)
                };
                let bid = BuiltinId::from_u32(extra);
                if bid == BuiltinId::BoundCallback {
                    match vm.roots.bound_callbacks.get(bound_cap as usize) {
                        Some(BoundCallback::BoundFn { target, .. }) => {
                            cur = *target;
                            continue;
                        }
                        _ => return false,
                    }
                }
                return is_constructible_builtin(bid, bound_cap);
            }
            Some(CellKind::Proxy) => {
                let cell = unsafe { &*(raw as *const ProxyCell) };
                if cell.header.extra != 0 || cell.target.is_null() {
                    return false;
                }
                cur = Value::from_object(cell.target);
            }
            _ => return false,
        }
    }
    false
}

/// Compute implicit `.name` string value for a `ClosureCell` or `NativeFnCell`.
pub fn fn_implicit_name(vm: &mut Vm, ptr: HeapPtr32, kind: CellKind) -> Value {
    let mut ptr = ptr;
    if vm.roots.empty_str.is_null() {
        let r = vm.push_root(Value::from_object(ptr));
        let _ = vm.get_empty_str();
        ptr = vm.root_at(r).as_ptr().unwrap();
        vm.pop_roots(r);
    }
    let raw = vm.heap.ptr_to_raw(ptr);
    match kind {
        CellKind::Closure => {
            let (fn_id, mod_id) = unsafe {
                let cl = &*(raw as *const ClosureCell);
                (cl.header.extra as usize, cl.module_id as usize)
            };
            let Some(name_str) = vm
                .modules
                .get(mod_id)
                .and_then(|m| m.func_metas.get(fn_id))
                .map(|meta| meta.name_str)
            else {
                return Value::from_string(vm.roots.empty_str);
            };
            let s_ptr = vm
                .get_mod_string_for(mod_id, name_str)
                .unwrap_or(vm.roots.empty_str);
            if s_ptr != vm.roots.empty_str {
                let s = unsafe { heap_string_to_rust(vm.heap.cage_base(), s_ptr) };
                if s.starts_with('<') && s.ends_with('>') {
                    return Value::from_string(vm.roots.empty_str);
                }
            }
            Value::from_string(s_ptr)
        }
        CellKind::NativeFn => {
            let nf_name = unsafe { (*(raw as *const NativeFnCell)).name_str };
            Value::from_string(if nf_name.is_null() {
                vm.roots.empty_str
            } else {
                nf_name
            })
        }
        _ => Value::from_string(vm.roots.empty_str),
    }
}

/// Compute implicit `.length` number value for a `ClosureCell` or `NativeFnCell`.
pub fn fn_implicit_length(vm: &Vm, ptr: HeapPtr32, kind: CellKind) -> Value {
    let raw = vm.heap.ptr_to_raw(ptr);
    match kind {
        CellKind::Closure => {
            let (fn_id, mod_id) = unsafe {
                let cl = &*(raw as *const ClosureCell);
                (cl.header.extra as usize, cl.module_id as usize)
            };
            let len = vm
                .modules
                .get(mod_id)
                .and_then(|m| m.func_metas.get(fn_id))
                .map_or(0, fn_meta_length);
            Value::from_f64(len as f64)
        }
        CellKind::NativeFn => {
            let (extra, bound_cap) = unsafe {
                let nf = &*(raw as *const NativeFnCell);
                (nf.header.extra, nf.bound_cap)
            };
            let bid = BuiltinId::from_u32(extra);
            if bid == BuiltinId::BoundCallback {
                match vm.roots.bound_callbacks.get(bound_cap as usize) {
                    Some(BoundCallback::BoundFn {
                        target,
                        preset_args,
                        ..
                    }) => {
                        let base_len = if target.is_object() {
                            let tp = target.as_ptr().unwrap();
                            let thdr = unsafe { *(vm.heap.ptr_to_raw(tp) as *const CellHeader) };
                            match thdr.kind() {
                                Some(k @ (CellKind::Closure | CellKind::NativeFn)) => {
                                    fn_implicit_length(vm, tp, k).as_f64().unwrap_or(0.0)
                                }
                                _ => 0.0,
                            }
                        } else {
                            0.0
                        };
                        return Value::from_f64((base_len - preset_args.len() as f64).max(0.0));
                    }
                    Some(
                        BoundCallback::PromiseResolve { .. }
                        | BoundCallback::PromiseReject { .. }
                        | BoundCallback::PromiseCombStep { .. }
                        | BoundCallback::PromiseFinally { .. },
                    ) => return Value::from_f64(1.0),
                    _ => {}
                }
            }
            if bid == BuiltinId::TypedArrayProtoOp {
                use crate::typed_array_proto::*;
                let len = match bound_cap {
                    TA_GET_BUFFER | TA_GET_BYTE_LENGTH | TA_GET_BYTE_OFFSET | TA_GET_LENGTH
                    | TA_GET_TO_STRING_TAG | TA_GET_SPECIES | TA_REVERSE | TA_KEYS | TA_VALUES
                    | TA_ENTRIES | TA_TO_LOCALE_STRING => 0,
                    TA_COPY_WITHIN => 2,
                    _ => 1,
                };
                return Value::from_f64(len as f64);
            }
            if bid == BuiltinId::ArrayBufferProtoOp {
                use crate::typed_array_proto::*;
                let len = match bound_cap {
                    AB_SLICE => 2,
                    AB_RESIZE => 1,
                    _ => 0,
                };
                return Value::from_f64(len as f64);
            }
            if bid == BuiltinId::RegExpProtoOp {
                use crate::regexp_proto::*;
                let len = match bound_cap {
                    RE_SYM_REPLACE | RE_SYM_SPLIT => 2,
                    RE_SYM_MATCH | RE_SYM_MATCH_ALL | RE_SYM_SEARCH | RE_ESCAPE => 1,
                    _ => 0,
                };
                return Value::from_f64(len as f64);
            }
            if bid == BuiltinId::DisposableOp {
                use crate::es_extras::*;
                let len = match bound_cap {
                    DISP_SUPPRESSED_CTOR => 3,
                    DISP_SYNC_ADOPT | DISP_ASYNC_ADOPT => 2,
                    DISP_SYNC_USE | DISP_ASYNC_USE | DISP_SYNC_DEFER | DISP_ASYNC_DEFER => 1,
                    _ => 0,
                };
                return Value::from_f64(len as f64);
            }
            if bid == BuiltinId::IteratorHelperOp {
                use crate::iterator_helpers::*;
                let len = match bound_cap {
                    IH_CTOR | IH_TO_ARRAY | IH_HELPER_NEXT | IH_HELPER_RETURN | IH_WRAP_NEXT
                    | IH_WRAP_RETURN | IH_GET_TAG => 0,
                    _ => 1,
                };
                return Value::from_f64(len as f64);
            }
            if bid == BuiltinId::BoxedPrimValueOf {
                return Value::from_f64(if bound_cap == 6 { 1.0 } else { 0.0 });
            }
            if bid == BuiltinId::GenProtoOp {
                use crate::gen_proto::*;
                let len = match bound_cap {
                    ASYNC_ITER_SELF | ASYNC_ITER_DISPOSE | AGEN_RESUME_OK | AGEN_RESUME_ERR
                    | ADISPOSE_CHECK | OBJ_GET_PROTO | OBJ_VALUE_OF | STR_NORMALIZE => 0,
                    _ => 1,
                };
                return Value::from_f64(len as f64);
            }
            Value::from_f64(builtin_arity(bid) as f64)
        }
        _ => Value::from_f64(0.0),
    }
}

pub use crate::gen_proto::{closure_flags, closure_has_prototype, ensure_closure_prototype};

/// Materialize implicit `length`, `name`, and (for constructible closures) `prototype`
/// onto `fn_ptr.props` with exact ES2024 descriptors and set `FLAG_FN_META_MAT`.
pub fn materialize_fn_meta(vm: &mut Vm, fn_ptr: HeapPtr32) -> Result<HeapPtr32, OutOfMemory> {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(fn_ptr) as *const CellHeader) };
    let Some(kind @ (CellKind::Closure | CellKind::NativeFn)) = hdr.kind() else {
        return Ok(HeapPtr32::NULL);
    };
    if hdr.has_fn_meta_mat() {
        return ensure_aux_props(vm, fn_ptr);
    }
    let saved = vm.push_root(Value::from_object(fn_ptr));
    let props = ensure_aux_props(vm, fn_ptr)?;
    if props.is_null() {
        vm.pop_roots(saved);
        return Ok(HeapPtr32::NULL);
    }
    let fn_live = vm.root_at(saved).as_ptr().unwrap();
    // Mark materialized BEFORE writing properties so re-entrancy won't loop.
    unsafe {
        (*(vm.heap.ptr_to_raw(fn_live) as *mut CellHeader)).meta |= FLAG_FN_META_MAT;
    }
    let len_val = fn_implicit_length(vm, fn_live, kind);
    let name_val = fn_implicit_name(vm, fn_live, kind);
    let cl_flags = if kind == CellKind::Closure {
        closure_flags(vm, fn_live)
    } else {
        0
    };
    let is_ctor_cl = kind == CellKind::Closure && (cl_flags & FN_FLAG_NON_CONSTRUCTIBLE) == 0;
    let is_gen_cl = kind == CellKind::Closure && (cl_flags & ibex_bc::FN_FLAG_GENERATOR) != 0;
    let is_agen_cl =
        kind == CellKind::Closure && (cl_flags & ibex_bc::FN_FLAG_ASYNC_GENERATOR) != 0;
    let r_len = vm.push_root(len_val);
    let r_name = vm.push_root(name_val);

    let props_live = if kind == CellKind::Closure {
        unsafe {
            (*(vm.heap.ptr_to_raw(vm.root_at(saved).as_ptr().unwrap()) as *const ClosureCell)).props
        }
    } else {
        unsafe {
            (*(vm.heap.ptr_to_raw(vm.root_at(saved).as_ptr().unwrap()) as *const NativeFnCell))
                .props
        }
    };
    let ps = unsafe {
        (*(vm.heap.ptr_to_raw(props_live) as *const ObjectCell))
            .header
            .extra
    };
    let has_len = vm.shapes.lookup(ps, vm.wk.length).is_some();
    let has_name = vm.shapes.lookup(ps, vm.wk.name).is_some();
    let has_proto = vm.shapes.lookup(ps, vm.wk.prototype).is_some();

    if !has_len {
        let fp = vm.root_at(saved).as_ptr().unwrap();
        let v = vm.root_at(r_len);
        put_own_prop_with_attrs(vm, fp, vm.wk.length, v, PROP_CONFIGURABLE)?;
    }
    if !has_name {
        let fp = vm.root_at(saved).as_ptr().unwrap();
        let v = vm.root_at(r_name);
        put_own_prop_with_attrs(vm, fp, vm.wk.name, v, PROP_CONFIGURABLE)?;
    }
    if (is_ctor_cl || is_gen_cl || is_agen_cl) && !has_proto {
        let base_proto = if is_agen_cl {
            crate::gen_proto::get_async_generator_proto(vm)
        } else if is_gen_cl {
            crate::gen_proto::get_generator_proto(vm)
        } else {
            vm.roots.intrinsics.object_proto
        };
        let proto_obj = alloc_object_with_proto(vm, base_proto, 4)?;
        let r_proto = vm.push_root(Value::from_object(proto_obj));
        if is_ctor_cl {
            let a_ctor = vm.roots.atoms.intern("constructor");
            let fn_v = vm.root_at(saved);
            put_own_prop_with_attrs(
                vm,
                proto_obj,
                a_ctor,
                fn_v,
                PROP_WRITABLE | PROP_CONFIGURABLE,
            )?;
        }
        let fp = vm.root_at(saved).as_ptr().unwrap();
        let pv = vm.root_at(r_proto);
        put_own_prop_with_attrs(vm, fp, vm.wk.prototype, pv, PROP_WRITABLE)?;
    }

    let fp = vm.root_at(saved).as_ptr().unwrap();
    let out_props = if kind == CellKind::Closure {
        unsafe { (*(vm.heap.ptr_to_raw(fp) as *const ClosureCell)).props }
    } else {
        unsafe { (*(vm.heap.ptr_to_raw(fp) as *const NativeFnCell)).props }
    };
    vm.pop_roots(saved);
    Ok(out_props)
}

/// Own-property lookup for `ClosureCell` and `NativeFnCell` (used by `get_prop_result`).
pub fn get_fn_own_prop(
    vm: &mut Vm,
    receiver: Value,
    ptr: HeapPtr32,
    kind: CellKind,
    atom: u32,
) -> Option<Result<Value, Value>> {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    let props = if kind == CellKind::Closure {
        unsafe { (*(raw as *const ClosureCell)).props }
    } else {
        unsafe { (*(raw as *const NativeFnCell)).props }
    };
    if !props.is_null() {
        let ps = unsafe {
            (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                .header
                .extra
        };
        if let Some(desc) = vm.shapes.lookup(ps, atom) {
            return Some(read_own_prop_value(vm, receiver, props, desc));
        }
    }
    if hdr.has_fn_meta_mat() {
        return None;
    }
    if atom == vm.wk.name {
        return Some(Ok(fn_implicit_name(vm, ptr, kind)));
    }
    if atom == vm.wk.length {
        return Some(Ok(fn_implicit_length(vm, ptr, kind)));
    }
    if kind == CellKind::Closure && atom == vm.wk.prototype && closure_has_prototype(vm, ptr) {
        return Some(ensure_closure_prototype(vm, receiver));
    }
    None
}

/// Own-property descriptor for `ClosureCell` and `NativeFnCell`.
pub fn get_fn_own_descriptor(
    vm: &mut Vm,
    ptr: HeapPtr32,
    kind: CellKind,
    atom: u32,
) -> Result<Option<Value>, Value> {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.has_fn_meta_mat() {
        return Ok(None);
    }
    let frozen = hdr.is_frozen_cell();
    if atom == vm.wk.name {
        let v = fn_implicit_name(vm, ptr, kind);
        return Ok(Some(make_data_desc_obj(vm, v, false, false, !frozen)?));
    }
    if atom == vm.wk.length {
        let v = fn_implicit_length(vm, ptr, kind);
        return Ok(Some(make_data_desc_obj(vm, v, false, false, !frozen)?));
    }
    if kind == CellKind::Closure && atom == vm.wk.prototype && closure_has_prototype(vm, ptr) {
        let proto = ensure_closure_prototype(vm, Value::from_object(ptr))?;
        return Ok(Some(make_data_desc_obj(vm, proto, !frozen, false, false)?));
    }
    Ok(None)
}

/// `hasOwnProperty` for `ClosureCell` and `NativeFnCell`.
pub fn has_fn_own_prop(vm: &Vm, ptr: HeapPtr32, kind: CellKind, atom: u32) -> bool {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    let props = if kind == CellKind::Closure {
        unsafe { (*(raw as *const ClosureCell)).props }
    } else {
        unsafe { (*(raw as *const NativeFnCell)).props }
    };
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
    if hdr.has_fn_meta_mat() {
        return false;
    }
    if atom == vm.wk.name || atom == vm.wk.length {
        return true;
    }
    kind == CellKind::Closure && atom == vm.wk.prototype && closure_has_prototype(vm, ptr)
}

/// `Object.getOwnPropertyNames` collection for `ClosureCell` and `NativeFnCell`.
pub fn collect_fn_own_names(vm: &Vm, ptr: HeapPtr32, kind: CellKind, out: &mut Vec<String>) {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    let props = if kind == CellKind::Closure {
        unsafe { (*(raw as *const ClosureCell)).props }
    } else {
        unsafe { (*(raw as *const NativeFnCell)).props }
    };
    let mut has_length = false;
    let mut has_name = false;
    let mut has_proto = false;
    let mut prop_names = Vec::new();
    if !props.is_null() {
        let ps = unsafe {
            (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                .header
                .extra
        };
        let keys = order_own_prop_keys(&vm.roots.atoms, vm.shapes.own_keys_in_order(ps));
        for (atom, _) in keys {
            let name = vm.roots.atoms.get_str(atom);
            if !crate::collections::is_hidden_prop_key(name) {
                if atom == vm.wk.length {
                    has_length = true;
                } else if atom == vm.wk.name {
                    has_name = true;
                } else if atom == vm.wk.prototype {
                    has_proto = true;
                }
                prop_names.push(name.to_owned());
            }
        }
    }
    if !hdr.has_fn_meta_mat() {
        if !has_length {
            out.push("length".to_owned());
        }
        if !has_name {
            out.push("name".to_owned());
        }
        if kind == CellKind::Closure && !has_proto && closure_has_prototype(vm, ptr) {
            out.push("prototype".to_owned());
        }
    }
    out.extend(prop_names);
}

/// Guard strict writes to unmaterialized non-writable `name`/`length` on functions.
pub fn check_fn_write_guard(
    vm: &mut Vm,
    ptr: HeapPtr32,
    kind: CellKind,
    atom: u32,
) -> Result<bool, Value> {
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.has_fn_meta_mat() {
        return Ok(false);
    }
    if atom == vm.wk.name || atom == vm.wk.length {
        return Err(vm.make_type_error("cannot assign to read-only property"));
    }
    if kind == CellKind::Closure && atom == vm.wk.prototype && closure_has_prototype(vm, ptr) {
        // Materialize so `fn.prototype = ...` keeps `{ writable: true, enumerable: false, configurable: false }`.
        let _ = materialize_fn_meta(vm, ptr);
    }
    Ok(false)
}

/// Current `new.target` for a native builtin invoked via `[[Construct]]` (`undefined` if plain call).
#[inline]
pub fn current_new_target(vm: &Vm) -> Value {
    let cur_fp = vm.state.fp as usize;
    vm.construct_targets
        .last()
        .and_then(|&(fp, root_idx)| (fp == cur_fp).then(|| vm.root_at(root_idx)))
        .unwrap_or(Value::UNDEFINED)
}

/// Shared ECMAScript `[[Construct]](callee, args, newTarget)` used by `new` and `Reflect.construct`.
pub fn construct_value(
    vm: &mut Vm,
    callee: Value,
    new_target: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if !is_constructor_value(vm, callee) || !is_constructor_value(vm, new_target) {
        return Err(vm.make_type_error("value is not a constructor"));
    }
    let mut scope = vm.root_scope();
    let h_callee = scope.root(callee);
    let h_nt = scope.root(new_target);
    let h_args = scope.root_slice(args);
    let callee_live = scope.get(h_callee);
    let ptr = callee_live.as_ptr().unwrap();
    let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(ptr) as *const CellHeader) };

    match hdr.kind() {
        Some(CellKind::Proxy) => {
            let cell = unsafe { &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const ProxyCell) };
            if cell.header.extra != 0 || cell.target.is_null() {
                return Err(scope
                    .vm()
                    .make_type_error("Cannot perform 'construct' on a revoked Proxy"));
            }
            let target_v = Value::from_object(cell.target);
            let handler_v = Value::from_object(cell.handler);
            let h_t = scope.root(target_v);
            let h_h = scope.root(handler_v);
            let a_construct = scope.vm().roots.atoms.intern("construct");
            let trap = get_prop_result(scope.vm(), handler_v, a_construct, None)?;
            if trap.is_undefined() || trap.is_null() {
                let t_live = scope.get(h_t);
                let nt_live = scope.get(h_nt);
                let live_args = scope.slice_to_vec(h_args);
                return construct_value(scope.vm(), t_live, nt_live, &live_args);
            }
            if !crate::proxy::is_callable(scope.vm_ref(), trap) {
                return Err(scope
                    .vm()
                    .make_type_error("Proxy construct trap is not callable"));
            }
            let h_trap = scope.root(trap);
            let arr = alloc_array(scope.vm(), args.len().max(4), ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_arr = scope.root(Value::from_object(arr));
            for i in 0..scope.slice_len(h_args) {
                let av = scope.slice_get(h_args, i);
                let arr_p = scope.get_ptr(h_arr);
                array_push(scope.vm(), arr_p, av)
                    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            }
            let t_live = scope.get(h_t);
            let arr_live = scope.get(h_arr);
            let nt_live = scope.get(h_nt);
            let h_live = scope.get(h_h);
            let trap_live = scope.get(h_trap);
            let res = scope
                .vm()
                .call_value(trap_live, h_live, &[t_live, arr_live, nt_live])?;
            if !res.is_object() {
                return Err(scope
                    .vm()
                    .make_type_error("Proxy construct trap must return an object"));
            }
            Ok(res)
        }
        Some(CellKind::NativeFn) => {
            let (extra, aux, bound_cap, name_str) = unsafe {
                let nf = &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const NativeFnCell);
                (nf.header.extra, nf.header.aux(), nf.bound_cap, nf.name_str)
            };
            let bid = BuiltinId::from_u32(extra);
            if bid == BuiltinId::BoundCallback {
                let (bound_target, preset) =
                    match scope.vm_ref().roots.bound_callbacks.get(bound_cap as usize) {
                        Some(BoundCallback::BoundFn {
                            target,
                            preset_args,
                            ..
                        }) => (*target, preset_args.clone()),
                        _ => return Err(scope.vm().make_type_error("value is not a constructor")),
                    };
                let mut combined = preset;
                combined.extend(scope.slice_to_vec(h_args));
                let nt_live = if scope.get(h_nt) == scope.get(h_callee) {
                    bound_target
                } else {
                    scope.get(h_nt)
                };
                return construct_value(scope.vm(), bound_target, nt_live, &combined);
            }
            let live_args = scope.slice_to_vec(h_args);
            let cur_fp = scope.vm_ref().state.fp as usize;
            let nt_live = scope.get(h_nt);
            let nt_root = scope.vm().push_root(nt_live);
            scope.vm().construct_targets.push((cur_fp, nt_root));
            let res = scope.vm().dispatch_native(
                bid,
                aux,
                name_str,
                Value::UNDEFINED,
                &live_args,
                bound_cap,
            );
            scope.vm().construct_targets.pop();
            scope.vm().pop_roots(nt_root);
            let res = res?;
            if matches!(
                bid,
                BuiltinId::BooleanCtor | BuiltinId::NumberCtor | BuiltinId::StringCtor
            ) {
                let nt_v = scope.get(h_nt);
                let proto_atom = scope.vm_ref().wk.prototype;
                let proto_val = get_prop_by_atom(scope.vm(), nt_v, proto_atom);
                let custom_proto = proto_val.is_object().then(|| proto_val.as_ptr().unwrap());
                return box_primitive(scope.vm(), res, custom_proto);
            }
            if res.is_object() && scope.get(h_nt) != scope.get(h_callee) {
                let h_res = scope.root(res);
                let nt_v = scope.get(h_nt);
                let proto_atom = scope.vm_ref().wk.prototype;
                let proto_val = get_prop_by_atom(scope.vm(), nt_v, proto_atom);
                if proto_val.is_object() {
                    let res_ptr = scope.get_ptr(h_res);
                    let _ = crate::object::set_prototype_of(
                        scope.vm(),
                        res_ptr,
                        proto_val.as_ptr().unwrap(),
                    );
                }
                return Ok(scope.get(h_res));
            }
            Ok(res)
        }
        Some(CellKind::Closure) => {
            let (fn_id, mod_id) = unsafe {
                let cl = &*(scope.vm_ref().heap.ptr_to_raw(ptr) as *const ClosureCell);
                (cl.header.extra, cl.module_id)
            };
            let is_derived_ctor = scope
                .vm_ref()
                .modules
                .get(mod_id as usize)
                .and_then(|m| m.func_metas.get(fn_id as usize))
                .is_some_and(|m| (m.flags & ibex_bc::FN_FLAG_DERIVED_CTOR) != 0);
            let nt_v = scope.get(h_nt);
            let proto_atom = scope.vm_ref().wk.prototype;
            let proto_val = get_prop_by_atom(scope.vm(), nt_v, proto_atom);
            let proto = if proto_val.is_object() {
                proto_val.as_ptr().unwrap()
            } else {
                scope.vm_ref().roots.intrinsics.object_proto
            };
            let inst = alloc_object_with_proto(scope.vm(), proto, 4)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let inst_v = Value::from_object(inst);
            let h_inst = scope.root(inst_v);
            let callee_live = scope.get(h_callee);
            let nt_live = scope.get(h_nt);
            let live_args = scope.slice_to_vec(h_args);
            let expected_fp = unsafe {
                scope
                    .vm_ref()
                    .roots
                    .frames
                    .as_ptr()
                    .add(scope.vm_ref().roots.active_frames) as usize
            };
            let nt_root = scope.vm().push_root(nt_live);
            scope.vm().construct_targets.push((expected_fp, nt_root));
            let res = scope
                .vm()
                .call_value_inner(callee_live, inst_v, &live_args, true);
            scope.vm().construct_targets.pop();
            scope.vm().pop_roots(nt_root);
            let inst_live = scope.get(h_inst);
            match res {
                Ok(v) if v.is_object() => Ok(v),
                Ok(v) if is_derived_ctor && !v.is_undefined() => Err(scope
                    .vm()
                    .make_type_error("Derived constructor returned a primitive")),
                Ok(_) => Ok(inst_live),
                Err(e) => Err(e),
            }
        }
        _ => Err(scope.vm().make_type_error("value is not a constructor")),
    }
}

/// Hidden own-property key storing the internal primitive value of `new Boolean`/`Number`/`String`.
pub const PRIM_BOX_KEY: &str = "\0#prim";

/// Wrap a primitive boolean, number, or string into its ES2024 wrapper object.
pub fn box_primitive(
    vm: &mut Vm,
    prim: Value,
    custom_proto: Option<HeapPtr32>,
) -> Result<Value, Value> {
    let default_proto = if prim.is_bool() {
        vm.roots.intrinsics.boolean_proto
    } else if prim.is_number() {
        vm.roots.intrinsics.number_proto
    } else if prim.is_string() {
        vm.roots.intrinsics.string_proto
    } else if prim.is_bigint() {
        vm.roots.intrinsics.bigint_proto
    } else if prim.is_symbol() {
        vm.roots.intrinsics.symbol_proto
    } else {
        return Ok(prim);
    };
    let proto = custom_proto.unwrap_or(default_proto);
    let saved = vm.push_root(prim);
    let obj =
        alloc_object_with_proto(vm, proto, 4).map_err(|_| vm.make_range_error("Out of memory"))?;
    let r_obj = vm.push_root(Value::from_object(obj));
    let k_atom = vm.roots.atoms.intern(PRIM_BOX_KEY);
    let prim_live = vm.root_at(saved);
    put_own_prop_with_attrs(vm, obj, k_atom, prim_live, 0)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let prim_live = vm.root_at(saved);
    if prim_live.is_string() {
        let (_, _, len, _) = unsafe {
            crate::string::string_parts(vm.heap.cage_base(), prim_live.as_ptr().unwrap())
        };
        let len_atom = vm.wk.length;
        let obj_live = vm.root_at(r_obj).as_ptr().unwrap();
        put_own_prop_with_attrs(vm, obj_live, len_atom, Value::from_f64(f64::from(len)), 0)
            .map_err(|_| vm.make_range_error("Out of memory"))?;
    }
    let out = vm.root_at(r_obj);
    vm.pop_roots(saved);
    Ok(out)
}

/// Check own properties of exotic non-Object cells (`RegExp`, `TypedArray`, `Promise`, `Map`,
/// `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `ArrayBuffer`) and return `Err(next_proto)` if absent.
pub fn has_exotic_own_or_proto(
    vm: &Vm,
    cur: HeapPtr32,
    kind: CellKind,
    atom: u32,
) -> Result<(), HeapPtr32> {
    let raw = vm.heap.ptr_to_raw(cur);
    match kind {
        CellKind::RegExp => {
            let r = unsafe { &*(raw as *const ibex_heap::RegExpCell) };
            if vm.roots.atoms.get_str(atom) == "lastIndex" {
                return Ok(());
            }
            if !r.props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(r.props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return Ok(());
                }
            }
            Err(r.proto)
        }
        CellKind::TypedArray => {
            let s = vm.roots.atoms.get_str(atom);
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(s) {
                return if crate::typed_array::valid_ta_integer_index(vm, cur, n).is_some() {
                    Ok(())
                } else {
                    Err(HeapPtr32::NULL)
                };
            }
            let props = aux_props_of(vm, cur);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return Ok(());
                }
            }
            Err(unsafe { (*(raw as *const ibex_heap::TypedArrayCell)).proto })
        }
        CellKind::Promise => {
            let props = aux_props_of(vm, cur);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return Ok(());
                }
            }
            Err(unsafe { (*(raw as *const ibex_heap::PromiseCell)).proto })
        }
        CellKind::Map | CellKind::Set | CellKind::WeakMap | CellKind::WeakSet => {
            let c = unsafe { &*(raw as *const ibex_heap::CollectionCell) };
            if !c.props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(c.props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return Ok(());
                }
            }
            Err(c.proto)
        }
        CellKind::WeakRef => {
            let w = unsafe { &*(raw as *const ibex_heap::WeakRefCell) };
            if !w.props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(w.props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return Ok(());
                }
            }
            Err(w.proto)
        }
        CellKind::ArrayBuffer => {
            let props = aux_props_of(vm, cur);
            if !props.is_null() {
                let ps = unsafe {
                    (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                        .header
                        .extra
                };
                if vm.shapes.lookup(ps, atom).is_some() {
                    return Ok(());
                }
            }
            Err(vm.roots.intrinsics.array_buffer_proto)
        }
        _ => Err(HeapPtr32::NULL),
    }
}

include!("func_meta_ext.rs");
