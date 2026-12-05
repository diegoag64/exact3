//! Complete ES2024 `NewPromiseCapability`, `Promise.resolve`/`reject`/`withResolvers`,
//! `Promise.prototype.finally`, and `Promise.{all,race,allSettled,any}` combinators.

use crate::array::{alloc_array, array_get, array_set};
use crate::builtins::BuiltinId;
use crate::collections::{SYM_ITERATOR, SYM_SPECIES, symbol_to_prop_key};
use crate::object::{
    alloc_native_fn, alloc_object_with_proto, get_prop_result, put_own_prop_unchecked,
};
use crate::promise::{
    PROMISE_REJECTED, alloc_promise, is_promise, make_aggregate_error_val, make_resolver_pair,
    perform_promise_then, resolve_promise, settle_promise,
};
use crate::proxy::is_callable;
use crate::string::value_to_bool;
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, CellKind, ElementsKind};
use ibex_value::{HeapPtr32, Value};

fn make_bound_cb(
    vm: &mut Vm,
    cap_tag: u32,
    this_arg: Value,
    preset: Vec<Value>,
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_arg);
    let h_preset = scope.root_slice(&preset);
    let target = alloc_native_fn(scope.vm(), BuiltinId::PromiseFinally as u32, "", cap_tag)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_tgt = scope.root(Value::from_object(target));
    let f = alloc_native_fn(scope.vm(), BuiltinId::BoundCallback as u32, "", u32::MAX)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let tgt_v = scope.get(h_tgt);
    let this_v = scope.get(h_this);
    let preset_live = scope.slice_to_vec(h_preset);
    scope.vm().attach_bound_callback(
        f,
        BoundCallback::BoundFn {
            target: tgt_v,
            this_arg: this_v,
            preset_args: preset_live,
        },
    );
    let h_f = scope.root(Value::from_object(f));
    let arity = match cap_tag {
        3 => 2.0,
        4 | 5 => 1.0,
        _ => 0.0,
    };
    let len_atom = scope.vm_ref().wk.length;
    let fp = scope.get_ptr(h_f);
    let _ = crate::func_meta::put_own_prop_with_attrs(
        scope.vm(),
        fp,
        len_atom,
        Value::from_f64(arity),
        crate::shape::PROP_CONFIGURABLE,
    );
    Ok(scope.get(h_f))
}

