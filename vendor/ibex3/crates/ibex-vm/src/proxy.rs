//! ES2024 `Proxy`, `Proxy.revocable`, and `Reflect.*` runtime implementation.
//!

use crate::builtins::BuiltinId;
use crate::collections::{
    PRIVATE_KEY_PREFIX, parse_symbol_prop_key, same_value, symbol_to_prop_key,
};
use crate::object::{
    alloc_array, alloc_native_fn, alloc_object_with_proto, array_push, delete_prop_by_atom,
    get_prop_by_atom, has_prop_by_atom, prototype_of, put_own_prop_unchecked, read_own_slot,
};
pub use crate::proxy_ops::{
    complete_desc, has_prop_result, is_compatible_desc, normalize_property_descriptor,
    ordinary_set_with_receiver, proxy_property_is_enumerable, proxy_set_integrity_level,
};
use crate::string::value_to_bool;
use crate::vm::{BoundCallback, Vm};
use ibex_heap::{CellHeader, CellKind, ElementsKind, ProxyCell};
use ibex_value::{HeapPtr32, Value};

// =============================================================================
// Proxy & Reflect (checked exclusively on slow paths; 0% overhead on normal PICs)
// =============================================================================

#[inline]
pub fn is_proxy(vm: &Vm, val: Value) -> bool {
    if let Some(p) = val.as_ptr()
        && val.is_object()
    {
        let hdr = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
        return hdr.kind() == Some(CellKind::Proxy);
    }
    false
}

