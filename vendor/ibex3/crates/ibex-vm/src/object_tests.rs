//! Regression unit tests for property access, descriptors, prototypes, arrays, typed arrays and
//! slow-call status, exercised under both default execution and `IBEX_GC_STRESS=1`.

use crate::array::{
    array_delete, array_get, array_has, array_len, array_push, array_set, array_set_length,
};
use crate::builtins::{BuiltinId, call_builtin};
use crate::descriptor::{
    builtin_define_property, builtin_get_own_property_descriptor, has_own_property,
    is_object_frozen, is_object_sealed, seal_object,
};
use crate::object::{
    alloc_array, alloc_array_buffer, alloc_object_with_proto, alloc_typed_array,
    delete_prop_by_atom, get_prop_by_atom, get_prop_result, has_prop_by_atom, prototype_of,
    put_own_prop_unchecked, put_prop_with_ic, set_prototype_of, typed_array_get, typed_array_set,
};
use crate::typed_array::{
    alloc_ta_from_arg, builtin_typed_array_set, builtin_typed_array_subarray,
};
use crate::vm::{Vm, VmConfig};
use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode};
use ibex_heap::{ElementsKind, TypedArrayKind};
use ibex_value::{HeapPtr32, Value};

fn make_desc(vm: &mut Vm, pairs: &[(&str, Value)]) -> Value {
    let op = vm.roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(vm, op, 6).unwrap();
    let r = vm.push_root(Value::from_object(obj));
    for &(k, v) in pairs {
        let vr = vm.push_root(v);
        let atom = vm.roots.atoms.intern(k);
        let live_obj = vm.root_at(r).as_ptr().unwrap();
        let live_v = vm.root_at(vr);
        put_own_prop_unchecked(vm, live_obj, atom, live_v).unwrap();
        vm.pop_roots(vr);
    }
    let out = vm.root_at(r);
    vm.pop_roots(r);
    out
}

