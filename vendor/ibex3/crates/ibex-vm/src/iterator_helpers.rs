//! ES2025 `Iterator` constructor, `Iterator.from`, and `Iterator.prototype` helper methods
//! (`map`, `filter`, `take`, `drop`, `flatMap`, `reduce`, `toArray`, `forEach`, `some`,
//! `every`, `find`, `[Symbol.iterator]`, `[Symbol.toStringTag]`).

use crate::builtins::BuiltinId;
use crate::collections::{
    SYM_ITERATOR, SYM_TO_STRING_TAG, make_iter_result_obj, symbol_to_prop_key,
};
use crate::descriptor::alloc_accessor_pair;
use crate::func_meta::put_own_prop_with_attrs;
use crate::object::{
    alloc_array, alloc_native_fn, alloc_object_with_proto, array_push, get_prop_by_atom,
    get_prop_result, put_own_prop_unchecked,
};
use crate::proxy::is_callable;
use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
use crate::string::value_to_bool;
use crate::vm::Vm;
use ibex_heap::{ElementsKind, OutOfMemory};
use ibex_value::{HeapPtr32, Value};

pub const IH_CTOR: u32 = 1;
pub const IH_FROM: u32 = 2;
pub const IH_MAP: u32 = 3;
pub const IH_FILTER: u32 = 4;
pub const IH_TAKE: u32 = 5;
pub const IH_DROP: u32 = 6;
pub const IH_FLAT_MAP: u32 = 7;
pub const IH_REDUCE: u32 = 8;
pub const IH_TO_ARRAY: u32 = 9;
pub const IH_FOR_EACH: u32 = 10;
pub const IH_SOME: u32 = 11;
pub const IH_EVERY: u32 = 12;
pub const IH_FIND: u32 = 13;
pub const IH_HELPER_NEXT: u32 = 14;
pub const IH_HELPER_RETURN: u32 = 15;
pub const IH_WRAP_NEXT: u32 = 16;
pub const IH_WRAP_RETURN: u32 = 17;
pub const IH_GET_TAG: u32 = 18;
pub const IH_SET_TAG: u32 = 19;

const K_ITER_PROTO: &str = "\0#iterator_proto";
const K_HELPER_PROTO: &str = "\0#iter_helper_proto";
const K_WRAP_PROTO: &str = "\0#iter_wrap_proto";

// Per-helper hidden object slots (all GC-traced as ordinary ObjectCell properties)
const S_KIND: &str = "\0#ih_k";
const S_ITER: &str = "\0#ih_i";
const S_NEXT: &str = "\0#ih_n";
const S_FN: &str = "\0#ih_f";
const S_COUNT: &str = "\0#ih_c";
const S_LIMIT: &str = "\0#ih_l";
const S_STATE: &str = "\0#ih_s"; // 0=open, 1=running, 2=closed
const S_INNER_ITER: &str = "\0#ih_ii";
const S_INNER_NEXT: &str = "\0#ih_in";

const KIND_MAP: f64 = 1.0;
const KIND_FILTER: f64 = 2.0;
const KIND_TAKE: f64 = 3.0;
const KIND_DROP: f64 = 4.0;
const KIND_FLAT_MAP: f64 = 5.0;

fn def_ih_fn(vm: &mut Vm, target: HeapPtr32, name: &str, cap: u32) -> Result<(), OutOfMemory> {
    let saved = vm.push_root(Value::from_object(target));
    let f = alloc_native_fn(vm, BuiltinId::IteratorHelperOp as u32, name, cap)?;
    let atom = vm.roots.atoms.intern(name);
    let t = vm.root_at(saved).as_ptr().unwrap();
    let res = put_own_prop_with_attrs(
        vm,
        t,
        atom,
        Value::from_object(f),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    );
    vm.pop_roots(saved);
    res
}

/// Fetch `Iterator.prototype` stored on `object_proto` (falls back to `object_proto`).
pub fn get_iterator_proto(vm: &mut Vm) -> HeapPtr32 {
    let atom = vm.roots.atoms.intern(K_ITER_PROTO);
    let op = vm.roots.intrinsics.object_proto;
    let v = get_prop_by_atom(vm, Value::from_object(op), atom);
    v.as_ptr().filter(|_| v.is_object()).unwrap_or(op)
}

fn get_hidden_proto(vm: &mut Vm, key: &str) -> HeapPtr32 {
    let atom = vm.roots.atoms.intern(key);
    let op = vm.roots.intrinsics.object_proto;
    let v = get_prop_by_atom(vm, Value::from_object(op), atom);
    v.as_ptr().filter(|_| v.is_object()).unwrap_or(op)
}