/// Unified ECMAScript `IsCallable` check: true for `Closure`, `NativeFn`, and callable `Proxy`
/// (including revoked proxies whose original target was callable; safely handles nested proxies).
#[inline]
pub fn is_callable(vm: &Vm, val: Value) -> bool {
    let mut cur = val;
    for _ in 0..64 {
        let Some(p) = cur.as_ptr() else {
            return false;
        };
        if !cur.is_object() {
            return false;
        }
        let hdr = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Closure | CellKind::NativeFn) => return true,
            Some(CellKind::Proxy) => {
                if hdr.aux() != 0 {
                    return true;
                }
                let cell = unsafe { &*(vm.heap.ptr_to_raw(p) as *const ProxyCell) };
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

pub fn alloc_proxy(vm: &mut Vm, target: Value, handler: Value) -> Result<HeapPtr32, Value> {
    if !target.is_object() || !handler.is_object() {
        return Err(
            vm.make_type_error("Cannot create proxy with a non-object as target or handler")
        );
    }
    let callable_flag = u16::from(is_callable(vm, target));
    let saved = vm.push_root(target);
    vm.push_root(handler);
    let ptr = vm
        .alloc_gc(core::mem::size_of::<ProxyCell>())
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let t_live = vm.root_at(saved).as_ptr().unwrap();
    let h_live = vm.root_at(saved + 1).as_ptr().unwrap();
    vm.pop_roots(saved);
    unsafe {
        let cell = vm.heap.ptr_to_raw(ptr) as *mut ProxyCell;
        (*cell).header = CellHeader::new(CellKind::Proxy, 0, callable_flag, 0);
        (*cell).target = t_live;
        (*cell).handler = h_live;
    }
    Ok(ptr)
}

fn proxy_parts(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<(HeapPtr32, HeapPtr32), Value> {
    let (revoked, target, handler) = unsafe {
        let c = &*(vm.heap.ptr_to_raw(proxy_ptr) as *const ProxyCell);
        (c.header.extra, c.target, c.handler)
    };
    if revoked != 0 || target.is_null() || handler.is_null() {
        return Err(vm.make_type_error("Cannot perform operation on a proxy that has been revoked"));
    }
    Ok((target, handler))
}

pub fn key_val_from_atom(vm: &mut Vm, atom: u32) -> Result<Value, Value> {
    let name = vm.roots.atoms.get_str(atom).to_string();
    if let Some(sym) = parse_symbol_prop_key(&name) {
        return Ok(Value::from_symbol(sym));
    }
    let p = vm
        .alloc_str(&name)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_string(p))
}

pub fn proxy_get(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    receiver: Value,
) -> Result<Value, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_r = scope.root(receiver);
    let a_get = scope.vm().roots.atoms.intern("get");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_get, None)?;
    if trap.is_undefined() || trap.is_null() {
        let (tv, rv) = (scope.get(h_t), scope.get(h_r));
        return reflect_get_with_receiver(scope.vm(), tv, atom, rv);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'get' on proxy: trap is not a function"));
    }
    let h_tr = scope.root(trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_k = scope.root(key_v);
    let (tr, hv, tv, kv, rv) = (
        scope.get(h_tr),
        scope.get(h_h),
        scope.get(h_t),
        scope.get(h_k),
        scope.get(h_r),
    );
    let res = scope.vm().call_value(tr, hv, &[tv, kv, rv])?;
    let h_res = scope.root(res);
    let (tv, kv) = (scope.get(h_t), scope.get(h_k));
    let tdesc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
    if tdesc.is_object() {
        let a_cfg = scope.vm().roots.atoms.intern("configurable");
        if get_prop_by_atom(scope.vm(), tdesc, a_cfg) == Value::FALSE {
            let a_get = scope.vm().roots.atoms.intern("get");
            let a_set = scope.vm().roots.atoms.intern("set");
            let is_acc = has_prop_by_atom(scope.vm_ref(), tdesc, a_get)
                || has_prop_by_atom(scope.vm_ref(), tdesc, a_set);
            if is_acc {
                let g = get_prop_by_atom(scope.vm(), tdesc, a_get);
                if g.is_undefined() && !scope.get(h_res).is_undefined() {
                    return Err(scope.vm().make_type_error(
                        "'get' on proxy: property is non-configurable accessor with undefined getter",
                    ));
                }
            } else {
                let a_writ = scope.vm().roots.atoms.intern("writable");
                let a_val = scope.vm().roots.atoms.intern("value");
                if get_prop_by_atom(scope.vm(), tdesc, a_writ) == Value::FALSE {
                    let tv = get_prop_by_atom(scope.vm(), tdesc, a_val);
                    let rv = scope.get(h_res);
                    if !same_value(scope.vm_ref(), rv, tv) {
                        return Err(scope.vm().make_type_error(
                            "'get' on proxy: property is read-only and non-configurable",
                        ));
                    }
                }
            }
        }
    }
    Ok(scope.get(h_res))
}

pub fn proxy_set(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    atom: u32,
    val: Value,
    receiver: Value,
) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_v = scope.root(val);
    let h_r = scope.root(receiver);
    let a_set = scope.vm().roots.atoms.intern("set");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_set, None)?;
    if trap.is_undefined() || trap.is_null() {
        let (tv, vv, rv) = (scope.get(h_t), scope.get(h_v), scope.get(h_r));
        return ordinary_set_with_receiver(scope.vm(), tv, atom, vv, rv);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'set' on proxy: trap is not a function"));
    }
    let h_tr = scope.root(trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_k = scope.root(key_v);
    let (tr, hv, tv, kv, vv, rv) = (
        scope.get(h_tr),
        scope.get(h_h),
        scope.get(h_t),
        scope.get(h_k),
        scope.get(h_v),
        scope.get(h_r),
    );
    let res = scope.vm().call_value(tr, hv, &[tv, kv, vv, rv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if ok {
        let (tv, kv) = (scope.get(h_t), scope.get(h_k));
        let tdesc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
        if tdesc.is_object() {
            let a_cfg = scope.vm().roots.atoms.intern("configurable");
            if get_prop_by_atom(scope.vm(), tdesc, a_cfg) == Value::FALSE {
                let a_get = scope.vm().roots.atoms.intern("get");
                let a_set = scope.vm().roots.atoms.intern("set");
                let is_acc = has_prop_by_atom(scope.vm_ref(), tdesc, a_get)
                    || has_prop_by_atom(scope.vm_ref(), tdesc, a_set);
                if is_acc {
                    if get_prop_by_atom(scope.vm(), tdesc, a_set).is_undefined() {
                        return Err(scope.vm().make_type_error(
                            "'set' on proxy: trap returned truish for non-configurable accessor with undefined setter",
                        ));
                    }
                } else {
                    let a_writ = scope.vm().roots.atoms.intern("writable");
                    let a_val = scope.vm().roots.atoms.intern("value");
                    if get_prop_by_atom(scope.vm(), tdesc, a_writ) == Value::FALSE {
                        let existing = get_prop_by_atom(scope.vm(), tdesc, a_val);
                        let vv = scope.get(h_v);
                        if !same_value(scope.vm_ref(), vv, existing) {
                            return Err(scope.vm().make_type_error(
                                "'set' on proxy: trap returned truish for non-writable non-configurable property",
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(ok)
}

pub fn proxy_has(vm: &mut Vm, proxy_ptr: HeapPtr32, atom: u32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let a_has = scope.vm().roots.atoms.intern("has");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_has, None)?;
    if trap.is_undefined() || trap.is_null() {
        let tv = scope.get(h_t);
        return has_prop_result(scope.vm(), tv, atom);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'has' on proxy: trap is not a function"));
    }
    let h_tr = scope.root(trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_k = scope.root(key_v);
    let (tr, hv, tv, kv) = (
        scope.get(h_tr),
        scope.get(h_h),
        scope.get(h_t),
        scope.get(h_k),
    );
    let res = scope.vm().call_value(tr, hv, &[tv, kv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        let (tv, kv) = (scope.get(h_t), scope.get(h_k));
        let tdesc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
        if tdesc.is_object() {
            let a_cfg = scope.vm().roots.atoms.intern("configurable");
            if get_prop_by_atom(scope.vm(), tdesc, a_cfg) == Value::FALSE {
                return Err(scope.vm().make_type_error(
                    "'has' on proxy: trap returned falsish for non-configurable property",
                ));
            }
            let tv = scope.get(h_t);
            if builtin_reflect(scope.vm(), 10, &[tv])? == Value::FALSE {
                return Err(scope.vm().make_type_error(
                    "'has' on proxy: trap returned falsish for property of non-extensible target",
                ));
            }
        }
    }
    Ok(ok)
}

pub fn proxy_delete(vm: &mut Vm, proxy_ptr: HeapPtr32, atom: u32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let a_del = scope.vm().roots.atoms.intern("deleteProperty");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_del, None)?;
    if trap.is_undefined() || trap.is_null() {
        let tv = scope.get(h_t);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_delete(scope.vm(), tv.as_ptr().unwrap(), atom);
        }
        return Ok(delete_prop_by_atom(scope.vm(), tv, atom));
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'deleteProperty' on proxy: trap is not a function"));
    }
    let h_tr = scope.root(trap);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_k = scope.root(key_v);
    let (tr, hv, tv, kv) = (
        scope.get(h_tr),
        scope.get(h_h),
        scope.get(h_t),
        scope.get(h_k),
    );
    let res = scope.vm().call_value(tr, hv, &[tv, kv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if ok {
        let (tv, kv) = (scope.get(h_t), scope.get(h_k));
        let tdesc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
        if tdesc.is_object() {
            let a_cfg = scope.vm().roots.atoms.intern("configurable");
            if get_prop_by_atom(scope.vm(), tdesc, a_cfg) == Value::FALSE {
                return Err(scope.vm().make_type_error(
                    "'deleteProperty' on proxy: trap returned truish for non-configurable property",
                ));
            }
            let tv = scope.get(h_t);
            if builtin_reflect(scope.vm(), 10, &[tv])? == Value::FALSE {
                return Err(scope.vm().make_type_error(
                    "'deleteProperty' on proxy: trap returned truish for property of non-extensible target",
                ));
            }
        }
    }
    Ok(ok)
}

pub fn proxy_apply(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    this_arg: Value,
    args: &[Value],
) -> Result<Value, Value> {
    if !is_callable(vm, Value::from_object(proxy_ptr)) {
        return Err(vm.make_type_error("value is not a function"));
    }
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let saved = vm.push_root(Value::from_object(target));
    vm.push_root(Value::from_object(handler));
    vm.push_root(this_arg);
    let args_base = vm.roots.handles.len();
    for &a in args {
        vm.push_root(a);
    }
    let a_apply = vm.roots.atoms.intern("apply");
    let trap = get_prop_by_atom(vm, vm.root_at(saved + 1), a_apply);
    if trap.is_undefined() || trap.is_null() {
        let t = vm.root_at(saved);
        let th = vm.root_at(saved + 2);
        let live_args: Vec<Value> = (0..args.len()).map(|i| vm.root_at(args_base + i)).collect();
        vm.pop_roots(saved);
        return vm.call_value(t, th, &live_args);
    }
    let tr = vm.push_root(trap);
    let arr = alloc_array(vm, args.len(), ElementsKind::PackedValues)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let ar = vm.push_root(Value::from_object(arr));
    for i in 0..args.len() {
        array_push(
            vm,
            vm.root_at(ar).as_ptr().unwrap(),
            vm.root_at(args_base + i),
        )
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    }
    let res = vm.call_value(
        vm.root_at(tr),
        vm.root_at(saved + 1),
        &[vm.root_at(saved), vm.root_at(saved + 2), vm.root_at(ar)],
    )?;
    vm.pop_roots(saved);
    Ok(res)
}

pub fn builtin_proxy_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let t = args.first().copied().unwrap_or(Value::UNDEFINED);
    let h = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let p = alloc_proxy(vm, t, h)?;
    Ok(Value::from_object(p))
}

pub fn builtin_proxy_revocable(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let t = args.first().copied().unwrap_or(Value::UNDEFINED);
    let h = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let p = alloc_proxy(vm, t, h)?;
    let saved = vm.push_root(Value::from_object(p));
    let rev_fn = alloc_native_fn(vm, BuiltinId::BoundCallback as u32, "revoke", u32::MAX)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let p_live = vm.root_at(saved).as_ptr().unwrap();
    vm.attach_bound_callback(rev_fn, BoundCallback::ProxyRevoke { proxy: p_live });
    let rr = vm.push_root(Value::from_object(rev_fn));
    let op = vm.roots.intrinsics.object_proto;
    let obj =
        alloc_object_with_proto(vm, op, 2).map_err(|_| vm.make_range_error("Out of memory"))?;
    let or = vm.push_root(Value::from_object(obj));
    let a_p = vm.roots.atoms.intern("proxy");
    let a_r = vm.roots.atoms.intern("revoke");
    put_own_prop_unchecked(vm, vm.root_at(or).as_ptr().unwrap(), a_p, vm.root_at(saved))
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    put_own_prop_unchecked(vm, vm.root_at(or).as_ptr().unwrap(), a_r, vm.root_at(rr))
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    let out = vm.root_at(or);
    vm.pop_roots(saved);
    Ok(out)
}

pub fn prop_key_to_atom(vm: &mut Vm, key: Value) -> u32 {
    if let Some(sym) = key.as_symbol() {
        return vm.roots.atoms.intern(&symbol_to_prop_key(sym));
    }
    if key.is_string() {
        let (raw, is_two_byte, _, _) =
            unsafe { crate::string::string_parts(vm.heap.cage_base(), key.as_ptr().unwrap()) };
        if !is_two_byte && crate::string::is_all_ascii(raw) {
            let s = unsafe { core::str::from_utf8_unchecked(raw) };
            return vm.roots.atoms.intern(s);
        }
    }
    let s = vm.format_value(key);
    vm.roots.atoms.intern(&s)
}

/// `Proxy.[[OwnPropertyKeys]]()`
pub fn proxy_own_keys(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<Value, Value> {
    proxy_own_keys_within(vm, proxy_ptr, None)
}

/// `Proxy.[[OwnPropertyKeys]]()`, refusing with `RangeError` a trap result whose length passes
/// `limit`, on this proxy, one it forwards to or a proxy target whose keys its trap's are
/// checked against, before any key is read or interned. Each key read charges one fuel unit.
pub fn proxy_own_keys_within(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    limit: Option<usize>,
) -> Result<Value, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let a_ok = scope.vm().roots.atoms.intern("ownKeys");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_ok, None)?;
    if trap.is_undefined() || trap.is_null() {
        let tv = scope.get(h_t);
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_own_keys_within(scope.vm(), tv.as_ptr().unwrap(), limit);
        }
        return builtin_reflect(scope.vm(), 6, &[tv]);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'ownKeys' on proxy: trap is not a function"));
    }
    let (hv, tv) = (scope.get(h_h), scope.get(h_t));
    let trap_res = scope.vm().call_value(trap, hv, &[tv])?;
    if !trap_res.is_object() {
        return Err(scope
            .vm()
            .make_type_error("'ownKeys' on proxy: trap returned non-object"));
    }
    let h_res = scope.root(trap_res);
    let len = crate::array_generic::to_length(scope.vm(), trap_res)? as usize;
    if let Some(max) = limit
        && len > max
    {
        return Err(scope.vm().make_range_error(&format!(
            "'ownKeys' on proxy: trap returned more than {max} keys"
        )));
    }
    let out = alloc_array(scope.vm(), len.clamp(4, 64), ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    let mut seen_atoms = std::collections::HashSet::with_capacity(len.min(64));
    for i in 0..len {
        scope
            .vm()
            .charge_runtime_fuel(1)
            .map_err(|_| Value::UNDEFINED)?;
        let rv = scope.get(h_res);
        let elem = crate::array_generic::elem_get(scope.vm(), rv, i as u64)?;
        if !elem.is_string() && !elem.is_symbol() {
            return Err(scope
                .vm()
                .make_type_error("'ownKeys' on proxy: trap returned non-String/Symbol key"));
        }
        let atom = prop_key_to_atom(scope.vm(), elem);
        if !seen_atoms.insert(atom) {
            return Err(scope
                .vm()
                .make_type_error("'ownKeys' on proxy: trap returned duplicate key"));
        }
        let op = scope.get_ptr(h_out);
        array_push(scope.vm(), op, elem)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    // Check invariant: if target is non-extensible, every own key of target must appear in trap_res.
    let tv = scope.get(h_t);
    let target_ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
    // The target's keys, which the trap's are checked against, are read under the same limit.
    let tv = scope.get(h_t);
    let target_keys = if is_proxy(scope.vm_ref(), tv) {
        proxy_own_keys_within(scope.vm(), tv.as_ptr().unwrap(), limit)?
    } else {
        builtin_reflect(scope.vm(), 6, &[tv])?
    };
    let h_tk = scope.root(target_keys);
    let tk_len = crate::object::array_len(scope.vm_ref(), target_keys.as_ptr().unwrap());
    let a_cfg = scope.vm().roots.atoms.intern("configurable");
    let mut target_key_atoms = std::collections::HashSet::with_capacity(tk_len);
    for i in 0..tk_len {
        let tk = crate::object::array_get(scope.vm_ref(), scope.get_ptr(h_tk), i);
        let h_k = scope.root(tk);
        let ta = prop_key_to_atom(scope.vm(), tk);
        target_key_atoms.insert(ta);
        let tv = scope.get(h_t);
        let kv = scope.get(h_k);
        let desc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
        if desc.is_object() {
            let is_cfg = get_prop_by_atom(scope.vm(), desc, a_cfg);
            if is_cfg == Value::FALSE && !seen_atoms.contains(&ta) {
                return Err(scope
                    .vm()
                    .make_type_error("'ownKeys' on proxy: trap omitted non-configurable key"));
            }
        }
        if !target_ext && !seen_atoms.contains(&ta) {
            return Err(scope
                .vm()
                .make_type_error("'ownKeys' on proxy: trap omitted key of non-extensible target"));
        }
    }
    if !target_ext {
        for a in &seen_atoms {
            if !target_key_atoms.contains(a) {
                return Err(scope.vm().make_type_error(
                    "'ownKeys' on proxy: trap returned extra key for non-extensible target",
                ));
            }
        }
    }
    Ok(scope.get(h_out))
}

/// `Proxy.[[GetOwnProperty]](P)`
pub fn proxy_get_own_property_descriptor(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    key: Value,
) -> Result<Value, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_k = scope.root(key);
    let atom = crate::collections::to_property_key_atom(scope.vm(), key)?;
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_kv = scope.root(key_v);
    let _ = h_k;
    let a_gopd = scope.vm().roots.atoms.intern("getOwnPropertyDescriptor");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_gopd, None)?;
    if trap.is_undefined() || trap.is_null() {
        let (tv, kv) = (scope.get(h_t), scope.get(h_kv));
        return crate::descriptor::builtin_get_own_property_descriptor(scope.vm(), tv, kv);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'getOwnPropertyDescriptor' on proxy: trap is not a function"));
    }
    let (hv, tv, kv) = (scope.get(h_h), scope.get(h_t), scope.get(h_kv));
    let res = scope.vm().call_value(trap, hv, &[tv, kv])?;
    if !res.is_undefined() && !res.is_object() {
        return Err(scope.vm().make_type_error(
            "'getOwnPropertyDescriptor' on proxy: trap returned neither object nor undefined",
        ));
    }
    let h_res = scope.root(res);
    let (tv, kv) = (scope.get(h_t), scope.get(h_kv));
    let tdesc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
    let h_td = scope.root(tdesc);
    let a_cfg = scope.vm().roots.atoms.intern("configurable");
    let a_writ = scope.vm().roots.atoms.intern("writable");
    if scope.get(h_res).is_undefined() {
        let td = scope.get(h_td);
        if td.is_object() {
            if get_prop_by_atom(scope.vm(), td, a_cfg) == Value::FALSE {
                return Err(scope.vm().make_type_error(
                    "'getOwnPropertyDescriptor' on proxy: trap returned undefined for non-configurable property",
                ));
            }
            let tv = scope.get(h_t);
            if builtin_reflect(scope.vm(), 10, &[tv])? == Value::FALSE {
                return Err(scope.vm().make_type_error(
                    "'getOwnPropertyDescriptor' on proxy: trap returned undefined for property of non-extensible target",
                ));
            }
        }
        return Ok(Value::UNDEFINED);
    }
    let tv = scope.get(h_t);
    let ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
    let rv = scope.get(h_res);
    let norm = normalize_property_descriptor(scope.vm(), rv)?;
    let comp = complete_desc(scope.vm(), norm)?;
    let h_comp = scope.root(comp);
    let td = scope.get(h_td);
    if !is_compatible_desc(scope.vm(), ext, comp, td) {
        return Err(scope.vm().make_type_error(
            "'getOwnPropertyDescriptor' on proxy: trap returned incompatible descriptor",
        ));
    }
    let comp = scope.get(h_comp);
    if get_prop_by_atom(scope.vm(), comp, a_cfg) == Value::FALSE {
        let td = scope.get(h_td);
        if td.is_undefined() || get_prop_by_atom(scope.vm(), td, a_cfg) == Value::TRUE {
            return Err(scope.vm().make_type_error(
                "'getOwnPropertyDescriptor' on proxy: trap reported non-configurability for configurable or absent property",
            ));
        }
        let comp = scope.get(h_comp);
        if has_prop_by_atom(scope.vm_ref(), comp, a_writ)
            && get_prop_by_atom(scope.vm(), comp, a_writ) == Value::FALSE
            && get_prop_by_atom(scope.vm(), td, a_writ) == Value::TRUE
        {
            return Err(scope.vm().make_type_error(
                "'getOwnPropertyDescriptor' on proxy: trap reported non-writable for writable property",
            ));
        }
    }
    Ok(scope.get(h_comp))
}

/// `Proxy.[[DefineOwnProperty]](P, Desc)`
pub fn proxy_define_own_property(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    key: Value,
    desc: Value,
) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_d = scope.root(desc);
    let atom = crate::collections::to_property_key_atom(scope.vm(), key)?;
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_kv = scope.root(key_v);
    let a_dp = scope.vm().roots.atoms.intern("defineProperty");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_dp, None)?;
    if trap.is_undefined() || trap.is_null() {
        let (tv, kv, dv) = (scope.get(h_t), scope.get(h_kv), scope.get(h_d));
        if is_proxy(scope.vm_ref(), tv) {
            return proxy_define_own_property(scope.vm(), tv.as_ptr().unwrap(), kv, dv);
        }
        return Ok(crate::descriptor::builtin_define_property(scope.vm(), tv, kv, dv).is_ok());
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'defineProperty' on proxy: trap is not a function"));
    }
    let (hv, tv, kv, dv) = (
        scope.get(h_h),
        scope.get(h_t),
        scope.get(h_kv),
        scope.get(h_d),
    );
    let res = scope.vm().call_value(trap, hv, &[tv, kv, dv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        return Ok(false);
    }
    let (tv, kv) = (scope.get(h_t), scope.get(h_kv));
    let tdesc = builtin_reflect(scope.vm(), 9, &[tv, kv])?;
    let h_td = scope.root(tdesc);
    let tv = scope.get(h_t);
    let ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
    let dv = scope.get(h_d);
    let a_cfg = scope.vm().roots.atoms.intern("configurable");
    let a_writ = scope.vm().roots.atoms.intern("writable");
    let setting_nc = has_prop_by_atom(scope.vm_ref(), dv, a_cfg)
        && get_prop_by_atom(scope.vm(), dv, a_cfg) == Value::FALSE;
    let td = scope.get(h_td);
    if td.is_undefined() {
        if !ext {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for defining property on non-extensible target",
            ));
        }
        if setting_nc {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for defining non-configurable property not on target",
            ));
        }
    } else {
        if !is_compatible_desc(scope.vm(), ext, dv, td) {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for incompatible descriptor",
            ));
        }
        if setting_nc && get_prop_by_atom(scope.vm(), td, a_cfg) == Value::TRUE {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for defining non-configurable property that is configurable on target",
            ));
        }
        let dv = scope.get(h_d);
        let td = scope.get(h_td);
        if has_prop_by_atom(scope.vm_ref(), dv, a_writ)
            && get_prop_by_atom(scope.vm(), dv, a_writ) == Value::FALSE
            && get_prop_by_atom(scope.vm(), td, a_cfg) == Value::FALSE
            && get_prop_by_atom(scope.vm(), td, a_writ) == Value::TRUE
        {
            return Err(scope.vm().make_type_error(
                "'defineProperty' on proxy: trap returned truish for defining non-writable property on non-configurable writable target property",
            ));
        }
    }
    Ok(true)
}