#[test]
fn issue_01_property_accessor_dispatch_own_inherited_and_pic_safe() {
    let mut mb = ModuleBuilder::new();
    let s_get = mb.intern_string("get_x");
    let s_set = mb.intern_string("set_x");
    let s_read = mb.intern_string("read_x");
    let s_write = mb.intern_string("write_x");
    let s_x = mb.intern_string("x");
    let s_val = mb.intern_string("_v");
    let s_main = mb.intern_string("main");

    let mut eg = Emitter::new();
    eg.emit_u8_u8(Opcode::GetUpval, 0, 0);
    eg.emit_u8_u8(Opcode::LoadCell, 1, 0);
    eg.emit_u8_i8(Opcode::LoadI8, 2, 1);
    eg.emit_u8_u8_u8(Opcode::AddN, 1, 1, 2);
    eg.emit_u8_u8(Opcode::StoreCell, 0, 1);
    eg.emit_u8(Opcode::LoadThis, 3);
    eg.emit_u8_u8_u16_u8(Opcode::GetById, 4, 3, s_val as u16, 0);
    eg.emit_u8_u8_u8(Opcode::AddN, 4, 4, 1);
    eg.emit_u8(Opcode::Ret, 4);
    let f_get = mb.add_function(FuncBuild {
        name_str: s_get,
        num_regs: 5,
        num_params: 0,
        num_ics: 1,
        num_upvalues: 1,
        flags: 0,
        code: eg.finish(),
        handlers: vec![],
    });

    let mut es = Emitter::new();
    es.emit_u8_i8(Opcode::LoadI8, 1, 2);
    es.emit_u8_u8_u8(Opcode::MulN, 1, 0, 1);
    es.emit_u8(Opcode::LoadThis, 2);
    es.emit_u8_u8_u16_u8(Opcode::PutById, 2, 1, s_val as u16, 0);
    es.emit_raw(&[Opcode::RetUndef as u8]);
    let f_set = mb.add_function(FuncBuild {
        name_str: s_set,
        num_regs: 3,
        num_params: 1,
        num_ics: 1,
        num_upvalues: 0,
        flags: 0,
        code: es.finish(),
        handlers: vec![],
    });

    let mut er = Emitter::new();
    er.emit_u8_u8_u16_u8(Opcode::GetById, 1, 0, s_x as u16, 0);
    er.emit_u8(Opcode::Ret, 1);
    let f_read = mb.add_function(FuncBuild {
        name_str: s_read,
        num_regs: 2,
        num_params: 1,
        num_ics: 1,
        num_upvalues: 0,
        flags: 0,
        code: er.finish(),
        handlers: vec![],
    });

    let mut ew = Emitter::new();
    ew.emit_u8_u8_u16_u8(Opcode::PutById, 0, 1, s_x as u16, 0);
    ew.emit_raw(&[Opcode::RetUndef as u8]);
    let f_write = mb.add_function(FuncBuild {
        name_str: s_write,
        num_regs: 2,
        num_params: 2,
        num_ics: 1,
        num_upvalues: 0,
        flags: 0,
        code: ew.finish(),
        handlers: vec![],
    });

    let mut em = Emitter::new();
    em.emit_u8(Opcode::LoadZero, 0);
    em.emit_u8_u8(Opcode::NewCell, 1, 0);
    em.emit_u8_u16_u8(Opcode::NewClosure, 2, f_get, 1);
    em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
    em.emit_u8_u16_u8(Opcode::PutGlobalById, 2, s_get as u16, 0);
    em.emit_u8_u16_u8(Opcode::NewClosure, 2, f_set, 0);
    em.emit_u8_u16_u8(Opcode::PutGlobalById, 2, s_set as u16, 1);
    em.emit_u8_u16_u8(Opcode::NewClosure, 2, f_read, 0);
    em.emit_u8_u16_u8(Opcode::PutGlobalById, 2, s_read as u16, 2);
    em.emit_u8_u16_u8(Opcode::NewClosure, 2, f_write, 0);
    em.emit_u8_u16_u8(Opcode::PutGlobalById, 2, s_write as u16, 3);
    em.emit_raw(&[Opcode::RetUndef as u8]);
    let f_main = mb.add_function(FuncBuild {
        name_str: s_main,
        num_regs: 3,
        num_params: 0,
        num_ics: 4,
        num_upvalues: 0,
        flags: 0,
        code: em.finish(),
        handlers: vec![],
    });
    mb.set_entry(f_main as u32);
    let bytes = mb.finish();

    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.run_module(bytes).unwrap();
    let getter = vm.get_global("get_x");
    let setter = vm.get_global("set_x");
    let read_fn = vm.get_global("read_x");
    let write_fn = vm.get_global("write_x");
    let saved = vm.push_root(getter);
    vm.push_root(setter);
    vm.push_root(read_fn);
    vm.push_root(write_fn);

    let op = vm.roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let r_proto = vm.push_root(Value::from_object(proto));
    let k_x = Value::from_string(vm.alloc_str("x").unwrap());
    let r_kx = vm.push_root(k_x);
    let (g_v, s_v) = (vm.root_at(saved), vm.root_at(saved + 1));
    let desc = make_desc(
        &mut vm,
        &[
            ("get", g_v),
            ("set", s_v),
            ("enumerable", Value::TRUE),
            ("configurable", Value::TRUE),
        ],
    );
    let (pv, kxv) = (vm.root_at(r_proto), vm.root_at(r_kx));
    builtin_define_property(&mut vm, pv, kxv, desc).unwrap();

    let proto_ptr = vm.root_at(r_proto).as_ptr().unwrap();
    let child = alloc_object_with_proto(&mut vm, proto_ptr, 4).unwrap();
    let r_child = vm.push_root(Value::from_object(child));
    let a_v = vm.roots.atoms.intern("_v");
    let child_ptr = vm.root_at(r_child).as_ptr().unwrap();
    put_own_prop_unchecked(&mut vm, child_ptr, a_v, Value::from_f64(10.0)).unwrap();

    let (rf, cv) = (vm.root_at(saved + 2), vm.root_at(r_child));
    let v1 = vm.call_value(rf, Value::UNDEFINED, &[cv]).unwrap();
    let (rf, cv) = (vm.root_at(saved + 2), vm.root_at(r_child));
    let v2 = vm.call_value(rf, Value::UNDEFINED, &[cv]).unwrap();
    assert_eq!(v1.as_f64(), Some(11.0));
    assert_eq!(v2.as_f64(), Some(12.0));

    let (wf, cv) = (vm.root_at(saved + 3), vm.root_at(r_child));
    vm.call_value(wf, Value::UNDEFINED, &[cv, Value::from_f64(50.0)])
        .unwrap();
    let (rf, cv) = (vm.root_at(saved + 2), vm.root_at(r_child));
    let v3 = vm.call_value(rf, Value::UNDEFINED, &[cv]).unwrap();
    assert_eq!(v3.as_f64(), Some(103.0));
    vm.pop_roots(saved);
}

