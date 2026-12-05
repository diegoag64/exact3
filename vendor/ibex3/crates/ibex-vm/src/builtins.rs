//! Builtin standard library intrinsics and capability-safe `globalThis` bootstrap.
//!

use crate::json::{json_parse, json_parse_with_reviver, json_stringify_full};
use crate::object::{
    alloc_array, alloc_array_buffer, alloc_native_fn, alloc_object_with_proto, array_get,
    array_len, array_push, array_set_length, freeze_object, get_prop_by_atom, is_object_frozen,
    prototype_of, to_int32,
};
use crate::string::{heap_string_to_rust, js_f64_to_radix_string, js_f64_to_string, value_to_bool};
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, ElementsKind, ObjectCell, OutOfMemory, TypedArrayKind};
use ibex_value::{HeapPtr32, HostCap, Value};

pub use crate::builtin_ids::BuiltinId;

/// Opt-in external native function dispatcher registered per `Vm` instance
/// so `ibex-vm` stays zero-dependency with zero process-wide mutable state (P12).
pub type ExternalNativeFn = fn(&mut Vm, Value, &[Value], u16) -> Result<Value, Value>;

/// Register a stateless external native dispatcher function on `vm` and return its `u16` module ID.
/// Idempotent: registering the same function pointer again returns its existing ID.
pub fn register_external_native(vm: &mut Vm, f: ExternalNativeFn) -> u16 {
    if let Some(pos) = vm
        .external_natives
        .iter()
        .position(|&existing| existing as usize == f as usize)
    {
        return pos as u16;
    }
    let id = vm.external_natives.len();
    assert!(
        id < u16::MAX as usize,
        "too many external native dispatchers registered"
    );
    vm.external_natives.push(f);
    id as u16
}

/// Allocate a `NativeFnCell` backed by a registered [`ExternalNativeFn`] dispatcher and `op_id`.
pub fn alloc_external_native_fn(
    vm: &mut Vm,
    name: &str,
    mod_id: u16,
    op_id: u16,
) -> Result<HeapPtr32, OutOfMemory> {
    let packed = ((mod_id as u32) << 16) | (op_id as u32);
    alloc_native_fn(vm, BuiltinId::InvokeExternalNative as u32, name, packed)
}

/// Out-of-line helper so the 4 KiB uninitialized stack buffer never enlarges `call_builtin`'s frame.
#[inline(never)]
fn parse_inline_ascii_json(vm: &mut Vm, ptr: HeapPtr32) -> Result<Value, Value> {
    let (raw_ptr, byte_len) = unsafe {
        let base = vm.heap.ptr_to_raw(ptr);
        let cell = &*(base as *const ibex_heap::StringInlineCell);
        (
            base.add(core::mem::size_of::<ibex_heap::StringInlineCell>()),
            cell.byte_len as usize,
        )
    };
    if byte_len <= 4096 {
        let mut stack_buf = core::mem::MaybeUninit::<[u8; 4096]>::uninit();
        let bytes = unsafe {
            let dst = stack_buf.as_mut_ptr() as *mut u8;
            core::ptr::copy_nonoverlapping(raw_ptr, dst, byte_len);
            core::slice::from_raw_parts(dst, byte_len)
        };
        crate::json::json_parse_bytes(vm, bytes)
    } else {
        let mut owned = vec![0u8; byte_len];
        unsafe {
            core::ptr::copy_nonoverlapping(raw_ptr, owned.as_mut_ptr(), byte_len);
        }
        crate::json::json_parse_bytes(vm, &owned)
    }
}

