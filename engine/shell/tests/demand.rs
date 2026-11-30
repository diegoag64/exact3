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

#[test]
fn signed_zero_invalidates_memo_and_nan_hits_cache() {
    use exact_plan::Opcode;
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let number = b.primitive(TypeKind::Number);
    let boolean = b.primitive(TypeKind::Bool);
    let zero = b.constant(&Value::Number(0.0));
    let slot = b.slot("x", number, zero);
    let mut inner = Asm::new();
    inner.load_slot(slot);
    let inner_code = b.code(inner);
    let inner = b.derive("inner", number, inner_code);
    let mut positive_inv = Asm::new();
    positive_inv
        .number(1.0)
        .load_derive(inner)
        .simple(Opcode::Div)
        .number(0.0)
        .simple(Opcode::Gt);
    let pos_code = b.code(positive_inv);
    let outer = b.derive("positive_inv", boolean, pos_code);
    // Direct slot reader returning Bool so NaN slot dependencies produce a conforming result.
    let mut is_nan_check = Asm::new();
    is_nan_check
        .load_slot(slot)
        .load_slot(slot)
        .simple(Opcode::Eq);
    let is_nan_code = b.code(is_nan_check);
    let direct_slot = b.derive("is_self_equal", boolean, is_nan_code);
    let plan = b.finish().unwrap();
    let strings = vm::intern(&plan);
    let memo = exact_engine_shell::demand::Memo::default();
    let mut read_outer = Asm::new();
    read_outer.load_derive(outer);
    let read_outer = read_outer.finish();
    let mut read_direct = Asm::new();
    read_direct.load_derive(direct_slot);
    let read_direct = read_direct.finish();

    let eval_with = |code: &[u8], input: f64| {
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
        vm::eval(code, &env, &[]).unwrap().value
    };

    // +0.0 -> 1.0 / +0.0 = +inf > 0.0 => true
    assert_eq!(eval_with(&read_outer, 0.0), Value::Bool(true));
    assert_eq!(memo.evaluated(), vec![outer.0, inner.0]);
    // -0.0 must invalidate both inner and outer despite -0.0 == +0.0 under IEEE PartialEq.
    assert_eq!(eval_with(&read_outer, -0.0), Value::Bool(false));
    assert_eq!(memo.evaluated(), vec![inner.0, outer.0]);
    // Unchanged -0.0 hits cache without re-evaluating.
    assert_eq!(eval_with(&read_outer, -0.0), Value::Bool(false));
    assert!(memo.evaluated().is_empty());

    // Direct slot dependency holding NaN evaluates once, then hits cache on subsequent turns.
    assert_eq!(eval_with(&read_direct, f64::NAN), Value::Bool(false));
    assert_eq!(memo.evaluated(), vec![direct_slot.0]);
    assert_eq!(eval_with(&read_direct, f64::NAN), Value::Bool(false));
    assert!(memo.evaluated().is_empty(), "unchanged NaN must hit cache");
}

#[test]
fn shell_derive_recomputes_format_number_across_signed_zero_transition() {
    use exact_engine_api::{Answered, Engine, Event, Metrics, Platform, Question, Verdict};
    use exact_engine_shell::{Links, Shell, DEFAULT_VIEWPORT};

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
            Metrics {
                width: (text.chars().count() as f32 * size).min(width),
                height: size * 1.5,
                baseline: size,
            }
        }
    }

    let source = "\
component App
  state x = 0
  derive label = formatNumber(x, \"decimal\")
  action flip
    x = -x
  view
    column
      text label testId=\"label\"
      button \"flip\" press=flip testId=\"flip\"
";
    let bytes = contract::compile(source).unwrap().encode();
    let mut shell =
        Shell::from_plan(&bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    shell.open("/").unwrap();

    let label_text = |shell: &mut Shell| {
        shell
            .observed_views()
            .into_iter()
            .find(|(id, _)| id == "label")
            .and_then(|(_, text)| text)
    };
    assert_eq!(label_text(&mut shell).as_deref(), Some("0"));

    let Answered::Node(Some(flip_node)) = shell
        .sync(Question::Find {
            test_id: "flip".into(),
        })
        .unwrap()
    else {
        panic!("flip button not found");
    };

    assert_eq!(
        shell.post(Event::Press { node: flip_node }),
        Verdict::Queued
    );
    assert_eq!(shell.run(), Verdict::Accepted);
    assert_eq!(label_text(&mut shell).as_deref(), Some("-0"));

    assert_eq!(
        shell.post(Event::Press { node: flip_node }),
        Verdict::Queued
    );
    assert_eq!(shell.run(), Verdict::Accepted);
    assert_eq!(label_text(&mut shell).as_deref(), Some("0"));
}