#[test]
fn issue_02_property_descriptors_and_seal_vs_freeze() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let op = vm.roots.intrinsics.object_proto;
    let x = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let rx = vm.push_root(Value::from_object(x));
    let ka = Value::from_string(vm.alloc_str("a").unwrap());
    let rka = vm.push_root(ka);
    let desc = make_desc(&mut vm, &[("value", Value::from_f64(7.0))]);
    let (xv, kav) = (vm.root_at(rx), vm.root_at(rka));
    builtin_define_property(&mut vm, xv, kav, desc).unwrap();

    let xv = vm.root_at(rx);
    let keys = call_builtin(&mut vm, BuiltinId::ObjectKeys, Value::UNDEFINED, &[xv], 0).unwrap();
    assert_eq!(array_len(&vm, keys.as_ptr().unwrap()), 0);
    let (xv, kav) = (vm.root_at(rx), vm.root_at(rka));
    let got_desc = builtin_get_own_property_descriptor(&mut vm, xv, kav).unwrap();
    let rgd = vm.push_root(got_desc);
    let a_w = vm.roots.atoms.intern("writable");
    let a_e = vm.roots.atoms.intern("enumerable");
    let a_c = vm.roots.atoms.intern("configurable");
    let gd = vm.root_at(rgd);
    assert_eq!(get_prop_by_atom(&mut vm, gd, a_w), Value::FALSE);
    let gd = vm.root_at(rgd);
    assert_eq!(get_prop_by_atom(&mut vm, gd, a_e), Value::FALSE);
    let gd = vm.root_at(rgd);
    assert_eq!(get_prop_by_atom(&mut vm, gd, a_c), Value::FALSE);

    let atom_a = vm.roots.atoms.intern("a");
    let xv = vm.root_at(rx);
    assert!(!delete_prop_by_atom(&mut vm, xv, atom_a));
    let xv = vm.root_at(rx);
    assert!(put_prop_with_ic(&mut vm, xv, atom_a, Value::from_f64(9.0), None).is_err());

    let op = vm.roots.intrinsics.object_proto;
    let y = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let ry = vm.push_root(Value::from_object(y));
    let yv = vm.root_at(ry);
    put_prop_with_ic(&mut vm, yv, atom_a, Value::from_f64(1.0), None).unwrap();
    let yp = vm.root_at(ry).as_ptr().unwrap();
    seal_object(&mut vm, yp);
    let yp = vm.root_at(ry).as_ptr().unwrap();
    assert!(is_object_sealed(&vm, yp));
    assert!(!is_object_frozen(&vm, yp));
    let yv = vm.root_at(ry);
    put_prop_with_ic(&mut vm, yv, atom_a, Value::from_f64(2.0), None).unwrap();
    let yv = vm.root_at(ry);
    assert_eq!(get_prop_by_atom(&mut vm, yv, atom_a).as_f64(), Some(2.0));
    let atom_b = vm.roots.atoms.intern("b");
    let yv = vm.root_at(ry);
    assert!(put_prop_with_ic(&mut vm, yv, atom_b, Value::from_f64(3.0), None).is_err());
    let yv = vm.root_at(ry);
    assert!(!delete_prop_by_atom(&mut vm, yv, atom_a));
    vm.pop_roots(rx);
}

