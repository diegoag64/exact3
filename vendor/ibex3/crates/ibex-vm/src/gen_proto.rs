//! ES2024 `%GeneratorPrototype%`, `%AsyncGeneratorPrototype%`, `%AsyncIteratorPrototype%`,
//! `%AsyncFunction.prototype%`, FIFO `AsyncGeneratorQueue`, tagged template object cache,
//! and runtime `SetFunctionName`.

use crate::builtins::BuiltinId;
use crate::callbacks::BoundCallback;
use crate::collections::{
    SYM_ASYNC_DISPOSE, SYM_ASYNC_ITERATOR, SYM_TO_STRING_TAG, symbol_to_prop_key,
};
use crate::func_meta::put_own_prop_with_attrs;
use crate::object::{
    alloc_array, alloc_native_fn, alloc_object_with_proto, array_get, array_len, array_pop,
    array_push, array_set, get_prop_by_atom, get_prop_result, put_own_prop_unchecked,
    read_own_slot,
};
use crate::promise::{alloc_promise, make_resolver_pair};
use crate::shape::{PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::vm::Vm;
use ibex_bc::{FN_FLAG_ASYNC, FN_FLAG_ASYNC_GENERATOR, FN_FLAG_GENERATOR};
use ibex_heap::{CellHeader, CellKind, ClosureCell, ElementsKind, OutOfMemory};
use ibex_value::{HeapPtr32, Value};

const K_GEN_PROTO: &str = "\0#generator_proto";
const K_GEN_FN_PROTO: &str = "\0#generator_fn_proto";
const K_ASYNC_ITER_PROTO: &str = "\0#async_iterator_proto";
const K_ASYNC_GEN_PROTO: &str = "\0#async_generator_proto";
const K_ASYNC_GEN_FN_PROTO: &str = "\0#async_generator_fn_proto";
const K_ASYNC_FN_PROTO: &str = "\0#async_fn_proto";
const K_GEN_DRIVER: &str = "\0#gen_driver";
const K_AGEN_DRIVER: &str = "\0#agen_driver";
const K_AGEN_QUEUE: &str = "\0#agen_queue";
const K_AGEN_BUSY: &str = "\0#agen_busy";
const K_AGEN_RESUME_OK: &str = "\0#agen_resume_ok";
const K_AGEN_RESUME_ERR: &str = "\0#agen_resume_err";
const K_AGEN_RESUME_RET: &str = "\0#agen_resume_ret";
const K_ADISPOSE_CHECK: &str = "\0#adispose_check";
const K_ARGS_BRAND: &str = "\0#args";

pub const GEN_NEXT: u32 = 1;
pub const GEN_RETURN: u32 = 2;
pub const GEN_THROW: u32 = 3;
pub const ASYNC_ITER_SELF: u32 = 4;
pub const ASYNC_ITER_DISPOSE: u32 = 5;
pub const AGEN_NEXT: u32 = 6;
pub const AGEN_RETURN: u32 = 7;
pub const AGEN_THROW: u32 = 8;
pub const AGEN_RESUME_OK: u32 = 9;
pub const AGEN_RESUME_ERR: u32 = 10;
pub const ADISPOSE_CHECK: u32 = 11;
pub const OBJ_GET_PROTO: u32 = 12;
pub const OBJ_SET_PROTO: u32 = 13;
pub const OBJ_VALUE_OF: u32 = 14;
pub const STR_NORMALIZE: u32 = 15;
pub const AGEN_RESUME_RET: u32 = 16;

fn shift_queue(vm: &mut Vm, q_ptr: HeapPtr32) {
    let len = array_len(vm, q_ptr);
    if len == 0 {
        return;
    }
    let mut scope = vm.root_scope();
    let h_q = scope.root(Value::from_object(q_ptr));
    for i in 1..len {
        let qp = scope.get_ptr(h_q);
        let v = array_get(scope.vm_ref(), qp, i);
        let _ = array_set(scope.vm(), qp, i - 1, v);
    }
    let qp = scope.get_ptr(h_q);
    let _ = array_pop(scope.vm(), qp);
}

pub(crate) fn get_own_hidden(vm: &Vm, obj: Value, atom: u32) -> Option<Value> {
    let ptr = obj.as_ptr().filter(|_| obj.is_object())?;
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return None;
    }
    let desc = vm.shapes.lookup(hdr.extra, atom)?;
    Some(read_own_slot(vm, ptr, desc.slot))
}

fn lookup_hidden_global_ptr(vm: &Vm, key: &str, fallback: HeapPtr32) -> HeapPtr32 {
    let Some(atom) = vm.roots.atoms.lookup(key) else {
        return fallback;
    };
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    get_own_hidden(vm, g, atom)
        .and_then(|v| v.as_ptr().filter(|_| v.is_object()))
        .unwrap_or(fallback)
}

pub fn get_generator_proto(vm: &Vm) -> HeapPtr32 {
    lookup_hidden_global_ptr(vm, K_GEN_PROTO, vm.roots.intrinsics.object_proto)
}

pub fn get_async_generator_proto(vm: &Vm) -> HeapPtr32 {
    lookup_hidden_global_ptr(vm, K_ASYNC_GEN_PROTO, vm.roots.intrinsics.object_proto)
}

/// Read `FunctionMeta::flags` for a `ClosureCell`.
#[inline]
pub fn closure_flags(vm: &Vm, ptr: HeapPtr32) -> u16 {
    let (fn_id, mod_id) = unsafe {
        let cl = &*(vm.heap.ptr_to_raw(ptr) as *const ClosureCell);
        (cl.header.extra as usize, cl.module_id as usize)
    };
    vm.modules
        .get(mod_id)
        .and_then(|m| m.func_metas.get(fn_id))
        .map_or(0, |meta| meta.flags)
}

/// True if a `ClosureCell` has an own `.prototype` property (constructible, generator, or async generator).
#[inline]
pub fn closure_has_prototype(vm: &Vm, ptr: HeapPtr32) -> bool {
    let flags = closure_flags(vm, ptr);
    (flags & ibex_bc::FN_FLAG_NON_CONSTRUCTIBLE) == 0
        || (flags & (FN_FLAG_GENERATOR | FN_FLAG_ASYNC_GENERATOR)) != 0
}