pub fn call_builtin(
    vm: &mut Vm,
    id: BuiltinId,
    this_val: Value,
    args: &[Value],
    bound_cap: u32,
) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);

    match id {
        BuiltinId::Noop => Ok(Value::UNDEFINED),
        BuiltinId::Print => {
            let out = vm.format_diagnostic_line(args);
            if let Some(ref mut sink) = vm.print_sink {
                sink(&out);
            } else {
                println!("{out}");
            }
            Ok(Value::UNDEFINED)
        }
        BuiltinId::NowMs => {
            let ms = match vm.host_env.clock {
                crate::host::HostClock::System => vm.start_instant.elapsed().as_secs_f64() * 1000.0,
                _ => vm.host_env.clock.now_ms() as f64,
            };
            Ok(Value::from_f64(ms))
        }
        BuiltinId::DateNow => Ok(Value::from_f64(vm.host_env.clock.now_ms() as f64)),
        BuiltinId::ParseInt => crate::es_extras::builtin_parse_int(vm, arg0, arg1),
        BuiltinId::ParseFloat => crate::es_extras::builtin_parse_float(vm, arg0),
        BuiltinId::GlobalIsNaN => Ok(Value::from_bool(
            crate::coerce::to_number(vm, arg0)?.is_nan(),
        )),
        BuiltinId::GlobalIsFinite => Ok(Value::from_bool(
            crate::coerce::to_number(vm, arg0)?.is_finite(),
        )),
        BuiltinId::InvokeHostCap => {
            let cap = HostCap(bound_cap);
            let Some(mut handler) = vm.host_cap_handler.take() else {
                return Err(vm.make_type_error("no host capability handler registered"));
            };
            let res = handler(vm, cap, args);
            vm.host_cap_handler = Some(handler);
            res
        }
        BuiltinId::InvokeExternalNative => {
            let mod_id = (bound_cap >> 16) as usize;
            let op_id = (bound_cap & 0xFFFF) as u16;
            match vm.external_natives.get(mod_id).copied() {
                Some(f) => f(vm, this_val, args, op_id),
                None => Err(vm.make_type_error("unregistered external native function")),
            }
        }

        // Object builtins
        BuiltinId::ObjectCtor => {
            if arg0.is_object() {
                return Ok(arg0);
            }
            if arg0.is_bool()
                || arg0.is_number()
                || arg0.is_string()
                || arg0.is_bigint()
                || arg0.is_symbol()
            {
                return crate::func_meta::box_primitive(vm, arg0, None);
            }
            let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 4)
                .map_err(|_| vm.make_range_error("out of memory"))?;
            Ok(Value::from_object(obj))
        }
        BuiltinId::ObjectKeys => crate::descriptor::builtin_object_keys_values_entries(vm, arg0, 0),
        BuiltinId::ObjectValues => {
            crate::descriptor::builtin_object_keys_values_entries(vm, arg0, 1)
        }
        BuiltinId::ObjectEntries => {
            crate::descriptor::builtin_object_keys_values_entries(vm, arg0, 2)
        }
        BuiltinId::ObjectAssign => {
            if arg0.is_null() || arg0.is_undefined() {
                return Err(vm.make_type_error("Cannot convert undefined or null to object"));
            }
            let target_val = if arg0.is_object() {
                arg0
            } else if arg0.is_bool()
                || arg0.is_number()
                || arg0.is_string()
                || arg0.is_symbol()
                || arg0.is_bigint()
            {
                crate::func_meta::box_primitive(vm, arg0, None)?
            } else {
                return Err(vm.make_type_error("Cannot convert value to object"));
            };
            let mut scope = vm.root_scope();
            let h_tgt = scope.root(target_val);
            let h_srcs = scope.root_slice(&args[1..]);
            for si in 0..scope.slice_len(h_srcs) {
                let src = scope.slice_get(h_srcs, si);
                if src.is_null() || src.is_undefined() {
                    continue;
                }
                if src.is_string() {
                    let s_str = unsafe {
                        heap_string_to_rust(scope.vm_ref().heap.cage_base(), src.as_ptr().unwrap())
                    };
                    let units: Vec<u16> = s_str.encode_utf16().collect();
                    for (i, u) in units.into_iter().enumerate() {
                        let ch = String::from_utf16_lossy(&[u]);
                        let cp = scope
                            .vm()
                            .alloc_str(&ch)
                            .map_err(|_| scope.vm().make_range_error("oom"))?;
                        let atom = scope.vm().roots.atoms.intern(&i.to_string());
                        let tgt_live = scope.get(h_tgt);
                        crate::object::put_prop_with_ic(
                            scope.vm(),
                            tgt_live,
                            atom,
                            Value::from_string(cp),
                            None,
                        )?;
                    }
                    continue;
                }
                if !src.is_object() {
                    continue;
                }
                let sp = src.as_ptr().unwrap();
                let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(sp) as *const CellHeader) };
                if hdr.kind() == Some(CellKind::Object) {
                    let keys = crate::descriptor::order_own_prop_keys(
                        &scope.vm_ref().roots.atoms,
                        scope.vm_ref().shapes.own_keys_in_order(hdr.extra),
                    );
                    for (atom, desc) in keys {
                        if (desc.attrs & crate::shape::PROP_ENUMERABLE) == 0
                            || crate::collections::is_internal_hidden_key(
                                scope.vm_ref().roots.atoms.get_str(atom),
                            )
                        {
                            continue;
                        }
                        let src_v = scope.slice_get(h_srcs, si);
                        let src_live = src_v.as_ptr().unwrap();
                        let v = crate::descriptor::read_own_prop_value(
                            scope.vm(),
                            src_v,
                            src_live,
                            desc,
                        )?;
                        let tgt_live = scope.get(h_tgt);
                        crate::object::put_prop_with_ic(scope.vm(), tgt_live, atom, v, None)?;
                    }
                } else {
                    // Proxy, Array, Function, TypedArray, etc. via Reflect.ownKeys + gOPD + Get
                    let keys_arr = crate::proxy::builtin_reflect(scope.vm(), 6, &[src])?;
                    let h_keys = scope.root(keys_arr);
                    let klen = array_len(scope.vm_ref(), keys_arr.as_ptr().unwrap());
                    let a_enum = scope.vm().roots.atoms.intern("enumerable");
                    for ki in 0..klen {
                        let key = array_get(scope.vm_ref(), scope.get_ptr(h_keys), ki);
                        let h_k = scope.root(key);
                        let src_v = scope.slice_get(h_srcs, si);
                        let desc = crate::proxy::builtin_reflect(scope.vm(), 9, &[src_v, key])?;
                        if desc.is_undefined() || desc.is_null() {
                            continue;
                        }
                        let is_en = get_prop_by_atom(scope.vm(), desc, a_enum);
                        if is_en != Value::TRUE {
                            continue;
                        }
                        let kv = scope.get(h_k);
                        let atom = crate::collections::prop_key_to_atom(scope.vm(), kv);
                        let src_v = scope.slice_get(h_srcs, si);
                        let v = crate::object::get_prop_result(scope.vm(), src_v, atom, None)?;
                        let tgt_live = scope.get(h_tgt);
                        crate::object::put_prop_with_ic(scope.vm(), tgt_live, atom, v, None)?;
                    }
                }
            }
            Ok(scope.get(h_tgt))
        }
        BuiltinId::ObjectCreate => {
            if !arg0.is_object() && !arg0.is_null() {
                return Err(vm.make_type_error("Object prototype may only be an Object or null"));
            }
            let proto = if arg0.is_object() {
                arg0.as_ptr().unwrap()
            } else {
                HeapPtr32::NULL
            };
            let saved = vm.push_root(arg1);
            let obj = alloc_object_with_proto(vm, proto, 4).map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("out of memory")
            })?;
            let obj_val = Value::from_object(obj);
            let props = vm.root_at(saved);
            vm.pop_roots(saved);
            if !props.is_undefined() {
                return crate::descriptor::builtin_define_properties(vm, obj_val, props);
            }
            Ok(obj_val)
        }
        BuiltinId::ObjectFreeze => {
            if crate::proxy::is_proxy(vm, arg0) {
                let saved = vm.push_root(arg0);
                crate::proxy::proxy_set_integrity_level(vm, arg0.as_ptr().unwrap(), true)
                    .inspect_err(|_| vm.pop_roots(saved))?;
                let out = vm.root_at(saved);
                vm.pop_roots(saved);
                return Ok(out);
            }
            if arg0.is_object() {
                freeze_object(vm, arg0.as_ptr().unwrap());
            }
            Ok(arg0)
        }
        BuiltinId::ObjectIsFrozen => {
            if arg0.is_object() {
                Ok(Value::from_bool(is_object_frozen(
                    vm,
                    arg0.as_ptr().unwrap(),
                )))
            } else {
                Ok(Value::TRUE)
            }
        }
        BuiltinId::ObjectGetProto => {
            if arg0.is_null() || arg0.is_undefined() {
                return Err(vm.make_type_error("Cannot convert undefined or null to object"));
            }
            if crate::proxy::is_proxy(vm, arg0) {
                return crate::proxy::proxy_get_prototype_of(vm, arg0.as_ptr().unwrap());
            }
            let p = prototype_of(vm, arg0);
            Ok(if p.is_null() {
                Value::NULL
            } else {
                Value::from_object(p)
            })
        }
        BuiltinId::ObjectHasOwn => Ok(Value::from_bool(
            crate::descriptor::has_own_property_checked(vm, arg0, arg1, true)?,
        )),
        BuiltinId::ObjectProtoHasOwn => Ok(Value::from_bool(
            crate::descriptor::has_own_property_checked(vm, this_val, arg0, false)?,
        )),
        BuiltinId::ObjectProtoPropIsEnumerable => Ok(Value::from_bool(
            crate::descriptor::property_is_enumerable(vm, this_val, arg0)?,
        )),
        BuiltinId::ObjectProtoIsPrototypeOf => {
            crate::proxy_ops::builtin_is_prototype_or_has_instance(vm, this_val, arg0, bound_cap)
        }
        BuiltinId::ObjectProtoToString => {
            if !this_val.is_undefined() && !this_val.is_null() {
                let mut scope = vm.root_scope();
                let h_this = scope.root(this_val);
                let tag_atom =
                    scope
                        .vm()
                        .roots
                        .atoms
                        .intern(&crate::collections::symbol_to_prop_key(
                            crate::collections::SYM_TO_STRING_TAG,
                        ));
                let tag_v = crate::object::get_prop_result(scope.vm(), this_val, tag_atom, None)?;
                if tag_v.is_string() {
                    let custom = unsafe {
                        heap_string_to_rust(
                            scope.vm_ref().heap.cage_base(),
                            tag_v.as_ptr().unwrap(),
                        )
                    };
                    let formatted = format!("[object {custom}]");
                    let s = scope
                        .vm()
                        .alloc_str(&formatted)
                        .map_err(|_| scope.vm().make_range_error("oom"))?;
                    return Ok(Value::from_string(s));
                }
                let tv = scope.get(h_this);
                let tag = if tv.is_number() {
                    "[object Number]"
                } else if tv.is_string() {
                    "[object String]"
                } else if tv.is_bool() {
                    "[object Boolean]"
                } else if tv.is_object() {
                    if let Some(prim) = crate::func_meta::unbox_primitive(scope.vm(), tv) {
                        if prim.is_bool() {
                            "[object Boolean]"
                        } else if prim.is_number() {
                            "[object Number]"
                        } else if prim.is_string() {
                            "[object String]"
                        } else {
                            "[object Object]"
                        }
                    } else if crate::gen_proto::is_arguments_obj(scope.vm_ref(), tv) {
                        "[object Arguments]"
                    } else if crate::proxy::is_callable(scope.vm_ref(), tv) {
                        "[object Function]"
                    } else if crate::array_generic::is_array_value(scope.vm(), tv)? {
                        "[object Array]"
                    } else {
                        let tv = scope.get(h_this);
                        let hdr = unsafe {
                            *(scope.vm_ref().heap.ptr_to_raw(tv.as_ptr().unwrap())
                                as *const CellHeader)
                        };
                        match hdr.kind() {
                            Some(CellKind::RegExp) => "[object RegExp]",
                            Some(CellKind::Object)
                                if crate::date::is_date_object(scope.vm(), tv) =>
                            {
                                "[object Date]"
                            }
                            Some(CellKind::Object)
                                if crate::stack_trace::is_error_obj(scope.vm_ref(), tv) =>
                            {
                                "[object Error]"
                            }
                            _ => "[object Object]",
                        }
                    }
                } else {
                    "[object Object]"
                };
                let s = scope
                    .vm()
                    .alloc_str(tag)
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                return Ok(Value::from_string(s));
            }
            let tag = if this_val.is_undefined() {
                "[object Undefined]"
            } else {
                "[object Null]"
            };
            let s = vm.alloc_str(tag).map_err(|_| vm.make_range_error("oom"))?;
            Ok(Value::from_string(s))
        }

        // Array builtins
        BuiltinId::ArrayCtor => {
            if args.len() == 1 && arg0.is_number() {
                let n = arg0.as_f64_unchecked();
                if n >= 0.0 && (n as u32 as f64) == n {
                    let arr = alloc_array(vm, (n as usize).min(64), ElementsKind::HoleyValues)
                        .map_err(|_| vm.make_range_error("oom"))?;
                    array_set_length(vm, arr, n as u32);
                    return Ok(Value::from_object(arr));
                }
                return Err(vm.make_range_error("Invalid array length"));
            }
            let saved = vm.roots.handles.len();
            for &v in args {
                vm.push_root(v);
            }
            let arr = alloc_array(vm, args.len(), ElementsKind::PackedDouble).map_err(|_| {
                vm.pop_roots(saved);
                vm.make_range_error("oom")
            })?;
            let arr_slot = vm.push_root(Value::from_object(arr));
            for i in 0..args.len() {
                let a = vm.root_at(arr_slot).as_ptr().unwrap();
                let v = vm.root_at(saved + i);
                if array_push(vm, a, v).is_err() {
                    vm.pop_roots(saved);
                    return Err(vm.make_range_error("oom"));
                }
            }
            let res = vm.root_at(arr_slot);
            vm.pop_roots(saved);
            Ok(res)
        }
        BuiltinId::ArrayIsArray => {
            let is_arr = crate::array_generic::is_array_value(vm, arg0)?;
            Ok(Value::from_bool(is_arr))
        }
        BuiltinId::ArrayFrom => crate::builtins_extra::builtin_array_from(vm, this_val, args),
        BuiltinId::ArrayPush => crate::array_generic::builtin_array_push(vm, this_val, args),
        BuiltinId::ArrayPop => crate::array_generic::builtin_array_pop(vm, this_val),
        BuiltinId::ArrayShift => crate::array_generic::builtin_array_shift(vm, this_val),
        BuiltinId::ArraySlice => crate::array_generic::builtin_array_slice(vm, this_val, args),
        BuiltinId::ArrayJoin => crate::array_generic::builtin_array_join(vm, this_val, args),
        BuiltinId::ArrayIndexOf => {
            crate::array_generic::builtin_array_index_of_or_includes(vm, false, this_val, args)
        }
        BuiltinId::ArrayIncludes => {
            crate::array_generic::builtin_array_index_of_or_includes(vm, true, this_val, args)
        }
        BuiltinId::ArrayMap => crate::array_generic::builtin_array_iter(
            vm,
            crate::array_generic::IterOp::Map,
            this_val,
            args,
        ),
        BuiltinId::ArrayFilter => crate::array_generic::builtin_array_iter(
            vm,
            crate::array_generic::IterOp::Filter,
            this_val,
            args,
        ),
        BuiltinId::ArrayForEach => crate::array_generic::builtin_array_iter(
            vm,
            crate::array_generic::IterOp::ForEach,
            this_val,
            args,
        ),
        BuiltinId::ArraySome => crate::array_generic::builtin_array_iter(
            vm,
            crate::array_generic::IterOp::Some,
            this_val,
            args,
        ),
        BuiltinId::ArrayEvery => crate::array_generic::builtin_array_iter(
            vm,
            crate::array_generic::IterOp::Every,
            this_val,
            args,
        ),
        BuiltinId::ArrayFind => crate::array_generic::builtin_array_iter(
            vm,
            crate::array_generic::IterOp::Find,
            this_val,
            args,
        ),
        BuiltinId::ArrayReduce => {
            crate::array_generic::builtin_array_reduce(vm, false, this_val, args)
        }
        BuiltinId::ArrayConcat => crate::array_generic::array_concat(vm, this_val, args),
        BuiltinId::ArrayReverse => crate::array_generic::builtin_array_reverse(vm, this_val),
        BuiltinId::ArrayFill => crate::array::builtin_array_fill(vm, this_val, args),
        BuiltinId::ArraySort => crate::array_generic::builtin_array_sort(vm, this_val, args),

        // String builtins
        BuiltinId::StringCtor => {
            if args.is_empty() {
                return Ok(Value::from_string(vm.roots.empty_str));
            }
            if arg0.is_symbol() {
                let s = vm.format_value(arg0);
                let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
                return Ok(Value::from_string(sp));
            }
            // A string, given or returned by `ToPrimitive`, is the result itself, not a copy.
            let prim = crate::coerce::to_primitive(vm, arg0, crate::coerce::PrimHint::String)?;
            if prim.is_string() {
                return Ok(prim);
            }
            let s = crate::coerce::to_string_val(vm, prim)?;
            let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
            Ok(Value::from_string(sp))
        }
        BuiltinId::StringFromCharCode => {
            let mut scope = vm.root_scope();
            let h_args = scope.root_slice(args);
            let mut units = Vec::with_capacity(args.len());
            for i in 0..scope.slice_len(h_args) {
                let a = scope.slice_get(h_args, i);
                let n = crate::coerce::to_number(scope.vm(), a)?;
                units.push(to_int32(n) as u16);
            }
            let s = String::from_utf16_lossy(&units);
            let sp = scope
                .vm()
                .alloc_str(&s)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            Ok(Value::from_string(sp))
        }
        BuiltinId::StringSlice => crate::string_ops::string_slice(vm, this_val, arg0, arg1, true),
        BuiltinId::StringSubstring => {
            crate::string_ops::string_slice(vm, this_val, arg0, arg1, false)
        }
        BuiltinId::StringIndexOf => {
            if this_val.is_null() || this_val.is_undefined() {
                return Err(
                    vm.make_type_error("String.prototype.indexOf called on null or undefined")
                );
            }
            if this_val.is_string() && arg0.is_string() && (arg1.is_undefined() || arg1.is_number())
            {
                let from = if arg1.is_undefined() {
                    0usize
                } else {
                    let n = arg1.as_f64_unchecked();
                    if n.is_nan() || n <= 0.0 {
                        0
                    } else if n >= usize::MAX as f64 {
                        usize::MAX
                    } else {
                        n as usize
                    }
                };
                let idx = unsafe {
                    crate::string::heap_string_index_of(
                        vm.heap.cage_base(),
                        this_val.as_ptr().unwrap(),
                        arg0.as_ptr().unwrap(),
                        from,
                    )
                };
                return Ok(Value::from_f64(idx.map(|i| i as f64).unwrap_or(-1.0)));
            }
            let mut scope = vm.root_scope();
            let h_t = scope.root(this_val);
            let h_a0 = scope.root(arg0);
            let h_a1 = scope.root(arg1);
            let tv = scope.get(h_t);
            let s = crate::coerce::to_string_val(scope.vm(), tv)?;
            let a0 = scope.get(h_a0);
            let needle = crate::coerce::to_string_val(scope.vm(), a0)?;
            let a1 = scope.get(h_a1);
            let from = if a1.is_undefined() {
                0usize
            } else {
                let n = crate::coerce::to_number(scope.vm(), a1)?;
                if n.is_nan() || n <= 0.0 {
                    0
                } else if n >= usize::MAX as f64 {
                    usize::MAX
                } else {
                    n.trunc() as usize
                }
            };
            if crate::simd::is_ascii_simd(s.as_bytes())
                && crate::simd::is_ascii_simd(needle.as_bytes())
            {
                let idx = crate::string::find_bytes_index_of(s.as_bytes(), needle.as_bytes(), from);
                return Ok(Value::from_f64(idx.map(|i| i as f64).unwrap_or(-1.0)));
            }
            let su: Vec<u16> = s.encode_utf16().collect();
            let nu: Vec<u16> = needle.encode_utf16().collect();
            let idx = crate::string::find_u16_index_of(&su, &nu, from);
            Ok(Value::from_f64(idx.map(|i| i as f64).unwrap_or(-1.0)))
        }
        BuiltinId::StringIncludes => {
            if this_val.is_null() || this_val.is_undefined() {
                return Err(
                    vm.make_type_error("String.prototype.includes called on null or undefined")
                );
            }
            let (this_val, arg0, arg1) = if arg0.is_object() {
                let mut sc = vm.root_scope();
                let (ht, ha0, ha1) = (sc.root(this_val), sc.root(arg0), sc.root(arg1));
                if crate::string_ops::is_regexp_es(sc.vm(), arg0)? {
                    return Err(sc.vm().make_type_error("First argument to String.prototype.includes must not be a regular expression"));
                }
                (sc.get(ht), sc.get(ha0), sc.get(ha1))
            } else {
                (this_val, arg0, arg1)
            };
            if this_val.is_string() && arg0.is_string() && (arg1.is_undefined() || arg1.is_number())
            {
                let from = if arg1.is_undefined() {
                    0usize
                } else {
                    let n = arg1.as_f64_unchecked();
                    if n.is_nan() || n <= 0.0 {
                        0
                    } else if n >= usize::MAX as f64 {
                        usize::MAX
                    } else {
                        n as usize
                    }
                };
                let hit = unsafe {
                    crate::string::heap_string_index_of(
                        vm.heap.cage_base(),
                        this_val.as_ptr().unwrap(),
                        arg0.as_ptr().unwrap(),
                        from,
                    )
                }
                .is_some();
                return Ok(Value::from_bool(hit));
            }
            let mut scope = vm.root_scope();
            let h_t = scope.root(this_val);
            let h_a0 = scope.root(arg0);
            let h_a1 = scope.root(arg1);
            let tv = scope.get(h_t);
            let s = crate::coerce::to_string_val(scope.vm(), tv)?;
            let a0 = scope.get(h_a0);
            let needle = crate::coerce::to_string_val(scope.vm(), a0)?;
            let a1 = scope.get(h_a1);
            let from = if a1.is_undefined() {
                0usize
            } else {
                let n = crate::coerce::to_number(scope.vm(), a1)?;
                if n.is_nan() || n <= 0.0 {
                    0
                } else if n >= usize::MAX as f64 {
                    usize::MAX
                } else {
                    n.trunc() as usize
                }
            };
            if crate::simd::is_ascii_simd(s.as_bytes())
                && crate::simd::is_ascii_simd(needle.as_bytes())
            {
                return Ok(Value::from_bool(
                    crate::string::find_bytes_index_of(s.as_bytes(), needle.as_bytes(), from)
                        .is_some(),
                ));
            }
            let su: Vec<u16> = s.encode_utf16().collect();
            let nu: Vec<u16> = needle.encode_utf16().collect();
            Ok(Value::from_bool(
                crate::string::find_u16_index_of(&su, &nu, from).is_some(),
            ))
        }
        BuiltinId::StringStartsWith => {
            crate::string_ops::string_starts_with(vm, this_val, arg0, arg1)
        }
        BuiltinId::StringEndsWith => crate::string_ops::string_ends_with(vm, this_val, arg0, arg1),
        BuiltinId::StringSplit => {
            if this_val.is_null() || this_val.is_undefined() {
                return Err(
                    vm.make_type_error("String.prototype.split called on null or undefined")
                );
            }
            if arg0.is_object() {
                let mut scope = vm.root_scope();
                let h_this = scope.root(this_val);
                let h_sep = scope.root(arg0);
                let h_lim = scope.root(arg1);
                if let Some(split_fn) = crate::string_ops::get_symbol_method(
                    scope.vm(),
                    arg0,
                    crate::collections::SYM_SPLIT,
                )? {
                    let (sv, tv, lv) = (scope.get(h_sep), scope.get(h_this), scope.get(h_lim));
                    return scope.vm().call_value(split_fn, sv, &[tv, lv]);
                }
            }
            let saved = vm.push_root(this_val);
            let r_sep = vm.push_root(arg0);
            let r_lim = vm.push_root(arg1);
            let s = crate::coerce::to_string_val(vm, vm.root_at(saved))
                .inspect_err(|_| vm.pop_roots(saved))?;
            let lim_arg = vm.root_at(r_lim);
            let limit: usize = if lim_arg.is_undefined() {
                u32::MAX as usize
            } else {
                let n =
                    crate::coerce::to_number(vm, lim_arg).inspect_err(|_| vm.pop_roots(saved))?;
                (to_int32(n) as u32) as usize
            };
            let sep_arg = vm.root_at(r_sep);
            let sep_is_undef = sep_arg.is_undefined();
            let sep = if sep_is_undef {
                String::new()
            } else {
                crate::coerce::to_string_val(vm, sep_arg).inspect_err(|_| vm.pop_roots(saved))?
            };
            vm.pop_roots(saved);
            if limit == 0 {
                let arr = alloc_array(vm, 0, ElementsKind::PackedValues)
                    .map_err(|_| vm.make_range_error("oom"))?;
                return Ok(Value::from_object(arr));
            }
            let parts: Vec<String> = if sep_is_undef {
                vec![s]
            } else if sep.is_empty() {
                let units: Vec<u16> = s.encode_utf16().take(limit).collect();
                units
                    .into_iter()
                    .map(|u| String::from_utf16_lossy(&[u]))
                    .collect()
            } else {
                s.split(&sep).take(limit).map(|p| p.to_owned()).collect()
            };
            let arr = alloc_array(vm, parts.len().max(4), ElementsKind::PackedValues)
                .map_err(|_| vm.make_range_error("oom"))?;
            let arr_saved = vm.push_root(Value::from_object(arr));
            for part in parts {
                let sp = vm.alloc_str(&part).map_err(|_| {
                    vm.pop_roots(arr_saved);
                    vm.make_range_error("oom")
                })?;
                let a = vm.root_at(arr_saved).as_ptr().unwrap();
                let _ = array_push(vm, a, Value::from_string(sp));
            }
            let res = vm.root_at(arr_saved);
            vm.pop_roots(arr_saved);
            Ok(res)
        }
        BuiltinId::StringTrim => crate::string_ops::string_trim(vm, this_val),
        BuiltinId::StringToLower => crate::string_ops::string_to_lower(vm, this_val),
        BuiltinId::StringToUpper => crate::string_ops::string_to_upper(vm, this_val),
        BuiltinId::StringCharAt => crate::string_ops::string_char_at(vm, this_val, arg0),
        BuiltinId::StringCharCodeAt => crate::string_ops::string_char_code_at(vm, this_val, arg0),
        BuiltinId::StringRepeat => crate::string_ops::string_repeat(vm, this_val, arg0),
        BuiltinId::StringReplace => crate::string_ops::string_replace(vm, this_val, arg0, arg1),

        // Number & Boolean
        BuiltinId::NumberCtor => {
            let n = if args.is_empty() {
                0.0
            } else if arg0.is_bigint() {
                crate::bigint::read_bigint(vm, arg0.as_ptr().unwrap()).to_f64()
            } else {
                crate::coerce::to_number(vm, arg0)?
            };
            Ok(Value::from_f64(n))
        }
        BuiltinId::NumberIsNaN => Ok(Value::from_bool(arg0.as_f64().is_some_and(|n| n.is_nan()))),
        BuiltinId::NumberIsFinite => Ok(Value::from_bool(
            arg0.as_f64().is_some_and(|n| n.is_finite()),
        )),
        BuiltinId::NumberIsInteger => Ok(Value::from_bool(
            arg0.as_f64()
                .is_some_and(|n| n.is_finite() && n.trunc() == n),
        )),
        BuiltinId::NumberIsSafeInteger => Ok(Value::from_bool(arg0.as_f64().is_some_and(|n| {
            n.is_finite() && n.trunc() == n && n.abs() <= 9_007_199_254_740_991.0
        }))),
        BuiltinId::NumberToFixed => {
            let prim = if this_val.is_number() {
                this_val
            } else if let Some(u) = crate::func_meta::unbox_primitive(vm, this_val)
                && u.is_number()
            {
                u
            } else {
                return Err(vm.make_type_error("Number.prototype.toFixed requires a number"));
            };
            let n = prim.as_f64().unwrap_or(f64::NAN);
            let d = if arg0.is_undefined() {
                0usize
            } else {
                let f = crate::coerce::to_number(vm, arg0)?;
                if f.is_nan() {
                    0
                } else if !(0.0..=100.0).contains(&f.trunc()) {
                    return Err(
                        vm.make_range_error("toFixed() digits argument must be between 0 and 100")
                    );
                } else {
                    f.trunc() as usize
                }
            };
            let s = if !n.is_finite() || n.abs() >= 1e21 {
                js_f64_to_string(n)
            } else {
                let v = if n == 0.0 { 0.0 } else { n };
                format!("{v:.d$}")
            };
            let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
            Ok(Value::from_string(sp))
        }
        BuiltinId::NumberToString => {
            let prim = if this_val.is_number() {
                this_val
            } else if let Some(u) = crate::func_meta::unbox_primitive(vm, this_val)
                && u.is_number()
            {
                u
            } else {
                return Err(vm.make_type_error("Number.prototype.toString requires a number"));
            };
            let n = prim.as_f64().unwrap_or(f64::NAN);
            let radix = if arg0.is_undefined() {
                10u32
            } else {
                let r = crate::coerce::to_number(vm, arg0)?;
                if r.is_nan() || r.is_infinite() {
                    return Err(vm.make_range_error("toString() radix must be between 2 and 36"));
                }
                let ri = r.trunc();
                if !(2.0..=36.0).contains(&ri) {
                    return Err(vm.make_range_error("toString() radix must be between 2 and 36"));
                }
                ri as u32
            };
            let s = if radix == 10 {
                js_f64_to_string(n)
            } else {
                js_f64_to_radix_string(n, radix)
            };
            let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
            Ok(Value::from_string(sp))
        }
        BuiltinId::BooleanCtor => {
            let b = unsafe { value_to_bool(vm.heap.cage_base(), arg0) };
            Ok(Value::from_bool(b))
        }

        // Math
        BuiltinId::MathAbs => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.abs())),
        BuiltinId::MathFloor => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.floor())),
        BuiltinId::MathCeil => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.ceil())),
        BuiltinId::MathRound => Ok(Value::from_f64(
            (crate::coerce::to_number(vm, arg0)? + 0.5).floor(),
        )),
        BuiltinId::MathTrunc => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.trunc())),
        BuiltinId::MathSqrt => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.sqrt())),
        BuiltinId::MathPow => {
            let saved = vm.push_root(arg1);
            let a = crate::coerce::to_number(vm, arg0);
            let b_val = vm.root_at(saved);
            vm.pop_roots(saved);
            let a = a?;
            let b = crate::coerce::to_number(vm, b_val)?;
            if a.abs() == 1.0 && b.is_infinite() {
                return Ok(Value::from_f64(f64::NAN));
            }
            Ok(Value::from_f64(a.powf(b)))
        }
        BuiltinId::MathSin => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.sin())),
        BuiltinId::MathCos => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.cos())),
        BuiltinId::MathLog => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.ln())),
        BuiltinId::MathExp => Ok(Value::from_f64(crate::coerce::to_number(vm, arg0)?.exp())),
        BuiltinId::MathImul => {
            let saved = vm.push_root(arg1);
            let a_res = crate::coerce::to_number(vm, arg0);
            let b_val = vm.root_at(saved);
            vm.pop_roots(saved);
            let a = to_int32(a_res?);
            let b = to_int32(crate::coerce::to_number(vm, b_val)?);
            Ok(Value::from_i32(a.wrapping_mul(b)))
        }
        BuiltinId::MathClz32 => {
            let a = to_int32(crate::coerce::to_number(vm, arg0)?) as u32;
            Ok(Value::from_f64(a.leading_zeros() as f64))
        }
        BuiltinId::MathRandom => {
            // xorshift64*
            let mut x = vm.rng_state;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            vm.rng_state = x;
            let r =
                ((x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64) * (1.0 / 9007199254740992.0);
            Ok(Value::from_f64(r))
        }
        BuiltinId::MathMin | BuiltinId::MathMax => {
            let is_min = id == BuiltinId::MathMin;
            let saved = vm.roots.handles.len();
            for &a in args {
                vm.push_root(a);
            }
            let mut m = if is_min {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
            let mut saw_nan = false;
            for i in 0..args.len() {
                let n = match crate::coerce::to_number(vm, vm.root_at(saved + i)) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                if n.is_nan() {
                    saw_nan = true;
                } else if !saw_nan
                    && ((is_min && (n < m || (n == 0.0 && m == 0.0 && n.is_sign_negative())))
                        || (!is_min && (n > m || (n == 0.0 && m == 0.0 && n.is_sign_positive()))))
                {
                    m = n;
                }
            }
            vm.pop_roots(saved);
            Ok(if saw_nan {
                Value::NAN
            } else {
                Value::from_f64(m)
            })
        }

        // JSON
        BuiltinId::JsonParse => {
            let r_rev = vm.push_root(arg1);
            let parsed = if arg0.is_string() {
                let ptr = arg0.as_ptr().unwrap();
                let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
                if hdr.kind() == Some(CellKind::StringExternal)
                    && (hdr.flags() & ibex_heap::FLAG_TWO_BYTE) == 0
                {
                    let r_s = vm.push_root(arg0);
                    let (data_ptr, byte_len) = unsafe {
                        let s = &*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::StringExternalCell);
                        (s.data_ptr, s.byte_len as usize)
                    };
                    let bytes = unsafe { core::slice::from_raw_parts(data_ptr, byte_len) };
                    let res = crate::json::json_parse_bytes(vm, bytes);
                    vm.pop_roots(r_s);
                    res
                } else if hdr.kind() == Some(CellKind::StringInline)
                    && (hdr.flags() & ibex_heap::FLAG_TWO_BYTE) == 0
                {
                    parse_inline_ascii_json(vm, ptr)
                } else {
                    let s = unsafe { heap_string_to_rust(vm.heap.cage_base(), ptr) };
                    json_parse(vm, &s)
                }
            } else {
                let s = vm.format_value(arg0);
                json_parse(vm, &s)
            };
            let rev_live = vm.root_at(r_rev);
            vm.pop_roots(r_rev);
            let val = parsed?;
            if rev_live.is_undefined() {
                Ok(val)
            } else {
                json_parse_with_reviver(vm, val, rev_live)
            }
        }
        BuiltinId::JsonStringify => {
            let arg2 = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            json_stringify_full(vm, arg0, arg1, arg2)
        }

        // Errors
        BuiltinId::ErrorCtor
        | BuiltinId::TypeErrorCtor
        | BuiltinId::RangeErrorCtor
        | BuiltinId::ReferenceErrorCtor
        | BuiltinId::SyntaxErrorCtor
        | BuiltinId::EvalErrorCtor
        | BuiltinId::URIErrorCtor => {
            let (proto, name) = match id {
                BuiltinId::TypeErrorCtor => (vm.roots.intrinsics.type_error_proto, "TypeError"),
                BuiltinId::RangeErrorCtor => (vm.roots.intrinsics.range_error_proto, "RangeError"),
                BuiltinId::ReferenceErrorCtor => {
                    (vm.roots.intrinsics.reference_error_proto, "ReferenceError")
                }
                BuiltinId::SyntaxErrorCtor => {
                    (vm.roots.intrinsics.syntax_error_proto, "SyntaxError")
                }
                BuiltinId::EvalErrorCtor | BuiltinId::URIErrorCtor => {
                    let err_name = if id == BuiltinId::EvalErrorCtor {
                        "EvalError"
                    } else {
                        "URIError"
                    };
                    let g = Value::from_object(vm.roots.intrinsics.global_obj);
                    let a_ctor = vm.roots.atoms.intern(err_name);
                    let ctor_v = get_prop_by_atom(vm, g, a_ctor);
                    let p = if ctor_v.is_object() {
                        let pv = get_prop_by_atom(vm, ctor_v, vm.wk.prototype);
                        pv.as_ptr()
                            .filter(|_| pv.is_object())
                            .unwrap_or(vm.roots.intrinsics.error_proto)
                    } else {
                        vm.roots.intrinsics.error_proto
                    };
                    (p, err_name)
                }
                _ => (vm.roots.intrinsics.error_proto, "Error"),
            };
            crate::stack_trace::make_error_from_ctor(vm, proto, name, arg0, arg1)
        }
        BuiltinId::ErrorIsError => Ok(Value::from_bool(crate::stack_trace::is_error_obj(vm, arg0))),
        BuiltinId::ErrorCaptureStackTrace => {
            crate::stack_trace::builtin_error_capture_stack_trace(vm, args)
        }
        BuiltinId::ErrorToString => crate::stack_trace::builtin_error_to_string(vm, this_val),

        // Function
        BuiltinId::FunctionCtor => crate::builtins_extra::builtin_function_ctor(vm, args),
        BuiltinId::FunctionCall => {
            let rest = if args.len() > 1 { &args[1..] } else { &[] };
            vm.call_value(this_val, arg0, rest)
        }
        BuiltinId::FunctionApply => {
            if !crate::proxy::is_callable(vm, this_val) {
                return Err(vm.make_type_error("Function.prototype.apply called on non-callable"));
            }
            if arg1.is_null() || arg1.is_undefined() {
                return vm.call_value(this_val, arg0, &[]);
            }
            if !arg1.is_object() {
                return Err(vm.make_type_error("CreateListFromArrayLike called on non-object"));
            }
            let ptr = arg1.as_ptr().unwrap();
            let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
            if hdr.kind() == Some(CellKind::Array) {
                let len = apply_arg_count(vm, array_len(vm, ptr) as u64)?;
                if len <= 8 {
                    let mut buf = [Value::UNDEFINED; 8];
                    for (i, slot) in buf.iter_mut().enumerate().take(len) {
                        *slot = array_get(vm, ptr, i);
                    }
                    return vm.call_value(this_val, arg0, &buf[..len]);
                }
                let mut call_args = Vec::with_capacity(len);
                for i in 0..len {
                    call_args.push(array_get(vm, ptr, i));
                }
                return vm.call_value(this_val, arg0, &call_args);
            }
            let mut scope = vm.root_scope();
            let h_fn = scope.root(this_val);
            let h_this = scope.root(arg0);
            let h_arr = scope.root(arg1);
            let len = crate::array_generic::to_length(scope.vm(), arg1)?;
            let len = apply_arg_count(scope.vm(), len)?;
            let mut call_args = Vec::with_capacity(len.min(1024));
            for i in 0..len {
                let a = scope.get(h_arr);
                let v = crate::array_generic::elem_get(scope.vm(), a, i as u64)?;
                scope.root(v);
                call_args.push(v);
            }
            // Refresh rooted args in case GC moved them during elem_get
            let base = scope.vm_ref().roots.handles.len() - call_args.len();
            for (i, slot) in call_args.iter_mut().enumerate() {
                *slot = scope.vm_ref().root_at(base + i);
            }
            let f = scope.get(h_fn);
            let t = scope.get(h_this);
            scope.vm().call_value(f, t, &call_args)
        }

        // ArrayBuffer & TypedArrays
        BuiltinId::ArrayBufferCtor => {
            let mut scope = vm.root_scope();
            let h_a1 = scope.root(arg1);
            let byte_len = crate::typed_array::parse_ta_index(
                scope.vm(),
                arg0,
                "Invalid array buffer length",
            )?;
            let opts = scope.get(h_a1);
            if opts.is_object() {
                let a_max = scope.vm().roots.atoms.intern("maxByteLength");
                let max_v = crate::object::get_prop_result(scope.vm(), opts, a_max, None)?;
                if !max_v.is_undefined() {
                    let max_len = crate::typed_array::parse_ta_index(
                        scope.vm(),
                        max_v,
                        "Invalid maxByteLength",
                    )?;
                    if byte_len > max_len {
                        return Err(scope
                            .vm()
                            .make_range_error("byteLength exceeds maxByteLength"));
                    }
                    let ab = crate::typed_array::alloc_resizable_array_buffer(
                        scope.vm(),
                        byte_len,
                        max_len,
                    )
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                    return Ok(Value::from_object(ab));
                }
            }
            let ab = alloc_array_buffer(scope.vm(), byte_len)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            Ok(Value::from_object(ab))
        }
        BuiltinId::TypedArrayBaseCtor => {
            Err(vm.make_type_error("Abstract class TypedArray not directly constructable"))
        }
        BuiltinId::Uint8ArrayCtor
        | BuiltinId::Int32ArrayCtor
        | BuiltinId::Float64ArrayCtor
        | BuiltinId::BigInt64ArrayCtor
        | BuiltinId::BigUint64ArrayCtor => {
            if crate::func_meta::current_new_target(vm).is_undefined() {
                return Err(vm.make_type_error("TypedArray constructor requires 'new'"));
            }
            let kind = match id {
                BuiltinId::Int32ArrayCtor => TypedArrayKind::Int32,
                BuiltinId::Float64ArrayCtor => TypedArrayKind::Float64,
                BuiltinId::BigInt64ArrayCtor => TypedArrayKind::BigInt64,
                BuiltinId::BigUint64ArrayCtor => TypedArrayKind::BigUint64,
                _ => TypedArrayKind::Uint8,
            };
            crate::typed_array::alloc_ta_from_arg(vm, kind, args)
        }
        BuiltinId::TypedArrayProtoOp => {
            crate::typed_array_proto::dispatch_ta_proto_op(vm, bound_cap, this_val, args)
        }
        BuiltinId::ArrayBufferProtoOp => {
            crate::typed_array_proto::dispatch_ab_proto_op(vm, bound_cap, this_val, args)
        }
        BuiltinId::TypedArrayFill => {
            crate::typed_array::builtin_typed_array_fill(vm, this_val, args)
        }
        BuiltinId::TypedArraySubarray => {
            crate::typed_array::builtin_typed_array_subarray(vm, this_val, args)
        }
        BuiltinId::TypedArraySet => crate::typed_array::builtin_typed_array_set(vm, this_val, args),
        BuiltinId::TypedArrayFrom => {
            crate::typed_array_proto::builtin_ta_from_generic(vm, this_val, args)
        }
        BuiltinId::TypedArrayOf => {
            crate::typed_array_proto::builtin_ta_of_generic(vm, this_val, args)
        }
        BuiltinId::BoundCallback => {
            if let Some(res) = crate::promise::try_invoke_promise_finally_cb(vm, bound_cap, args) {
                res
            } else {
                crate::builtins_extra::invoke_bound_callback(vm, bound_cap, this_val, args)
            }
        }
        BuiltinId::RegExpCtor => crate::regexp_js::builtin_regexp_ctor(vm, args),
        BuiltinId::RegExpExec => crate::regexp_js::builtin_regexp_exec(vm, this_val, args),
        BuiltinId::RegExpTest => crate::regexp_js::builtin_regexp_test(vm, this_val, args),
        BuiltinId::RegExpToString => crate::regexp_js::builtin_regexp_to_string(vm, this_val),
        BuiltinId::StringMatch => crate::string_ops::builtin_string_match(vm, this_val, arg0),
        BuiltinId::StringMatchAll => {
            if bound_cap == 1 {
                crate::regexp_js::regexp_match_all_iter_next(vm, this_val)
            } else {
                crate::string_ops::builtin_string_match_all(vm, this_val, arg0)
            }
        }
        BuiltinId::StringSearch => crate::string_ops::builtin_string_search(vm, this_val, arg0),
        BuiltinId::BigIntCtor => crate::bigint::builtin_bigint_ctor(vm, args),
        BuiltinId::BigIntAsIntN => crate::bigint::builtin_bigint_as_n(vm, args, true),
        BuiltinId::BigIntAsUintN => crate::bigint::builtin_bigint_as_n(vm, args, false),
        BuiltinId::BigIntToString | BuiltinId::SymbolToString => {
            crate::intrinsics::dispatch_proto_misc(vm, id, this_val, args, bound_cap)
        }
        BuiltinId::PromiseCtor => crate::promise::builtin_promise_ctor(vm, args),
        BuiltinId::PromiseResolve => {
            if bound_cap == 1 {
                crate::promise::invoke_resolve_thenable_job(vm, this_val, args)
            } else {
                crate::promise::builtin_promise_resolve(vm, this_val, args)
            }
        }
        BuiltinId::PromiseReject => crate::promise::builtin_promise_reject(vm, this_val, args),
        BuiltinId::PromiseAll => crate::promise::builtin_promise_combinator(vm, this_val, 0, args),
        BuiltinId::PromiseRace => crate::promise::builtin_promise_combinator(vm, this_val, 1, args),
        BuiltinId::PromiseAllSettled => {
            crate::promise::builtin_promise_combinator(vm, this_val, 2, args)
        }
        BuiltinId::PromiseAny => crate::promise::builtin_promise_combinator(vm, this_val, 3, args),
        BuiltinId::PromiseWithResolvers => {
            crate::promise::builtin_promise_with_resolvers(vm, this_val)
        }
        BuiltinId::PromiseThen => crate::promise::builtin_promise_then(vm, this_val, args),
        BuiltinId::PromiseCatch => crate::promise::builtin_promise_catch(vm, this_val, args),
        BuiltinId::PromiseFinally => {
            crate::promise::builtin_promise_finally(vm, this_val, args, bound_cap)
        }
        BuiltinId::QueueMicrotask => crate::promise::builtin_queue_microtask(vm, args),
        BuiltinId::MapCtor => {
            if crate::func_meta::current_new_target(vm).is_undefined() {
                return Err(vm.make_type_error("Constructor Map requires 'new'"));
            }
            crate::collections::builtin_map_ctor(vm, args)
        }
        BuiltinId::MapGet => crate::collections::builtin_map_method(vm, this_val, args, 0),
        BuiltinId::MapSet => crate::collections::builtin_map_method(vm, this_val, args, 1),
        BuiltinId::MapHas => crate::collections::builtin_map_method(vm, this_val, args, 2),
        BuiltinId::MapDelete => crate::collections::builtin_map_method(vm, this_val, args, 3),
        BuiltinId::MapClear => crate::collections::builtin_map_method(vm, this_val, args, 4),
        BuiltinId::MapForEach => crate::collections::builtin_map_method(vm, this_val, args, 5),
        BuiltinId::MapKeys => {
            if bound_cap == 1 {
                crate::collections::builtin_map_method(vm, this_val, args, 9)
            } else {
                crate::collections::builtin_map_method(vm, this_val, args, 6)
            }
        }
        BuiltinId::MapValues => crate::collections::builtin_map_method(vm, this_val, args, 7),
        BuiltinId::MapEntries => crate::collections::builtin_map_method(vm, this_val, args, 8),
        BuiltinId::SetCtor => {
            if crate::func_meta::current_new_target(vm).is_undefined() {
                return Err(vm.make_type_error("Constructor Set requires 'new'"));
            }
            crate::collections::builtin_set_ctor(vm, args)
        }
        BuiltinId::SetAdd => crate::collections::builtin_set_method(vm, this_val, args, 0),
        BuiltinId::SetHas => crate::collections::builtin_set_method(vm, this_val, args, 1),
        BuiltinId::SetDelete => crate::collections::builtin_set_method(vm, this_val, args, 2),
        BuiltinId::SetClear => crate::collections::builtin_set_method(vm, this_val, args, 3),
        BuiltinId::SetForEach => crate::collections::builtin_set_method(vm, this_val, args, 4),
        BuiltinId::SetValues => {
            if bound_cap == 1 {
                crate::collections::builtin_set_method(vm, this_val, args, 7)
            } else {
                crate::collections::builtin_set_method(vm, this_val, args, 5)
            }
        }
        BuiltinId::SetEntries => crate::collections::builtin_set_method(vm, this_val, args, 6),
        BuiltinId::WeakMapCtor => crate::collections::builtin_weakmap_ctor(vm, args),
        BuiltinId::WeakMapGet => crate::collections::builtin_weakmap_method(vm, this_val, args, 0),
        BuiltinId::WeakMapSet => crate::collections::builtin_weakmap_method(vm, this_val, args, 1),
        BuiltinId::WeakMapHas => crate::collections::builtin_weakmap_method(vm, this_val, args, 2),
        BuiltinId::WeakMapDelete => {
            crate::collections::builtin_weakmap_method(vm, this_val, args, 3)
        }
        BuiltinId::WeakSetCtor => crate::collections::builtin_weakset_ctor(vm, args),
        BuiltinId::WeakSetAdd => crate::collections::builtin_weakset_method(vm, this_val, args, 0),
        BuiltinId::WeakSetHas => crate::collections::builtin_weakset_method(vm, this_val, args, 1),
        BuiltinId::WeakSetDelete => {
            crate::collections::builtin_weakset_method(vm, this_val, args, 2)
        }
        BuiltinId::WeakRefCtor => crate::weakref::builtin_weakref_ctor(vm, args),
        BuiltinId::WeakRefDeref => crate::weakref::builtin_weakref_deref(vm, this_val),
        BuiltinId::SymbolCtor => crate::collections::builtin_symbol_ctor(vm, args),
        BuiltinId::SymbolFor => crate::collections::builtin_symbol_for(vm, args),
        BuiltinId::SymbolKeyFor => crate::collections::builtin_symbol_key_for(vm, args),
        BuiltinId::ProxyCtor => crate::collections::builtin_proxy_ctor(vm, args),
        BuiltinId::ProxyRevocable => crate::collections::builtin_proxy_revocable(vm, args),
        BuiltinId::ReflectGet => crate::collections::builtin_reflect(vm, 0, args),
        BuiltinId::ReflectSet => crate::collections::builtin_reflect(vm, 1, args),
        BuiltinId::ReflectHas => crate::collections::builtin_reflect(vm, 2, args),
        BuiltinId::ReflectDelete => crate::collections::builtin_reflect(vm, 3, args),
        BuiltinId::ReflectApply => crate::collections::builtin_reflect(vm, 4, args),
        BuiltinId::ReflectGetProto => crate::collections::builtin_reflect(vm, 5, args),
        BuiltinId::ReflectOwnKeys => crate::collections::builtin_reflect(vm, 6, args),
        BuiltinId::ReflectConstruct => crate::collections::builtin_reflect(vm, 7, args),
        BuiltinId::ReflectDefineProp => crate::collections::builtin_reflect(vm, 8, args),
        BuiltinId::ReflectGetOwnPropDesc => crate::collections::builtin_reflect(vm, 9, args),
        BuiltinId::ReflectIsExtensible => crate::collections::builtin_reflect(vm, 10, args),
        BuiltinId::ReflectPreventExtensions => crate::collections::builtin_reflect(vm, 11, args),
        BuiltinId::ReflectSetProto => crate::collections::builtin_reflect(vm, 12, args),
        BuiltinId::IteratorHelperOp => {
            crate::iterator_helpers::dispatch_iterator_op(vm, bound_cap, this_val, args)
        }
        BuiltinId::DateToPrimitive => {
            if !this_val.is_object() {
                return Err(
                    vm.make_type_error("Date.prototype[Symbol.toPrimitive] called on non-object")
                );
            }
            let hint_s = if arg0.is_string() {
                unsafe { heap_string_to_rust(vm.heap.cage_base(), arg0.as_ptr().unwrap()) }
            } else {
                return Err(
                    vm.make_type_error("Invalid hint for Date.prototype[Symbol.toPrimitive]")
                );
            };
            let order = match hint_s.as_str() {
                "string" | "default" => [vm.wk.to_string, vm.wk.value_of],
                "number" => [vm.wk.value_of, vm.wk.to_string],
                _ => {
                    return Err(
                        vm.make_type_error("Invalid hint for Date.prototype[Symbol.toPrimitive]")
                    );
                }
            };
            let saved = vm.push_root(this_val);
            for m_atom in order {
                let tv = vm.root_at(saved);
                let m = crate::object::get_prop_result(vm, tv, m_atom, None)?;
                if crate::proxy::is_callable(vm, m) {
                    let tv = vm.root_at(saved);
                    let res = vm.call_value(m, tv, &[])?;
                    if !res.is_object() {
                        vm.pop_roots(saved);
                        return Ok(res);
                    }
                }
            }
            vm.pop_roots(saved);
            Err(vm.make_type_error("Cannot convert Date to primitive value"))
        }
        BuiltinId::MathExtra => {
            let x = crate::coerce::to_number(vm, arg0)?;
            let out = match bound_cap {
                0 => x.exp_m1(),
                1 => x.ln_1p(),
                2 => x.sinh(),
                3 => x.cosh(),
                4 => x.tanh(),
                5 => x.asinh(),
                6 => x.acosh(),
                7 => x.atanh(),
                _ => (x as f32) as f64,
            };
            Ok(Value::from_f64(out))
        }
        _ => dispatch_builtin_tail(vm, id, this_val, args, bound_cap, arg0, arg1),
    }
}