/// `Proxy.[[GetPrototypeOf]]()`
pub fn proxy_get_prototype_of(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<Value, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let a_gp = scope.vm().roots.atoms.intern("getPrototypeOf");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_gp, None)?;
    if trap.is_undefined() || trap.is_null() {
        let tv = scope.get(h_t);
        return builtin_reflect(scope.vm(), 5, &[tv]);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'getPrototypeOf' on proxy: trap is not a function"));
    }
    let (hv, tv) = (scope.get(h_h), scope.get(h_t));
    let res = scope.vm().call_value(trap, hv, &[tv])?;
    if !res.is_null() && !res.is_object() {
        return Err(scope
            .vm()
            .make_type_error("'getPrototypeOf' on proxy: trap returned neither object nor null"));
    }
    let h_res = scope.root(res);
    let tv = scope.get(h_t);
    let ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
    if !ext {
        let tv = scope.get(h_t);
        let t_proto = builtin_reflect(scope.vm(), 5, &[tv])?;
        let rv = scope.get(h_res);
        if !same_value(scope.vm_ref(), rv, t_proto) {
            return Err(scope.vm().make_type_error(
                "'getPrototypeOf' on proxy: proxy target is non-extensible but trap did not return its actual prototype",
            ));
        }
    }
    Ok(scope.get(h_res))
}

