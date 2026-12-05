//! ES2024/ES2025/ES2026 built-ins: `DisposableStack`, `AsyncDisposableStack`, `SuppressedError`,
//! `Iterator.prototype[Symbol.dispose]`, `Array.fromAsync`, `Promise.try`,
//! `Number.prototype.{toExponential, toPrecision}`, `Map`/`WeakMap` `getOrInsert*`,
//! and Annex B `Object.prototype.{__defineGetter__, __defineSetter__, __lookupGetter__, __lookupSetter__}`.

use crate::builtins::BuiltinId;
use crate::collections::{
    SYM_ASYNC_DISPOSE, SYM_ASYNC_ITERATOR, SYM_DISPOSE, SYM_ITERATOR, SYM_TO_STRING_TAG,
    symbol_to_prop_key,
};
use crate::descriptor::alloc_accessor_pair;
use crate::func_meta::put_own_prop_with_attrs;
use crate::object::{
    alloc_array, alloc_native_fn, alloc_object_with_proto, array_get, array_len, array_push,
    get_prop_by_atom, get_prop_result, prototype_of, put_own_prop_unchecked,
};
use crate::promise::{alloc_promise, resolve_promise, settle_promise};
use crate::proxy::is_callable;
use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind, ElementsKind, OutOfMemory};
use ibex_value::{HeapPtr32, Value};

// Bound-cap tags for `BuiltinId::DisposableOp`
pub const DISP_SYNC_CTOR: u32 = 1;
pub const DISP_SYNC_DISPOSED: u32 = 2;
pub const DISP_SYNC_DISPOSE: u32 = 3;
pub const DISP_SYNC_USE: u32 = 4;
pub const DISP_SYNC_ADOPT: u32 = 5;
pub const DISP_SYNC_DEFER: u32 = 6;
pub const DISP_SYNC_MOVE: u32 = 7;
pub const DISP_ASYNC_CTOR: u32 = 11;
pub const DISP_ASYNC_DISPOSED: u32 = 12;
pub const DISP_ASYNC_DISPOSE: u32 = 13;
pub const DISP_ASYNC_USE: u32 = 14;
pub const DISP_ASYNC_ADOPT: u32 = 15;
pub const DISP_ASYNC_DEFER: u32 = 16;
pub const DISP_ASYNC_MOVE: u32 = 17;
pub const DISP_SUPPRESSED_CTOR: u32 = 20;
pub const DISP_ITER_DISPOSE: u32 = 21;

const K_DS_PROTO: &str = "\0#ds_proto";
const K_ADS_PROTO: &str = "\0#ads_proto";
const K_SE_PROTO: &str = "\0#se_proto";
const S_DS_KIND: &str = "\0#ds_k"; // 1.0 = sync, 2.0 = async
const S_DS_STATE: &str = "\0#ds_st"; // 0.0 = pending, 1.0 = disposed
const S_DS_STACK: &str = "\0#ds_arr"; // Array of [value, method] pairs (stored flat: 2*i, 2*i+1)

fn get_hidden_proto(vm: &mut Vm, key: &str) -> HeapPtr32 {
    let atom = vm.roots.atoms.intern(key);
    let op = vm.roots.intrinsics.object_proto;
    let v = get_prop_by_atom(vm, Value::from_object(op), atom);
    v.as_ptr().filter(|_| v.is_object()).unwrap_or(op)
}

fn read_own_slot_val(vm: &Vm, obj: Value, key: &str) -> Value {
    let Some(ptr) = obj.as_ptr().filter(|_| obj.is_object()) else {
        return Value::UNDEFINED;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return Value::UNDEFINED;
    }
    let Some(atom) = vm.roots.atoms.lookup(key) else {
        return Value::UNDEFINED;
    };
    let Some(desc) = vm.shapes.lookup(hdr.extra, atom) else {
        return Value::UNDEFINED;
    };
    crate::object::read_own_slot(vm, ptr, desc.slot)
}

fn def_disp_method(
    vm: &mut Vm,
    target: HeapPtr32,
    prop: &str,
    fn_name: &str,
    op: u32,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let f = alloc_native_fn(vm, BuiltinId::DisposableOp as u32, fn_name, op)?;
    let atom = vm.roots.atoms.intern(prop);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(
        vm,
        t_live,
        atom,
        Value::from_object(f),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
}

fn def_disp_getter(vm: &mut Vm, target: HeapPtr32, prop: &str, op: u32) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let fn_name = format!("get {prop}");
    let g = alloc_native_fn(vm, BuiltinId::DisposableOp as u32, &fn_name, op)?;
    let r_g = vm.push_root(Value::from_object(g));
    let pair = alloc_accessor_pair(vm, vm.root_at(r_g), Value::UNDEFINED)?;
    let atom = vm.roots.atoms.intern(prop);
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(vm, t_live, atom, pair, PROP_ACCESSOR | PROP_CONFIGURABLE)
}