#[test]
fn issue_03_prototype_cache_identity_and_invalidation() {
    let mut mb = ModuleBuilder::new();
    let s_read = mb.intern_string("read");
    let s_x = mb.intern_string("x");
    let s_main = mb.intern_string("main");

    let mut er = Emitter::new();
    er.emit_u8_u8_u16_u8(Opcode::GetById, 1, 0, s_x as u16, 0);
    er.emit_u8(Opcode::Ret, 1);
    let f_read = mb.add_function(FuncBuild {
        name_str: s_read,
        num_regs: 2,
        num_params: 1,
        num_ics: 1,
        num_upvalues: 0,
        flags: 0,
        code: er.finish(),
        handlers: vec![],
    });
    let mut em = Emitter::new();
    em.emit_u8_u16_u8(Opcode::NewClosure, 0, f_read, 0);
    em.emit_u8_u16_u8(Opcode::PutGlobalById, 0, s_read as u16, 0);
    em.emit_raw(&[Opcode::RetUndef as u8]);
    let f_main = mb.add_function(FuncBuild {
        name_str: s_main,
        num_regs: 1,
        num_params: 0,
        num_ics: 1,
        num_upvalues: 0,
        flags: 0,
        code: em.finish(),
        handlers: vec![],
    });
    mb.set_entry(f_main as u32);

    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.run_module(mb.finish()).unwrap();
    let read_fn = vm.get_global("read");
    let saved = vm.push_root(read_fn);

    let op = vm.roots.intrinsics.object_proto;
    let a = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let ra = vm.push_root(Value::from_object(a));
    let op = vm.roots.intrinsics.object_proto;
    let b = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let rb = vm.push_root(Value::from_object(b));
    let a_k = vm.roots.atoms.intern("k");
    let a_x = vm.roots.atoms.intern("x");
    let av = vm.root_at(ra);
    put_prop_with_ic(&mut vm, av, a_k, Value::from_f64(0.0), None).unwrap();
    let bv = vm.root_at(rb);
    put_prop_with_ic(&mut vm, bv, a_k, Value::from_f64(0.0), None).unwrap();

    let op = vm.roots.intrinsics.object_proto;
    let p1 = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let rp1 = vm.push_root(Value::from_object(p1));
    let op = vm.roots.intrinsics.object_proto;
    let p2 = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let rp2 = vm.push_root(Value::from_object(p2));
    let p1v = vm.root_at(rp1);
    put_prop_with_ic(&mut vm, p1v, a_x, Value::from_f64(1.0), None).unwrap();
    let p2v = vm.root_at(rp2);
    put_prop_with_ic(&mut vm, p2v, a_x, Value::from_f64(2.0), None).unwrap();

    let (ap, p1p) = (
        vm.root_at(ra).as_ptr().unwrap(),
        vm.root_at(rp1).as_ptr().unwrap(),
    );
    set_prototype_of(&mut vm, ap, p1p).unwrap();
    let (bp, p2p) = (
        vm.root_at(rb).as_ptr().unwrap(),
        vm.root_at(rp2).as_ptr().unwrap(),
    );
    set_prototype_of(&mut vm, bp, p2p).unwrap();

    let (rf, av) = (vm.root_at(saved), vm.root_at(ra));
    let r1 = vm.call_value(rf, Value::UNDEFINED, &[av]).unwrap();
    let (rf, bv) = (vm.root_at(saved), vm.root_at(rb));
    let r2 = vm.call_value(rf, Value::UNDEFINED, &[bv]).unwrap();
    assert_eq!(r1.as_f64(), Some(1.0));
    assert_eq!(r2.as_f64(), Some(2.0));

    let p1v = vm.root_at(rp1);
    assert!(delete_prop_by_atom(&mut vm, p1v, a_x));
    let (rf, av) = (vm.root_at(saved), vm.root_at(ra));
    let r3 = vm.call_value(rf, Value::UNDEFINED, &[av]).unwrap();
    assert!(r3.is_undefined());
    let p1v = vm.root_at(rp1);
    put_prop_with_ic(&mut vm, p1v, a_x, Value::from_f64(5.0), None).unwrap();
    let (rf, av) = (vm.root_at(saved), vm.root_at(ra));
    let r4 = vm.call_value(rf, Value::UNDEFINED, &[av]).unwrap();
    assert_eq!(r4.as_f64(), Some(5.0));
    vm.pop_roots(saved);
}