/// `Proxy.[[SetPrototypeOf]](V)`
pub fn proxy_set_prototype_of(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    proto: Value,
) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let h_p = scope.root(proto);
    let a_sp = scope.vm().roots.atoms.intern("setPrototypeOf");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_sp, None)?;
    if trap.is_undefined() || trap.is_null() {
        let (tv, pv) = (scope.get(h_t), scope.get(h_p));
        return Ok(builtin_reflect(scope.vm(), 12, &[tv, pv])? == Value::TRUE);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'setPrototypeOf' on proxy: trap is not a function"));
    }
    let (hv, tv, pv) = (scope.get(h_h), scope.get(h_t), scope.get(h_p));
    let res = scope.vm().call_value(trap, hv, &[tv, pv])?;
    let ok = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if !ok {
        return Ok(false);
    }
    let tv = scope.get(h_t);
    let ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
    if ext {
        return Ok(true);
    }
    let tv = scope.get(h_t);
    let t_proto = builtin_reflect(scope.vm(), 5, &[tv])?;
    let pv = scope.get(h_p);
    if !same_value(scope.vm_ref(), pv, t_proto) {
        return Err(scope.vm().make_type_error(
            "'setPrototypeOf' on proxy: trap returned truish for setting a new prototype on non-extensible target",
        ));
    }
    Ok(true)
}