/// Wire `DisposableStack`, `AsyncDisposableStack`, `SuppressedError`, `Iterator.prototype[Symbol.dispose]`,
/// `Array.fromAsync`, `Promise.try`, `Number.prototype.{toExponential,toPrecision}`,
/// `Map`/`WeakMap` `getOrInsert*`, and `Object.prototype.__define/lookupGetter/Setter__`.
pub fn init_es_extras(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let disp_key = symbol_to_prop_key(SYM_DISPOSE);
    let adisp_key = symbol_to_prop_key(SYM_ASYNC_DISPOSE);
    let tag_key = symbol_to_prop_key(SYM_TO_STRING_TAG);

    // Iterator.prototype[Symbol.dispose]
    let ip = crate::iterator_helpers::get_iterator_proto(vm);
    def_disp_method(vm, ip, &disp_key, "[Symbol.dispose]", DISP_ITER_DISPOSE)?;

    // DisposableStack
    let ds_proto = alloc_object_with_proto(vm, op, 10)?;
    let r_dsp = vm.push_root(Value::from_object(ds_proto));
    def_disp_getter(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        "disposed",
        DISP_SYNC_DISPOSED,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        "dispose",
        "dispose",
        DISP_SYNC_DISPOSE,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        "use",
        "use",
        DISP_SYNC_USE,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        "adopt",
        "adopt",
        DISP_SYNC_ADOPT,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        "defer",
        "defer",
        DISP_SYNC_DEFER,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        "move",
        "move",
        DISP_SYNC_MOVE,
    )?;
    let a_disp = vm.roots.atoms.intern("dispose");
    let disp_fn = get_prop_by_atom(vm, vm.root_at(r_dsp), a_disp);
    let a_sdisp = vm.roots.atoms.intern(&disp_key);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        a_sdisp,
        disp_fn,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let ds_tag = vm.alloc_ascii(b"DisposableStack")?;
    let a_tag = vm.roots.atoms.intern(&tag_key);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        a_tag,
        Value::from_string(ds_tag),
        PROP_CONFIGURABLE,
    )?;
    let ds_ctor = alloc_native_fn(
        vm,
        BuiltinId::DisposableOp as u32,
        "DisposableStack",
        DISP_SYNC_CTOR,
    )?;
    let r_dsc = vm.push_root(Value::from_object(ds_ctor));
    let dsp_v = vm.root_at(r_dsp);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_dsc).as_ptr().unwrap(),
        vm.wk.prototype,
        dsp_v,
        0,
    )?;
    let a_ctor = vm.roots.atoms.intern("constructor");
    let dsc_v = vm.root_at(r_dsc);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_dsp).as_ptr().unwrap(),
        a_ctor,
        dsc_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let a_k = vm.roots.atoms.intern(K_DS_PROTO);
    let dsp_v = vm.root_at(r_dsp);
    put_own_prop_with_attrs(vm, vm.roots.intrinsics.object_proto, a_k, dsp_v, 0)?;
    let a_g = vm.roots.atoms.intern("DisposableStack");
    let dsc_v = vm.root_at(r_dsc);
    put_own_prop_with_attrs(
        vm,
        vm.roots.intrinsics.global_obj,
        a_g,
        dsc_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    vm.pop_roots(r_dsp);

    // AsyncDisposableStack
    let op = vm.roots.intrinsics.object_proto;
    let ads_proto = alloc_object_with_proto(vm, op, 10)?;
    let r_adsp = vm.push_root(Value::from_object(ads_proto));
    def_disp_getter(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        "disposed",
        DISP_ASYNC_DISPOSED,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        "disposeAsync",
        "disposeAsync",
        DISP_ASYNC_DISPOSE,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        "use",
        "use",
        DISP_ASYNC_USE,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        "adopt",
        "adopt",
        DISP_ASYNC_ADOPT,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        "defer",
        "defer",
        DISP_ASYNC_DEFER,
    )?;
    def_disp_method(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        "move",
        "move",
        DISP_ASYNC_MOVE,
    )?;
    let a_adisp = vm.roots.atoms.intern("disposeAsync");
    let adisp_fn = get_prop_by_atom(vm, vm.root_at(r_adsp), a_adisp);
    let a_sadisp = vm.roots.atoms.intern(&adisp_key);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        a_sadisp,
        adisp_fn,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let ads_tag = vm.alloc_ascii(b"AsyncDisposableStack")?;
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        a_tag,
        Value::from_string(ads_tag),
        PROP_CONFIGURABLE,
    )?;
    let ads_ctor = alloc_native_fn(
        vm,
        BuiltinId::DisposableOp as u32,
        "AsyncDisposableStack",
        DISP_ASYNC_CTOR,
    )?;
    let r_adsc = vm.push_root(Value::from_object(ads_ctor));
    let adsp_v = vm.root_at(r_adsp);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_adsc).as_ptr().unwrap(),
        vm.wk.prototype,
        adsp_v,
        0,
    )?;
    let adsc_v = vm.root_at(r_adsc);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_adsp).as_ptr().unwrap(),
        a_ctor,
        adsc_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let a_k = vm.roots.atoms.intern(K_ADS_PROTO);
    let adsp_v = vm.root_at(r_adsp);
    put_own_prop_with_attrs(vm, vm.roots.intrinsics.object_proto, a_k, adsp_v, 0)?;
    let a_g = vm.roots.atoms.intern("AsyncDisposableStack");
    let adsc_v = vm.root_at(r_adsc);
    put_own_prop_with_attrs(
        vm,
        vm.roots.intrinsics.global_obj,
        a_g,
        adsc_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    vm.pop_roots(r_adsp);

    // SuppressedError
    let ep = vm.roots.intrinsics.error_proto;
    let se_proto = alloc_object_with_proto(vm, ep, 4)?;
    let r_sep = vm.push_root(Value::from_object(se_proto));
    let se_name = vm.alloc_ascii(b"SuppressedError")?;
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_sep).as_ptr().unwrap(),
        vm.wk.name,
        Value::from_string(se_name),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let empty = vm.alloc_ascii(b"")?;
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_sep).as_ptr().unwrap(),
        vm.wk.message,
        Value::from_string(empty),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let se_ctor = alloc_native_fn(
        vm,
        BuiltinId::DisposableOp as u32,
        "SuppressedError",
        DISP_SUPPRESSED_CTOR,
    )?;
    let r_sec = vm.push_root(Value::from_object(se_ctor));
    let sep_v = vm.root_at(r_sep);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_sec).as_ptr().unwrap(),
        vm.wk.prototype,
        sep_v,
        0,
    )?;
    let sec_v = vm.root_at(r_sec);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_sep).as_ptr().unwrap(),
        a_ctor,
        sec_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    let a_k = vm.roots.atoms.intern(K_SE_PROTO);
    let sep_v = vm.root_at(r_sep);
    put_own_prop_with_attrs(vm, vm.roots.intrinsics.object_proto, a_k, sep_v, 0)?;
    let a_g = vm.roots.atoms.intern("SuppressedError");
    let sec_v = vm.root_at(r_sec);
    put_own_prop_with_attrs(
        vm,
        vm.roots.intrinsics.global_obj,
        a_g,
        sec_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;
    vm.pop_roots(r_sep);

    // Extra methods on Array, Promise, Number.prototype, Map.prototype, WeakMap.prototype, Object.prototype
    for (target_kind, name, bid) in [
        (0u8, "fromAsync", BuiltinId::ArrayFromAsync),
        (1, "try", BuiltinId::PromiseTry),
        (2, "toExponential", BuiltinId::NumberToExponential),
        (2, "toPrecision", BuiltinId::NumberToPrecision),
        (3, "getOrInsert", BuiltinId::MapGetOrInsert),
        (3, "getOrInsertComputed", BuiltinId::MapGetOrInsertComputed),
        (4, "getOrInsert", BuiltinId::WeakMapGetOrInsert),
        (
            4,
            "getOrInsertComputed",
            BuiltinId::WeakMapGetOrInsertComputed,
        ),
        (5, "__defineGetter__", BuiltinId::ObjectDefineGetter),
        (5, "__defineSetter__", BuiltinId::ObjectDefineSetter),
        (5, "__lookupGetter__", BuiltinId::ObjectLookupGetter),
        (5, "__lookupSetter__", BuiltinId::ObjectLookupSetter),
    ] {
        let f = alloc_native_fn(vm, bid as u32, name, 0)?;
        let atom = vm.roots.atoms.intern(name);
        let target = match target_kind {
            0 => vm.roots.intrinsics.array_ctor,
            1 => vm.roots.intrinsics.promise_ctor,
            2 => vm.roots.intrinsics.number_proto,
            3 => vm.roots.intrinsics.map_proto,
            4 => vm.roots.intrinsics.weakmap_proto,
            _ => vm.roots.intrinsics.object_proto,
        };
        put_own_prop_with_attrs(
            vm,
            target,
            atom,
            Value::from_object(f),
            PROP_WRITABLE | PROP_CONFIGURABLE,
        )?;
    }
    Ok(())
}