#[test]
fn issue_04_prototype_cycles_rejected_and_deep_chains_succeed() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let op = vm.roots.intrinsics.object_proto;
    let a = alloc_object_with_proto(&mut vm, op, 4).unwrap();
    let ra = vm.push_root(Value::from_object(a));
    let ap = vm.root_at(ra).as_ptr().unwrap();
    assert!(set_prototype_of(&mut vm, ap, ap).is_err());

    let ap = vm.root_at(ra).as_ptr().unwrap();
    let b = alloc_object_with_proto(&mut vm, ap, 4).unwrap();
    let rb = vm.push_root(Value::from_object(b));
    let (ap, bp) = (
        vm.root_at(ra).as_ptr().unwrap(),
        vm.root_at(rb).as_ptr().unwrap(),
    );
    assert!(set_prototype_of(&mut vm, ap, bp).is_err());

    let a_x = vm.roots.atoms.intern("x");
    let av = vm.root_at(ra);
    put_prop_with_ic(&mut vm, av, a_x, Value::from_f64(7.0), None).unwrap();
    let mut cur_r = ra;
    for _ in 0..80 {
        let cp = vm.root_at(cur_r).as_ptr().unwrap();
        let next = alloc_object_with_proto(&mut vm, cp, 2).unwrap();
        cur_r = vm.push_root(Value::from_object(next));
    }
    let cv = vm.root_at(cur_r);
    assert_eq!(get_prop_by_atom(&mut vm, cv, a_x).as_f64(), Some(7.0));
    let cv = vm.root_at(cur_r);
    assert!(has_prop_by_atom(&vm, cv, a_x));
    vm.pop_roots(ra);
}

#[test]
fn issue_05_own_key_enumeration_arrays_and_integer_ordering() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let arr = alloc_array(&mut vm, 4, ElementsKind::PackedDouble).unwrap();
    let rarr = vm.push_root(Value::from_object(arr));
    let p = vm.root_at(rarr).as_ptr().unwrap();
    array_push(&mut vm, p, Value::from_f64(3.0)).unwrap();
    let p = vm.root_at(rarr).as_ptr().unwrap();
    array_push(&mut vm, p, Value::from_f64(4.0)).unwrap();
    let a_z = vm.roots.atoms.intern("z");
    let av = vm.root_at(rarr);
    put_prop_with_ic(&mut vm, av, a_z, Value::from_f64(9.0), None).unwrap();

    let av = vm.root_at(rarr);
    let keys = call_builtin(&mut vm, BuiltinId::ObjectKeys, Value::UNDEFINED, &[av], 0).unwrap();
    let rkeys = vm.push_root(keys);
    let kp = vm.root_at(rkeys).as_ptr().unwrap();
    assert_eq!(array_len(&vm, kp), 3);
    let k0 = array_get(&vm, kp, 0);
    let k1 = array_get(&vm, kp, 1);
    let k2 = array_get(&vm, kp, 2);
    assert_eq!(vm.format_value(k0), "0");
    assert_eq!(vm.format_value(k1), "1");
    assert_eq!(vm.format_value(k2), "z");

    let av = vm.root_at(rarr);
    let entries = call_builtin(
        &mut vm,
        BuiltinId::ObjectEntries,
        Value::UNDEFINED,
        &[av],
        0,
    )
    .unwrap();
    assert_eq!(array_len(&vm, entries.as_ptr().unwrap()), 3);

    let op = vm.roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(&mut vm, op, 6).unwrap();
    let robj = vm.push_root(Value::from_object(obj));
    for (k, v) in [("b", 0.0), ("2", 0.0), ("1", 0.0), ("a", 0.0)] {
        let atom = vm.roots.atoms.intern(k);
        let ov = vm.root_at(robj);
        put_prop_with_ic(&mut vm, ov, atom, Value::from_f64(v), None).unwrap();
    }
    let ov = vm.root_at(robj);
    let json = crate::json::json_stringify(&mut vm, ov).unwrap();
    assert_eq!(vm.format_value(json), r#"{"1":0,"2":0,"b":0,"a":0}"#);
    vm.pop_roots(rarr);
}

#[test]
fn issue_06_own_proto_data_property() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let parsed = crate::json::json_parse(&mut vm, r#"{"__proto__":7}"#).unwrap();
    let rp = vm.push_root(parsed);
    let pk = vm.wk.proto_key;
    let pv = vm.root_at(rp);
    assert_eq!(get_prop_by_atom(&mut vm, pv, pk).as_f64(), Some(7.0));
    let pv = vm.root_at(rp);
    assert!(delete_prop_by_atom(&mut vm, pv, pk));
    let pv = vm.root_at(rp);
    let op = Value::from_object(vm.roots.intrinsics.object_proto);
    assert_eq!(get_prop_by_atom(&mut vm, pv, pk), op);

    let null_o = alloc_object_with_proto(&mut vm, HeapPtr32::NULL, 4).unwrap();
    let rn = vm.push_root(Value::from_object(null_o));
    let nv = vm.root_at(rn);
    assert!(get_prop_by_atom(&mut vm, nv, pk).is_undefined());
    let nv = vm.root_at(rn);
    put_prop_with_ic(&mut vm, nv, pk, Value::from_f64(99.0), None).unwrap();
    let nv = vm.root_at(rn);
    assert_eq!(get_prop_by_atom(&mut vm, nv, pk).as_f64(), Some(99.0));
    let nv = vm.root_at(rn);
    assert!(prototype_of(&vm, nv).is_null());
    vm.pop_roots(rp);
}

