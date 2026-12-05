//! Proxy invariant validation, integrity-level traps, and prototype-chain `[[HasProperty]]`/`[[Set]]`.

use crate::collections::same_value;
use crate::object::{
    alloc_object_with_proto, get_prop_by_atom, has_prop_by_atom, put_own_prop_unchecked,
    put_prop_with_ic,
};
use crate::proxy::{
    builtin_reflect, is_callable, is_proxy, key_val_from_atom, proxy_define_own_property,
    proxy_get_own_property_descriptor, proxy_has, proxy_own_keys, proxy_prevent_extensions,
    proxy_set,
};
use crate::string::value_to_bool;
use crate::vm::Vm;
use ibex_heap::{CellHeader, CellKind};
use ibex_value::{HeapPtr32, Value};

/// ES2024 `[[HasProperty]](P)` walking ordinary & Proxy prototypes.
pub fn has_prop_result(vm: &mut Vm, receiver: Value, atom: u32) -> Result<bool, Value> {
    if !receiver.is_object() {
        return Ok(false);
    }
    let mut cur = receiver.as_ptr().unwrap();
    let mut hops = 0;
    while !cur.is_null() {
        hops += 1;
        if hops == 64 {
            vm.charge_runtime_fuel(64).map_err(|_| Value::UNDEFINED)?;
            hops = 0;
        }
        let raw = vm.heap.ptr_to_raw(cur);
        let hdr = unsafe { *(raw as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Proxy) => return proxy_has(vm, cur, atom),
            Some(CellKind::Object) => {
                if vm.shapes.lookup(hdr.extra, atom).is_some()
                    || crate::func_meta::boxed_string_atom(vm, Value::from_object(cur), atom)
                        .is_some()
                    || (atom == vm.wk.proto_key && cur == vm.roots.intrinsics.object_proto)
                {
                    return Ok(true);
                }
                cur = unsafe { (*(raw as *const ibex_heap::ObjectCell)).proto };
            }
            Some(CellKind::Array) => {
                if atom == vm.wk.length {
                    return Ok(true);
                }
                if let Some(idx) =
                    crate::descriptor::parse_array_index_str(vm.roots.atoms.get_str(atom))
                    && crate::object::array_has(vm, cur, idx as usize)
                {
                    return Ok(true);
                }
                let arr = unsafe { &*(raw as *const ibex_heap::ArrayCell) };
                if !arr.props.is_null() {
                    let ps = unsafe {
                        (*(vm.heap.ptr_to_raw(arr.props) as *const ibex_heap::ObjectCell))
                            .header
                            .extra
                    };
                    if vm.shapes.lookup(ps, atom).is_some() {
                        return Ok(true);
                    }
                }
                cur = arr.proto;
            }
            Some(CellKind::Closure) => {
                if crate::func_meta::has_fn_own_prop(vm, cur, CellKind::Closure, atom) {
                    return Ok(true);
                }
                cur = unsafe { (*(raw as *const ibex_heap::ClosureCell)).proto };
            }
            Some(CellKind::NativeFn) => {
                if crate::func_meta::has_fn_own_prop(vm, cur, CellKind::NativeFn, atom) {
                    return Ok(true);
                }
                cur = unsafe { (*(raw as *const ibex_heap::NativeFnCell)).proto };
            }
            Some(kind) => match crate::func_meta::has_exotic_own_or_proto(vm, cur, kind, atom) {
                Ok(()) => return Ok(true),
                Err(next) => cur = next,
            },
            None => return Ok(false),
        }
    }
    Ok(false)
}

pub fn proxy_property_is_enumerable(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    key: Value,
) -> Result<bool, Value> {
    let mut scope = vm.root_scope();
    let desc = proxy_get_own_property_descriptor(scope.vm(), proxy_ptr, key)?;
    if !desc.is_object() {
        return Ok(false);
    }
    let a_en = scope.vm().roots.atoms.intern("enumerable");
    let v = crate::object::get_prop_result(scope.vm(), desc, a_en, None)?;
    Ok(unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), v) })
}

/// ES2024 `SetIntegrityLevel(O, level)` for Proxy (`freeze = true` for `Object.freeze`, `false` for `Object.seal`).
pub fn proxy_set_integrity_level(
    vm: &mut Vm,
    proxy_ptr: HeapPtr32,
    freeze: bool,
) -> Result<(), Value> {
    let mut scope = vm.root_scope();
    let h_p = scope.root(Value::from_object(proxy_ptr));
    if !proxy_prevent_extensions(scope.vm(), proxy_ptr)? {
        return Err(scope
            .vm()
            .make_type_error("Cannot prevent extensions on proxy"));
    }
    let pp = scope.get_ptr(h_p);
    let keys = proxy_own_keys(scope.vm(), pp)?;
    let h_keys = scope.root(keys);
    let len = crate::object::array_len(scope.vm_ref(), keys.as_ptr().unwrap());
    let a_cfg = scope.vm().roots.atoms.intern("configurable");
    let a_writ = scope.vm().roots.atoms.intern("writable");
    let a_get = scope.vm().roots.atoms.intern("get");
    let a_set = scope.vm().roots.atoms.intern("set");
    for i in 0..len {
        let k = crate::object::array_get(scope.vm_ref(), scope.get_ptr(h_keys), i);
        let h_k = scope.root(k);
        if !freeze {
            let op = scope.vm_ref().roots.intrinsics.object_proto;
            let d = alloc_object_with_proto(scope.vm(), op, 2)
                .map_err(|_| scope.vm().make_range_error("oom"))?;
            let h_d = scope.root(Value::from_object(d));
            let _ = put_own_prop_unchecked(scope.vm(), d, a_cfg, Value::FALSE);
            let (pp, kv, dv) = (scope.get_ptr(h_p), scope.get(h_k), scope.get(h_d));
            if !proxy_define_own_property(scope.vm(), pp, kv, dv)? {
                return Err(scope
                    .vm()
                    .make_type_error("Cannot define property on proxy"));
            }
        } else {
            let pp = scope.get_ptr(h_p);
            let cur = proxy_get_own_property_descriptor(scope.vm(), pp, k)?;
            if cur.is_object() {
                let _h_cur = scope.root(cur);
                let is_acc = has_prop_by_atom(scope.vm_ref(), cur, a_get)
                    || has_prop_by_atom(scope.vm_ref(), cur, a_set);
                let op = scope.vm_ref().roots.intrinsics.object_proto;
                let d = alloc_object_with_proto(scope.vm(), op, 2)
                    .map_err(|_| scope.vm().make_range_error("oom"))?;
                let h_d = scope.root(Value::from_object(d));
                let _ = put_own_prop_unchecked(scope.vm(), d, a_cfg, Value::FALSE);
                if !is_acc {
                    let dp = scope.get_ptr(h_d);
                    let _ = put_own_prop_unchecked(scope.vm(), dp, a_writ, Value::FALSE);
                }
                let (pp, kv, dv) = (scope.get_ptr(h_p), scope.get(h_k), scope.get(h_d));
                if !proxy_define_own_property(scope.vm(), pp, kv, dv)? {
                    return Err(scope
                        .vm()
                        .make_type_error("Cannot define property on proxy"));
                }
            }
        }
    }
    Ok(())
}