fn make_suppressed_error(vm: &mut Vm, error: Value, suppressed: Value, msg: &str) -> Value {
    let mut scope = vm.root_scope();
    let h_err = scope.root(error);
    let h_sup = scope.root(suppressed);
    let proto = get_hidden_proto(scope.vm(), K_SE_PROTO);
    let obj = scope
        .vm()
        .make_error_with_proto(proto, "SuppressedError", msg);
    let h_obj = scope.root(obj);
    let a_error = scope.vm().roots.atoms.intern("error");
    let a_sup = scope.vm().roots.atoms.intern("suppressed");
    let (op, ev) = (scope.get_ptr(h_obj), scope.get(h_err));
    let _ = put_own_prop_with_attrs(
        scope.vm(),
        op,
        a_error,
        ev,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    );
    let (op, sv) = (scope.get_ptr(h_obj), scope.get(h_sup));
    let _ = put_own_prop_with_attrs(scope.vm(), op, a_sup, sv, PROP_WRITABLE | PROP_CONFIGURABLE);
    scope.get(h_obj)
}

fn make_ref_err(vm: &mut Vm, msg: &str) -> Value {
    let p = vm.roots.intrinsics.reference_error_proto;
    vm.make_error_with_proto(p, "ReferenceError", msg)
}

fn require_stack(vm: &mut Vm, this_val: Value, expected_kind: f64) -> Result<HeapPtr32, Value> {
    let k = read_own_slot_val(vm, this_val, S_DS_KIND).as_f64();
    if k != Some(expected_kind) {
        return Err(vm.make_type_error("Incompatible DisposableStack receiver"));
    }
    Ok(this_val.as_ptr().unwrap())
}