#[test]
fn issue_07_array_hole_transitions_and_presence() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let a = alloc_array(&mut vm, 4, ElementsKind::PackedDouble).unwrap();
    let ra = vm.push_root(Value::from_object(a));
    let p = vm.root_at(ra).as_ptr().unwrap();
    array_push(&mut vm, p, Value::from_f64(1.0)).unwrap();
    let p = vm.root_at(ra).as_ptr().unwrap();
    array_push(&mut vm, p, Value::from_f64(2.0)).unwrap();
    let p = vm.root_at(ra).as_ptr().unwrap();
    array_set_length(&mut vm, p, 1);
    let p = vm.root_at(ra).as_ptr().unwrap();
    array_set_length(&mut vm, p, 3);
    let p = vm.root_at(ra).as_ptr().unwrap();
    array_set(&mut vm, p, 2, Value::from_f64(6.0)).unwrap();

    let ap = vm.root_at(ra).as_ptr().unwrap();
    assert!(array_get(&vm, ap, 1).is_undefined());
    assert!(!array_has(&vm, ap, 1));
    assert!(array_has(&vm, ap, 0));
    assert!(array_has(&vm, ap, 2));
    let av = vm.root_at(ra);
    assert!(!has_own_property(&mut vm, av, Value::from_f64(1.0)));

    let p = vm.root_at(ra).as_ptr().unwrap();
    array_set(&mut vm, p, 1, Value::UNDEFINED).unwrap();
    assert!(array_has(&vm, vm.root_at(ra).as_ptr().unwrap(), 1));
    let av = vm.root_at(ra);
    assert!(has_own_property(&mut vm, av, Value::from_f64(1.0)));

    let p = vm.root_at(ra).as_ptr().unwrap();
    array_delete(&mut vm, p, 0).unwrap();
    assert!(!array_has(&vm, vm.root_at(ra).as_ptr().unwrap(), 0));
    vm.pop_roots(ra);
}

#[test]
fn issue_08_array_copy_within_overlaps_and_holes() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let a = alloc_array(&mut vm, 4, ElementsKind::PackedDouble).unwrap();
    let ra = vm.push_root(Value::from_object(a));
    for x in [1.0, 2.0, 3.0] {
        let p = vm.root_at(ra).as_ptr().unwrap();
        array_push(&mut vm, p, Value::from_f64(x)).unwrap();
    }
    let av = vm.root_at(ra);
    let ret = call_builtin(
        &mut vm,
        BuiltinId::ArrayCopyWithin,
        av,
        &[
            Value::from_f64(1.0),
            Value::from_f64(0.0),
            Value::from_f64(2.0),
        ],
        0,
    )
    .unwrap();
    assert_eq!(ret, vm.root_at(ra));
    let ap = vm.root_at(ra).as_ptr().unwrap();
    assert_eq!(array_get(&vm, ap, 0).as_f64(), Some(1.0));
    assert_eq!(array_get(&vm, ap, 1).as_f64(), Some(1.0));
    assert_eq!(array_get(&vm, ap, 2).as_f64(), Some(2.0));

    let p = vm.root_at(ra).as_ptr().unwrap();
    array_delete(&mut vm, p, 0).unwrap();
    let av = vm.root_at(ra);
    call_builtin(
        &mut vm,
        BuiltinId::ArrayCopyWithin,
        av,
        &[
            Value::from_f64(2.0),
            Value::from_f64(0.0),
            Value::from_f64(1.0),
        ],
        0,
    )
    .unwrap();
    assert!(!array_has(&vm, vm.root_at(ra).as_ptr().unwrap(), 2));
    vm.pop_roots(ra);
}