/// `Proxy.[[IsExtensible]]()`
pub fn proxy_is_extensible(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let a_ie = scope.vm().roots.atoms.intern("isExtensible");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_ie, None)?;
    if trap.is_undefined() || trap.is_null() {
        let tv = scope.get(h_t);
        return Ok(builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'isExtensible' on proxy: trap is not a function"));
    }
    let (hv, tv) = (scope.get(h_h), scope.get(h_t));
    let res = scope.vm().call_value(trap, hv, &[tv])?;
    let b = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    let tv = scope.get(h_t);
    let t_ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
    if b != t_ext {
        return Err(scope.vm().make_type_error(
            "'isExtensible' on proxy: trap result does not reflect extensibility of proxy target",
        ));
    }
    Ok(b)
}

/// `Proxy.[[PreventExtensions]]()`
pub fn proxy_prevent_extensions(vm: &mut Vm, proxy_ptr: HeapPtr32) -> Result<bool, Value> {
    let (target, handler) = proxy_parts(vm, proxy_ptr)?;
    let mut scope = vm.root_scope();
    let h_t = scope.root(Value::from_object(target));
    let h_h = scope.root(Value::from_object(handler));
    let a_pe = scope.vm().roots.atoms.intern("preventExtensions");
    let hv = scope.get(h_h);
    let trap = crate::object::get_prop_result(scope.vm(), hv, a_pe, None)?;
    if trap.is_undefined() || trap.is_null() {
        let tv = scope.get(h_t);
        return Ok(builtin_reflect(scope.vm(), 11, &[tv])? == Value::TRUE);
    }
    if !is_callable(scope.vm_ref(), trap) {
        return Err(scope
            .vm()
            .make_type_error("'preventExtensions' on proxy: trap is not a function"));
    }
    let (hv, tv) = (scope.get(h_h), scope.get(h_t));
    let res = scope.vm().call_value(trap, hv, &[tv])?;
    let b = unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), res) };
    if b {
        let tv = scope.get(h_t);
        let t_ext = builtin_reflect(scope.vm(), 10, &[tv])? == Value::TRUE;
        if t_ext {
            return Err(scope.vm().make_type_error("'preventExtensions' on proxy: trap returned truish but the proxy target is extensible"));
        }
    }
    Ok(b)
}