pub fn init_iterator_intrinsics(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let op = vm.roots.intrinsics.object_proto;
    let iter_proto = alloc_object_with_proto(vm, op, 20)?;
    let r_ip = vm.push_root(Value::from_object(iter_proto));

    let iter_ctor = alloc_native_fn(vm, BuiltinId::IteratorHelperOp as u32, "Iterator", IH_CTOR)?;
    let r_ic = vm.push_root(Value::from_object(iter_ctor));

    let a_proto = vm.wk.prototype;
    let a_ctor = vm.roots.atoms.intern("constructor");
    let ip_v = vm.root_at(r_ip);
    put_own_prop_with_attrs(vm, vm.root_at(r_ic).as_ptr().unwrap(), a_proto, ip_v, 0)?;
    let ic_v = vm.root_at(r_ic);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_ip).as_ptr().unwrap(),
        a_ctor,
        ic_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;

    def_ih_fn(vm, vm.root_at(r_ic).as_ptr().unwrap(), "from", IH_FROM)?;

    let iter_sym_key = symbol_to_prop_key(SYM_ITERATOR);
    let self_fn = alloc_native_fn(vm, BuiltinId::ReturnThis as u32, "[Symbol.iterator]", 0)?;
    let a_iter = vm.roots.atoms.intern(&iter_sym_key);
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_ip).as_ptr().unwrap(),
        a_iter,
        Value::from_object(self_fn),
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;

    // Iterator.prototype[Symbol.toStringTag] accessor
    let g_tag = alloc_native_fn(
        vm,
        BuiltinId::IteratorHelperOp as u32,
        "get [Symbol.toStringTag]",
        IH_GET_TAG,
    )?;
    let r_gt = vm.push_root(Value::from_object(g_tag));
    let s_tag = alloc_native_fn(
        vm,
        BuiltinId::IteratorHelperOp as u32,
        "set [Symbol.toStringTag]",
        IH_SET_TAG,
    )?;
    let r_st = vm.push_root(Value::from_object(s_tag));
    let pair = alloc_accessor_pair(vm, vm.root_at(r_gt), vm.root_at(r_st))?;
    let a_tag = vm
        .roots
        .atoms
        .intern(&symbol_to_prop_key(SYM_TO_STRING_TAG));
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_ip).as_ptr().unwrap(),
        a_tag,
        pair,
        PROP_ACCESSOR | PROP_CONFIGURABLE,
    )?;
    vm.pop_roots(r_gt);

    for (name, cap) in [
        ("map", IH_MAP),
        ("filter", IH_FILTER),
        ("take", IH_TAKE),
        ("drop", IH_DROP),
        ("flatMap", IH_FLAT_MAP),
        ("reduce", IH_REDUCE),
        ("toArray", IH_TO_ARRAY),
        ("forEach", IH_FOR_EACH),
        ("some", IH_SOME),
        ("every", IH_EVERY),
        ("find", IH_FIND),
    ] {
        def_ih_fn(vm, vm.root_at(r_ip).as_ptr().unwrap(), name, cap)?;
    }

    // %IteratorHelperPrototype%
    let hp = alloc_object_with_proto(vm, vm.root_at(r_ip).as_ptr().unwrap(), 4)?;
    let r_hp = vm.push_root(Value::from_object(hp));
    def_ih_fn(
        vm,
        vm.root_at(r_hp).as_ptr().unwrap(),
        "next",
        IH_HELPER_NEXT,
    )?;
    def_ih_fn(
        vm,
        vm.root_at(r_hp).as_ptr().unwrap(),
        "return",
        IH_HELPER_RETURN,
    )?;
    let htag = vm.alloc_ascii(b"Iterator Helper")?;
    put_own_prop_with_attrs(
        vm,
        vm.root_at(r_hp).as_ptr().unwrap(),
        a_tag,
        Value::from_string(htag),
        PROP_CONFIGURABLE,
    )?;

    // %WrapForValidIteratorPrototype%
    let wp = alloc_object_with_proto(vm, vm.root_at(r_ip).as_ptr().unwrap(), 4)?;
    let r_wp = vm.push_root(Value::from_object(wp));
    def_ih_fn(vm, vm.root_at(r_wp).as_ptr().unwrap(), "next", IH_WRAP_NEXT)?;
    def_ih_fn(
        vm,
        vm.root_at(r_wp).as_ptr().unwrap(),
        "return",
        IH_WRAP_RETURN,
    )?;

    // Stash hidden proto refs on `object_proto`
    let op = vm.roots.intrinsics.object_proto;
    let a_kp = vm.roots.atoms.intern(K_ITER_PROTO);
    let ip_v = vm.root_at(r_ip);
    put_own_prop_with_attrs(vm, op, a_kp, ip_v, 0)?;
    let a_kh = vm.roots.atoms.intern(K_HELPER_PROTO);
    let hp_v = vm.root_at(r_hp);
    put_own_prop_with_attrs(vm, vm.roots.intrinsics.object_proto, a_kh, hp_v, 0)?;
    let a_kw = vm.roots.atoms.intern(K_WRAP_PROTO);
    let wp_v = vm.root_at(r_wp);
    put_own_prop_with_attrs(vm, vm.roots.intrinsics.object_proto, a_kw, wp_v, 0)?;

    // Expose `globalThis.Iterator`
    let g_atom = vm.roots.atoms.intern("Iterator");
    let ic_v = vm.root_at(r_ic);
    put_own_prop_with_attrs(
        vm,
        vm.roots.intrinsics.global_obj,
        g_atom,
        ic_v,
        PROP_WRITABLE | PROP_CONFIGURABLE,
    )?;

    vm.pop_roots(r_ip);
    Ok(())
}