#[test]
fn issue_09_and_10_typedarray_buffer_views_subarray_and_set() {
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    let ab = alloc_array_buffer(&mut vm, 8).unwrap();
    let rab = vm.push_root(Value::from_object(ab));

    let abv = vm.root_at(rab);
    let view = alloc_ta_from_arg(
        &mut vm,
        TypedArrayKind::Uint8,
        &[abv, Value::from_f64(2.0), Value::from_f64(2.0)],
    )
    .unwrap();
    let rview = vm.push_root(view);
    let (wk_len, wk_off, wk_blen) = (vm.wk.length, vm.wk.byte_offset, vm.wk.byte_length);
    let vv = vm.root_at(rview);
    assert_eq!(
        get_prop_result(&mut vm, vv, wk_len, None).unwrap().as_f64(),
        Some(2.0)
    );
    let vv = vm.root_at(rview);
    assert_eq!(
        get_prop_result(&mut vm, vv, wk_off, None).unwrap().as_f64(),
        Some(2.0)
    );
    let vv = vm.root_at(rview);
    assert_eq!(
        get_prop_result(&mut vm, vv, wk_blen, None)
            .unwrap()
            .as_f64(),
        Some(2.0)
    );
    typed_array_set(
        &vm,
        vm.root_at(rview).as_ptr().unwrap(),
        0,
        Value::from_f64(33.0),
    );

    let abv = vm.root_at(rab);
    let full = alloc_ta_from_arg(&mut vm, TypedArrayKind::Uint8, &[abv]).unwrap();
    let rfull = vm.push_root(full);
    assert_eq!(
        typed_array_get(&vm, vm.root_at(rfull).as_ptr().unwrap(), 2).as_f64(),
        Some(33.0)
    );

    let vv = vm.root_at(rview);
    let sub =
        builtin_typed_array_subarray(&mut vm, vv, &[Value::from_f64(1.0), Value::from_f64(2.0)])
            .unwrap();
    let rsub = vm.push_root(sub);
    let sv = vm.root_at(rsub);
    assert_eq!(
        get_prop_result(&mut vm, sv, wk_off, None).unwrap().as_f64(),
        Some(3.0)
    );
    typed_array_set(
        &vm,
        vm.root_at(rsub).as_ptr().unwrap(),
        0,
        Value::from_f64(77.0),
    );
    assert_eq!(
        typed_array_get(&vm, vm.root_at(rfull).as_ptr().unwrap(), 3).as_f64(),
        Some(77.0)
    );

    let i32a = alloc_typed_array(&mut vm, TypedArrayKind::Int32, 4).unwrap();
    let ri32 = vm.push_root(Value::from_object(i32a));
    let js_arr = alloc_array(&mut vm, 2, ElementsKind::PackedDouble).unwrap();
    let rjs = vm.push_root(Value::from_object(js_arr));
    let jp = vm.root_at(rjs).as_ptr().unwrap();
    array_push(&mut vm, jp, Value::from_f64(4.0)).unwrap();
    let jp = vm.root_at(rjs).as_ptr().unwrap();
    array_push(&mut vm, jp, Value::from_f64(5.0)).unwrap();
    let (dst_v, src_v) = (vm.root_at(ri32), vm.root_at(rjs));
    builtin_typed_array_set(&mut vm, dst_v, &[src_v, Value::from_f64(1.0)]).unwrap();
    assert_eq!(
        typed_array_get(&vm, vm.root_at(ri32).as_ptr().unwrap(), 1).as_f64(),
        Some(4.0)
    );
    assert_eq!(
        typed_array_get(&vm, vm.root_at(ri32).as_ptr().unwrap(), 2).as_f64(),
        Some(5.0)
    );

    let dst_v = vm.root_at(ri32);
    let sub0 = builtin_typed_array_subarray(
        &mut vm,
        dst_v,
        &[Value::from_f64(1.0), Value::from_f64(3.0)],
    )
    .unwrap();
    let rsub0 = vm.push_root(sub0);
    let (dst_v, src_v) = (vm.root_at(ri32), vm.root_at(rsub0));
    builtin_typed_array_set(&mut vm, dst_v, &[src_v, Value::from_f64(2.0)]).unwrap();
    assert_eq!(
        typed_array_get(&vm, vm.root_at(ri32).as_ptr().unwrap(), 2).as_f64(),
        Some(4.0)
    );
    assert_eq!(
        typed_array_get(&vm, vm.root_at(ri32).as_ptr().unwrap(), 3).as_f64(),
        Some(5.0)
    );

    let (dst_v, src_v) = (vm.root_at(ri32), vm.root_at(rjs));
    assert!(builtin_typed_array_set(&mut vm, dst_v, &[src_v, Value::from_f64(3.0)]).is_err());
    vm.pop_roots(rab);
}