/// ECMA-262 §27.2.1.5 `NewPromiseCapability(C)` returning `(promise, resolve, reject)`.
pub fn new_promise_capability(vm: &mut Vm, ctor: Value) -> Result<(Value, Value, Value), Value> {
    if !crate::func_meta::is_constructor_value(vm, ctor) {
        return Err(vm.make_type_error("Promise constructor is not a constructor"));
    }
    if ctor.as_ptr() == Some(vm.roots.intrinsics.promise_ctor) {
        let mut scope = vm.root_scope();
        let p =
            alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let h_p = scope.root(Value::from_object(p));
        let (res, rej) = make_resolver_pair(scope.vm(), p)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        return Ok((scope.get(h_p), res, rej));
    }
    let mut scope = vm.root_scope();
    let h_ctor = scope.root(ctor);
    let cap_box = alloc_array(scope.vm(), 2, ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_box = scope.root(Value::from_object(cap_box));
    let bp = scope.get_ptr(h_box);
    let _ = array_set(scope.vm(), bp, 0, Value::UNDEFINED);
    let bp = scope.get_ptr(h_box);
    let _ = array_set(scope.vm(), bp, 1, Value::UNDEFINED);
    let box_v = scope.get(h_box);
    let exec = make_bound_cb(scope.vm(), 3, box_v, Vec::new())?;
    let h_exec = scope.root(exec);
    let c_live = scope.get(h_ctor);
    let e_live = scope.get(h_exec);
    let promise = crate::func_meta::construct_value(scope.vm(), c_live, c_live, &[e_live])?;
    let h_p = scope.root(promise);
    let bp = scope.get_ptr(h_box);
    let res = array_get(scope.vm_ref(), bp, 0);
    let rej = array_get(scope.vm_ref(), bp, 1);
    if !is_callable(scope.vm_ref(), res) || !is_callable(scope.vm_ref(), rej) {
        return Err(scope
            .vm()
            .make_type_error("Promise resolve or reject function is not callable"));
    }
    Ok((scope.get(h_p), res, rej))
}

/// ECMA-262 §7.3.22 `SpeciesConstructor(O, defaultConstructor)`.
pub fn species_constructor(vm: &mut Vm, obj: Value, default_ctor: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_obj = scope.root(obj);
    let h_def = scope.root(default_ctor);
    let a_ctor = scope.vm_ref().wk.constructor;
    let c = get_prop_result(scope.vm(), obj, a_ctor, None)?;
    if c.is_undefined() {
        return Ok(scope.get(h_def));
    }
    if !c.is_object() {
        return Err(scope
            .vm()
            .make_type_error("constructor property is not an object"));
    }
    let h_c = scope.root(c);
    let sk = symbol_to_prop_key(SYM_SPECIES);
    let a_sp = scope.vm().roots.atoms.intern(&sk);
    let cv = scope.get(h_c);
    let s = get_prop_result(scope.vm(), cv, a_sp, None)?;
    if s.is_undefined() || s.is_null() {
        return Ok(scope.get(h_def));
    }
    if !crate::func_meta::is_constructor_value(scope.vm_ref(), s) {
        return Err(scope
            .vm()
            .make_type_error("Symbol.species is not a constructor"));
    }
    let _ = h_obj;
    Ok(s)
}

/// ECMA-262 §7.3.22 `SpeciesConstructor(O, %Promise%)`.
pub fn promise_species_ctor(vm: &mut Vm, obj: Value) -> Result<Value, Value> {
    let def = Value::from_object(vm.roots.intrinsics.promise_ctor);
    species_constructor(vm, obj, def)
}

/// `Promise.resolve(x)` per ES2024 §27.2.4.7.
pub fn builtin_promise_resolve(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Promise.resolve called on non-object"));
    }
    let val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_val = scope.root(val);
    if is_promise(scope.vm_ref(), val) {
        let a_ctor = scope.vm_ref().wk.constructor;
        let ctor_v = get_prop_result(scope.vm(), val, a_ctor, None)?;
        if ctor_v == scope.get(h_this) {
            return Ok(scope.get(h_val));
        }
    }
    let tv = scope.get(h_this);
    if tv.as_ptr() == Some(scope.vm_ref().roots.intrinsics.promise_ctor) {
        let p =
            alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let h_p = scope.root(Value::from_object(p));
        let v_live = scope.get(h_val);
        resolve_promise(scope.vm(), p, v_live)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        return Ok(scope.get(h_p));
    }
    let (p, res, _rej) = new_promise_capability(scope.vm(), tv)?;
    let h_p = scope.root(p);
    let v_live = scope.get(h_val);
    scope.vm().call_value(res, Value::UNDEFINED, &[v_live])?;
    Ok(scope.get(h_p))
}

/// `Promise.reject(r)` per ES2024 §27.2.4.6.
pub fn builtin_promise_reject(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Promise.reject called on non-object"));
    }
    let reason = args.first().copied().unwrap_or(Value::UNDEFINED);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_reason = scope.root(reason);
    if this_val.as_ptr() == Some(scope.vm_ref().roots.intrinsics.promise_ctor) {
        let p =
            alloc_promise(scope.vm()).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let h_p = scope.root(Value::from_object(p));
        let r_live = scope.get(h_reason);
        settle_promise(scope.vm(), p, PROMISE_REJECTED, r_live)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        return Ok(scope.get(h_p));
    }
    let tv = scope.get(h_this);
    let (p, _res, rej) = new_promise_capability(scope.vm(), tv)?;
    let h_p = scope.root(p);
    let r_live = scope.get(h_reason);
    scope.vm().call_value(rej, Value::UNDEFINED, &[r_live])?;
    Ok(scope.get(h_p))
}