/// Lazily allocate `fn.prototype` for constructible `ClosureCell`s (with `.constructor = fn`)
/// and generator / async-generator closures (inheriting `%GeneratorPrototype%` / `%AsyncGeneratorPrototype%`).
pub fn ensure_closure_prototype(vm: &mut Vm, receiver: Value) -> Result<Value, Value> {
    let ptr = receiver.as_ptr().unwrap();
    let flags = closure_flags(vm, ptr);
    let is_gen = (flags & FN_FLAG_GENERATOR) != 0;
    let is_agen = (flags & FN_FLAG_ASYNC_GENERATOR) != 0;
    let is_ctor = (flags & ibex_bc::FN_FLAG_NON_CONSTRUCTIBLE) == 0;
    if !is_ctor && !is_gen && !is_agen {
        return Ok(Value::UNDEFINED);
    }
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.has_fn_meta_mat() || hdr.is_frozen_cell() {
        return Ok(Value::UNDEFINED);
    }
    let saved = vm.push_root(receiver);
    let base_proto = if is_agen {
        get_async_generator_proto(vm)
    } else if is_gen {
        get_generator_proto(vm)
    } else {
        vm.roots.intrinsics.object_proto
    };
    let proto_obj = alloc_object_with_proto(vm, base_proto, 4)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let r_proto = vm.push_root(Value::from_object(proto_obj));
    if is_ctor {
        let a_ctor = vm.roots.atoms.intern("constructor");
        let fn_live = vm.root_at(saved);
        put_own_prop_with_attrs(
            vm,
            proto_obj,
            a_ctor,
            fn_live,
            PROP_WRITABLE | PROP_CONFIGURABLE,
        )
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    }
    let fn_ptr = vm.root_at(saved).as_ptr().unwrap();
    let proto_val = vm.root_at(r_proto);
    put_own_prop_with_attrs(vm, fn_ptr, vm.wk.prototype, proto_val, PROP_WRITABLE)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let out = vm.root_at(r_proto);
    vm.pop_roots(saved);
    Ok(out)
}

/// Default `[[Prototype]]` for a `ClosureCell` based on its `FunctionMeta::flags`.
pub fn closure_default_proto(vm: &Vm, cl: &ClosureCell) -> HeapPtr32 {
    let fp = vm.roots.intrinsics.function_proto;
    let flags = vm
        .modules
        .get(cl.module_id as usize)
        .and_then(|m| m.func_metas.get(cl.header.extra as usize))
        .map_or(0, |meta| meta.flags);
    if (flags & FN_FLAG_ASYNC_GENERATOR) != 0 {
        lookup_hidden_global_ptr(vm, K_ASYNC_GEN_FN_PROTO, fp)
    } else if (flags & FN_FLAG_GENERATOR) != 0 {
        lookup_hidden_global_ptr(vm, K_GEN_FN_PROTO, fp)
    } else if (flags & FN_FLAG_ASYNC) != 0 {
        lookup_hidden_global_ptr(vm, K_ASYNC_FN_PROTO, fp)
    } else {
        fp
    }
}

fn put_gen_method(
    vm: &mut Vm,
    target: HeapPtr32,
    key_str: &str,
    fn_name: &str,
    op: u32,
) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let f = alloc_native_fn(vm, BuiltinId::GenProtoOp as u32, fn_name, op)?;
    let atom = vm.roots.atoms.intern(key_str);
    let tp = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(
        vm,
        tp,
        atom,
        Value::from_object(f),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
}

fn put_tag(vm: &mut Vm, target: HeapPtr32, tag: &str) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let s = vm.alloc_ascii(tag.as_bytes())?;
    let atom = vm
        .roots
        .atoms
        .intern(&symbol_to_prop_key(SYM_TO_STRING_TAG));
    let tp = vm.root_at(saved).as_ptr().unwrap();
    vm.pop_roots(saved);
    put_own_prop_with_attrs(vm, tp, atom, Value::from_string(s), PROP_CONFIGURABLE)
}

fn store_hidden_global(vm: &mut Vm, key: &str, val: Value) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(val);
    let atom = vm.roots.atoms.intern(key);
    let g = vm.roots.intrinsics.global_obj;
    let v = vm.root_at(saved);
    vm.pop_roots(saved);
    put_own_prop_with_attrs(vm, g, atom, v, 0)
}