/// The most arguments `Function.prototype.apply`, `Reflect.apply` and `Reflect.construct`
/// spread into one call.
const MAX_APPLY_ARGS: usize = 262_144;

/// The count of a spread of `len` arguments, checked before any is read: over
/// `MAX_APPLY_ARGS`, or over what the register stack holds, it throws `RangeError`, and
/// otherwise it charges one fuel unit per argument to be read.
pub(crate) fn apply_arg_count(vm: &mut Vm, len: u64) -> Result<usize, Value> {
    if len > MAX_APPLY_ARGS.min(vm.roots.reg_stack.len()) as u64 {
        return Err(vm.make_range_error("Maximum call stack size exceeded"));
    }
    vm.charge_runtime_fuel(len).map_err(|_| Value::UNDEFINED)?;
    Ok(len as usize)
}

/// Helper to create a callable `NativeFn` bound to a `HostCap` for host-capability injection.
pub fn make_host_cap_fn(vm: &mut Vm, name: &str, cap: HostCap) -> Result<Value, OutOfMemory> {
    let ptr = alloc_native_fn(vm, BuiltinId::InvokeHostCap as u32, name, cap.0)?;
    Ok(Value::from_object(ptr))
}

#[allow(dead_code)]
fn _keep_imports_used(_: ObjectCell, _: fn(&mut Vm, Value, u32) -> Value) {
    let _ = get_prop_by_atom;
}

include!("builtins_tail.rs");