/// ES2024 `ToPropertyDescriptor(Obj)` returning a normalized plain descriptor object.
pub fn normalize_property_descriptor(vm: &mut Vm, desc: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_d = scope.root(desc);
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let norm = alloc_object_with_proto(scope.vm(), op, 6)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_n = scope.root(Value::from_object(norm));
    let mut has_data = false;
    let mut has_acc = false;
    for &(name, kind) in &[
        ("enumerable", 0u8),
        ("configurable", 0),
        ("value", 1),
        ("writable", 0),
        ("get", 2),
        ("set", 2),
    ] {
        let atom = scope.vm().roots.atoms.intern(name);
        let dv = scope.get(h_d);
        let has = has_prop_result(scope.vm(), dv, atom)?;
        if !has {
            continue;
        }
        let dv = scope.get(h_d);
        let v = crate::object::get_prop_result(scope.vm(), dv, atom, None)?;
        let out_v = match kind {
            0 => Value::from_bool(unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), v) }),
            1 => {
                has_data = true;
                v
            }
            _ => {
                has_acc = true;
                if !v.is_undefined() && !is_callable(scope.vm_ref(), v) {
                    return Err(scope.vm().make_type_error(
                        "Getter/setter in property descriptor must be a function",
                    ));
                }
                v
            }
        };
        if name == "writable" {
            has_data = true;
        }
        let np = scope.get_ptr(h_n);
        let _ = put_own_prop_unchecked(scope.vm(), np, atom, out_v);
    }
    if has_data && has_acc {
        return Err(scope.vm().make_type_error(
            "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute",
        ));
    }
    Ok(scope.get(h_n))
}