/// Install `%GeneratorPrototype%`, `%GeneratorFunction.prototype%`, `%AsyncIteratorPrototype%`,
/// `%AsyncGeneratorPrototype%`, `%AsyncGeneratorFunction.prototype%`, and `%AsyncFunction.prototype%`.
pub fn init_generator_intrinsics(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let iter_proto = crate::iterator_helpers::get_iterator_proto(vm);
    let fn_proto = vm.roots.intrinsics.function_proto;
    let obj_proto = vm.roots.intrinsics.object_proto;

    // %GeneratorPrototype% -> %IteratorPrototype%
    let gen_proto = alloc_object_with_proto(vm, iter_proto, 8)?;
    let r_gp = vm.push_root(Value::from_object(gen_proto));
    put_gen_method(
        vm,
        vm.root_at(r_gp).as_ptr().unwrap(),
        "next",
        "next",
        GEN_NEXT,
    )?;
    put_gen_method(
        vm,
        vm.root_at(r_gp).as_ptr().unwrap(),
        "return",
        "return",
        GEN_RETURN,
    )?;
    put_gen_method(
        vm,
        vm.root_at(r_gp).as_ptr().unwrap(),
        "throw",
        "throw",
        GEN_THROW,
    )?;
    put_tag(vm, vm.root_at(r_gp).as_ptr().unwrap(), "Generator")?;

    // %GeneratorFunction.prototype% -> Function.prototype
    let gen_fn_proto = alloc_object_with_proto(vm, fn_proto, 4)?;
    let r_gfp = vm.push_root(Value::from_object(gen_fn_proto));
    put_tag(vm, vm.root_at(r_gfp).as_ptr().unwrap(), "GeneratorFunction")?;
    let gp_v = vm.root_at(r_gp);
    let gfp_p = vm.root_at(r_gfp).as_ptr().unwrap();
    put_own_prop_with_attrs(vm, gfp_p, vm.wk.prototype, gp_v, PROP_CONFIGURABLE)?;
    let gfp_v = vm.root_at(r_gfp);
    let gp_p = vm.root_at(r_gp).as_ptr().unwrap();
    let a_ctor = vm.roots.atoms.intern("constructor");
    put_own_prop_with_attrs(vm, gp_p, a_ctor, gfp_v, PROP_CONFIGURABLE)?;

    // %AsyncIteratorPrototype% -> Object.prototype
    let aip = alloc_object_with_proto(vm, obj_proto, 4)?;
    let r_aip = vm.push_root(Value::from_object(aip));
    let k_ai = symbol_to_prop_key(SYM_ASYNC_ITERATOR);
    put_gen_method(
        vm,
        vm.root_at(r_aip).as_ptr().unwrap(),
        &k_ai,
        "[Symbol.asyncIterator]",
        ASYNC_ITER_SELF,
    )?;
    let k_ad = symbol_to_prop_key(SYM_ASYNC_DISPOSE);
    put_gen_method(
        vm,
        vm.root_at(r_aip).as_ptr().unwrap(),
        &k_ad,
        "[Symbol.asyncDispose]",
        ASYNC_ITER_DISPOSE,
    )?;

    // %AsyncGeneratorPrototype% -> %AsyncIteratorPrototype%
    let agp = alloc_object_with_proto(vm, vm.root_at(r_aip).as_ptr().unwrap(), 8)?;
    let r_agp = vm.push_root(Value::from_object(agp));
    put_gen_method(
        vm,
        vm.root_at(r_agp).as_ptr().unwrap(),
        "next",
        "next",
        AGEN_NEXT,
    )?;
    put_gen_method(
        vm,
        vm.root_at(r_agp).as_ptr().unwrap(),
        "return",
        "return",
        AGEN_RETURN,
    )?;
    put_gen_method(
        vm,
        vm.root_at(r_agp).as_ptr().unwrap(),
        "throw",
        "throw",
        AGEN_THROW,
    )?;
    put_tag(vm, vm.root_at(r_agp).as_ptr().unwrap(), "AsyncGenerator")?;

    // %AsyncGeneratorFunction.prototype% -> Function.prototype
    let agfp = alloc_object_with_proto(vm, fn_proto, 4)?;
    let r_agfp = vm.push_root(Value::from_object(agfp));
    put_tag(
        vm,
        vm.root_at(r_agfp).as_ptr().unwrap(),
        "AsyncGeneratorFunction",
    )?;
    let agp_v = vm.root_at(r_agp);
    let agfp_p = vm.root_at(r_agfp).as_ptr().unwrap();
    put_own_prop_with_attrs(vm, agfp_p, vm.wk.prototype, agp_v, PROP_CONFIGURABLE)?;
    let agfp_v = vm.root_at(r_agfp);
    let agp_p = vm.root_at(r_agp).as_ptr().unwrap();
    put_own_prop_with_attrs(vm, agp_p, a_ctor, agfp_v, PROP_CONFIGURABLE)?;

    // %AsyncFunction.prototype% -> Function.prototype
    let afp = alloc_object_with_proto(vm, fn_proto, 4)?;
    let r_afp = vm.push_root(Value::from_object(afp));
    put_tag(vm, vm.root_at(r_afp).as_ptr().unwrap(), "AsyncFunction")?;

    // Internal singleton resume callbacks for AsyncGeneratorQueue & asyncDispose
    let rok = alloc_native_fn(vm, BuiltinId::GenProtoOp as u32, "", AGEN_RESUME_OK)?;
    let r_rok = vm.push_root(Value::from_object(rok));
    let rerr = alloc_native_fn(vm, BuiltinId::GenProtoOp as u32, "", AGEN_RESUME_ERR)?;
    let r_rerr = vm.push_root(Value::from_object(rerr));
    let rret = alloc_native_fn(vm, BuiltinId::GenProtoOp as u32, "", AGEN_RESUME_RET)?;
    let r_rret = vm.push_root(Value::from_object(rret));
    let dchk = alloc_native_fn(vm, BuiltinId::GenProtoOp as u32, "", ADISPOSE_CHECK)?;
    let r_dchk = vm.push_root(Value::from_object(dchk));

    store_hidden_global(vm, K_GEN_PROTO, vm.root_at(r_gp))?;
    store_hidden_global(vm, K_GEN_FN_PROTO, vm.root_at(r_gfp))?;
    store_hidden_global(vm, K_ASYNC_ITER_PROTO, vm.root_at(r_aip))?;
    store_hidden_global(vm, K_ASYNC_GEN_PROTO, vm.root_at(r_agp))?;
    store_hidden_global(vm, K_ASYNC_GEN_FN_PROTO, vm.root_at(r_agfp))?;
    store_hidden_global(vm, K_ASYNC_FN_PROTO, vm.root_at(r_afp))?;
    store_hidden_global(vm, K_AGEN_RESUME_OK, vm.root_at(r_rok))?;
    store_hidden_global(vm, K_AGEN_RESUME_ERR, vm.root_at(r_rerr))?;
    store_hidden_global(vm, K_AGEN_RESUME_RET, vm.root_at(r_rret))?;
    store_hidden_global(vm, K_ADISPOSE_CHECK, vm.root_at(r_dchk))?;

    // Object.prototype.__proto__ accessor (ES2024 Annex B 2.2.1), Object.prototype.valueOf, String.prototype.normalize
    let gp_fn = alloc_native_fn(
        vm,
        BuiltinId::GenProtoOp as u32,
        "get __proto__",
        OBJ_GET_PROTO,
    )?;
    let r_gpf = vm.push_root(Value::from_object(gp_fn));
    let sp_fn = alloc_native_fn(
        vm,
        BuiltinId::GenProtoOp as u32,
        "set __proto__",
        OBJ_SET_PROTO,
    )?;
    let r_spf = vm.push_root(Value::from_object(sp_fn));
    let pair = crate::descriptor::alloc_accessor_pair(vm, vm.root_at(r_gpf), vm.root_at(r_spf))?;
    let op_live = vm.roots.intrinsics.object_proto;
    let a_proto = vm.wk.proto_key;
    put_own_prop_with_attrs(
        vm,
        op_live,
        a_proto,
        pair,
        crate::shape::PROP_ACCESSOR | PROP_CONFIGURABLE,
    )?;
    let op_live = vm.roots.intrinsics.object_proto;
    put_gen_method(vm, op_live, "valueOf", "valueOf", OBJ_VALUE_OF)?;
    let sp_live = vm.roots.intrinsics.string_proto;
    put_gen_method(vm, sp_live, "normalize", "normalize", STR_NORMALIZE)?;

    vm.pop_roots(r_gp);
    Ok(())
}