/// Helper for `Object.keys` (`mode=0`), `Object.values` (`mode=1`), `Object.entries` (`mode=2`) on a Proxy.
pub fn proxy_keys_values_entries(vm: &mut Vm, proxy_val: Value, mode: u8) -> Result<Value, Value> {
    proxy_keys_values_entries_within(vm, proxy_val, mode, None)
}

/// `proxy_keys_values_entries`, whose `ownKeys` enumeration refuses more than `limit` keys
/// (`proxy_own_keys_within`).
pub fn proxy_keys_values_entries_within(
    vm: &mut Vm,
    proxy_val: Value,
    mode: u8,
    limit: Option<usize>,
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_p = scope.root(proxy_val);
    let keys = proxy_own_keys_within(scope.vm(), proxy_val.as_ptr().unwrap(), limit)?;
    let h_keys = scope.root(keys);
    let klen = crate::object::array_len(scope.vm_ref(), keys.as_ptr().unwrap());
    let out = alloc_array(scope.vm(), klen.clamp(4, 64), ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_out = scope.root(Value::from_object(out));
    let a_enum = scope.vm().roots.atoms.intern("enumerable");
    for i in 0..klen {
        let key = crate::object::array_get(scope.vm_ref(), scope.get_ptr(h_keys), i);
        if !key.is_string() {
            continue;
        }
        let h_k = scope.root(key);
        let pv = scope.get(h_p);
        let desc = proxy_get_own_property_descriptor(scope.vm(), pv.as_ptr().unwrap(), key)?;
        if !desc.is_object() {
            continue;
        }
        let is_en = crate::object::get_prop_result(scope.vm(), desc, a_enum, None)?;
        if !unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), is_en) } {
            continue;
        }
        let item = if mode == 0 {
            scope.get(h_k)
        } else {
            let kv = scope.get(h_k);
            let atom = prop_key_to_atom(scope.vm(), kv);
            let pv = scope.get(h_p);
            let val = crate::object::get_prop_result(scope.vm(), pv, atom, None)?;
            if mode == 1 {
                val
            } else {
                let h_v = scope.root(val);
                let pair = alloc_array(scope.vm(), 2, ElementsKind::PackedValues)
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                let h_pair = scope.root(Value::from_object(pair));
                let (pp, kv) = (scope.get_ptr(h_pair), scope.get(h_k));
                let _ = array_push(scope.vm(), pp, kv);
                let (pp, vv) = (scope.get_ptr(h_pair), scope.get(h_v));
                let _ = array_push(scope.vm(), pp, vv);
                scope.get(h_pair)
            }
        };
        let op = scope.get_ptr(h_out);
        array_push(scope.vm(), op, item).map_err(|_| scope.vm().make_range_error("oom"))?;
    }
    Ok(scope.get(h_out))
}

/// Helper for `Object.getOwnPropertyNames` (`symbols=false`) / `getOwnPropertySymbols` (`symbols=true`) on a Proxy.
pub fn proxy_own_names_or_symbols(
    vm: &mut Vm,
    proxy_val: Value,
    symbols: bool,
) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let keys = proxy_own_keys(scope.vm(), proxy_val.as_ptr().unwrap())?;
    let h_keys = scope.root(keys);
    let klen = crate::object::array_len(scope.vm_ref(), keys.as_ptr().unwrap());
    let out = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    let h_out = scope.root(Value::from_object(out));
    for i in 0..klen {
        let k = crate::object::array_get(scope.vm_ref(), scope.get_ptr(h_keys), i);
        if (symbols && k.is_symbol()) || (!symbols && k.is_string()) {
            let op = scope.get_ptr(h_out);
            array_push(scope.vm(), op, k).map_err(|_| scope.vm().make_range_error("oom"))?;
        }
    }
    Ok(scope.get(h_out))
}

fn to_prop_key_atom(vm: &mut Vm, key: Value) -> Result<u32, Value> {
    let prim = if key.is_object() {
        crate::coerce::to_primitive(vm, key, crate::coerce::PrimHint::String)?
    } else {
        key
    };
    Ok(prop_key_to_atom(vm, prim))
}