/// Look up `key` as an own accessor on `holder` and return its `[getter, setter]` pair.
fn own_accessor_pair(vm: &Vm, holder: HeapPtr32, key: &str) -> (Value, Value) {
    let atom = vm
        .roots
        .atoms
        .lookup(key)
        .expect("accessor key is interned");
    let shape = unsafe { (*(vm.heap.ptr_to_raw(holder) as *const ibex_heap::CellHeader)).extra };
    let desc = vm.shapes.lookup(shape, atom).expect("own accessor exists");
    assert_ne!(
        desc.attrs & crate::shape::PROP_ACCESSOR,
        0,
        "{key} is an accessor"
    );
    let slot = crate::object::read_own_slot(vm, holder, desc.slot);
    crate::descriptor::read_accessor_pair(vm, slot)
}

fn is_frozen_function(vm: &Vm, f: Value) -> bool {
    let hdr = unsafe { *(vm.heap.ptr_to_raw(f.as_ptr().unwrap()) as *const ibex_heap::CellHeader) };
    hdr.is_frozen_cell() && hdr.has_immutable_proto()
}

#[test]
fn lockdown_freezes_intrinsic_getter_and_setter_functions() {
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        ..VmConfig::default()
    })
    .unwrap();
    // `length` lives on `%TypedArray%.prototype`, the prototype of `Uint8Array.prototype`.
    let ta_proto = prototype_of(
        &vm,
        Value::from_object(vm.roots.intrinsics.uint8_array_proto),
    );
    let holders = [
        (ta_proto, "length"),
        (vm.roots.intrinsics.array_buffer_proto, "byteLength"),
        (vm.roots.intrinsics.map_proto, "size"),
        (vm.roots.intrinsics.regexp_proto, "flags"),
    ];
    for (holder, key) in holders {
        let (getter, _) = own_accessor_pair(&vm, holder, key);
        assert!(
            !is_frozen_function(&vm, getter),
            "{key} getter starts unfrozen"
        );
    }
    vm.lockdown_intrinsics();
    for (holder, key) in holders {
        let (getter, setter) = own_accessor_pair(&vm, holder, key);
        assert!(getter.is_object(), "{key} has a getter function");
        assert!(is_frozen_function(&vm, getter), "{key} getter is frozen");
        if setter.is_object() {
            assert!(is_frozen_function(&vm, setter), "{key} setter is frozen");
        }
    }
}

/// A slow call that returns normally once nested overdraw is exceeded records `DISPATCH_BUDGET`
/// instead of handing its value to the next instruction. The native-call post-check reads the
/// deadline and the heap but not the overdraw, and a helper may swallow the refused call.
#[test]
fn slow_call_returning_after_overdraw_is_exceeded_ends_the_turn() {
    use crate::abi::{DISPATCH_BUDGET, DISPATCH_OK};
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.state.vm_ptr = (&mut vm as *mut Vm).cast();
    let global = Value::from_object(vm.roots.intrinsics.global_obj);
    let math = vm.roots.atoms.intern("Math");
    let math = get_prop_by_atom(&mut vm, global, math);
    let abs = vm.roots.atoms.intern("abs");
    let abs = get_prop_by_atom(&mut vm, math, abs);
    let r_abs = vm.push_root(abs);
    let call = |vm: &mut Vm| {
        vm.state.status = DISPATCH_OK;
        let state: *mut crate::abi::VmState = &mut *vm.state;
        let arg = Value::from_i32(-1).raw();
        let callee = vm.root_at(r_abs).raw();
        let out = unsafe {
            crate::slow::ibex_slow_call_native(state, callee, Value::UNDEFINED.raw(), &arg, 1)
        };
        (Value(out).as_f64(), vm.state.status)
    };
    assert_eq!(call(&mut vm), (Some(1.0), DISPATCH_OK));
    vm.overdraw_exceeded = true;
    assert_eq!(call(&mut vm), (None, DISPATCH_BUDGET));
    vm.overdraw_exceeded = false;
    assert_eq!(call(&mut vm), (Some(1.0), DISPATCH_OK));
}