/// Resolve the prototype for a newly-constructed generator/async-generator instance from the
/// active generator function's `.prototype` (defaulting to `default_proto`).
fn resolve_gen_instance_proto(vm: &mut Vm, default_proto: HeapPtr32) -> Result<HeapPtr32, Value> {
    let callee_val = unsafe {
        if !vm.state.fp.is_null() {
            (*vm.state.fp).closure
        } else {
            Value::UNDEFINED
        }
    };
    if !callee_val.is_object() {
        return Ok(default_proto);
    }
    let mut scope = vm.root_scope();
    let h_def = scope.root(Value::from_object(default_proto));
    let a_proto = scope.vm_ref().wk.prototype;
    let pv = get_prop_result(scope.vm(), callee_val, a_proto, None)?;
    if pv.is_object() {
        Ok(pv.as_ptr().unwrap())
    } else {
        Ok(scope.get_ptr(h_def))
    }
}

/// `BuiltinId::InternalMakeGenerator(driver)` — allocate a generator instance inheriting from `callee.prototype`.
pub fn builtin_make_generator(vm: &mut Vm, driver: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_drv = scope.root(driver);
    let def_proto = get_generator_proto(scope.vm_ref());
    let inst_proto = resolve_gen_instance_proto(scope.vm(), def_proto)?;
    let obj = alloc_object_with_proto(scope.vm(), inst_proto, 2)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    let a_drv = scope.vm().roots.atoms.intern(K_GEN_DRIVER);
    let drv_v = scope.get(h_drv);
    let op = scope.get_ptr(h_obj);
    put_own_prop_with_attrs(scope.vm(), op, a_drv, drv_v, 0)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(scope.get(h_obj))
}

/// `BuiltinId::InternalMakeAsyncGenerator(driver)` — allocate an async generator with FIFO request queue.
pub fn builtin_make_async_generator(vm: &mut Vm, driver: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_drv = scope.root(driver);
    let def_proto = get_async_generator_proto(scope.vm_ref());
    let inst_proto = resolve_gen_instance_proto(scope.vm(), def_proto)?;
    let obj = alloc_object_with_proto(scope.vm(), inst_proto, 4)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    let queue = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_q = scope.root(Value::from_object(queue));
    let a_drv = scope.vm().roots.atoms.intern(K_AGEN_DRIVER);
    let a_q = scope.vm().roots.atoms.intern(K_AGEN_QUEUE);
    let a_busy = scope.vm().roots.atoms.intern(K_AGEN_BUSY);
    let op = scope.get_ptr(h_obj);
    let drv_v = scope.get(h_drv);
    put_own_prop_with_attrs(scope.vm(), op, a_drv, drv_v, 0)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let op = scope.get_ptr(h_obj);
    let q_v = scope.get(h_q);
    put_own_prop_with_attrs(scope.vm(), op, a_q, q_v, 0)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let op = scope.get_ptr(h_obj);
    put_own_prop_with_attrs(scope.vm(), op, a_busy, Value::FALSE, PROP_WRITABLE)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(scope.get(h_obj))
}

fn make_bound_cb(
    vm: &mut Vm,
    key: &str,
    this_arg: Value,
    preset: &[Value],
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_arg);
    let h_pre = scope.root_slice(preset);
    let a_k = scope.vm().roots.atoms.intern(key);
    let g = Value::from_object(scope.vm_ref().roots.intrinsics.global_obj);
    let target = get_prop_by_atom(scope.vm(), g, a_k);
    let h_target = scope.root(target);
    let cb_id = scope.vm().roots.bound_callbacks.len() as u32;
    let tv = scope.get(h_target);
    let thv = scope.get(h_this);
    let preset_args = (0..scope.slice_len(h_pre))
        .map(|i| scope.slice_get(h_pre, i))
        .collect();
    scope
        .vm()
        .roots
        .bound_callbacks
        .push(BoundCallback::BoundFn {
            target: tv,
            this_arg: thv,
            preset_args,
        });
    let nf = alloc_native_fn(scope.vm(), BuiltinId::BoundCallback as u32, "", cb_id)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(Value::from_object(nf))
}

fn async_gen_enqueue(vm: &mut Vm, this_val: Value, arg: Value, mode: f64) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_arg = scope.root(arg);
    let p = alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_p = scope.root(Value::from_object(p));
    let p_ptr = scope.get_ptr(h_p);
    let (res_fn, rej_fn) = make_resolver_pair(scope.vm(), p_ptr)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_res = scope.root(res_fn);
    let h_rej = scope.root(rej_fn);

    let a_drv = scope.vm().roots.atoms.intern(K_AGEN_DRIVER);
    let tv = scope.get(h_this);
    if get_own_hidden(scope.vm_ref(), tv, a_drv).is_none() {
        let err = scope
            .vm()
            .make_type_error("Method AsyncGenerator.prototype called on incompatible receiver");
        let rej = scope.get(h_rej);
        let _ = scope.vm().call_value(rej, Value::UNDEFINED, &[err]);
        return Ok(scope.get(h_p));
    }

    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let req = alloc_object_with_proto(scope.vm(), op, 4)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_req = scope.root(Value::from_object(req));
    let a_mode = scope.vm().roots.atoms.intern("m");
    let a_val = scope.vm().roots.atoms.intern("v");
    let a_res = scope.vm().roots.atoms.intern("r");
    let a_rej = scope.vm().roots.atoms.intern("j");
    let rp = scope.get_ptr(h_req);
    let _ = put_own_prop_unchecked(scope.vm(), rp, a_mode, Value::from_f64(mode));
    let rp = scope.get_ptr(h_req);
    let av = scope.get(h_arg);
    let _ = put_own_prop_unchecked(scope.vm(), rp, a_val, av);
    let rp = scope.get_ptr(h_req);
    let rv = scope.get(h_res);
    let _ = put_own_prop_unchecked(scope.vm(), rp, a_res, rv);
    let rp = scope.get_ptr(h_req);
    let jv = scope.get(h_rej);
    let _ = put_own_prop_unchecked(scope.vm(), rp, a_rej, jv);

    let a_q = scope.vm().roots.atoms.intern(K_AGEN_QUEUE);
    let a_busy = scope.vm().roots.atoms.intern(K_AGEN_BUSY);
    let q_val = get_own_hidden(scope.vm_ref(), scope.get(h_this), a_q).unwrap();
    let req_v = scope.get(h_req);
    let _ = array_push(scope.vm(), q_val.as_ptr().unwrap(), req_v);
    let busy = get_own_hidden(scope.vm_ref(), scope.get(h_this), a_busy).unwrap_or(Value::FALSE);
    if busy != Value::TRUE {
        let tp = scope.get_ptr(h_this);
        let _ = put_own_prop_unchecked(scope.vm(), tp, a_busy, Value::TRUE);
        let tv = scope.get(h_this);
        async_gen_step_head(scope.vm(), tv, None)?;
    }
    Ok(scope.get(h_p))
}