fn reflect_get_with_receiver(
    vm: &mut Vm,
    target: Value,
    atom: u32,
    receiver: Value,
) -> Result<Value, Value> {
    if is_proxy(vm, target) {
        return proxy_get(vm, target.as_ptr().unwrap(), atom, receiver);
    }
    if target == receiver {
        return crate::object::get_prop_result(vm, target, atom, None);
    }
    let mut scope = vm.root_scope();
    let h_recv = scope.root(receiver);
    let mut cur = target;
    for _ in 0..64 {
        if !cur.is_object() {
            return Ok(Value::UNDEFINED);
        }
        let h_cur = scope.root(cur);
        if is_proxy(scope.vm_ref(), cur) {
            let rv = scope.get(h_recv);
            return proxy_get(scope.vm(), cur.as_ptr().unwrap(), atom, rv);
        }
        let ptr = cur.as_ptr().unwrap();
        let hdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(ptr) as *const CellHeader) };
        if let Some((string, idx)) = crate::func_meta::boxed_string_atom(scope.vm_ref(), cur, atom)
        {
            return crate::string_ops::string_get_index(scope.vm(), string, idx)
                .map(|v| v.unwrap_or(Value::UNDEFINED))
                .map_err(|_| scope.vm().make_range_error("Out of memory"));
        }
        if hdr.kind() == Some(CellKind::TypedArray) {
            let key = scope.vm_ref().roots.atoms.get_str(atom);
            if let Some(index) = crate::typed_array::canonical_numeric_index_string(key) {
                return match crate::typed_array::valid_ta_integer_index(scope.vm_ref(), ptr, index)
                {
                    Some(index) => crate::typed_array::typed_array_get_val(scope.vm(), ptr, index),
                    None => Ok(Value::UNDEFINED),
                };
            }
        }
        if hdr.kind() == Some(CellKind::Object)
            && let Some(desc) = scope.vm_ref().shapes.lookup(hdr.extra, atom)
        {
            if (desc.attrs & crate::shape::PROP_ACCESSOR) != 0 {
                let slot_val = read_own_slot(scope.vm_ref(), ptr, desc.slot);
                let rv = scope.get(h_recv);
                return crate::descriptor::invoke_getter(scope.vm(), rv, slot_val);
            }
            return Ok(read_own_slot(scope.vm_ref(), ptr, desc.slot));
        }
        let aux = crate::object::aux_props_of(scope.vm_ref(), ptr);
        if !aux.is_null() {
            let ahdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(aux) as *const CellHeader) };
            if let Some(desc) = scope.vm_ref().shapes.lookup(ahdr.extra, atom) {
                if (desc.attrs & crate::shape::PROP_ACCESSOR) != 0 {
                    let slot_val = read_own_slot(scope.vm_ref(), aux, desc.slot);
                    let rv = scope.get(h_recv);
                    return crate::descriptor::invoke_getter(scope.vm(), rv, slot_val);
                }
                return Ok(read_own_slot(scope.vm_ref(), aux, desc.slot));
            }
        }
        if hdr.kind() != Some(CellKind::Object) {
            let cv = scope.get(h_cur);
            if has_prop_by_atom(scope.vm_ref(), cv, atom) {
                return crate::object::get_prop_result(scope.vm(), cv, atom, None);
            }
        }
        let p = prototype_of(scope.vm_ref(), scope.get(h_cur));
        if p.is_null() {
            return Ok(Value::UNDEFINED);
        }
        cur = Value::from_object(p);
    }
    Ok(Value::UNDEFINED)
}