/// `Promise.withResolvers()` per ES2024 §27.2.4.8 (generic `this`).
pub fn builtin_promise_with_resolvers(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let (p, res_fn, rej_fn) = new_promise_capability(scope.vm(), this_val)?;
    let h_p = scope.root(p);
    let h_r1 = scope.root(res_fn);
    let h_r2 = scope.root(rej_fn);
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(scope.vm(), op, 4)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    let a_p = scope.vm().roots.atoms.intern("promise");
    let a_res = scope.vm().roots.atoms.intern("resolve");
    let a_rej = scope.vm().roots.atoms.intern("reject");
    let (op_p, pv) = (scope.get_ptr(h_obj), scope.get(h_p));
    put_own_prop_unchecked(scope.vm(), op_p, a_p, pv)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let (op_p, r1v) = (scope.get_ptr(h_obj), scope.get(h_r1));
    put_own_prop_unchecked(scope.vm(), op_p, a_res, r1v)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let (op_p, r2v) = (scope.get_ptr(h_obj), scope.get(h_r2));
    put_own_prop_unchecked(scope.vm(), op_p, a_rej, r2v)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    Ok(scope.get(h_obj))
}

/// `Promise.prototype.finally(onFinally)` + internal capability/combinator/finally callbacks.
pub fn builtin_promise_finally(
    vm: &mut Vm,
    this: Value,
    args: &[Value],
    bound_cap: u32,
) -> Result<Value, Value> {
    match bound_cap {
        1 => return Ok(this),
        2 => return Err(this),
        3 => return invoke_cap_executor(vm, this, args),
        4 => return invoke_comb_elem(vm, this, args),
        5 => return invoke_finally_handler(vm, this, args),
        _ => {}
    }
    if !this.is_object() {
        return Err(vm.make_type_error("Promise.prototype.finally called on non-object"));
    }
    let on_fin = args.first().copied().unwrap_or(Value::UNDEFINED);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this);
    let h_fin = scope.root(on_fin);
    let ctor = promise_species_ctor(scope.vm(), this)?;
    let h_ctor = scope.root(ctor);
    let (then_fin, catch_fin) = if !is_callable(scope.vm_ref(), scope.get(h_fin)) {
        let fv = scope.get(h_fin);
        (fv, fv)
    } else {
        let fv = scope.get(h_fin);
        let cv = scope.get(h_ctor);
        let f1 = make_bound_cb(scope.vm(), 5, fv, vec![cv, Value::FALSE])?;
        let h_f1 = scope.root(f1);
        let fv = scope.get(h_fin);
        let cv = scope.get(h_ctor);
        let f2 = make_bound_cb(scope.vm(), 5, fv, vec![cv, Value::TRUE])?;
        (scope.get(h_f1), f2)
    };
    let h_tf = scope.root(then_fin);
    let h_cf = scope.root(catch_fin);
    let a_then = scope.vm().roots.atoms.intern("then");
    let tv = scope.get(h_this);
    let then_fn = get_prop_result(scope.vm(), tv, a_then, None)?;
    let (tv, tf, cf) = (scope.get(h_this), scope.get(h_tf), scope.get(h_cf));
    scope.vm().call_value(then_fn, tv, &[tf, cf])
}