fn async_gen_step_head(
    vm: &mut Vm,
    gen_obj: Value,
    mut resume_override: Option<(f64, Value)>,
) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_gen = scope.root(gen_obj);
    let h_ov = scope.root(resume_override.map_or(Value::UNDEFINED, |(_, v)| v));
    let a_drv = scope.vm().roots.atoms.intern(K_AGEN_DRIVER);
    let a_q = scope.vm().roots.atoms.intern(K_AGEN_QUEUE);
    let a_busy = scope.vm().roots.atoms.intern(K_AGEN_BUSY);
    let a_mode = scope.vm().roots.atoms.intern("m");
    let a_val = scope.vm().roots.atoms.intern("v");
    let a_res = scope.vm().roots.atoms.intern("r");
    let a_rej = scope.vm().roots.atoms.intern("j");
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_value = scope.vm().roots.atoms.intern("value");

    loop {
        let gv = scope.get(h_gen);
        let Some(q_val) = get_own_hidden(scope.vm_ref(), gv, a_q) else {
            return Ok(());
        };
        let q_ptr = q_val.as_ptr().unwrap();
        if array_len(scope.vm_ref(), q_ptr) == 0 {
            let gp = scope.get_ptr(h_gen);
            let _ = put_own_prop_unchecked(scope.vm(), gp, a_busy, Value::FALSE);
            return Ok(());
        }
        let req = array_get(scope.vm_ref(), q_ptr, 0);
        let h_req = scope.root(req);
        let (mode, val, from_override) = if let Some((rm, _)) = resume_override.take() {
            (rm, scope.get(h_ov), true)
        } else {
            let m = get_prop_by_atom(scope.vm(), req, a_mode)
                .as_f64()
                .unwrap_or(0.0);
            let v = get_prop_by_atom(scope.vm(), req, a_val);
            (m, v, false)
        };
        if mode == 2.0 && !from_override {
            // ES2024 27.6.3.6 AsyncGeneratorAwaitReturn: await return value before completing/resuming.
            let h_v = scope.root(val);
            let p_ctor = Value::from_object(scope.vm_ref().roots.intrinsics.promise_ctor);
            let vv = scope.get(h_v);
            match crate::promise_comb::builtin_promise_resolve(scope.vm(), p_ctor, &[vv]) {
                Ok(wp) => {
                    let h_wp = scope.root(wp);
                    let gv = scope.get(h_gen);
                    let ret_cb = make_bound_cb(scope.vm(), K_AGEN_RESUME_RET, gv, &[])?;
                    let h_ok = scope.root(ret_cb);
                    let gv = scope.get(h_gen);
                    let err_cb = make_bound_cb(scope.vm(), K_AGEN_RESUME_ERR, gv, &[])?;
                    let h_err = scope.root(err_cb);
                    let a_then = scope.vm().roots.atoms.intern("then");
                    let wp_v = scope.get(h_wp);
                    let then_fn = get_prop_result(scope.vm(), wp_v, a_then, None)?;
                    let (ok_v, err_v, wp_v) = (scope.get(h_ok), scope.get(h_err), scope.get(h_wp));
                    let _ = scope.vm().call_value(then_fn, wp_v, &[ok_v, err_v]);
                    return Ok(());
                }
                Err(exc) => {
                    let h_exc = scope.root(exc);
                    let q_ptr = get_own_hidden(scope.vm_ref(), scope.get(h_gen), a_q)
                        .unwrap()
                        .as_ptr()
                        .unwrap();
                    shift_queue(scope.vm(), q_ptr);
                    let req_v = scope.get(h_req);
                    let rej_fn = get_prop_by_atom(scope.vm(), req_v, a_rej);
                    let ev = scope.get(h_exc);
                    let _ = scope.vm().call_value(rej_fn, Value::UNDEFINED, &[ev]);
                    continue;
                }
            }
        }
        let drv = get_own_hidden(scope.vm_ref(), scope.get(h_gen), a_drv).unwrap();
        match scope
            .vm()
            .call_value(drv, Value::UNDEFINED, &[val, Value::from_f64(mode)])
        {
            Err(exc) => {
                let h_exc = scope.root(exc);
                let q_ptr = get_own_hidden(scope.vm_ref(), scope.get(h_gen), a_q)
                    .unwrap()
                    .as_ptr()
                    .unwrap();
                shift_queue(scope.vm(), q_ptr);
                let req_v = scope.get(h_req);
                let rej_fn = get_prop_by_atom(scope.vm(), req_v, a_rej);
                let ev = scope.get(h_exc);
                let _ = scope.vm().call_value(rej_fn, Value::UNDEFINED, &[ev]);
            }
            Ok(res) => {
                let h_res = scope.root(res);
                let done = get_prop_by_atom(scope.vm(), res, a_done);
                if done == Value::from_f64(2.0) {
                    let rv = scope.get(h_res);
                    let awaited = get_prop_by_atom(scope.vm(), rv, a_value);
                    let h_aw = scope.root(awaited);
                    let p_ctor = Value::from_object(scope.vm_ref().roots.intrinsics.promise_ctor);
                    let aw_v = scope.get(h_aw);
                    let wrapped =
                        crate::promise_comb::builtin_promise_resolve(scope.vm(), p_ctor, &[aw_v]);
                    match wrapped {
                        Ok(wp) => {
                            let h_wp = scope.root(wp);
                            let gv = scope.get(h_gen);
                            let ok_cb = make_bound_cb(scope.vm(), K_AGEN_RESUME_OK, gv, &[])?;
                            let h_ok = scope.root(ok_cb);
                            let gv = scope.get(h_gen);
                            let err_cb = make_bound_cb(scope.vm(), K_AGEN_RESUME_ERR, gv, &[])?;
                            let h_err = scope.root(err_cb);
                            let a_then = scope.vm().roots.atoms.intern("then");
                            let wp_v = scope.get(h_wp);
                            let then_fn = get_prop_result(scope.vm(), wp_v, a_then, None)?;
                            let ok_v = scope.get(h_ok);
                            let err_v = scope.get(h_err);
                            let wp_v = scope.get(h_wp);
                            let _ = scope.vm().call_value(then_fn, wp_v, &[ok_v, err_v]);
                            return Ok(());
                        }
                        Err(exc) => {
                            let h_exc = scope.root(exc);
                            let q_ptr = get_own_hidden(scope.vm_ref(), scope.get(h_gen), a_q)
                                .unwrap()
                                .as_ptr()
                                .unwrap();
                            shift_queue(scope.vm(), q_ptr);
                            let req_v = scope.get(h_req);
                            let rej_fn = get_prop_by_atom(scope.vm(), req_v, a_rej);
                            let ev = scope.get(h_exc);
                            let _ = scope.vm().call_value(rej_fn, Value::UNDEFINED, &[ev]);
                        }
                    }
                } else {
                    let q_ptr = get_own_hidden(scope.vm_ref(), scope.get(h_gen), a_q)
                        .unwrap()
                        .as_ptr()
                        .unwrap();
                    shift_queue(scope.vm(), q_ptr);
                    let req_v = scope.get(h_req);
                    let res_fn = get_prop_by_atom(scope.vm(), req_v, a_res);
                    let rv = scope.get(h_res);
                    let _ = scope.vm().call_value(res_fn, Value::UNDEFINED, &[rv]);
                }
            }
        }
    }
}