fn alloc_stack_obj(vm: &mut Vm, is_async: bool, proto: HeapPtr32) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_p = scope.root(Value::from_object(proto));
    let stack = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_st = scope.root(Value::from_object(stack));
    let p_live = scope.get_ptr(h_p);
    let obj = alloc_object_with_proto(scope.vm(), p_live, 4)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    let a_k = scope.vm().roots.atoms.intern(S_DS_KIND);
    let a_s = scope.vm().roots.atoms.intern(S_DS_STATE);
    let a_arr = scope.vm().roots.atoms.intern(S_DS_STACK);
    let op = scope.get_ptr(h_obj);
    let _ = put_own_prop_unchecked(
        scope.vm(),
        op,
        a_k,
        Value::from_f64(if is_async { 2.0 } else { 1.0 }),
    );
    let op = scope.get_ptr(h_obj);
    let _ = put_own_prop_unchecked(scope.vm(), op, a_s, Value::from_f64(0.0));
    let (op, av) = (scope.get_ptr(h_obj), scope.get(h_st));
    let _ = put_own_prop_unchecked(scope.vm(), op, a_arr, av);
    Ok(scope.get(h_obj))
}

fn push_disposable_pair(
    vm: &mut Vm,
    stack_obj: HeapPtr32,
    val: Value,
    method: Value,
) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_v = scope.root(val);
    let h_m = scope.root(method);
    let arr_v = read_own_slot_val(scope.vm_ref(), Value::from_object(stack_obj), S_DS_STACK);
    let h_arr = scope.root(arr_v);
    let (ap, vv) = (scope.get_ptr(h_arr), scope.get(h_v));
    array_push(scope.vm(), ap, vv).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let (ap, mv) = (scope.get_ptr(h_arr), scope.get(h_m));
    array_push(scope.vm(), ap, mv).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(())
}

