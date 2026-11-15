use exact_plan::{asm::Asm, builder::PlanBuilder, TypeKind, Value};
use exact_runner::vm::{self, Env};

#[test]
fn a_root_derive_is_pulled_by_a_mounted_binding() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty = b.primitive(TypeKind::Number);
    let body = b.constant(&Value::Number(7.0));
    let derive = b.derive("answer", ty, body);
    let mut read = Asm::new();
    read.load_derive(derive);
    let plan = b.finish().unwrap();
    let strings = vm::intern(&plan);
    let memo = exact_engine_shell::demand::Memo::default();
    let env = Env {
        demand: Some(&memo),
        plan: &plan,
        strings: &strings,
        router: None,
        lists: None,
        format: None,
        geometry: None,
        slots: &[],
        derives: &[None],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
    };
    let code = read.finish();
    assert_eq!(
        vm::eval(&code, &env, &[]).map(|o| o.value),
        Ok(Value::Number(7.0))
    );
    let seeded = Env {
        demand: None,
        ..env
    };
    assert_ne!(
        vm::eval(&code, &seeded, &[]).map(|o| o.value),
        Ok(Value::Number(7.0))
    );
}

#[test]
fn an_equal_derive_result_leaves_its_reader_unevaluated() {
    use exact_plan::Opcode;
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let number = b.primitive(TypeKind::Number);
    let one = b.constant(&Value::Number(1.0));
    let slot = b.slot("input", number, one);
    let mut inner = Asm::new();
    inner.load_slot(slot).number(2.0).simple(Opcode::Rem);
    let code = b.code(inner);
    let inner = b.derive("inner", number, code);
    let mut outer = Asm::new();
    outer.load_derive(inner).number(1.0).simple(Opcode::Add);
    let code = b.code(outer);
    let outer = b.derive("reader", number, code);
    let plan = b.finish().unwrap();
    let strings = vm::intern(&plan);
    let memo = exact_engine_shell::demand::Memo::default();
    let mut read = Asm::new();
    read.load_derive(outer);
    let read = read.finish();
    for input in [1.0, 3.0] {
        memo.begin();
        let slots = [Value::Number(input)];
        let env = Env {
            demand: Some(&memo),
            plan: &plan,
            strings: &strings,
            router: None,
            lists: None,
            format: None,
            geometry: None,
            slots: &slots,
            derives: &[],
            resources: (&[]).into(),
            params: &[],
            frames: &[],
            now_ms: 0.0,
            pending_resources: (&[]).into(),
            current_resources: (&[]).into(),
            failed_resources: (&[]).into(),
            failed_why: (&[]).into(),
            pending_mutations: &[],
            failed_mutations: &[],
            store_dependent_derives: &[],
            store_dependent_resources: (&[]).into(),
        };
        assert_eq!(
            vm::eval(&read, &env, &[]).unwrap().value,
            Value::Number(2.0)
        );
        if input == 3.0 {
            assert_eq!(
                memo.evaluated(),
                [inner.0],
                "the reader sees an equal result"
            );
        }
    }
}