pub fn builtin_reflect(vm: &mut Vm, op: u8, args: &[Value]) -> Result<Value, Value> {
    let target = args.first().copied().unwrap_or(Value::UNDEFINED);
    if op == 4 {
        // Reflect.apply(target, thisArg, argList)
        if !is_callable(vm, target) {
            return Err(vm.make_type_error("Reflect.apply target is not a function"));
        }
        let this_arg = args.get(1).copied().unwrap_or(Value::UNDEFINED);
        let list = args.get(2).copied().unwrap_or(Value::UNDEFINED);
        if !list.is_object() {
            return Err(vm.make_type_error("CreateListFromArrayLike called on non-object"));
        }
        let mut scope = vm.root_scope();
        let h_tgt = scope.root(target);
        let h_this = scope.root(this_arg);
        let h_list = scope.root(list);
        let len = crate::array_generic::to_length(scope.vm(), list)?;
        let len = crate::builtins::apply_arg_count(scope.vm(), len)?;
        let mut hs = Vec::with_capacity(len.min(64));
        for i in 0..len as u64 {
            let lv = scope.get(h_list);
            let v = crate::array_generic::elem_get(scope.vm(), lv, i)?;
            hs.push(scope.root(v));
        }
        let call_args: Vec<Value> = hs.into_iter().map(|h| scope.get(h)).collect();
        let tv = scope.get(h_tgt);
        let thv = scope.get(h_this);
        return scope.vm().call_value(tv, thv, &call_args);
    }
    if !target.is_object() {
        return Err(vm.make_type_error("Reflect target must be an object"));
    }
    let key = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    match op {
        0 => {
            // Reflect.get(target, prop, receiver?)
            let recv = args.get(2).copied().unwrap_or(target);
            let mut scope = vm.root_scope();
            let h_t = scope.root(target);
            let h_r = scope.root(recv);
            let atom = to_prop_key_atom(scope.vm(), key)?;
            let tv = scope.get(h_t);
            let rv = scope.get(h_r);
            reflect_get_with_receiver(scope.vm(), tv, atom, rv)
        }
        1 => {
            // Reflect.set(target, prop, value, receiver?)
            let val = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            let recv = args.get(3).copied().unwrap_or(target);
            let mut scope = vm.root_scope();
            let h_t = scope.root(target);
            let h_v = scope.root(val);
            let h_r = scope.root(recv);
            let atom = to_prop_key_atom(scope.vm(), key)?;
            let tv = scope.get(h_t);
            let vv = scope.get(h_v);
            let rv = scope.get(h_r);
            Ok(Value::from_bool(ordinary_set_with_receiver(
                scope.vm(),
                tv,
                atom,
                vv,
                rv,
            )?))
        }
        2 => {
            // Reflect.has(target, prop)
            let mut scope = vm.root_scope();
            let h_t = scope.root(target);
            let atom = to_prop_key_atom(scope.vm(), key)?;
            let tv = scope.get(h_t);
            Ok(Value::from_bool(has_prop_result(scope.vm(), tv, atom)?))
        }
        3 => {
            // Reflect.deleteProperty(target, prop)
            let mut scope = vm.root_scope();
            let h_t = scope.root(target);
            let atom = to_prop_key_atom(scope.vm(), key)?;
            let tv = scope.get(h_t);
            if is_proxy(scope.vm_ref(), tv) {
                return Ok(Value::from_bool(proxy_delete(
                    scope.vm(),
                    tv.as_ptr().unwrap(),
                    atom,
                )?));
            }
            Ok(Value::from_bool(delete_prop_by_atom(scope.vm(), tv, atom)))
        }
        5 => {
            // Reflect.getPrototypeOf(target)
            if is_proxy(vm, target) {
                return proxy_get_prototype_of(vm, target.as_ptr().unwrap());
            }
            let p = prototype_of(vm, target);
            Ok(if p.is_null() {
                Value::NULL
            } else {
                Value::from_object(p)
            })
        }
        6 => {
            // Reflect.ownKeys(target) — own string keys (indices asc, then insertion) + own symbols
            if is_proxy(vm, target) {
                return proxy_own_keys(vm, target.as_ptr().unwrap());
            }
            let saved = vm.push_root(target);
            let names = crate::descriptor::collect_own_property_names(vm, target);
            let arr = alloc_array(vm, names.len().max(4), ElementsKind::PackedValues)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            let ar = vm.push_root(Value::from_object(arr));
            for name in names {
                let sp = vm
                    .alloc_str(&name)
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
                array_push(vm, vm.root_at(ar).as_ptr().unwrap(), Value::from_string(sp))
                    .map_err(|_| vm.make_range_error("Out of memory"))?;
            }
            let ptr = vm.root_at(saved).as_ptr().unwrap();
            let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
            let props_ptr = if hdr.kind() == Some(CellKind::Object) {
                ptr
            } else {
                crate::object::aux_props_of(vm, ptr)
            };
            if !props_ptr.is_null() {
                let sh = unsafe {
                    (*(vm.heap.ptr_to_raw(props_ptr) as *const ibex_heap::ObjectCell))
                        .header
                        .extra
                };
                let props = vm.shapes.own_keys_in_order(sh);
                for (atom, _) in props {
                    let name = vm.roots.atoms.get_str(atom);
                    if name.starts_with(PRIVATE_KEY_PREFIX) {
                        continue;
                    }
                    if let Some(sym) = parse_symbol_prop_key(name) {
                        array_push(
                            vm,
                            vm.root_at(ar).as_ptr().unwrap(),
                            Value::from_symbol(sym),
                        )
                        .map_err(|_| vm.make_range_error("Out of memory"))?;
                    }
                }
            }
            let _ = read_own_slot;
            let out = vm.root_at(ar);
            vm.pop_roots(saved);
            Ok(out)
        }
        7 => {
            // Reflect.construct(target, argumentsList [, newTarget])
            if !crate::func_meta::is_constructor_value(vm, target) {
                return Err(vm.make_type_error("Reflect.construct target is not a constructor"));
            }
            let list = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            if !list.is_object() {
                return Err(vm.make_type_error("CreateListFromArrayLike called on non-object"));
            }
            let new_target = if args.len() >= 3 {
                let nt = args[2];
                if !crate::func_meta::is_constructor_value(vm, nt) {
                    return Err(
                        vm.make_type_error("Reflect.construct newTarget is not a constructor")
                    );
                }
                nt
            } else {
                target
            };
            let saved = vm.push_root(target);
            let r_nt = vm.push_root(new_target);
            let r_list = vm.push_root(list);
            let len = match crate::array_generic::to_length(vm, list)
                .and_then(|n| crate::builtins::apply_arg_count(vm, n))
            {
                Ok(n) => n,
                Err(e) => {
                    vm.pop_roots(saved);
                    return Err(e);
                }
            };
            let mut call_args = Vec::with_capacity(len.min(64));
            for i in 0..len as u64 {
                let lv = vm.root_at(r_list);
                let v = match crate::array_generic::elem_get(vm, lv, i) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(saved);
                        return Err(e);
                    }
                };
                vm.push_root(v);
                call_args.push(v);
            }
            // Refresh rooted call_args in case GC moved values during element reads.
            for (i, slot) in call_args.iter_mut().enumerate() {
                *slot = vm.root_at(r_list + 1 + i);
            }
            let t_live = vm.root_at(saved);
            let nt_live = vm.root_at(r_nt);
            let res = crate::func_meta::construct_value(vm, t_live, nt_live, &call_args);
            vm.pop_roots(saved);
            res
        }
        8 => {
            // Reflect.defineProperty(target, key, attributes)
            let desc = args.get(2).copied().unwrap_or(Value::UNDEFINED);
            let mut scope = vm.root_scope();
            let h_t = scope.root(target);
            let h_d = scope.root(desc);
            let key_prim = if key.is_object() {
                crate::coerce::to_primitive(scope.vm(), key, crate::coerce::PrimHint::String)?
            } else {
                key
            };
            let h_k = scope.root(key_prim);
            let dv = scope.get(h_d);
            if !dv.is_object() {
                return Err(scope
                    .vm()
                    .make_type_error("Property description must be an object"));
            }
            // Validate & read descriptor properties once so abrupt getters propagate per ES2024.
            let norm_desc = normalize_property_descriptor(scope.vm(), dv)?;
            let h_nd = scope.root(norm_desc);
            let tv = scope.get(h_t);
            let kv = scope.get(h_k);
            let ndv = scope.get(h_nd);
            if is_proxy(scope.vm_ref(), tv) {
                return Ok(Value::from_bool(proxy_define_own_property(
                    scope.vm(),
                    tv.as_ptr().unwrap(),
                    kv,
                    ndv,
                )?));
            }
            Ok(Value::from_bool(
                crate::descriptor::builtin_define_property(scope.vm(), tv, kv, ndv).is_ok(),
            ))
        }
        9 => {
            // Reflect.getOwnPropertyDescriptor(target, key)
            if is_proxy(vm, target) {
                return proxy_get_own_property_descriptor(vm, target.as_ptr().unwrap(), key);
            }
            crate::descriptor::builtin_get_own_property_descriptor(vm, target, key)
        }
        10 => {
            // Reflect.isExtensible(target)
            if is_proxy(vm, target) {
                return Ok(Value::from_bool(proxy_is_extensible(
                    vm,
                    target.as_ptr().unwrap(),
                )?));
            }
            Ok(Value::from_bool(crate::descriptor::is_object_extensible(
                vm,
                target.as_ptr().unwrap(),
            )))
        }
        11 => {
            // Reflect.preventExtensions(target)
            if is_proxy(vm, target) {
                return Ok(Value::from_bool(proxy_prevent_extensions(
                    vm,
                    target.as_ptr().unwrap(),
                )?));
            }
            let ok = crate::descriptor::prevent_extensions(vm, target.as_ptr().unwrap());
            Ok(Value::from_bool(ok))
        }
        12 => {
            // Reflect.setPrototypeOf(target, proto)
            if !key.is_null() && !key.is_object() {
                return Err(vm.make_type_error("Object prototype may only be an Object or null"));
            }
            if is_proxy(vm, target) {
                return Ok(Value::from_bool(proxy_set_prototype_of(
                    vm,
                    target.as_ptr().unwrap(),
                    key,
                )?));
            }
            let proto = if key.is_null() {
                HeapPtr32::NULL
            } else {
                key.as_ptr().unwrap()
            };
            Ok(Value::from_bool(
                crate::object::set_prototype_of(vm, target.as_ptr().unwrap(), proto).is_ok(),
            ))
        }
        _ => Ok(Value::UNDEFINED),
    }
}