/// Dispatch all `BuiltinId::DisposableOp` operations.
pub fn dispatch_disposable_op(
    vm: &mut Vm,
    op: u32,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        DISP_ITER_DISPOSE => {
            let mut scope = vm.root_scope();
            let h_t = scope.root(this_val);
            let a_ret = scope.vm().roots.atoms.intern("return");
            let tv = scope.get(h_t);
            let ret_fn = get_prop_result(scope.vm(), tv, a_ret, None)?;
            if !ret_fn.is_undefined() && !ret_fn.is_null() {
                if !is_callable(scope.vm_ref(), ret_fn) {
                    return Err(scope
                        .vm()
                        .make_type_error("Iterator return is not callable"));
                }
                let tv = scope.get(h_t);
                scope.vm().call_value(ret_fn, tv, &[])?;
            }
            Ok(Value::UNDEFINED)
        }
        DISP_SUPPRESSED_CTOR => {
            let mut scope = vm.root_scope();
            let h_e = scope.root(arg0);
            let h_s = scope.root(arg1);
            let h_m = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
            let mv = scope.get(h_m);
            let msg = if mv.is_undefined() {
                String::new()
            } else {
                crate::coerce::to_string_val(scope.vm(), mv)?
            };
            let (ev, sv) = (scope.get(h_e), scope.get(h_s));
            Ok(make_suppressed_error(scope.vm(), ev, sv, &msg))
        }
        DISP_SYNC_CTOR | DISP_ASYNC_CTOR => {
            let is_async = op == DISP_ASYNC_CTOR;
            let cur_fp = vm.state.fp as usize;
            let nt = vm
                .construct_targets
                .last()
                .and_then(|&(fp, root_idx)| (fp == cur_fp).then(|| vm.root_at(root_idx)))
                .unwrap_or(Value::UNDEFINED);
            if nt.is_undefined() {
                return Err(vm.make_type_error("Constructor requires 'new'"));
            }
            let def_p = get_hidden_proto(vm, if is_async { K_ADS_PROTO } else { K_DS_PROTO });
            let pv = get_prop_by_atom(vm, nt, vm.wk.prototype);
            let proto = pv.as_ptr().filter(|_| pv.is_object()).unwrap_or(def_p);
            alloc_stack_obj(vm, is_async, proto)
        }
        DISP_SYNC_DISPOSED | DISP_ASYNC_DISPOSED => {
            let kind = if op == DISP_SYNC_DISPOSED { 1.0 } else { 2.0 };
            let ptr = require_stack(vm, this_val, kind)?;
            let st = read_own_slot_val(vm, Value::from_object(ptr), S_DS_STATE)
                .as_f64()
                .unwrap_or(0.0);
            Ok(Value::from_bool(st != 0.0))
        }
        DISP_SYNC_USE | DISP_ASYNC_USE => {
            let is_async = op == DISP_ASYNC_USE;
            let ptr = require_stack(vm, this_val, if is_async { 2.0 } else { 1.0 })?;
            let st = read_own_slot_val(vm, Value::from_object(ptr), S_DS_STATE)
                .as_f64()
                .unwrap_or(0.0);
            if st != 0.0 {
                return Err(make_ref_err(vm, "DisposableStack is already disposed"));
            }
            if arg0.is_null() || arg0.is_undefined() {
                return Ok(arg0);
            }
            if !arg0.is_object() {
                return Err(vm.make_type_error("Value is not disposable"));
            }
            let mut scope = vm.root_scope();
            let h_this = scope.root(Value::from_object(ptr));
            let h_v = scope.root(arg0);
            let method = if is_async {
                let a_ad = scope
                    .vm()
                    .roots
                    .atoms
                    .intern(&symbol_to_prop_key(SYM_ASYNC_DISPOSE));
                let m = get_prop_result(scope.vm(), arg0, a_ad, None)?;
                if !m.is_undefined() && !m.is_null() {
                    m
                } else {
                    let a_sd = scope
                        .vm()
                        .roots
                        .atoms
                        .intern(&symbol_to_prop_key(SYM_DISPOSE));
                    let v = scope.get(h_v);
                    get_prop_result(scope.vm(), v, a_sd, None)?
                }
            } else {
                let a_sd = scope
                    .vm()
                    .roots
                    .atoms
                    .intern(&symbol_to_prop_key(SYM_DISPOSE));
                get_prop_result(scope.vm(), arg0, a_sd, None)?
            };
            if !is_callable(scope.vm_ref(), method) {
                return Err(scope.vm().make_type_error("Dispose method is not callable"));
            }
            let (tp, vv) = (scope.get_ptr(h_this), scope.get(h_v));
            push_disposable_pair(scope.vm(), tp, vv, method)?;
            Ok(scope.get(h_v))
        }
        DISP_SYNC_ADOPT | DISP_ASYNC_ADOPT => {
            let is_async = op == DISP_ASYNC_ADOPT;
            let ptr = require_stack(vm, this_val, if is_async { 2.0 } else { 1.0 })?;
            let st = read_own_slot_val(vm, Value::from_object(ptr), S_DS_STATE)
                .as_f64()
                .unwrap_or(0.0);
            if st != 0.0 {
                return Err(make_ref_err(vm, "DisposableStack is already disposed"));
            }
            if !is_callable(vm, arg1) {
                return Err(vm.make_type_error("onDispose callback must be callable"));
            }
            let saved = vm.push_root(arg0);
            push_disposable_pair(vm, ptr, arg0, arg1).inspect_err(|_| vm.pop_roots(saved))?;
            let out = vm.root_at(saved);
            vm.pop_roots(saved);
            Ok(out)
        }
        DISP_SYNC_DEFER | DISP_ASYNC_DEFER => {
            let is_async = op == DISP_ASYNC_DEFER;
            let ptr = require_stack(vm, this_val, if is_async { 2.0 } else { 1.0 })?;
            let st = read_own_slot_val(vm, Value::from_object(ptr), S_DS_STATE)
                .as_f64()
                .unwrap_or(0.0);
            if st != 0.0 {
                return Err(make_ref_err(vm, "DisposableStack is already disposed"));
            }
            if !is_callable(vm, arg0) {
                return Err(vm.make_type_error("onDispose callback must be callable"));
            }
            push_disposable_pair(vm, ptr, Value::UNDEFINED, arg0)?;
            Ok(Value::UNDEFINED)
        }
        DISP_SYNC_MOVE | DISP_ASYNC_MOVE => {
            let is_async = op == DISP_ASYNC_MOVE;
            let ptr = require_stack(vm, this_val, if is_async { 2.0 } else { 1.0 })?;
            let st = read_own_slot_val(vm, Value::from_object(ptr), S_DS_STATE)
                .as_f64()
                .unwrap_or(0.0);
            if st != 0.0 {
                return Err(make_ref_err(vm, "DisposableStack is already disposed"));
            }
            let mut scope = vm.root_scope();
            let h_old = scope.root(Value::from_object(ptr));
            let old_arr = read_own_slot_val(scope.vm_ref(), Value::from_object(ptr), S_DS_STACK);
            let h_old_arr = scope.root(old_arr);
            let def_p =
                get_hidden_proto(scope.vm(), if is_async { K_ADS_PROTO } else { K_DS_PROTO });
            let new_obj = alloc_stack_obj(scope.vm(), is_async, def_p)?;
            let h_new = scope.root(new_obj);
            let a_arr = scope.vm().roots.atoms.intern(S_DS_STACK);
            let a_st = scope.vm().roots.atoms.intern(S_DS_STATE);
            let (np, oa) = (scope.get_ptr(h_new), scope.get(h_old_arr));
            let _ = put_own_prop_unchecked(scope.vm(), np, a_arr, oa);
            let empty_arr = alloc_array(scope.vm(), 0, ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let op_live = scope.get_ptr(h_old);
            let _ =
                put_own_prop_unchecked(scope.vm(), op_live, a_arr, Value::from_object(empty_arr));
            let op_live = scope.get_ptr(h_old);
            let _ = put_own_prop_unchecked(scope.vm(), op_live, a_st, Value::from_f64(1.0));
            Ok(scope.get(h_new))
        }
        DISP_SYNC_DISPOSE | DISP_ASYNC_DISPOSE => {
            let is_async = op == DISP_ASYNC_DISPOSE;
            let ptr = match require_stack(vm, this_val, if is_async { 2.0 } else { 1.0 }) {
                Ok(p) => p,
                Err(e) if is_async => {
                    let saved = vm.push_root(e);
                    let p = alloc_promise(vm).map_err(|_| {
                        vm.pop_roots(saved);
                        vm.make_range_error("oom")
                    })?;
                    let ev = vm.root_at(saved);
                    vm.pop_roots(saved);
                    let _ = settle_promise(vm, p, 2, ev);
                    return Ok(Value::from_object(p));
                }
                Err(e) => return Err(e),
            };
            let st = read_own_slot_val(vm, Value::from_object(ptr), S_DS_STATE)
                .as_f64()
                .unwrap_or(0.0);
            if st != 0.0 {
                if is_async {
                    let p = alloc_promise(vm).map_err(|_| vm.make_range_error("oom"))?;
                    let _ = resolve_promise(vm, p, Value::UNDEFINED);
                    return Ok(Value::from_object(p));
                }
                return Ok(Value::UNDEFINED);
            }
            let mut scope = vm.root_scope();
            let h_this = scope.root(Value::from_object(ptr));
            let arr_v = read_own_slot_val(scope.vm_ref(), Value::from_object(ptr), S_DS_STACK);
            let h_arr = scope.root(arr_v);
            let a_st = scope.vm().roots.atoms.intern(S_DS_STATE);
            let tp = scope.get_ptr(h_this);
            let _ = put_own_prop_unchecked(scope.vm(), tp, a_st, Value::from_f64(1.0));
            let n = array_len(scope.vm_ref(), scope.get_ptr(h_arr)) / 2;
            let mut cur_err = None;
            for idx in (0..n).rev() {
                let ap = scope.get_ptr(h_arr);
                let val = array_get(scope.vm_ref(), ap, idx * 2);
                let method = array_get(scope.vm_ref(), ap, idx * 2 + 1);
                let call_res = if val.is_undefined() {
                    scope.vm().call_value(method, Value::UNDEFINED, &[])
                } else {
                    scope.vm().call_value(method, val, &[val])
                };
                if let Err(e) = call_res {
                    let next_err = if let Some(prev_h) = cur_err {
                        let prev = scope.get(prev_h);
                        make_suppressed_error(
                            scope.vm(),
                            e,
                            prev,
                            "An error was suppressed during disposal.",
                        )
                    } else {
                        e
                    };
                    cur_err = Some(scope.root(next_err));
                }
            }
            if is_async {
                let p =
                    alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("oom"))?;
                let h_p = scope.root(Value::from_object(p));
                if let Some(eh) = cur_err {
                    let (pp, ev) = (scope.get_ptr(h_p), scope.get(eh));
                    let _ = settle_promise(scope.vm(), pp, 2, ev);
                } else {
                    let pp = scope.get_ptr(h_p);
                    let _ = resolve_promise(scope.vm(), pp, Value::UNDEFINED);
                }
                Ok(scope.get(h_p))
            } else if let Some(eh) = cur_err {
                Err(scope.get(eh))
            } else {
                Ok(Value::UNDEFINED)
            }
        }
        _ => Ok(Value::UNDEFINED),
    }
}