fn close_iterator(vm: &mut Vm, iter: Value) {
    if !iter.is_object() {
        return;
    }
    let saved = vm.push_root(iter);
    let a_ret = vm.roots.atoms.intern("return");
    if let Ok(ret_fn) = get_prop_result(vm, vm.root_at(saved), a_ret, None)
        && is_callable(vm, ret_fn)
    {
        let _ = vm.call_value(ret_fn, vm.root_at(saved), &[]);
    }
    vm.pop_roots(saved);
}

fn close_iterator_returning_err(vm: &mut Vm, iter: Value, err: Value) -> Value {
    let saved = vm.push_root(err);
    close_iterator(vm, iter);
    let out = vm.root_at(saved);
    vm.pop_roots(saved);
    out
}

fn get_iterator_direct(vm: &mut Vm, obj: Value) -> Result<(Value, Value), Value> {
    if !obj.is_object() {
        return Err(vm.make_type_error("Iterator helper called on non-object"));
    }
    let saved = vm.push_root(obj);
    let a_next = vm.roots.atoms.intern("next");
    let next_fn = match get_prop_result(vm, vm.root_at(saved), a_next, None) {
        Ok(v) => v,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    let out_obj = vm.root_at(saved);
    vm.pop_roots(saved);
    Ok((out_obj, next_fn))
}

fn step_iter(vm: &mut Vm, iter: Value, next_fn: Value) -> Result<Option<Value>, Value> {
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

fn set_slot(vm: &mut Vm, obj: HeapPtr32, key: &str, val: Value) -> Result<(), Value> {
    let atom = vm.roots.atoms.intern(key);
    put_own_prop_unchecked(vm, obj, atom, val).map_err(|_| vm.make_range_error("Out of memory"))
}

fn get_slot(vm: &mut Vm, obj: Value, key: &str) -> Value {
    let Some(ptr) = obj.as_ptr().filter(|_| obj.is_object()) else {
        return Value::UNDEFINED;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::CellHeader) };
    if hdr.kind() != Some(ibex_heap::CellKind::Object) {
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

fn make_helper(
    vm: &mut Vm,
    kind: f64,
    iter: Value,
    next_fn: Value,
    cb: Value,
    limit: f64,
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_it = scope.root(iter);
    let h_nx = scope.root(next_fn);
    let h_cb = scope.root(cb);
    let hp = get_hidden_proto(scope.vm(), K_HELPER_PROTO);
    let obj = alloc_object_with_proto(scope.vm(), hp, 10)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    let op = scope.get_ptr(h_obj);
    set_slot(scope.vm(), op, S_KIND, Value::from_f64(kind))?;
    let (op, v) = (scope.get_ptr(h_obj), scope.get(h_it));
    set_slot(scope.vm(), op, S_ITER, v)?;
    let (op, v) = (scope.get_ptr(h_obj), scope.get(h_nx));
    set_slot(scope.vm(), op, S_NEXT, v)?;
    let (op, v) = (scope.get_ptr(h_obj), scope.get(h_cb));
    set_slot(scope.vm(), op, S_FN, v)?;
    let op = scope.get_ptr(h_obj);
    set_slot(scope.vm(), op, S_COUNT, Value::from_f64(0.0))?;
    let op = scope.get_ptr(h_obj);
    set_slot(scope.vm(), op, S_LIMIT, Value::from_f64(limit))?;
    let op = scope.get_ptr(h_obj);
    set_slot(scope.vm(), op, S_STATE, Value::from_f64(0.0))?;
    let op = scope.get_ptr(h_obj);
    set_slot(scope.vm(), op, S_INNER_ITER, Value::UNDEFINED)?;
    let op = scope.get_ptr(h_obj);
    set_slot(scope.vm(), op, S_INNER_NEXT, Value::UNDEFINED)?;
    Ok(scope.get(h_obj))
}

fn parse_nonneg_int(vm: &mut Vm, arg: Value, iter_to_close: Value) -> Result<f64, Value> {
    let n = match crate::coerce::to_number(vm, arg) {
        Ok(v) => v,
        Err(e) => return Err(close_iterator_returning_err(vm, iter_to_close, e)),
    };
    if n.is_nan() {
        let e = vm.make_range_error("Iterator limit must not be NaN");
        return Err(close_iterator_returning_err(vm, iter_to_close, e));
    }
    let t = if n.is_infinite() { n } else { n.trunc() };
    if t < 0.0 {
        let e = vm.make_range_error("Iterator limit must be non-negative");
        return Err(close_iterator_returning_err(vm, iter_to_close, e));
    }
    Ok(t)
}

/// Dispatch all `BuiltinId::IteratorHelperOp` operations.
pub fn dispatch_iterator_op(
    vm: &mut Vm,
    op: u32,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    match op {
        IH_CTOR => {
            let cur_fp = vm.state.fp as usize;
            let nt = vm
                .construct_targets
                .last()
                .and_then(|&(fp, root_idx)| (fp == cur_fp).then(|| vm.root_at(root_idx)))
                .unwrap_or(Value::UNDEFINED);
            if nt.is_undefined() {
                return Err(vm.make_type_error("Constructor Iterator requires 'new'"));
            }
            let a_iter_ctor = vm.roots.atoms.intern("Iterator");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            let iter_ctor = get_prop_by_atom(vm, g, a_iter_ctor);
            if nt == iter_ctor {
                return Err(
                    vm.make_type_error("Abstract class Iterator not directly constructable")
                );
            }
            let proto_v = get_prop_by_atom(vm, nt, vm.wk.prototype);
            let proto = if proto_v.is_object() {
                proto_v.as_ptr().unwrap()
            } else {
                get_iterator_proto(vm)
            };
            let inst = alloc_object_with_proto(vm, proto, 4)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_object(inst))
        }
        IH_GET_TAG => {
            let s = vm
                .alloc_ascii(b"Iterator")
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(s))
        }
        IH_SET_TAG => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Cannot set Symbol.toStringTag on non-object"));
            }
            let ip = get_iterator_proto(vm);
            if this_val.as_ptr() == Some(ip) {
                return Err(
                    vm.make_type_error("Cannot set Symbol.toStringTag on Iterator.prototype")
                );
            }
            let a_tag = vm
                .roots
                .atoms
                .intern(&symbol_to_prop_key(SYM_TO_STRING_TAG));
            let ptr = this_val.as_ptr().unwrap();
            let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::CellHeader) };
            let has_own = hdr.kind() == Some(ibex_heap::CellKind::Object)
                && vm.shapes.lookup(hdr.extra, a_tag).is_some();
            if has_own {
                crate::object::put_prop_with_ic(vm, this_val, a_tag, arg0, None)?;
            } else {
                // CreateDataPropertyOrThrow: check extensibility on Object
                if hdr.kind() == Some(ibex_heap::CellKind::Object)
                    && vm.shapes.is_non_extensible(hdr.extra)
                {
                    return Err(
                        vm.make_type_error("Cannot define property on non-extensible object")
                    );
                }
                let attrs = crate::shape::PROP_WRITABLE
                    | crate::shape::PROP_ENUMERABLE
                    | crate::shape::PROP_CONFIGURABLE;
                put_own_prop_with_attrs(vm, ptr, a_tag, arg0, attrs)
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
            }
            Ok(Value::UNDEFINED)
        }
        IH_FROM => {
            if !arg0.is_object() && !arg0.is_string() {
                return Err(vm.make_type_error("Iterator.from called on non-object"));
            }
            let mut scope = vm.root_scope();
            let h_arg = scope.root(arg0);
            let iter_key = symbol_to_prop_key(SYM_ITERATOR);
            let a_sym = scope.vm().roots.atoms.intern(&iter_key);
            let a0 = scope.get(h_arg);
            let method = get_prop_result(scope.vm(), a0, a_sym, None)?;
            let iter_obj = if !method.is_undefined() && !method.is_null() {
                if !is_callable(scope.vm_ref(), method) {
                    return Err(scope.vm().make_type_error("@@iterator is not callable"));
                }
                let a0 = scope.get(h_arg);
                let it = scope.vm().call_value(method, a0, &[])?;
                if !it.is_object() {
                    return Err(scope.vm().make_type_error("Iterator must be an object"));
                }
                it
            } else {
                scope.get(h_arg)
            };
            let h_it = scope.root(iter_obj);
            let ip = get_iterator_proto(scope.vm());
            // If already inherits from Iterator.prototype, return it directly.
            let mut cur = crate::object::prototype_of(scope.vm_ref(), iter_obj);
            for _ in 0..64 {
                if cur.is_null() {
                    break;
                }
                if cur == ip {
                    return Ok(scope.get(h_it));
                }
                cur = crate::object::prototype_of(scope.vm_ref(), Value::from_object(cur));
            }
            let it_v = scope.get(h_it);
            let (_, next_fn) = get_iterator_direct(scope.vm(), it_v)?;
            let h_nx = scope.root(next_fn);
            let wp = get_hidden_proto(scope.vm(), K_WRAP_PROTO);
            let wrap = alloc_object_with_proto(scope.vm(), wp, 4)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_w = scope.root(Value::from_object(wrap));
            let (wp_p, iv) = (scope.get_ptr(h_w), scope.get(h_it));
            set_slot(scope.vm(), wp_p, S_ITER, iv)?;
            let (wp_p, nv) = (scope.get_ptr(h_w), scope.get(h_nx));
            set_slot(scope.vm(), wp_p, S_NEXT, nv)?;
            Ok(scope.get(h_w))
        }
        IH_WRAP_NEXT => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Invalid wrapped iterator"));
            }
            let it = get_slot(vm, this_val, S_ITER);
            let nx = get_slot(vm, this_val, S_NEXT);
            if !it.is_object() {
                return Err(vm.make_type_error("Invalid wrapped iterator"));
            }
            vm.call_value(nx, it, &[])
        }
        IH_WRAP_RETURN => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Invalid wrapped iterator"));
            }
            let it = get_slot(vm, this_val, S_ITER);
            if !it.is_object() {
                return Err(vm.make_type_error("Invalid wrapped iterator"));
            }
            let saved = vm.push_root(it);
            let a_ret = vm.roots.atoms.intern("return");
            let ret_fn = get_prop_result(vm, vm.root_at(saved), a_ret, None)?;
            let out = if ret_fn.is_undefined() || ret_fn.is_null() {
                make_iter_result_obj(vm, Value::UNDEFINED, true)
                    .map_err(|_| vm.make_range_error("Out of memory"))
            } else {
                vm.call_value(ret_fn, vm.root_at(saved), &[])
            };
            vm.pop_roots(saved);
            out
        }
        IH_MAP | IH_FILTER | IH_FLAT_MAP => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Iterator helper called on non-object"));
            }
            if !is_callable(vm, arg0) {
                let err = vm.make_type_error("Callback must be callable");
                return Err(close_iterator_returning_err(vm, this_val, err));
            }
            let saved = vm.push_root(arg0);
            let (iter, next_fn) = match get_iterator_direct(vm, this_val) {
                Ok(pair) => pair,
                Err(e) => {
                    vm.pop_roots(saved);
                    return Err(e);
                }
            };
            let cb = vm.root_at(saved);
            vm.pop_roots(saved);
            let kind = match op {
                IH_MAP => KIND_MAP,
                IH_FILTER => KIND_FILTER,
                _ => KIND_FLAT_MAP,
            };
            make_helper(vm, kind, iter, next_fn, cb, 0.0)
        }
        IH_TAKE | IH_DROP => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Iterator helper called on non-object"));
            }
            let saved = vm.push_root(this_val);
            let limit = match parse_nonneg_int(vm, arg0, this_val) {
                Ok(n) => n,
                Err(e) => {
                    vm.pop_roots(saved);
                    return Err(e);
                }
            };
            let tv = vm.root_at(saved);
            let (iter, next_fn) = match get_iterator_direct(vm, tv) {
                Ok(pair) => pair,
                Err(e) => {
                    vm.pop_roots(saved);
                    return Err(e);
                }
            };
            vm.pop_roots(saved);
            let kind = if op == IH_TAKE { KIND_TAKE } else { KIND_DROP };
            make_helper(vm, kind, iter, next_fn, Value::UNDEFINED, limit)
        }
        IH_HELPER_RETURN => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Invalid iterator helper"));
            }
            let state = get_slot(vm, this_val, S_STATE).as_f64().unwrap_or(2.0);
            if state == 1.0 {
                return Err(vm.make_type_error("Iterator helper is already executing"));
            }
            let saved = vm.push_root(this_val);
            let p = this_val.as_ptr().unwrap();
            set_slot(vm, p, S_STATE, Value::from_f64(2.0))?;
            if state == 0.0 {
                let inner = get_slot(vm, vm.root_at(saved), S_INNER_ITER);
                if inner.is_object() {
                    close_iterator(vm, inner);
                }
                let outer = get_slot(vm, vm.root_at(saved), S_ITER);
                if outer.is_object() {
                    close_iterator(vm, outer);
                }
            }
            vm.pop_roots(saved);
            make_iter_result_obj(vm, Value::UNDEFINED, true)
                .map_err(|_| vm.make_range_error("Out of memory"))
        }
        IH_HELPER_NEXT => step_helper(vm, this_val),
        IH_TO_ARRAY => {
            let mut scope = vm.root_scope();
            let (iter, next_fn) = get_iterator_direct(scope.vm(), this_val)?;
            let h_it = scope.root(iter);
            let h_nx = scope.root(next_fn);
            let arr = alloc_array(scope.vm(), 8, ElementsKind::PackedValues)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            let h_arr = scope.root(Value::from_object(arr));
            loop {
                let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
                let Some(v) = step_iter(scope.vm(), iv, nv)? else {
                    break;
                };
                let ap = scope.get_ptr(h_arr);
                array_push(scope.vm(), ap, v)
                    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
            }
            Ok(scope.get(h_arr))
        }
        IH_FOR_EACH | IH_SOME | IH_EVERY | IH_FIND => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Iterator helper called on non-object"));
            }
            if !is_callable(vm, arg0) {
                let err = vm.make_type_error("Callback must be callable");
                return Err(close_iterator_returning_err(vm, this_val, err));
            }
            let mut scope = vm.root_scope();
            let h_cb = scope.root(arg0);
            let (iter, next_fn) = get_iterator_direct(scope.vm(), this_val)?;
            let h_it = scope.root(iter);
            let h_nx = scope.root(next_fn);
            let mut count = 0u64;
            loop {
                let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
                let Some(v) = step_iter(scope.vm(), iv, nv)? else {
                    break;
                };
                let h_v = scope.root(v);
                let cb = scope.get(h_cb);
                let res = match scope.vm().call_value(
                    cb,
                    Value::UNDEFINED,
                    &[v, Value::from_f64(count as f64)],
                ) {
                    Ok(r) => r,
                    Err(e) => {
                        let iv2 = scope.get(h_it);
                        return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                    }
                };
                count += 1;
                let truthy = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
                match op {
                    IH_SOME if truthy => {
                        let iv2 = scope.get(h_it);
                        close_iterator(scope.vm(), iv2);
                        return Ok(Value::TRUE);
                    }
                    IH_EVERY if !truthy => {
                        let iv2 = scope.get(h_it);
                        close_iterator(scope.vm(), iv2);
                        return Ok(Value::FALSE);
                    }
                    IH_FIND if truthy => {
                        let iv2 = scope.get(h_it);
                        close_iterator(scope.vm(), iv2);
                        return Ok(scope.get(h_v));
                    }
                    _ => {}
                }
            }
            Ok(match op {
                IH_SOME => Value::FALSE,
                IH_EVERY => Value::TRUE,
                _ => Value::UNDEFINED,
            })
        }
        IH_REDUCE => {
            if !this_val.is_object() {
                return Err(vm.make_type_error("Iterator.prototype.reduce called on non-object"));
            }
            if !is_callable(vm, arg0) {
                let err = vm.make_type_error("Reducer must be callable");
                return Err(close_iterator_returning_err(vm, this_val, err));
            }
            let mut scope = vm.root_scope();
            let h_cb = scope.root(arg0);
            let has_init = args.len() >= 2;
            let init_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let h_init = scope.root(init_v);
            let (iter, next_fn) = get_iterator_direct(scope.vm(), this_val)?;
            let h_it = scope.root(iter);
            let h_nx = scope.root(next_fn);
            let (mut count, first_acc) = if has_init {
                (0u64, scope.get(h_init))
            } else {
                let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
                let Some(v) = step_iter(scope.vm(), iv, nv)? else {
                    return Err(scope
                        .vm()
                        .make_type_error("Reduce of empty iterator with no initial value"));
                };
                (1u64, v)
            };
            let h_acc = scope.root(first_acc);
            loop {
                let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
                let Some(v) = step_iter(scope.vm(), iv, nv)? else {
                    break;
                };
                let (cb, acc) = (scope.get(h_cb), scope.get(h_acc));
                let next_acc = match scope.vm().call_value(
                    cb,
                    Value::UNDEFINED,
                    &[acc, v, Value::from_f64(count as f64)],
                ) {
                    Ok(r) => r,
                    Err(e) => {
                        let iv2 = scope.get(h_it);
                        return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                    }
                };
                scope.set(h_acc, next_acc);
                count += 1;
            }
            Ok(scope.get(h_acc))
        }
        _ => Ok(Value::UNDEFINED),
    }
}