/// Check ES2024 `IsCompatiblePropertyDescriptor(extensible, Desc, Current)` on normalized descriptor objects.
pub fn is_compatible_desc(vm: &mut Vm, extensible: bool, desc: Value, current: Value) -> bool {
    if !current.is_object() {
        return extensible;
    }
    let a_cfg = vm.roots.atoms.intern("configurable");
    let a_en = vm.roots.atoms.intern("enumerable");
    let a_val = vm.roots.atoms.intern("value");
    let a_writ = vm.roots.atoms.intern("writable");
    let a_get = vm.roots.atoms.intern("get");
    let a_set = vm.roots.atoms.intern("set");

    let cur_cfg = get_prop_by_atom(vm, current, a_cfg) == Value::TRUE;
    let cur_en = get_prop_by_atom(vm, current, a_en) == Value::TRUE;
    let cur_is_acc = has_prop_by_atom(vm, current, a_get) || has_prop_by_atom(vm, current, a_set);

    let d_has_cfg = has_prop_by_atom(vm, desc, a_cfg);
    let d_has_en = has_prop_by_atom(vm, desc, a_en);
    let d_has_val = has_prop_by_atom(vm, desc, a_val);
    let d_has_writ = has_prop_by_atom(vm, desc, a_writ);
    let d_has_get = has_prop_by_atom(vm, desc, a_get);
    let d_has_set = has_prop_by_atom(vm, desc, a_set);
    let d_is_acc = d_has_get || d_has_set;
    let d_is_data = d_has_val || d_has_writ;
    if !d_has_cfg && !d_has_en && !d_is_acc && !d_is_data {
        return true;
    }
    if !cur_cfg {
        if d_has_cfg && get_prop_by_atom(vm, desc, a_cfg) == Value::TRUE {
            return false;
        }
        if d_has_en && (get_prop_by_atom(vm, desc, a_en) == Value::TRUE) != cur_en {
            return false;
        }
        if !d_is_acc && !d_is_data {
            return true;
        }
        if cur_is_acc != d_is_acc {
            return false;
        }
        if cur_is_acc {
            if d_has_get {
                let dg = get_prop_by_atom(vm, desc, a_get);
                let cg = get_prop_by_atom(vm, current, a_get);
                if !same_value(vm, dg, cg) {
                    return false;
                }
            }
            if d_has_set {
                let ds = get_prop_by_atom(vm, desc, a_set);
                let cs = get_prop_by_atom(vm, current, a_set);
                if !same_value(vm, ds, cs) {
                    return false;
                }
            }
        } else {
            let cur_writ = get_prop_by_atom(vm, current, a_writ) == Value::TRUE;
            if !cur_writ {
                if d_has_writ && get_prop_by_atom(vm, desc, a_writ) == Value::TRUE {
                    return false;
                }
                if d_has_val {
                    let dv = get_prop_by_atom(vm, desc, a_val);
                    let cv = get_prop_by_atom(vm, current, a_val);
                    if !same_value(vm, dv, cv) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

pub fn complete_desc(vm: &mut Vm, norm: Value) -> Result<Value, Value> {
    let mut scope = vm.root_scope();
    let h_n = scope.root(norm);
    let a_cfg = scope.vm().roots.atoms.intern("configurable");
    let a_en = scope.vm().roots.atoms.intern("enumerable");
    let a_val = scope.vm().roots.atoms.intern("value");
    let a_writ = scope.vm().roots.atoms.intern("writable");
    let a_get = scope.vm().roots.atoms.intern("get");
    let a_set = scope.vm().roots.atoms.intern("set");
    let nv = scope.get(h_n);
    let is_acc =
        has_prop_by_atom(scope.vm_ref(), nv, a_get) || has_prop_by_atom(scope.vm_ref(), nv, a_set);
    if is_acc {
        if !has_prop_by_atom(scope.vm_ref(), scope.get(h_n), a_get) {
            let p = scope.get_ptr(h_n);
            let _ = put_own_prop_unchecked(scope.vm(), p, a_get, Value::UNDEFINED);
        }
        if !has_prop_by_atom(scope.vm_ref(), scope.get(h_n), a_set) {
            let p = scope.get_ptr(h_n);
            let _ = put_own_prop_unchecked(scope.vm(), p, a_set, Value::UNDEFINED);
        }
    } else {
        if !has_prop_by_atom(scope.vm_ref(), scope.get(h_n), a_val) {
            let p = scope.get_ptr(h_n);
            let _ = put_own_prop_unchecked(scope.vm(), p, a_val, Value::UNDEFINED);
        }
        if !has_prop_by_atom(scope.vm_ref(), scope.get(h_n), a_writ) {
            let p = scope.get_ptr(h_n);
            let _ = put_own_prop_unchecked(scope.vm(), p, a_writ, Value::FALSE);
        }
    }
    if !has_prop_by_atom(scope.vm_ref(), scope.get(h_n), a_en) {
        let p = scope.get_ptr(h_n);
        let _ = put_own_prop_unchecked(scope.vm(), p, a_en, Value::FALSE);
    }
    if !has_prop_by_atom(scope.vm_ref(), scope.get(h_n), a_cfg) {
        let p = scope.get_ptr(h_n);
        let _ = put_own_prop_unchecked(scope.vm(), p, a_cfg, Value::FALSE);
    }
    Ok(scope.get(h_n))
}

pub fn ordinary_set_with_receiver(
    vm: &mut Vm,
    target: Value,
    atom: u32,
    val: Value,
    receiver: Value,
) -> Result<bool, Value> {
    if is_proxy(vm, target) {
        return proxy_set(vm, target.as_ptr().unwrap(), atom, val, receiver);
    }
    if target == receiver {
        return Ok(put_prop_with_ic(vm, target, atom, val, None).is_ok());
    }
    let mut scope = vm.root_scope();
    let h_t = scope.root(target);
    let h_v = scope.root(val);
    let h_r = scope.root(receiver);
    let key_v = key_val_from_atom(scope.vm(), atom)?;
    let h_k = scope.root(key_v);
    let tv = scope.get(h_t);
    if tv.is_object() {
        let tptr = tv.as_ptr().unwrap();
        let thdr = unsafe { *(scope.vm_ref().heap.ptr_to_raw(tptr) as *const CellHeader) };
        if thdr.kind() == Some(CellKind::TypedArray) {
            let ks = scope.vm_ref().roots.atoms.get_str(atom).to_owned();
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(&ks) {
                let rv = scope.get(h_r);
                if tv == rv {
                    let kind = crate::typed_array::typed_array_kind_from_u16(thdr.aux())
                        .unwrap_or(ibex_heap::TypedArrayKind::Uint8);
                    let vv = scope.get(h_v);
                    let cv = if crate::typed_array::is_bigint_typed_array(kind) {
                        crate::coerce::to_bigint(scope.vm(), vv)?
                    } else {
                        Value::from_f64(crate::coerce::to_number(scope.vm(), vv)?)
                    };
                    let tp = scope.get_ptr(h_t);
                    if let Some(idx) =
                        crate::typed_array::valid_ta_integer_index(scope.vm_ref(), tp, n)
                    {
                        crate::typed_array::typed_array_set_val(scope.vm(), tp, idx, cv)?;
                    }
                    return Ok(true);
                }
                if crate::typed_array::valid_ta_integer_index(scope.vm_ref(), tptr, n).is_none() {
                    return Ok(true);
                }
            }
        }
    }
    let own_desc = builtin_reflect(scope.vm(), 9, &[tv, key_v])?;
    let a_get = scope.vm().roots.atoms.intern("get");
    let a_set = scope.vm().roots.atoms.intern("set");
    let a_writ = scope.vm().roots.atoms.intern("writable");
    let a_val = scope.vm().roots.atoms.intern("value");
    let a_en = scope.vm().roots.atoms.intern("enumerable");
    let a_cfg = scope.vm().roots.atoms.intern("configurable");
    if own_desc.is_undefined() {
        let tv = scope.get(h_t);
        let parent = builtin_reflect(scope.vm(), 5, &[tv])?;
        if parent.is_object() {
            let (vv, rv) = (scope.get(h_v), scope.get(h_r));
            return ordinary_set_with_receiver(scope.vm(), parent, atom, vv, rv);
        }
    } else if own_desc.is_object() {
        let is_acc = has_prop_by_atom(scope.vm_ref(), own_desc, a_get)
            || has_prop_by_atom(scope.vm_ref(), own_desc, a_set);
        if is_acc {
            let setter = get_prop_by_atom(scope.vm(), own_desc, a_set);
            if setter.is_undefined() {
                return Ok(false);
            }
            let (rv, vv) = (scope.get(h_r), scope.get(h_v));
            let _ = scope.vm().call_value(setter, rv, &[vv])?;
            return Ok(true);
        }
        if get_prop_by_atom(scope.vm(), own_desc, a_writ) != Value::TRUE {
            return Ok(false);
        }
    }
    let rv = scope.get(h_r);
    if !rv.is_object() {
        return Ok(false);
    }
    let kv = scope.get(h_k);
    let ex_desc = builtin_reflect(scope.vm(), 9, &[rv, kv])?;
    if ex_desc.is_object() {
        let is_acc = has_prop_by_atom(scope.vm_ref(), ex_desc, a_get)
            || has_prop_by_atom(scope.vm_ref(), ex_desc, a_set);
        if is_acc || get_prop_by_atom(scope.vm(), ex_desc, a_writ) != Value::TRUE {
            return Ok(false);
        }
        let op = scope.vm_ref().roots.intrinsics.object_proto;
        let vd = alloc_object_with_proto(scope.vm(), op, 2)
            .map_err(|_| scope.vm().make_range_error("oom"))?;
        let h_vd = scope.root(Value::from_object(vd));
        let vv = scope.get(h_v);
        let _ = put_own_prop_unchecked(scope.vm(), vd, a_val, vv);
        let (rv, kv, vdv) = (scope.get(h_r), scope.get(h_k), scope.get(h_vd));
        return Ok(builtin_reflect(scope.vm(), 8, &[rv, kv, vdv])? == Value::TRUE);
    }
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let nd = alloc_object_with_proto(scope.vm(), op, 4)
        .map_err(|_| scope.vm().make_range_error("oom"))?;
    let h_nd = scope.root(Value::from_object(nd));
    let vv = scope.get(h_v);
    let _ = put_own_prop_unchecked(scope.vm(), nd, a_val, vv);
    let p = scope.get_ptr(h_nd);
    let _ = put_own_prop_unchecked(scope.vm(), p, a_writ, Value::TRUE);
    let p = scope.get_ptr(h_nd);
    let _ = put_own_prop_unchecked(scope.vm(), p, a_en, Value::TRUE);
    let p = scope.get_ptr(h_nd);
    let _ = put_own_prop_unchecked(scope.vm(), p, a_cfg, Value::TRUE);
    let (rv, kv, ndv) = (scope.get(h_r), scope.get(h_k), scope.get(h_nd));
    Ok(builtin_reflect(scope.vm(), 8, &[rv, kv, ndv])? == Value::TRUE)
}

/// Shared `Object.prototype.isPrototypeOf` (`bound_cap == 0`) and
/// `Function.prototype[Symbol.hasInstance]` (`bound_cap == 1`).
pub fn builtin_is_prototype_or_has_instance(
    vm: &mut Vm,
    this_val: Value,
    arg0: Value,
    bound_cap: u32,
) -> Result<Value, Value> {
    if bound_cap == 1 {
        if !is_callable(vm, this_val) || !arg0.is_object() {
            return Ok(Value::FALSE);
        }
        let mut cur_c = this_val;
        for _ in 0..64 {
            if let Some(p) = cur_c.as_ptr()
                && cur_c.is_object()
            {
                let hdr = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
                if hdr.kind() == Some(CellKind::NativeFn)
                    && hdr.extra == crate::builtins::BuiltinId::BoundCallback as u32
                {
                    let cap = unsafe {
                        (*(vm.heap.ptr_to_raw(p) as *const ibex_heap::NativeFnCell)).bound_cap
                    };
                    if let Some(crate::vm::BoundCallback::BoundFn { target, .. }) =
                        vm.roots.bound_callbacks.get(cap as usize)
                    {
                        cur_c = *target;
                        continue;
                    }
                }
            }
            break;
        }
        let mut scope = vm.root_scope();
        let h_v = scope.root(arg0);
        let wk_p = scope.vm_ref().wk.prototype;
        let proto = crate::object::get_prop_result(scope.vm(), cur_c, wk_p, None)?;
        if !proto.is_object() {
            return Err(scope
                .vm()
                .make_type_error("Function has non-object prototype in instanceof check"));
        }
        let h_p = scope.root(proto);
        let mut cur = scope.get(h_v);
        for _ in 0..256 {
            let next = if is_proxy(scope.vm_ref(), cur) {
                crate::proxy::proxy_get_prototype_of(scope.vm(), cur.as_ptr().unwrap())?
            } else {
                let p = crate::object::prototype_of(scope.vm_ref(), cur);
                if p.is_null() {
                    Value::NULL
                } else {
                    Value::from_object(p)
                }
            };
            if !next.is_object() {
                return Ok(Value::FALSE);
            }
            if next == scope.get(h_p) {
                return Ok(Value::TRUE);
            }
            cur = next;
        }
        return Ok(Value::FALSE);
    }
    if !arg0.is_object() {
        return Ok(Value::FALSE);
    }
    if this_val.is_null() || this_val.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    if !this_val.is_object() {
        return Ok(Value::FALSE);
    }
    let mut scope = vm.root_scope();
    let h_t = scope.root(this_val);
    let mut cur = arg0;
    for _ in 0..256 {
        let next = if is_proxy(scope.vm_ref(), cur) {
            crate::proxy::proxy_get_prototype_of(scope.vm(), cur.as_ptr().unwrap())?
        } else {
            let p = crate::object::prototype_of(scope.vm_ref(), cur);
            if p.is_null() {
                Value::NULL
            } else {
                Value::from_object(p)
            }
        };
        if !next.is_object() {
            return Ok(Value::FALSE);
        }
        if next == scope.get(h_t) {
            return Ok(Value::TRUE);
        }
        cur = next;
    }
    Ok(Value::FALSE)
}

/// Walk prototype chain from `start_proto` during `[[Set]]`, invoking inherited accessors,
/// `Object.prototype.__proto__`, or Proxy prototype `[[Set]]`. Returns `Some(res)` if handled.
pub fn walk_proto_set(
    vm: &mut Vm,
    start_proto: HeapPtr32,
    receiver: Value,
    atom: u32,
    val: Value,
) -> Option<Result<(), Value>> {
    use crate::object::{read_own_slot, set_prototype_of};
    use crate::shape::PROP_ACCESSOR;
    use ibex_heap::{ArrayCell, ClosureCell, NativeFnCell, ObjectCell};
    let mut cur = start_proto;
    while !cur.is_null() {
        let craw = vm.heap.ptr_to_raw(cur);
        let chdr = unsafe { *(craw as *const CellHeader) };
        match chdr.kind() {
            Some(CellKind::Object) => {
                if crate::func_meta::boxed_string_atom(vm, Value::from_object(cur), atom).is_some()
                {
                    return Some(Err(
                        vm.make_type_error("cannot assign to read-only property")
                    ));
                }
                if let Some(desc) = vm.shapes.lookup(chdr.extra, atom) {
                    if (desc.attrs & PROP_ACCESSOR) != 0 {
                        let slot_val = read_own_slot(vm, cur, desc.slot);
                        return Some(crate::descriptor::invoke_setter(
                            vm, receiver, slot_val, val,
                        ));
                    }
                    break;
                }
                if atom == vm.wk.proto_key && cur == vm.roots.intrinsics.object_proto {
                    let Some(ptr) = receiver.as_ptr() else {
                        return Some(Ok(()));
                    };
                    return Some(if val.is_null() {
                        set_prototype_of(vm, ptr, HeapPtr32::NULL)
                    } else if val.is_object() {
                        set_prototype_of(vm, ptr, val.as_ptr().unwrap())
                    } else {
                        Ok(())
                    });
                }
                cur = unsafe { (*(craw as *const ObjectCell)).proto };
            }
            Some(CellKind::Closure | CellKind::NativeFn | CellKind::Array) => {
                let (props, next) = match chdr.kind() {
                    Some(CellKind::Closure) => unsafe {
                        let c = &*(craw as *const ClosureCell);
                        (c.props, c.proto)
                    },
                    Some(CellKind::NativeFn) => unsafe {
                        let c = &*(craw as *const NativeFnCell);
                        (c.props, c.proto)
                    },
                    _ => unsafe {
                        let c = &*(craw as *const ArrayCell);
                        (c.props, c.proto)
                    },
                };
                if !props.is_null() {
                    let ps = unsafe {
                        (*(vm.heap.ptr_to_raw(props) as *const ObjectCell))
                            .header
                            .extra
                    };
                    if let Some(desc) = vm.shapes.lookup(ps, atom) {
                        if (desc.attrs & PROP_ACCESSOR) != 0 {
                            let slot_val = read_own_slot(vm, props, desc.slot);
                            return Some(crate::descriptor::invoke_setter(
                                vm, receiver, slot_val, val,
                            ));
                        }
                        break;
                    }
                }
                cur = next;
            }
            Some(CellKind::Proxy) => {
                return Some(match proxy_set(vm, cur, atom, val, receiver) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(vm.make_type_error("'set' on proxy: trap returned falsish")),
                    Err(e) => Err(e),
                });
            }
            _ => break,
        }
    }
    None
}

/// ES2024 `Object.fromEntries(iterable)` with step-by-step iteration and `IteratorClose`.
pub fn builtin_object_from_entries(vm: &mut Vm, iterable: Value) -> Result<Value, Value> {
    use crate::collections::{SYM_ITERATOR, prop_key_to_atom, symbol_to_prop_key};
    use crate::object::get_prop_result;
    use crate::shape::PROP_DEFAULT;
    if iterable.is_null() || iterable.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    let mut scope = vm.root_scope();
    let h_in = scope.root(iterable);
    let a_iter = scope
        .vm()
        .roots
        .atoms
        .intern(&symbol_to_prop_key(SYM_ITERATOR));
    let inv = scope.get(h_in);
    let iter_fn = get_prop_result(scope.vm(), inv, a_iter, None)?;
    if !is_callable(scope.vm_ref(), iter_fn) {
        return Err(scope
            .vm()
            .make_type_error("Object.fromEntries argument is not iterable"));
    }
    let inv = scope.get(h_in);
    let iter = scope.vm().call_value(iter_fn, inv, &[])?;
    if !iter.is_object() {
        return Err(scope.vm().make_type_error("Iterator must be an object"));
    }
    let h_iter = scope.root(iter);
    let a_next = scope.vm().roots.atoms.intern("next");
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");
    let a_0 = scope.vm().roots.atoms.intern("0");
    let a_1 = scope.vm().roots.atoms.intern("1");
    let it_v = scope.get(h_iter);
    let next_fn = get_prop_result(scope.vm(), it_v, a_next, None)?;
    if !is_callable(scope.vm_ref(), next_fn) {
        return Err(scope.vm().make_type_error("Iterator next is not callable"));
    }
    let h_next = scope.root(next_fn);
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(scope.vm(), op, 8)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_obj = scope.root(Value::from_object(obj));
    loop {
        let (nf, it) = (scope.get(h_next), scope.get(h_iter));
        let step = scope.vm().call_value(nf, it, &[])?;
        if !step.is_object() {
            return Err(scope
                .vm()
                .make_type_error("Iterator result is not an object"));
        }
        let h_step = scope.root(step);
        let done_v = get_prop_result(scope.vm(), step, a_done, None)?;
        if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), done_v) } {
            break;
        }
        let step_v = scope.get(h_step);
        let entry = get_prop_result(scope.vm(), step_v, a_val, None)?;
        if !entry.is_object() {
            let it = scope.get(h_iter);
            crate::iter_ops::iterator_close_on_error(scope.vm(), it);
            return Err(scope
                .vm()
                .make_type_error("Iterator value is not an entry object"));
        }
        let h_ent = scope.root(entry);
        let k = match get_prop_result(scope.vm(), entry, a_0, None) {
            Ok(v) => v,
            Err(e) => {
                let it = scope.get(h_iter);
                crate::iter_ops::iterator_close_on_error(scope.vm(), it);
                return Err(e);
            }
        };
        let h_k = scope.root(k);
        let ev = scope.get(h_ent);
        let v = match get_prop_result(scope.vm(), ev, a_1, None) {
            Ok(v) => v,
            Err(e) => {
                let it = scope.get(h_iter);
                crate::iter_ops::iterator_close_on_error(scope.vm(), it);
                return Err(e);
            }
        };
        let h_v = scope.root(v);
        let kv = scope.get(h_k);
        let k_prim = if kv.is_object() {
            match crate::coerce::to_primitive(scope.vm(), kv, crate::coerce::PrimHint::String) {
                Ok(p) => p,
                Err(e) => {
                    let it = scope.get(h_iter);
                    crate::iter_ops::iterator_close_on_error(scope.vm(), it);
                    return Err(e);
                }
            }
        } else {
            kv
        };
        let atom = prop_key_to_atom(scope.vm(), k_prim);
        let op = scope.get_ptr(h_obj);
        let vv = scope.get(h_v);
        if crate::func_meta::put_own_prop_with_attrs(scope.vm(), op, atom, vv, PROP_DEFAULT)
            .is_err()
        {
            let it = scope.get(h_iter);
            crate::iter_ops::iterator_close_on_error(scope.vm(), it);
            return Err(scope.vm().make_range_error("Out of memory"));
        }
    }
    Ok(scope.get(h_obj))
}

/// ES2024 `Array.from` iterable path with step-by-step iteration and `IteratorClose`.
pub fn array_from_iterable(
    vm: &mut Vm,
    items: Value,
    iter_fn: Value,
    is_custom_ctor: bool,
    ctor: Value,
    map_fn: Option<Value>,
    this_arg: Value,
) -> Result<Value, Value> {
    use crate::object::{alloc_array, array_push, get_prop_result};
    use ibex_heap::ElementsKind;
    if !is_callable(vm, iter_fn) {
        return Err(vm.make_type_error("Symbol.iterator is not callable"));
    }
    let has_map = map_fn.is_some();
    let mut scope = vm.root_scope();
    let h_items = scope.root(items);
    let h_ifn = scope.root(iter_fn);
    let h_ctor = scope.root(ctor);
    let h_map = scope.root(map_fn.unwrap_or(Value::UNDEFINED));
    let h_this = scope.root(this_arg);
    let out_obj = if is_custom_ctor {
        let c = scope.get(h_ctor);
        crate::func_meta::construct_value(scope.vm(), c, c, &[])?
    } else {
        let arr = alloc_array(scope.vm(), 4, ElementsKind::PackedValues)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        Value::from_object(arr)
    };
    let h_out = scope.root(out_obj);
    let (ifn, itms) = (scope.get(h_ifn), scope.get(h_items));
    let iter = scope.vm().call_value(ifn, itms, &[])?;
    if !iter.is_object() {
        return Err(scope.vm().make_type_error("Iterator must be an object"));
    }
    let h_iter = scope.root(iter);
    let a_next = scope.vm().roots.atoms.intern("next");
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");
    let it_v = scope.get(h_iter);
    let next_fn = get_prop_result(scope.vm(), it_v, a_next, None)?;
    if !is_callable(scope.vm_ref(), next_fn) {
        return Err(scope.vm().make_type_error("Iterator next is not callable"));
    }
    let h_next = scope.root(next_fn);
    let mut k: u64 = 0;
    loop {
        let (nf, it) = (scope.get(h_next), scope.get(h_iter));
        let step = scope.vm().call_value(nf, it, &[])?;
        if !step.is_object() {
            return Err(scope
                .vm()
                .make_type_error("Iterator result is not an object"));
        }
        let h_step = scope.root(step);
        let done_v = get_prop_result(scope.vm(), step, a_done, None)?;
        if unsafe { value_to_bool(scope.vm_ref().heap.cage_base(), done_v) } {
            break;
        }
        let step_v = scope.get(h_step);
        let mut val = get_prop_result(scope.vm(), step_v, a_val, None)?;
        if has_map {
            let (mf, ta) = (scope.get(h_map), scope.get(h_this));
            val = match scope
                .vm()
                .call_value(mf, ta, &[val, Value::from_f64(k as f64)])
            {
                Ok(m) => m,
                Err(e) => {
                    let it = scope.get(h_iter);
                    crate::iter_ops::iterator_close_on_error(scope.vm(), it);
                    return Err(e);
                }
            };
        }
        let res = if is_custom_ctor {
            let ov = scope.get(h_out);
            crate::array_generic::create_data_property_or_throw(scope.vm(), ov, k, val)
        } else {
            let op = scope.get_ptr(h_out);
            array_push(scope.vm(), op, val)
                .map(|_| ())
                .map_err(|_| scope.vm().make_range_error("Out of memory"))
        };
        if let Err(e) = res {
            let it = scope.get(h_iter);
            crate::iter_ops::iterator_close_on_error(scope.vm(), it);
            return Err(e);
        }
        k += 1;
    }
    if is_custom_ctor {
        let ov = scope.get(h_out);
        let wk_len = scope.vm_ref().wk.length;
        put_prop_with_ic(scope.vm(), ov, wk_len, Value::from_f64(k as f64), None)?;
    }
    Ok(scope.get(h_out))
}

/// ES2024 `Function.prototype.bind(thisArg, ...args)`.
pub fn builtin_function_bind(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Value, Value> {
    use crate::builtin_ids::BuiltinId;
    use crate::object::{alloc_native_fn, get_prop_result, prototype_of};
    use crate::shape::PROP_CONFIGURABLE;
    use crate::vm::BoundCallback;
    use ibex_heap::{FLAG_FN_META_MAT, NativeFnCell};
    if !is_callable(vm, this) {
        return Err(vm.make_type_error("Bind must be called on a function"));
    }
    let this_arg = args.first().copied().unwrap_or(Value::UNDEFINED);
    let preset_len = args.len().saturating_sub(1);
    let mut scope = vm.root_scope();
    let h_tgt = scope.root(this);
    let h_ta = scope.root(this_arg);
    let h_pre = scope.root_slice(if args.len() > 1 { &args[1..] } else { &[] });

    // ES2024 BoundFunctionCreate: proto = target.[[GetPrototypeOf]]().
    let tv = scope.get(h_tgt);
    let bound_proto = if is_proxy(scope.vm_ref(), tv) {
        let p = crate::proxy::proxy_get_prototype_of(scope.vm(), tv.as_ptr().unwrap())?;
        if p.is_object() {
            p.as_ptr().unwrap()
        } else {
            HeapPtr32::NULL
        }
    } else {
        prototype_of(scope.vm_ref(), tv)
    };
    let h_bp = scope.root(if bound_proto.is_null() {
        Value::NULL
    } else {
        Value::from_object(bound_proto)
    });

    // Step 4-6: L = targetHasLength ? max(0, ToIntegerOrInfinity(target.length) - preset_len) : 0.
    let wk_len = scope.vm_ref().wk.length;
    let len_key = key_val_from_atom(scope.vm(), wk_len)?;
    let tv = scope.get(h_tgt);
    let has_len = if is_proxy(scope.vm_ref(), tv) {
        let d = proxy_get_own_property_descriptor(scope.vm(), tv.as_ptr().unwrap(), len_key)?;
        !d.is_undefined()
    } else {
        crate::func_meta::has_own_property(scope.vm(), tv, len_key)
    };
    let bound_len: f64 = if has_len {
        let tv = scope.get(h_tgt);
        let lv = get_prop_result(scope.vm(), tv, wk_len, None)?;
        if lv.is_number() {
            let n = lv.as_f64().unwrap_or(0.0);
            if n == f64::INFINITY {
                f64::INFINITY
            } else if n == f64::NEG_INFINITY || n.is_nan() {
                0.0
            } else {
                (n.trunc() - preset_len as f64).max(0.0)
            }
        } else {
            0.0
        }
    } else {
        0.0
    };

    // Step 8-10: targetName = Get(Target, "name") -> "bound " + (is_string ? targetName : "").
    let tv = scope.get(h_tgt);
    let wk_name = scope.vm_ref().wk.name;
    let tn = get_prop_result(scope.vm(), tv, wk_name, None)?;
    let bound_name = if tn.is_string() {
        let s = unsafe {
            crate::string::heap_string_to_rust(
                scope.vm_ref().heap.cage_base(),
                tn.as_ptr().unwrap(),
            )
        };
        format!("bound {s}")
    } else {
        "bound ".to_string()
    };

    let f = alloc_native_fn(
        scope.vm(),
        BuiltinId::BoundCallback as u32,
        &bound_name,
        u32::MAX,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_f = scope.root(Value::from_object(f));
    let live_preset: Vec<Value> = (0..preset_len).map(|i| scope.slice_get(h_pre, i)).collect();
    let (tv, ta, fp) = (scope.get(h_tgt), scope.get(h_ta), scope.get_ptr(h_f));
    scope.vm().attach_bound_callback(
        fp,
        BoundCallback::BoundFn {
            target: tv,
            this_arg: ta,
            preset_args: live_preset,
        },
    );
    let bp = scope.get(h_bp);
    unsafe {
        let cell = scope.vm_ref().heap.ptr_to_raw(fp) as *mut NativeFnCell;
        (*cell).proto = if bp.is_object() {
            bp.as_ptr().unwrap()
        } else {
            HeapPtr32::NULL
        };
    }
    let bn_s = scope
        .vm()
        .alloc_str(&bound_name)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let h_bn = scope.root(Value::from_string(bn_s));
    let fp = scope.get_ptr(h_f);
    crate::func_meta::put_own_prop_with_attrs(
        scope.vm(),
        fp,
        wk_len,
        Value::from_f64(bound_len),
        PROP_CONFIGURABLE,
    )
    .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let (fp, bnv) = (scope.get_ptr(h_f), scope.get(h_bn));
    crate::func_meta::put_own_prop_with_attrs(scope.vm(), fp, wk_name, bnv, PROP_CONFIGURABLE)
        .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    let fp = scope.get_ptr(h_f);
    unsafe {
        (*(scope.vm_ref().heap.ptr_to_raw(fp) as *mut CellHeader)).meta |= FLAG_FN_META_MAT;
    }
    Ok(scope.get(h_f))
}

/// ES2024 `Array.of(...items)` supporting custom `this` constructors and `CreateDataPropertyOrThrow`.
pub fn builtin_array_of(vm: &mut Vm, this_val: Value, args: &[Value]) -> Result<Value, Value> {
    use crate::object::{alloc_array, array_push};
    use ibex_heap::ElementsKind;
    let is_custom = this_val != Value::from_object(vm.roots.intrinsics.array_ctor)
        && crate::func_meta::is_constructor_value(vm, this_val);
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
    let h_args = scope.root_slice(args);
    let len = args.len();
    let out = if is_custom {
        let c = scope.get(h_this);
        crate::func_meta::construct_value(scope.vm(), c, c, &[Value::from_f64(len as f64)])?
    } else {
        let arr = alloc_array(scope.vm(), len, ElementsKind::PackedValues)
            .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        Value::from_object(arr)
    };
    let h_out = scope.root(out);
    for i in 0..len {
        let v = scope.slice_get(h_args, i);
        if is_custom {
            let ov = scope.get(h_out);
            crate::array_generic::create_data_property_or_throw(scope.vm(), ov, i as u64, v)?;
        } else {
            let op = scope.get_ptr(h_out);
            array_push(scope.vm(), op, v)
                .map_err(|_| scope.vm().make_range_error("Out of memory"))?;
        }
    }
    if is_custom {
        let ov = scope.get(h_out);
        let wk_len = scope.vm_ref().wk.length;
        put_prop_with_ic(scope.vm(), ov, wk_len, Value::from_f64(len as f64), None)?;
    }
    Ok(scope.get(h_out))
}

/// ES2024 `get Symbol.prototype.description`.
pub fn builtin_symbol_description(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    let prim = if this_val.is_symbol() {
        this_val
    } else if let Some(u) = crate::func_meta::unbox_primitive(vm, this_val)
        && u.is_symbol()
    {
        u
    } else {
        return Err(vm.make_type_error("Symbol.prototype.description requires a Symbol"));
    };
    let sid = prim.as_symbol().unwrap();
    let desc_opt = vm.symbols.description(sid).map(str::to_owned);
    match desc_opt {
        Some(desc) => {
            let sp = vm
                .alloc_str(&desc)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(sp))
        }
        None => Ok(Value::UNDEFINED),
    }
}

/// ES2024 `Array.prototype.toReversed()`.
pub fn builtin_array_to_reversed(vm: &mut Vm, this_val: Value) -> Result<Value, Value> {
    use crate::array_generic::{elem_get, require_coercible, to_length};
    use crate::object::{alloc_array, array_push};
    use ibex_heap::ElementsKind;
    let this_val = require_coercible(vm, this_val, "toReversed")?;
    let mut scope = vm.root_scope();
    let h_this = scope.root(this_val);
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
    for step in 0..len {
        if (step & 1023) == 0 && scope.vm().timed_out() {
            return Err(scope.vm().make_range_error("execution timed out"));
        }
        let from = len - 1 - step;
        let tv = scope.get(h_this);
        let v = elem_get(scope.vm(), tv, from)?;
        let o = scope.get_ptr(h_out);
        array_push(scope.vm(), o, v).map_err(|_| scope.vm().make_range_error("Out of memory"))?;
    }
    Ok(scope.get(h_out))
}

/// `Object.prototype.propertyIsEnumerable(V)` per ES2024 20.1.3.4.
pub fn property_is_enumerable(vm: &mut Vm, target: Value, key: Value) -> Result<bool, Value> {
    use crate::func_meta::aux_props_of;
    use crate::shape::PROP_ENUMERABLE;
    use ibex_heap::ObjectCell;
    let (target, key) = if key.is_object() {
        let mut scope = vm.root_scope();
        let h_t = scope.root(target);
        let prim = crate::coerce::to_primitive(scope.vm(), key, crate::coerce::PrimHint::String)?;
        (scope.get(h_t), prim)
    } else {
        (target, key)
    };
    if target.is_null() || target.is_undefined() {
        return Err(vm.make_type_error("Cannot convert undefined or null to object"));
    }
    if target.is_string() {
        if let Some(idx) = crate::object::value_to_array_index(vm, key) {
            let s = unsafe {
                crate::string::heap_string_to_rust(vm.heap.cage_base(), target.as_ptr().unwrap())
            };
            return Ok(idx < s.encode_utf16().count());
        }
        return Ok(false);
    }
    if !target.is_object() {
        return Ok(false);
    }
    let ptr = target.as_ptr().unwrap();
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    let props_ptr = match hdr.kind() {
        Some(CellKind::Object) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            if crate::func_meta::boxed_string_atom(vm, target, atom).is_some() {
                return Ok(true);
            }
            ptr
        }
        Some(CellKind::Array) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            if atom == vm.wk.length {
                return Ok(false);
            }
            let p = aux_props_of(vm, ptr);
            if !p.is_null() {
                let ps = unsafe { (*(vm.heap.ptr_to_raw(p) as *const ObjectCell)).header.extra };
                if let Some(desc) = vm.shapes.lookup(ps, atom) {
                    return Ok((desc.attrs & PROP_ENUMERABLE) != 0);
                }
            }
            if let Some(idx) = crate::object::value_to_array_index(vm, key) {
                return Ok(crate::object::array_has(vm, ptr, idx));
            }
            return Ok(false);
        }
        Some(CellKind::TypedArray) => {
            let atom = crate::collections::prop_key_to_atom(vm, key);
            let s = vm.roots.atoms.get_str(atom);
            if let Some(n) = crate::typed_array::canonical_numeric_index_string(s) {
                return Ok(crate::typed_array::valid_ta_integer_index(vm, ptr, n).is_some());
            }
            let p = aux_props_of(vm, ptr);
            if p.is_null() {
                return Ok(false);
            }
            p
        }
        Some(
            CellKind::Closure
            | CellKind::NativeFn
            | CellKind::RegExp
            | CellKind::Map
            | CellKind::Set
            | CellKind::WeakMap
            | CellKind::WeakSet
            | CellKind::WeakRef
            | CellKind::Promise
            | CellKind::ArrayBuffer,
        ) => {
            let p = aux_props_of(vm, ptr);
            if p.is_null() {
                return Ok(false);
            }
            p
        }
        Some(CellKind::Proxy) => return crate::proxy::proxy_property_is_enumerable(vm, ptr, key),
        _ => return Ok(false),
    };
    let atom = crate::collections::prop_key_to_atom(vm, key);
    let shape_id = unsafe {
        (*(vm.heap.ptr_to_raw(props_ptr) as *const ObjectCell))
            .header
            .extra
    };
    Ok(vm
        .shapes
        .lookup(shape_id, atom)
        .is_some_and(|desc| (desc.attrs & PROP_ENUMERABLE) != 0))
}