fn invoke_cap_executor(vm: &mut Vm, cap_box: Value, args: &[Value]) -> Result<Value, Value> {
    let bp = cap_box.as_ptr().unwrap();
    let cur0 = array_get(vm, bp, 0);
    let cur1 = array_get(vm, bp, 1);
    if !cur0.is_undefined() || !cur1.is_undefined() {
        return Err(vm.make_type_error("Promise capability executor already called"));
    }
    let mut scope = vm.root_scope();
    let h_box = scope.root(cap_box);
    let r0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    let r1 = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let h_r1 = scope.root(r1);
    let bp = scope.get_ptr(h_box);
    let _ = array_set(scope.vm(), bp, 0, r0);
    let bp = scope.get_ptr(h_box);
    let r1v = scope.get(h_r1);
    let _ = array_set(scope.vm(), bp, 1, r1v);
    Ok(Value::UNDEFINED)
}

fn invoke_finally_handler(vm: &mut Vm, on_finally: Value, args: &[Value]) -> Result<Value, Value> {
    // preset args: [ctor, is_reject], then incoming value/reason at args[2]
    let ctor = args.first().copied().unwrap_or(Value::UNDEFINED);
    let is_reject = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
    let val = args.get(2).copied().unwrap_or(Value::UNDEFINED);
    let mut scope = vm.root_scope();
    let h_fin = scope.root(on_finally);
    let h_ctor = scope.root(ctor);
    let h_val = scope.root(val);
    let fin_v = scope.get(h_fin);
    let cleanup = scope.vm().call_value(fin_v, Value::UNDEFINED, &[])?;
    let c_v = scope.get(h_ctor);
    let p = builtin_promise_resolve(scope.vm(), c_v, &[cleanup])?;
    let h_p = scope.root(p);
    let val_v = scope.get(h_val);
    let thunk = make_bound_cb(scope.vm(), if is_reject { 2 } else { 1 }, val_v, Vec::new())?;
    let h_thunk = scope.root(thunk);
    let a_then = scope.vm().roots.atoms.intern("then");
    let pv = scope.get(h_p);
    let then_fn = get_prop_result(scope.vm(), pv, a_then, None)?;
    let (pv, tv) = (scope.get(h_p), scope.get(h_thunk));
    scope.vm().call_value(then_fn, pv, &[tv])
}

fn invoke_comb_elem(vm: &mut Vm, state_box: Value, args: &[Value]) -> Result<Value, Value> {
    // preset args: [kind, is_reject, index, cap_resolve, cap_reject, called_box], incoming val at args[6]
    let kind = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0) as u8;
    let is_reject = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
    let index = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as usize;
    let cap_resolve = args.get(3).copied().unwrap_or(Value::UNDEFINED);
    let cap_reject = args.get(4).copied().unwrap_or(Value::UNDEFINED);
    let called_box = args.get(5).copied().unwrap_or(Value::UNDEFINED);
    let val = args.get(6).copied().unwrap_or(Value::UNDEFINED);

    let cb_ptr = called_box.as_ptr().unwrap();
    if array_get(vm, cb_ptr, 0).as_bool() == Some(true) {
        return Ok(Value::UNDEFINED);
    }
    let mut scope = vm.root_scope();
    let h_state = scope.root(state_box);
    let h_res = scope.root(cap_resolve);
    let h_rej = scope.root(cap_reject);
    let h_called = scope.root(called_box);
    let h_val = scope.root(val);
    let cbp = scope.get_ptr(h_called);
    let _ = array_set(scope.vm(), cbp, 0, Value::TRUE);

    let sp = scope.get_ptr(h_state);
    let vals_arr = array_get(scope.vm_ref(), sp, 0);
    let h_arr = scope.root(vals_arr);

    let stored = if kind == 2 {
        // Promise.allSettled: { status: "fulfilled"|"rejected", value|reason }
        let op = scope.vm_ref().roots.intrinsics.object_proto;
        let entry = alloc_object_with_proto(scope.vm(), op, 2)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let h_e = scope.root(Value::from_object(entry));
        let a_st = scope.vm().roots.atoms.intern("status");
        let st_s = scope
            .vm()
            .alloc_ascii(if is_reject { b"rejected" } else { b"fulfilled" })
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let ep = scope.get_ptr(h_e);
        put_own_prop_unchecked(scope.vm(), ep, a_st, Value::from_string(st_s))
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        let a_k = scope
            .vm()
            .roots
            .atoms
            .intern(if is_reject { "reason" } else { "value" });
        let ep = scope.get_ptr(h_e);
        let vv = scope.get(h_val);
        put_own_prop_unchecked(scope.vm(), ep, a_k, vv)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        scope.get(h_e)
    } else {
        scope.get(h_val)
    };
    let ap = scope.get_ptr(h_arr);
    array_set(scope.vm(), ap, index, stored)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;

    let sp = scope.get_ptr(h_state);
    let rem = array_get(scope.vm_ref(), sp, 1).as_f64().unwrap_or(1.0) - 1.0;
    let _ = array_set(scope.vm(), sp, 1, Value::from_f64(rem));
    if rem == 0.0 {
        let av = scope.get(h_arr);
        if kind == 3 {
            let err = make_aggregate_error_val(scope.vm(), av, "All promises were rejected");
            let rj = scope.get(h_rej);
            let _ = scope.vm().call_value(rj, Value::UNDEFINED, &[err])?;
        } else {
            let rs = scope.get(h_res);
            let _ = scope.vm().call_value(rs, Value::UNDEFINED, &[av])?;
        }
    }
    Ok(Value::UNDEFINED)
}