/// `Array.fromAsync(items, mapfn?, thisArg?)`
pub fn builtin_array_from_async(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_items = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let h_map = scope.root(args.get(1).copied().unwrap_or(Value::UNDEFINED));
    let h_targ = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
    let p = alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("oom"))?;
    let h_p = scope.root(Value::from_object(p));
    let res = (|| -> Result<Value, Value> {
        let mapfn = scope.get(h_map);
        if !mapfn.is_undefined() && !is_callable(scope.vm_ref(), mapfn) {
            return Err(scope
                .vm()
                .make_type_error("Array.fromAsync mapper must be a function"));
        }
        let items = scope.get(h_items);
        if items.is_null() || items.is_undefined() {
            return Err(scope
                .vm()
                .make_type_error("Cannot convert undefined or null to object"));
        }
        let a_aiter = scope
            .vm()
            .roots
            .atoms
            .intern(&symbol_to_prop_key(SYM_ASYNC_ITERATOR));
        let a_siter = scope
            .vm()
            .roots
            .atoms
            .intern(&symbol_to_prop_key(SYM_ITERATOR));
        let ait = get_prop_result(scope.vm(), items, a_aiter, None)?;
        let raw_elems: Vec<Value> = if !ait.is_undefined() && !ait.is_null() {
            if !is_callable(scope.vm_ref(), ait) {
                return Err(scope
                    .vm()
                    .make_type_error("@@asyncIterator is not callable"));
            }
            let iv = scope.get(h_items);
            let iter = scope.vm().call_value(ait, iv, &[])?;
            if !iter.is_object() {
                return Err(scope
                    .vm()
                    .make_type_error("Async iterator is not an object"));
            }
            let h_it = scope.root(iter);
            let a_next = scope.vm().roots.atoms.intern("next");
            let next_fn = get_prop_result(scope.vm(), iter, a_next, None)?;
            let h_nx = scope.root(next_fn);
            let a_done = scope.vm().roots.atoms.intern("done");
            let a_val = scope.vm().roots.atoms.intern("value");
            let mut out = Vec::new();
            loop {
                let (it_v, nx_v) = (scope.get(h_it), scope.get(h_nx));
                let step = scope.vm().call_value(nx_v, it_v, &[])?;
                // Unwrap resolved Promise step if synchronous microtask settled it
                let step_obj = if step.is_object() {
                    let sp = step.as_ptr().unwrap();
                    let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(sp) as *const CellHeader) };
                    if hdr.kind() == Some(CellKind::Promise) {
                        let h_sp = scope.root(step);
                        let _ = crate::promise::drain_microtasks(scope.vm());
                        let sp_live = scope.get_ptr(h_sp);
                        let pc = unsafe {
                            &*(scope.vm_ref().heap.ptr_to_raw(sp_live)
                                as *const ibex_heap::PromiseCell)
                        };
                        if pc.header.aux() == 2 {
                            return Err(scope.vm_ref().unpack_small_value(pc.result));
                        }
                        scope.vm_ref().unpack_small_value(pc.result)
                    } else {
                        step
                    }
                } else {
                    step
                };
                if !step_obj.is_object() {
                    return Err(scope
                        .vm()
                        .make_type_error("Iterator result is not an object"));
                }
                let h_so = scope.root(step_obj);
                let done_v = get_prop_result(scope.vm(), step_obj, a_done, None)?;
                if unsafe { crate::string::value_to_bool(scope.vm_ref().heap.cage_base(), done_v) }
                {
                    break;
                }
                let so = scope.get(h_so);
                let v = get_prop_result(scope.vm(), so, a_val, None)?;
                out.push(v);
            }
            out
        } else {
            let iv = scope.get(h_items);
            let sit = get_prop_result(scope.vm(), iv, a_siter, None)?;
            if !sit.is_undefined() && !sit.is_null() {
                let iv = scope.get(h_items);
                crate::collections::collect_iterable(scope.vm(), iv)?
            } else {
                let iv = scope.get(h_items);
                let len_u64 = crate::array_generic::to_length(scope.vm(), iv)?;
                if len_u64 > u32::MAX as u64 {
                    return Err(scope.vm().make_range_error("Invalid array length"));
                }
                let len = len_u64 as usize;
                let mut out = Vec::with_capacity(len.min(1024));
                for i in 0..len {
                    let iv = scope.get(h_items);
                    let v = crate::array_generic::elem_get(scope.vm(), iv, i as u64)?;
                    out.push(v);
                }
                out
            }
        };
        let h_raw = scope.root_slice(&raw_elems);
        let out_arr = alloc_array(
            scope.vm(),
            raw_elems.len().max(4),
            ElementsKind::PackedValues,
        )
        .map_err(|_| scope.vm().make_range_error("oom"))?;
        let h_out = scope.root(Value::from_object(out_arr));
        let _ = h_this;
        for i in 0..scope.slice_len(h_raw) {
            let mut v = scope.slice_get(h_raw, i);
            if v.is_object() {
                let vp = v.as_ptr().unwrap();
                let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(vp) as *const CellHeader) };
                if hdr.kind() == Some(CellKind::Promise) {
                    let h_vp = scope.root(v);
                    let _ = crate::promise::drain_microtasks(scope.vm());
                    let vp_live = scope.get_ptr(h_vp);
                    let pc = unsafe {
                        &*(scope.vm_ref().heap.ptr_to_raw(vp_live) as *const ibex_heap::PromiseCell)
                    };
                    if pc.header.aux() == 2 {
                        return Err(scope.vm_ref().unpack_small_value(pc.result));
                    }
                    if pc.header.aux() == 1 {
                        v = scope.vm_ref().unpack_small_value(pc.result);
                    }
                }
            }
            let mf = scope.get(h_map);
            let final_v = if !mf.is_undefined() {
                let ta = scope.get(h_targ);
                scope
                    .vm()
                    .call_value(mf, ta, &[v, Value::from_f64(i as f64)])?
            } else {
                v
            };
            let ap = scope.get_ptr(h_out);
            array_push(scope.vm(), ap, final_v).map_err(|_| scope.vm().make_range_error("oom"))?;
        }
        Ok(scope.get(h_out))
    })();
    match res {
        Ok(val) => {
            let pp = scope.get_ptr(h_p);
            let _ = resolve_promise(scope.vm(), pp, val);
        }
        Err(err) => {
            let pp = scope.get_ptr(h_p);
            let _ = settle_promise(scope.vm(), pp, 2, err);
        }
    }
    Ok(scope.get(h_p))
}