fn async_iter_dispose(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let p = alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_p = scope.root(Value::from_object(p));
    let p_ptr = scope.get_ptr(h_p);
    let (res_fn, rej_fn) = make_resolver_pair(scope.vm(), p_ptr)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_res = scope.root(res_fn);
    let h_rej = scope.root(rej_fn);

    let a_ret = scope.vm().roots.atoms.intern("return");
    let tv = scope.get(h_this);
    let ret_val = match get_prop_result(scope.vm(), tv, a_ret, None) {
        Ok(v) => v,
        Err(e) => {
            let rej = scope.get(h_rej);
            let _ = scope.vm().call_value(rej, Value::UNDEFINED, &[e]);
            return Ok(scope.get(h_p));
        }
    };
    if ret_val.is_undefined() || ret_val.is_null() {
        let res = scope.get(h_res);
        let _ = scope
            .vm()
            .call_value(res, Value::UNDEFINED, &[Value::UNDEFINED]);
        return Ok(scope.get(h_p));
    }
    let tv = scope.get(h_this);
    let call_res = scope.vm().call_value(ret_val, tv, &[]);
    let call_v = match call_res {
        Ok(v) => v,
        Err(e) => {
            let rej = scope.get(h_rej);
            let _ = scope.vm().call_value(rej, Value::UNDEFINED, &[e]);
            return Ok(scope.get(h_p));
        }
    };
    let h_cv = scope.root(call_v);
    let p_ctor = Value::from_object(scope.vm_ref().roots.intrinsics.promise_ctor);
    let cv = scope.get(h_cv);
    let wrapped = match crate::promise_comb::builtin_promise_resolve(scope.vm(), p_ctor, &[cv]) {
        Ok(v) => v,
        Err(e) => {
            let rej = scope.get(h_rej);
            let _ = scope.vm().call_value(rej, Value::UNDEFINED, &[e]);
            return Ok(scope.get(h_p));
        }
    };
    let h_wp = scope.root(wrapped);
    let rv = scope.get(h_res);
    let jv = scope.get(h_rej);
    let check_cb = make_bound_cb(scope.vm(), K_ADISPOSE_CHECK, Value::UNDEFINED, &[rv, jv])?;
    let h_chk = scope.root(check_cb);
    let a_then = scope.vm().roots.atoms.intern("then");
    let wp_v = scope.get(h_wp);
    let then_fn = match get_prop_result(scope.vm(), wp_v, a_then, None) {
        Ok(v) => v,
        Err(e) => {
            let rej = scope.get(h_rej);
            let _ = scope.vm().call_value(rej, Value::UNDEFINED, &[e]);
            return Ok(scope.get(h_p));
        }
    };
    let chk_v = scope.get(h_chk);
    let rej_v = scope.get(h_rej);
    let wp_v = scope.get(h_wp);
    let _ = scope.vm().call_value(then_fn, wp_v, &[chk_v, rej_v]);
    Ok(scope.get(h_p))
}