fn reject_cap(vm: &mut Vm, cap_reject: Value, err: Value) -> Result<(), Value> {
    let _ = vm.call_value(cap_reject, Value::UNDEFINED, &[err]);
    Ok(())
}

/// ES2024 `Promise.{all,race,allSettled,any}` (`kind`: 0=all, 1=race, 2=allSettled, 3=any).
pub fn builtin_promise_combinator(
    vm: &mut Vm,
    this_val: Value,
    kind: u8,
    args: &[Value],
) -> Result<Value, Value> {
    if !this_val.is_object() {
        return Err(vm.make_type_error("Promise combinator called on non-object"));
    }
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_iter_arg = scope.root(args.first().copied().unwrap_or(Value::UNDEFINED));
    let (out_p, cap_res, cap_rej) = new_promise_capability(scope.vm(), this_val)?;
    let h_out = scope.root(out_p);
    let h_res = scope.root(cap_res);
    let h_rej = scope.root(cap_rej);

    // GetPromiseResolve(C)
    let a_resolve = scope.vm().roots.atoms.intern("resolve");
    let tv = scope.get(h_this);
    let resolve_fn = match get_prop_result(scope.vm(), tv, a_resolve, None) {
        Ok(f) if is_callable(scope.vm_ref(), f) => f,
        Ok(_) => {
            let err = scope
                .vm()
                .make_type_error("Promise resolve is not a function");
            let rj = scope.get(h_rej);
            let _ = reject_cap(scope.vm(), rj, err);
            return Ok(scope.get(h_out));
        }
        Err(err) => {
            let rj = scope.get(h_rej);
            let _ = reject_cap(scope.vm(), rj, err);
            return Ok(scope.get(h_out));
        }
    };
    let h_res_fn = scope.root(resolve_fn);
    let is_builtin_resolve = scope.get(h_this).as_ptr()
        == Some(scope.vm_ref().roots.intrinsics.promise_ctor)
        && resolve_fn.is_object()
        && {
            let rp = resolve_fn.as_ptr().unwrap();
            let rh = unsafe { *(scope.vm_ref().heap.ptr_to_raw(rp) as *const CellHeader) };
            rh.kind() == Some(CellKind::NativeFn) && rh.extra == BuiltinId::PromiseResolve as u32
        };

    // GetIterator(iterable)
    let iter_key = symbol_to_prop_key(SYM_ITERATOR);
    let a_iter = scope.vm().roots.atoms.intern(&iter_key);
    let a_next = scope.vm().roots.atoms.intern("next");
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");
    let a_then = scope.vm().roots.atoms.intern("then");
    let open_res: Result<(Value, Value), Value> = (|| {
        let ia = scope.get(h_iter_arg);
        if ia.is_null() || ia.is_undefined() {
            return Err(scope
                .vm()
                .make_type_error("Cannot convert undefined or null to object"));
        }
        let iter_m = get_prop_result(scope.vm(), ia, a_iter, None)?;
        if !is_callable(scope.vm_ref(), iter_m) {
            return Err(scope.vm().make_type_error("Argument is not iterable"));
        }
        let ia = scope.get(h_iter_arg);
        let it = scope.vm().call_value(iter_m, ia, &[])?;
        if !it.is_object() {
            return Err(scope.vm().make_type_error("Iterator must be an object"));
        }
        let h_it = scope.root(it);
        let nf = get_prop_result(scope.vm(), it, a_next, None)?;
        if !is_callable(scope.vm_ref(), nf) {
            return Err(scope.vm().make_type_error("Iterator next is not callable"));
        }
        Ok((scope.get(h_it), nf))
    })();
    let (iter_obj, next_fn) = match open_res {
        Ok(pair) => pair,
        Err(err) => {
            let rj = scope.get(h_rej);
            let _ = reject_cap(scope.vm(), rj, err);
            return Ok(scope.get(h_out));
        }
    };
    let h_iter = scope.root(iter_obj);
    let h_next = scope.root(next_fn);

    let values_arr = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_vals = scope.root(Value::from_object(values_arr));
    let state_box = alloc_array(scope.vm(), 2, ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_state = scope.root(Value::from_object(state_box));
    let sp = scope.get_ptr(h_state);
    let vv = scope.get(h_vals);
    let _ = array_set(scope.vm(), sp, 0, vv);
    let sp = scope.get_ptr(h_state);
    let _ = array_set(scope.vm(), sp, 1, Value::from_f64(1.0));

    let mut index: usize = 0;
    loop {
        let mut step = scope.sub_scope();
        let (nf, it_v) = (step.get(h_next), step.get(h_iter));
        let next_res = step.vm().call_value(nf, it_v, &[]).and_then(|res| {
            if !res.is_object() {
                return Err(step
                    .vm()
                    .make_type_error("Iterator result is not an object"));
            }
            let h_r = step.root(res);
            let done_v = get_prop_result(step.vm(), res, a_done, None)?;
            if unsafe { value_to_bool(step.vm_ref().heap.cage_base(), done_v) } {
                return Ok(None);
            }
            let rv = step.get(h_r);
            let v = get_prop_result(step.vm(), rv, a_val, None)?;
            Ok(Some(v))
        });
        let next_val = match next_res {
            Ok(Some(v)) => v,
            Ok(None) => {
                // Iterator exhausted: decrement initial remaining count.
                let sp = step.get_ptr(h_state);
                let rem = array_get(step.vm_ref(), sp, 1).as_f64().unwrap_or(1.0) - 1.0;
                let _ = array_set(step.vm(), sp, 1, Value::from_f64(rem));
                if rem == 0.0 && kind != 1 {
                    let av = step.get(h_vals);
                    let settle_res = if kind == 3 {
                        let err =
                            make_aggregate_error_val(step.vm(), av, "All promises were rejected");
                        let rj = step.get(h_rej);
                        step.vm().call_value(rj, Value::UNDEFINED, &[err])
                    } else {
                        let rs = step.get(h_res);
                        step.vm().call_value(rs, Value::UNDEFINED, &[av])
                    };
                    if let Err(err) = settle_res {
                        let rj = step.get(h_rej);
                        let _ = reject_cap(step.vm(), rj, err);
                    }
                }
                return Ok(step.get(h_out));
            }
            Err(err) => {
                let rj = step.get(h_rej);
                let _ = reject_cap(step.vm(), rj, err);
                return Ok(step.get(h_out));
            }
        };

        let h_nv = step.root(next_val);
        let item_res: Result<(), Value> = (|| {
            if kind != 1 {
                let vp = step.get_ptr(h_vals);
                array_set(step.vm(), vp, index, Value::UNDEFINED)
                    .map_err(|_| step.vm().make_range_error("Out of memory"))?;
            }
            let nv = step.get(h_nv);
            let p_val = if is_builtin_resolve {
                let tv = step.get(h_this);
                builtin_promise_resolve(step.vm(), tv, &[nv])?
            } else {
                let (rf, tv) = (step.get(h_res_fn), step.get(h_this));
                step.vm().call_value(rf, tv, &[nv])?
            };
            let h_pv = step.root(p_val);

            let (on_ful, on_rej) = if kind == 1 {
                (step.get(h_res), step.get(h_rej))
            } else {
                let sp = step.get_ptr(h_state);
                let rem = array_get(step.vm_ref(), sp, 1).as_f64().unwrap_or(1.0) + 1.0;
                let _ = array_set(step.vm(), sp, 1, Value::from_f64(rem));

                let called = alloc_array(step.vm(), 1, ElementsKind::PackedValues)
                    .map_err(|_| step.vm().make_range_error("Out of memory"))?;
                let h_called = step.root(Value::from_object(called));
                let cp = step.get_ptr(h_called);
                let _ = array_set(step.vm(), cp, 0, Value::FALSE);

                let mk_cb =
                    |sc: &mut crate::root::RootScope<'_>, is_rej: bool| -> Result<Value, Value> {
                        let st_v = sc.get(h_state);
                        let preset = vec![
                            Value::from_f64(kind as f64),
                            Value::from_bool(is_rej),
                            Value::from_f64(index as f64),
                            sc.get(h_res),
                            sc.get(h_rej),
                            sc.get(h_called),
                        ];
                        make_bound_cb(sc.vm(), 4, st_v, preset)
                    };
                match kind {
                    0 => {
                        let f = mk_cb(&mut step, false)?;
                        (f, step.get(h_rej))
                    }
                    3 => {
                        let r = mk_cb(&mut step, true)?;
                        (step.get(h_res), r)
                    }
                    _ => {
                        let f = mk_cb(&mut step, false)?;
                        let h_f = step.root(f);
                        let r = mk_cb(&mut step, true)?;
                        (step.get(h_f), r)
                    }
                }
            };
            let h_ful = step.root(on_ful);
            let h_rj = step.root(on_rej);
            let pv = step.get(h_pv);
            let then_m = get_prop_result(step.vm(), pv, a_then, None)?;
            let is_native_then = is_promise(step.vm_ref(), pv) && then_m.is_object() && {
                let tp = then_m.as_ptr().unwrap();
                let th = unsafe { *(step.vm_ref().heap.ptr_to_raw(tp) as *const CellHeader) };
                th.kind() == Some(CellKind::NativeFn) && th.extra == BuiltinId::PromiseThen as u32
            };
            if is_native_then {
                let pp = step.get_ptr(h_pv);
                let (fv, rv) = (step.get(h_ful), step.get(h_rj));
                perform_promise_then(step.vm(), pp, fv, rv, HeapPtr32::NULL)
                    .map_err(|_| step.vm().make_range_error("Out of memory"))?;
            } else {
                let (pv, fv, rv) = (step.get(h_pv), step.get(h_ful), step.get(h_rj));
                step.vm().call_value(then_m, pv, &[fv, rv])?;
            }
            Ok(())
        })();

        if let Err(err) = item_res {
            let h_err = step.root(err);
            let it_v = step.get(h_iter);
            crate::iter_ops::iterator_close_on_error(step.vm(), it_v);
            let (rj, ev) = (step.get(h_rej), step.get(h_err));
            let _ = reject_cap(step.vm(), rj, ev);
            return Ok(step.get(h_out));
        }
        index += 1;
    }
}