/// `Promise.try(callbackfn, ...args)` using ES2025 `NewPromiseCapability(this)`.
pub fn builtin_promise_try(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Promise.try called on non-object"));
    }
    let cb = args.first().copied().unwrap_or(Value::UNDEFINED);
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    let mut scope = vm.root_scope();
    let h_cb = scope.root(cb);
    let h_rest = scope.root_slice(rest);
    let (p, res_fn, rej_fn) = crate::promise_comb::new_promise_capability(scope.vm(), this_val)?;
    let h_p = scope.root(p);
    let h_res = scope.root(res_fn);
    let h_rej = scope.root(rej_fn);
    let call_args = scope.slice_to_vec(h_rest);
    let cb_v = scope.get(h_cb);
    match scope.vm().call_value(cb_v, Value::UNDEFINED, &call_args) {
        Ok(val) => {
            let rf = scope.get(h_res);
            scope.vm().call_value(rf, Value::UNDEFINED, &[val])?;
        }
        Err(err) => {
            let rj = scope.get(h_rej);
            scope.vm().call_value(rj, Value::UNDEFINED, &[err])?;
        }
    }
    Ok(scope.get(h_p))
}

/// `Number.prototype.toExponential(fractionDigits?)` & `Number.prototype.toPrecision(precision?)`
pub fn builtin_number_format_extra(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    is_precision: bool,
) -> Result<Value, Value> {
    let n = this_val
        .as_f64()
        .or_else(|| crate::func_meta::unbox_primitive(vm, this_val).and_then(|v| v.as_f64()))
        .ok_or_else(|| vm.make_type_error("Number.prototype method requires a Number"))?;
    let n = if n == 0.0 { 0.0 } else { n };
    if !is_precision && arg0.is_undefined() {
        if !n.is_finite() {
            let s = if n.is_nan() {
                "NaN"
            } else if n > 0.0 {
                "Infinity"
            } else {
                "-Infinity"
            };
            let sp = vm
                .alloc_ascii(s.as_bytes())
                .map_err(|_| vm.make_range_error("oom"))?;
            return Ok(Value::from_string(sp));
        }
        let raw = format!("{n:e}");
        let formatted = normalize_exp(&raw);
        let sp = vm
            .alloc_str(&formatted)
            .map_err(|_| vm.make_range_error("oom"))?;
        return Ok(Value::from_string(sp));
    }
    if is_precision && arg0.is_undefined() {
        let s = crate::string::js_f64_to_string(n);
        let sp = vm.alloc_str(&s).map_err(|_| vm.make_range_error("oom"))?;
        return Ok(Value::from_string(sp));
    }
    let d_f = crate::coerce::to_number(vm, arg0)?;
    if !n.is_finite() {
        let s = if n.is_nan() {
            "NaN"
        } else if n > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        };
        let sp = vm
            .alloc_ascii(s.as_bytes())
            .map_err(|_| vm.make_range_error("oom"))?;
        return Ok(Value::from_string(sp));
    }
    let d = if d_f.is_nan() {
        0i64
    } else if !d_f.is_finite() {
        -1
    } else {
        d_f.trunc() as i64
    };
    if is_precision {
        if !(1..=100).contains(&d) {
            return Err(vm.make_range_error("toPrecision() argument must be between 1 and 100"));
        }
        let prec = d as usize;
        let abs_n = n.abs();
        let out = if abs_n == 0.0 {
            if prec == 1 {
                "0".to_string()
            } else {
                format!("0.{}", "0".repeat(prec - 1))
            }
        } else {
            let exp = abs_n.log10().floor() as i32;
            if exp < -6 || exp >= prec as i32 {
                normalize_exp(&format!("{n:.p$e}", p = prec - 1))
            } else {
                let frac = (prec as i32 - 1 - exp).max(0) as usize;
                format!("{n:.frac$}")
            }
        };
        let sp = vm.alloc_str(&out).map_err(|_| vm.make_range_error("oom"))?;
        Ok(Value::from_string(sp))
    } else {
        if !(0..=100).contains(&d) {
            return Err(vm.make_range_error("toExponential() argument must be between 0 and 100"));
        }
        let raw = format!("{n:.p$e}", p = d as usize);
        let formatted = normalize_exp(&raw);
        let sp = vm
            .alloc_str(&formatted)
            .map_err(|_| vm.make_range_error("oom"))?;
        Ok(Value::from_string(sp))
    }
}