fn step_helper(vm: &mut Vm, helper: Value) -> Result<Value, Value> {
    if !helper.is_object() {
        return Err(vm.make_type_error("Invalid iterator helper"));
    }
    let state = get_slot(vm, helper, S_STATE).as_f64().unwrap_or(2.0);
    if state == 1.0 {
        return Err(vm.make_type_error("Iterator helper is already executing"));
    }
    if state >= 2.0 {
        return make_iter_result_obj(vm, Value::UNDEFINED, true)
            .map_err(|_| vm.make_range_error("Out of memory"));
    }
    let mut scope = vm.root_scope();
    let h_self = scope.root(helper);
    let kind = get_slot(scope.vm(), helper, S_KIND).as_f64().unwrap_or(0.0);
    let iter = get_slot(scope.vm(), helper, S_ITER);
    let next_fn = get_slot(scope.vm(), helper, S_NEXT);
    let cb = get_slot(scope.vm(), helper, S_FN);
    let mut count = get_slot(scope.vm(), helper, S_COUNT)
        .as_f64()
        .unwrap_or(0.0);
    let limit = get_slot(scope.vm(), helper, S_LIMIT)
        .as_f64()
        .unwrap_or(0.0);
    let h_it = scope.root(iter);
    let h_nx = scope.root(next_fn);
    let h_cb = scope.root(cb);
    let sp = scope.get_ptr(h_self);
    set_slot(scope.vm(), sp, S_STATE, Value::from_f64(1.0))?;

    let finish_done = |scope: &mut crate::root::RootScope<'_>| -> Result<Value, Value> {
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0))?;
        make_iter_result_obj(scope.vm(), Value::UNDEFINED, true)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))
    };

    if kind == KIND_MAP {
        let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
        let Some(val) = (match step_iter(scope.vm(), iv, nv) {
            Ok(v) => v,
            Err(e) => {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                return Err(e);
            }
        }) else {
            return finish_done(&mut scope);
        };
        let cbf = scope.get(h_cb);
        let mapped =
            match scope
                .vm()
                .call_value(cbf, Value::UNDEFINED, &[val, Value::from_f64(count)])
            {
                Ok(v) => v,
                Err(e) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    let iv2 = scope.get(h_it);
                    return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                }
            };
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_COUNT, Value::from_f64(count + 1.0))?;
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_STATE, Value::from_f64(0.0))?;
        return make_iter_result_obj(scope.vm(), mapped, false)
            .map_err(|_| scope.vm().make_range_error("Out of memory"));
    }

    if kind == KIND_FILTER {
        loop {
            let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
            let Some(val) = (match step_iter(scope.vm(), iv, nv) {
                Ok(v) => v,
                Err(e) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    return Err(e);
                }
            }) else {
                return finish_done(&mut scope);
            };
            let h_v = scope.root(val);
            let cbf = scope.get(h_cb);
            let keep =
                match scope
                    .vm()
                    .call_value(cbf, Value::UNDEFINED, &[val, Value::from_f64(count)])
                {
                    Ok(v) => v,
                    Err(e) => {
                        let sp = scope.get_ptr(h_self);
                        let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                        let iv2 = scope.get(h_it);
                        return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                    }
                };
            count += 1.0;
            if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), keep) } {
                let sp = scope.get_ptr(h_self);
                set_slot(scope.vm(), sp, S_COUNT, Value::from_f64(count))?;
                let sp = scope.get_ptr(h_self);
                set_slot(scope.vm(), sp, S_STATE, Value::from_f64(0.0))?;
                let vv = scope.get(h_v);
                return make_iter_result_obj(scope.vm(), vv, false)
                    .map_err(|_| scope.vm().make_range_error("Out of memory"));
            }
        }
    }

    if kind == KIND_TAKE {
        if count >= limit {
            let iv2 = scope.get(h_it);
            close_iterator(scope.vm(), iv2);
            return finish_done(&mut scope);
        }
        let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
        let Some(val) = (match step_iter(scope.vm(), iv, nv) {
            Ok(v) => v,
            Err(e) => {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                return Err(e);
            }
        }) else {
            return finish_done(&mut scope);
        };
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_COUNT, Value::from_f64(count + 1.0))?;
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_STATE, Value::from_f64(0.0))?;
        return make_iter_result_obj(scope.vm(), val, false)
            .map_err(|_| scope.vm().make_range_error("Out of memory"));
    }

    if kind == KIND_DROP {
        while count < limit {
            let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
            let Some(_) = (match step_iter(scope.vm(), iv, nv) {
                Ok(v) => v,
                Err(e) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    return Err(e);
                }
            }) else {
                return finish_done(&mut scope);
            };
            count += 1.0;
        }
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_COUNT, Value::from_f64(count))?;
        let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
        let Some(val) = (match step_iter(scope.vm(), iv, nv) {
            Ok(v) => v,
            Err(e) => {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                return Err(e);
            }
        }) else {
            return finish_done(&mut scope);
        };
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_STATE, Value::from_f64(0.0))?;
        return make_iter_result_obj(scope.vm(), val, false)
            .map_err(|_| scope.vm().make_range_error("Out of memory"));
    }

    // KIND_FLAT_MAP
    loop {
        let sv = scope.get(h_self);
        let inner_it = get_slot(scope.vm(), sv, S_INNER_ITER);
        if inner_it.is_object() {
            let inner_nx = get_slot(scope.vm(), sv, S_INNER_NEXT);
            match step_iter(scope.vm(), inner_it, inner_nx) {
                Ok(Some(v)) => {
                    let sp = scope.get_ptr(h_self);
                    set_slot(scope.vm(), sp, S_STATE, Value::from_f64(0.0))?;
                    return make_iter_result_obj(scope.vm(), v, false)
                        .map_err(|_| scope.vm().make_range_error("Out of memory"));
                }
                Ok(None) => {
                    let sp = scope.get_ptr(h_self);
                    set_slot(scope.vm(), sp, S_INNER_ITER, Value::UNDEFINED)?;
                    let sp = scope.get_ptr(h_self);
                    set_slot(scope.vm(), sp, S_INNER_NEXT, Value::UNDEFINED)?;
                }
                Err(e) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    let iv2 = scope.get(h_it);
                    return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                }
            }
        }
        let (iv, nv) = (scope.get(h_it), scope.get(h_nx));
        let Some(val) = (match step_iter(scope.vm(), iv, nv) {
            Ok(v) => v,
            Err(e) => {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                return Err(e);
            }
        }) else {
            return finish_done(&mut scope);
        };
        let cbf = scope.get(h_cb);
        let mapped =
            match scope
                .vm()
                .call_value(cbf, Value::UNDEFINED, &[val, Value::from_f64(count)])
            {
                Ok(v) => v,
                Err(e) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    let iv2 = scope.get(h_it);
                    return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                }
            };
        count += 1.0;
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_COUNT, Value::from_f64(count))?;
        if !mapped.is_object() {
            let sp = scope.get_ptr(h_self);
            let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
            let err = scope
                .vm()
                .make_type_error("flatMap mapper must return an iterable or iterator object");
            let iv2 = scope.get(h_it);
            return Err(close_iterator_returning_err(scope.vm(), iv2, err));
        }
        let h_m = scope.root(mapped);
        let iter_key = symbol_to_prop_key(SYM_ITERATOR);
        let a_sym = scope.vm().roots.atoms.intern(&iter_key);
        let m_v = scope.get(h_m);
        let method = match get_prop_result(scope.vm(), m_v, a_sym, None) {
            Ok(v) => v,
            Err(e) => {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                let iv2 = scope.get(h_it);
                return Err(close_iterator_returning_err(scope.vm(), iv2, e));
            }
        };
        let new_inner = if !method.is_undefined() && !method.is_null() {
            if !is_callable(scope.vm_ref(), method) {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                let err = scope.vm().make_type_error("@@iterator is not callable");
                let iv2 = scope.get(h_it);
                return Err(close_iterator_returning_err(scope.vm(), iv2, err));
            }
            let m_v = scope.get(h_m);
            match scope.vm().call_value(method, m_v, &[]) {
                Ok(v) if v.is_object() => v,
                Ok(_) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    let err = scope.vm().make_type_error("Iterator must be an object");
                    let iv2 = scope.get(h_it);
                    return Err(close_iterator_returning_err(scope.vm(), iv2, err));
                }
                Err(e) => {
                    let sp = scope.get_ptr(h_self);
                    let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                    let iv2 = scope.get(h_it);
                    return Err(close_iterator_returning_err(scope.vm(), iv2, e));
                }
            }
        } else {
            scope.get(h_m)
        };
        let h_ni = scope.root(new_inner);
        let (_, new_nx) = match get_iterator_direct(scope.vm(), new_inner) {
            Ok(p) => p,
            Err(e) => {
                let sp = scope.get_ptr(h_self);
                let _ = set_slot(scope.vm(), sp, S_STATE, Value::from_f64(2.0));
                let iv2 = scope.get(h_it);
                return Err(close_iterator_returning_err(scope.vm(), iv2, e));
            }
        };
        let sp = scope.get_ptr(h_self);
        let ni_v = scope.get(h_ni);
        set_slot(scope.vm(), sp, S_INNER_ITER, ni_v)?;
        let sp = scope.get_ptr(h_self);
        set_slot(scope.vm(), sp, S_INNER_NEXT, new_nx)?;
    }
}