/// Dispatch `BuiltinId::GenProtoOp`.
pub fn builtin_gen_proto_op(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
    op: u32,
) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    match op {
        GEN_NEXT | GEN_RETURN | GEN_THROW => {
            let a_drv = vm.roots.atoms.intern(K_GEN_DRIVER);
            let Some(drv) = get_own_hidden(vm, this_val, a_drv) else {
                return Err(vm.make_type_error(
                    "Method Generator.prototype called on incompatible receiver",
                ));
            };
            let mode = match op {
                GEN_NEXT => 0.0,
                GEN_THROW => 1.0,
                _ => 2.0,
            };
            vm.call_value(drv, Value::UNDEFINED, &[arg0, Value::from_f64(mode)])
        }
        ASYNC_ITER_SELF => Ok(this_val),
        ASYNC_ITER_DISPOSE => async_iter_dispose(vm, this_val),
        AGEN_NEXT => async_gen_enqueue(vm, this_val, arg0, 0.0),
        AGEN_THROW => async_gen_enqueue(vm, this_val, arg0, 1.0),
        AGEN_RETURN => async_gen_enqueue(vm, this_val, arg0, 2.0),
        AGEN_RESUME_OK => {
            async_gen_step_head(vm, this_val, Some((0.0, arg0)))?;
            Ok(Value::UNDEFINED)
        }
        AGEN_RESUME_ERR => {
            async_gen_step_head(vm, this_val, Some((1.0, arg0)))?;
            Ok(Value::UNDEFINED)
        }
        AGEN_RESUME_RET => {
            async_gen_step_head(vm, this_val, Some((2.0, arg0)))?;
            Ok(Value::UNDEFINED)
        }
        ADISPOSE_CHECK => {
            let res_fn = args.first().copied().unwrap_or(Value::UNDEFINED);
            let rej_fn = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let settled = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            if !settled.is_object() {
                let err = vm.make_type_error("Iterator result is not an object");
                let _ = vm.call_value(rej_fn, Value::UNDEFINED, &[err]);
            } else {
                let _ = vm.call_value(res_fn, Value::UNDEFINED, &[Value::UNDEFINED]);
            }
            Ok(Value::UNDEFINED)
        }
        OBJ_GET_PROTO => {
            let obj = crate::array_generic::require_coercible(vm, this_val, "__proto__")?;
            if crate::collections::is_proxy(vm, obj) {
                return crate::collections::proxy_get_prototype_of(vm, obj.as_ptr().unwrap());
            }
            let p = crate::object::prototype_of(vm, obj);
            Ok(if p.is_null() {
                Value::NULL
            } else {
                Value::from_object(p)
            })
        }
        OBJ_SET_PROTO => {
            if this_val.is_null() || this_val.is_undefined() {
                return Err(vm.make_type_error("Cannot convert undefined or null to object"));
            }
            if !arg0.is_object() && !arg0.is_null() {
                return Ok(Value::UNDEFINED);
            }
            if !this_val.is_object() {
                return Ok(Value::UNDEFINED);
            }
            if crate::collections::is_proxy(vm, this_val) {
                let ok = crate::collections::proxy_set_prototype_of(
                    vm,
                    this_val.as_ptr().unwrap(),
                    arg0,
                )?;
                if !ok {
                    return Err(vm.make_type_error("Proxy setPrototypeOf trap returned falsy"));
                }
                return Ok(Value::UNDEFINED);
            }
            let new_p = if arg0.is_null() {
                HeapPtr32::NULL
            } else {
                arg0.as_ptr().unwrap()
            };
            crate::object::set_prototype_of(vm, this_val.as_ptr().unwrap(), new_p)?;
            Ok(Value::UNDEFINED)
        }
        OBJ_VALUE_OF => crate::array_generic::require_coercible(vm, this_val, "valueOf"),
        STR_NORMALIZE => {
            if this_val.is_null() || this_val.is_undefined() {
                return Err(
                    vm.make_type_error("String.prototype.normalize called on null or undefined")
                );
            }
            let mut scope = vm.root_scope();
            let h_a0 = scope.root(arg0);
            let s = crate::coerce::to_string_val(scope.vm(), this_val)?;
            let a0 = scope.get(h_a0);
            let form = if a0.is_undefined() {
                "NFC".to_owned()
            } else {
                crate::coerce::to_string_val(scope.vm(), a0)?
            };
            if !matches!(form.as_str(), "NFC" | "NFD" | "NFKC" | "NFKD") {
                return Err(scope.vm().make_range_error(
                    "The normalization form should be one of NFC, NFD, NFKC, NFKD.",
                ));
            }
            let sp = scope
                .vm()
                .alloc_str(&s)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

/// `BuiltinId::InternalGetTemplateObject(site_id, cooked_arr, raw_arr)` — ES2024 `GetTemplateObject`.
pub fn builtin_get_template_object(
    vm: &mut Vm,
    site_id: Value,
    cooked: Value,
    raw: Value,
) -> Result<Value, Value> {
    let mod_id = unsafe {
        if !vm.state.fp.is_null() {
            let cl_val = (*vm.state.fp).closure;
            if let Some(cl) = cl_val.as_ptr().filter(|_| cl_val.is_object()) {
                (*(vm.heap.ptr_to_raw(cl) as *const ClosureCell)).module_id
            } else {
                0
            }
        } else {
            0
        }
    };
    let site_num = site_id.as_f64().unwrap_or(0.0) as u32;
    let key = format!("{mod_id}:{site_num}");
    let mut scope = vm.root_scope();
    let h_cooked = scope.root(cooked);
    let h_raw = scope.root(raw);
    let atom = scope.vm().roots.atoms.intern(&key);

    if !scope.vm_ref().roots.template_cache.is_null() {
        let tc = Value::from_object(scope.vm_ref().roots.template_cache);
        let existing = get_prop_by_atom(scope.vm(), tc, atom);
        if existing.is_object() {
            return Ok(existing);
        }
    } else {
        let tc = alloc_object_with_proto(scope.vm(), HeapPtr32::NULL, 8)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        scope.vm().roots.template_cache = tc;
    }

    // Freeze `raw`, attach non-writable/non-enum/non-configurable `.raw` to `cooked`, freeze `cooked`.
    let rp = scope.get_ptr(h_raw);
    crate::descriptor::freeze_object(scope.vm(), rp);
    let a_raw = scope.vm().roots.atoms.intern("raw");
    let cp = scope.get_ptr(h_cooked);
    let rv = scope.get(h_raw);
    put_own_prop_with_attrs(scope.vm(), cp, a_raw, rv, 0)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let cp = scope.get_ptr(h_cooked);
    crate::descriptor::freeze_object(scope.vm(), cp);
    let tc = scope.vm_ref().roots.template_cache;
    let cv = scope.get(h_cooked);
    put_own_prop_unchecked(scope.vm(), tc, atom, cv)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(scope.get(h_cooked))
}

/// `BuiltinId::InternalSetFnName(fn_val, key_val, prefix)` — ES2024 `SetFunctionName`.
pub fn builtin_set_fn_name(
    vm: &mut Vm,
    fn_val: Value,
    key_val: Value,
    prefix: Value,
) -> Result<Value, Value> {
    if !fn_val.is_object() {
        return Ok(fn_val);
    }
    let mut scope = vm.root_scope();
    let h_fn = scope.root(fn_val);
    let h_key = scope.root(key_val);
    let h_pref = scope.root(prefix);

    let key_str = if let Some(sym_id) = key_val.as_symbol() {
        match scope.vm_ref().symbols.description(sym_id) {
            Some(desc) => format!("[{desc}]"),
            None => String::new(),
        }
    } else {
        let kv = scope.get(h_key);
        crate::coerce::to_string_val(scope.vm(), kv)?
    };
    let pref_v = scope.get(h_pref);
    let full_name = if pref_v.is_string() {
        let p = unsafe {
            crate::string::heap_string_to_rust(
                scope.vm_ref().heap.cage_base(),
                pref_v.as_ptr().unwrap(),
            )
        };
        if p.is_empty() {
            key_str
        } else {
            format!("{p} {key_str}")
        }
    } else {
        key_str
    };
    let ns = scope
        .vm()
        .alloc_str(&full_name)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_ns = scope.root(Value::from_string(ns));
    let fp = scope.get_ptr(h_fn);
    let _ = crate::func_meta::materialize_fn_meta(scope.vm(), fp);
    let fp = scope.get_ptr(h_fn);
    let a_name = scope.vm_ref().wk.name;
    let nv = scope.get(h_ns);
    put_own_prop_with_attrs(scope.vm(), fp, a_name, nv, PROP_CONFIGURABLE)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(scope.get(h_fn))
}

/// Returns `true` if `val` is an unmapped `Arguments` exotic object.
pub fn is_arguments_obj(vm: &Vm, val: Value) -> bool {
    let Some(a) = vm.roots.atoms.lookup(K_ARGS_BRAND) else {
        return false;
    };
    get_own_hidden(vm, val, a).is_some()
}

/// Build an ES2024 unmapped `Arguments` object (strict mode) from an array of incoming arguments.
pub fn builtin_make_arguments(vm: &mut Vm, raw_arr_opt: Option<Value>) -> Result<Value, Value> {
    if let Some(v) = raw_arr_opt
        && is_arguments_obj(vm, v)
    {
        return Ok(v);
    }
    let src_arr = match raw_arr_opt {
        Some(v) if v.is_object() => v,
        _ => crate::iter_ops::builtin_internal_frame_args(vm)?,
    };
    let mut scope = vm.root_scope();
    let h_src = scope.root(src_arr);
    let src_is_array = crate::array_generic::is_array_cell(scope.vm_ref(), src_arr).is_some();
    let len = if src_is_array {
        array_len(scope.vm_ref(), src_arr.as_ptr().unwrap())
    } else {
        crate::array_generic::to_length(scope.vm(), src_arr)?.min(65535) as usize
    };
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(scope.vm(), op, len.clamp(4, 32) as u16)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    // Hidden brand for Object.prototype.toString -> "[object Arguments]"
    let a_brand = scope.vm().roots.atoms.intern(K_ARGS_BRAND);
    let obj_p = scope.get_ptr(h_obj);
    put_own_prop_with_attrs(scope.vm(), obj_p, a_brand, Value::TRUE, 0)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    // Indexed own enumerable/writable/configurable properties "0"..len
    for i in 0..len {
        let sv = scope.get(h_src);
        let elem = if src_is_array {
            array_get(scope.vm_ref(), sv.as_ptr().unwrap(), i)
        } else {
            crate::array_generic::elem_get(scope.vm(), sv, i as u64)?
        };
        let h_el = scope.root(elem);
        let a_idx = scope.vm().roots.atoms.intern(&i.to_string());
        let obj_p = scope.get_ptr(h_obj);
        let ev = scope.get(h_el);
        put_own_prop_unchecked(scope.vm(), obj_p, a_idx, ev)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    // Non-enumerable writable configurable `length`
    let a_len = scope.vm_ref().wk.length;
    let obj_p = scope.get_ptr(h_obj);
    put_own_prop_with_attrs(
        scope.vm(),
        obj_p,
        a_len,
        Value::from_f64(len as f64),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    // Non-enumerable writable configurable `[Symbol.iterator]` = Array.prototype.values
    let a_vals = scope.vm().roots.atoms.intern("values");
    let ap_val = Value::from_object(scope.vm_ref().roots.intrinsics.array_proto);
    let arr_vals = get_prop_by_atom(scope.vm(), ap_val, a_vals);
    let h_av = scope.root(arr_vals);
    let k_iter = symbol_to_prop_key(crate::collections::SYM_ITERATOR);
    let a_iter = scope.vm().roots.atoms.intern(&k_iter);
    let obj_p = scope.get_ptr(h_obj);
    let av = scope.get(h_av);
    put_own_prop_with_attrs(
        scope.vm(),
        obj_p,
        a_iter,
        av,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    // Strict-mode non-enumerable non-configurable `callee` accessor throwing TypeError
    let thr = alloc_native_fn(scope.vm(), BuiltinId::ThrowTypeError as u32, "", 0)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_thr = scope.root(Value::from_object(thr));
    let tv = scope.get(h_thr);
    let pair = crate::descriptor::alloc_accessor_pair(scope.vm(), tv, tv)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let a_callee = scope.vm().roots.atoms.intern("callee");
    let obj_p = scope.get_ptr(h_obj);
    put_own_prop_with_attrs(
        scope.vm(),
        obj_p,
        a_callee,
        pair,
        crate::shape::PROP_ACCESSOR,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(scope.get(h_obj))
}

/// `BuiltinId::InternalDefineDataProp`: compact class/object own-property definition & heritage check.
pub fn builtin_define_data_prop(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    if args.len() == 1 {
        // ES2024 15.7.14 step 6: validate non-null superclass is a constructor and return its prototype.
        if !crate::func_meta::is_constructor_value(vm, arg0) {
            return Err(vm.make_type_error("Class extends value is not a constructor or null"));
        }
        let wk_p = vm.wk.prototype;
        let proto = get_prop_result(vm, arg0, wk_p, None)?;
        if !proto.is_object() && !proto.is_null() {
            return Err(
                vm.make_type_error("Class extends value does not have valid prototype property")
            );
        }
        return Ok(proto);
    }
    let arg1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    if !arg0.is_object() {
        return Ok(Value::UNDEFINED);
    }
    let mut scope = vm.root_scope();
    let h_t = scope.root(arg0);
    let h_a1 = scope.root(arg1);
    if args.len() == 2 && arg1.is_object() {
        let wk_p = scope.vm_ref().wk.prototype;
        let tp = scope.get_ptr(h_t);
        let pv = scope.get(h_a1);
        put_own_prop_with_attrs(scope.vm(), tp, wk_p, pv, 0)
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        let a_c = scope.vm().roots.atoms.intern("constructor");
        let pp = scope.get_ptr(h_a1);
        let tv = scope.get(h_t);
        put_own_prop_with_attrs(scope.vm(), pp, a_c, tv, PROP_WRITABLE | PROP_CONFIGURABLE)
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        return Ok(Value::UNDEFINED);
    }
    let h_v = scope.root(args.get(2).copied().unwrap_or(Value::UNDEFINED));
    let attrs = args
        .get(3)
        .and_then(|v| v.as_f64())
        .map_or(PROP_WRITABLE | PROP_CONFIGURABLE, |n| n as u8);
    let kv = scope.get(h_a1);
    let atom = crate::collections::to_property_key_atom(scope.vm(), kv)?;
    let tp = scope.get_ptr(h_t);
    let vv = scope.get(h_v);
    put_own_prop_with_attrs(scope.vm(), tp, atom, vv, attrs)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    Ok(Value::UNDEFINED)
}