fn normalize_exp(s: &str) -> String {
    if let Some((mant, exp)) = s.split_once('e') {
        if exp.starts_with('-') || exp.starts_with('+') {
            format!("{mant}e{exp}")
        } else {
            format!("{mant}e+{exp}")
        }
    } else {
        s.to_owned()
    }
}

/// `Map.prototype.{getOrInsert, getOrInsertComputed}` & `WeakMap.prototype.{getOrInsert, getOrInsertComputed}`
pub fn builtin_map_get_or_insert(
    vm: &mut Vm,
    id: BuiltinId,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let is_weak = matches!(
        id,
        BuiltinId::WeakMapGetOrInsert | BuiltinId::WeakMapGetOrInsertComputed
    );
    let is_computed = matches!(
        id,
        BuiltinId::MapGetOrInsertComputed | BuiltinId::WeakMapGetOrInsertComputed
    );
    let key = args.first().copied().unwrap_or(Value::UNDEFINED);
    let val_or_cb = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if !this_val.is_object() {
        return Err(vm.make_type_error("getOrInsert called on incompatible receiver"));
    }
    let ptr = this_val.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    let expected = if is_weak {
        CellKind::WeakMap
    } else {
        CellKind::Map
    };
    if hdr.kind() != Some(expected) {
        return Err(vm.make_type_error("getOrInsert called on incompatible receiver"));
    }
    if is_computed && !is_callable(vm, val_or_cb) {
        return Err(vm.make_type_error("getOrInsertComputed callback must be callable"));
    }
    if is_weak && !crate::collections::can_be_held_weakly(vm, key) {
        return Err(vm.make_type_error("Invalid value used as weak map key"));
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_key = scope.root(key);
    let h_vc = scope.root(val_or_cb);
    let has_bid = if is_weak {
        BuiltinId::WeakMapHas
    } else {
        BuiltinId::MapHas
    };
    let get_bid = if is_weak {
        BuiltinId::WeakMapGet
    } else {
        BuiltinId::MapGet
    };
    let set_bid = if is_weak {
        BuiltinId::WeakMapSet
    } else {
        BuiltinId::MapSet
    };
    let (tv, kv) = (scope.get(h_this), scope.get(h_key));
    let has = crate::builtins::call_builtin(scope.vm(), has_bid, tv, &[kv], 0)?;
    if has == Value::TRUE {
        let (tv, kv) = (scope.get(h_this), scope.get(h_key));
        return crate::builtins::call_builtin(scope.vm(), get_bid, tv, &[kv], 0);
    }
    let insert_v = if is_computed {
        let (cb, kv) = (scope.get(h_vc), scope.get(h_key));
        scope.vm().call_value(cb, Value::UNDEFINED, &[kv])?
    } else {
        scope.get(h_vc)
    };
    let h_ins = scope.root(insert_v);
    let (tv, kv, iv) = (scope.get(h_this), scope.get(h_key), scope.get(h_ins));
    crate::builtins::call_builtin(scope.vm(), set_bid, tv, &[kv, iv], 0)?;
    Ok(scope.get(h_ins))
}

include!("es_extras_ext.rs");
