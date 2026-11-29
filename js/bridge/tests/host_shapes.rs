#![forbid(unsafe_code)]
use exact_js_compile::compile_graph_with_provenance;
use exact_js_syntax::modules::{link, Source};
use exact_js_vm::Realm;
use exact_js_vm_api::{platform::DeclaredHostEntry, *};

#[derive(Default)]
struct Door(Vec<HostArg>);
impl Host for Door {
    fn post(&mut self, _: RequestId, op: u32, args: Vec<HostArg>) {
        assert_eq!(op, 77);
        self.0 = args;
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous call")
    }
}

fn realm(source: &str, shapes: &[Shape]) -> Realm {
    let source = format!("import {{ save }} from 'store'; export function run() {{ {source} }}");
    let params = (0..shapes.len())
        .map(|i| format!("p{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let graph = link("app", &source, &Default::default(), |_, spec| {
        Some(Source {
            name: spec.into(),
            text: format!("export function save({params}) {{}}"),
        })
    })
    .unwrap();
    let names = (0..shapes.len())
        .map(|i| format!("arg{i}"))
        .collect::<Vec<_>>();
    let parameters = names
        .iter()
        .map(String::as_str)
        .zip(shapes.iter().cloned())
        .collect::<Vec<_>>();
    let entry = DeclaredHostEntry {
        module: "store",
        name: "save",
        parameters: &parameters,
        operation: 77,
        asynchronous: true,
    };
    let (artifact, _) = compile_graph_with_provenance(&graph, &[entry.binding()]).unwrap();
    let bytes = Realm::encode_with_host_entries(&artifact, &[entry]).unwrap();
    let mut realm = Realm::new(Limits::default(), Default::default());
    realm.load(Realm::verify_bytecode(&bytes).unwrap()).unwrap();
    assert!(matches!(
        realm.start_call("__init__", &[], &[], &Shape::Unit, &mut Door::default()),
        CallOutcome::Settled(Ok(_))
    ));
    realm
}

#[test]
fn seeded_posts_carry_declared_shapes_in_every_field_order() {
    use Shape::*;
    let keys = ["enabled", "id", "due"];
    let values = ["true", "'x'", "null"];
    let due = Option(Box::new(Number));
    let row = Record(
        keys.iter()
            .copied()
            .zip([Bool, String, due.clone()])
            .map(|(k, s)| (k.into(), s))
            .collect(),
    );
    let list = List(Box::new(row.clone()));
    let empty = List(Box::new(List(Box::new(Number))));
    let shapes = [
        empty.clone(),
        list.clone(),
        Unit,
        Number,
        due.clone(),
        String,
        Bool,
    ];
    for i in 0..3 {
        for j in 0..3 {
            if i == j {
                continue;
            }
            let fields = [i, j, 3 - i - j]
                .map(|k| format!("{}:{}", keys[k], values[k]))
                .join(",");
            let source = format!("return save([], [{{{fields}}}, {{due:7,id:'y',enabled:false}}], undefined, 7, 7, 'a', false)");
            let mut original = realm(&source, &shapes);
            let image = Realm::encode_snapshot(&original.snapshot().unwrap());
            let mut restored = Realm::from_checkpoint(&image, Limits::default()).unwrap();
            for r in [&mut original, &mut restored] {
                let mut door = Door::default();
                let call = r.start_call("run", &[], &[], &Shape::Unit, &mut door);
                assert!(
                    matches!(call, CallOutcome::Pending(_)),
                    "{source}: {call:?}"
                );
                let rows = Value::list(vec![
                    Value::record(vec![Value::Bool(true), Value::str("x"), Value::NONE]),
                    Value::record(vec![
                        Value::Bool(false),
                        Value::str("y"),
                        Value::some(Value::Number(7.)),
                    ]),
                ]);
                let values = [
                    Value::list(vec![]),
                    rows,
                    Value::Unit,
                    Value::Number(7.),
                    Value::some(Value::Number(7.)),
                    Value::str("a"),
                    Value::Bool(false),
                ];
                let expected = values
                    .into_iter()
                    .zip(shapes.clone())
                    .map(|(v, s)| HostArg::Plan(v, s))
                    .collect::<Vec<_>>();
                assert_eq!(door.0, expected);
            }
        }
    }
}

#[test]
fn generated_nested_records_keep_each_child_shape_in_both_orders() {
    use Shape::*;
    let children = [
        (Unit, "undefined", Value::Unit),
        (Bool, "false", Value::Bool(false)),
        (Number, "-7", Value::Number(-7.)),
        (String, "'text'", Value::str("text")),
        (Record(vec![]), "{}", Value::record(vec![])),
        (List(Box::new(Bool)), "[]", Value::list(vec![])),
        (Option(Box::new(Number)), "undefined", Value::NONE),
        (
            Option(Box::new(String)),
            "'x'",
            Value::some(Value::str("x")),
        ),
    ];
    for (child, js, value) in children {
        for fields in [format!("child:{js},tag:0"), format!("tag:0,child:{js}")] {
            let record = Record(vec![
                ("child".into(), child.clone()),
                ("tag".into(), Number),
            ]);
            let shape = List(Box::new(Option(Box::new(record))));
            let source = format!("return save([null, {{{fields}}}, undefined])");
            let mut realm = realm(&source, std::slice::from_ref(&shape));
            let mut host = Door::default();
            let outcome = realm.start_call("run", &[], &[], &Unit, &mut host);
            assert!(
                matches!(outcome, CallOutcome::Pending(_)),
                "{source}: {outcome:?}"
            );
            let row = Value::record(vec![value.clone(), Value::Number(0.)]);
            assert_eq!(
                host.0,
                [HostArg::Plan(
                    Value::list(vec![Value::NONE, Value::some(row), Value::NONE]),
                    shape
                )],
                "{source}"
            );
        }
    }
}

#[test]
fn seeded_empty_save_keeps_the_declared_element() {
    let list = Shape::List(Box::new(Shape::String));
    let mut r = realm("return save([])", std::slice::from_ref(&list));
    let mut door = Door::default();
    assert!(matches!(
        r.start_call("run", &[], &[], &Shape::Unit, &mut door),
        CallOutcome::Pending(_)
    ));
    assert_eq!(door.0, [HostArg::Plan(Value::list(vec![]), list)]);
}

#[test]
fn seeded_host_signature_must_match_every_instruction() {
    use exact_js_vm_api::bytecode::{BytecodeArtifact, Function, Op};
    let mut f = Function::new("run", 2);
    f.emit(Op::HostCall, &[1, 7, 0, 1]);
    f.emit(Op::Return, &[1]);
    let code = BytecodeArtifact::new(vec![f]);
    let ok = DeclaredHostEntry {
        module: "store",
        name: "save",
        operation: 7,
        asynchronous: true,
        parameters: &[("state", Shape::String)],
    };
    for entry in [
        DeclaredHostEntry {
            parameters: &[],
            ..ok
        },
        DeclaredHostEntry {
            asynchronous: false,
            ..ok
        },
        DeclaredHostEntry { operation: 8, ..ok },
    ] {
        let bytes = Realm::encode_with_host_entries(&code, &[entry]).unwrap();
        assert!(Realm::verify_bytecode(&bytes).is_err());
    }
    let bytes = Realm::encode_with_host_entries(&code, &[ok, ok]).unwrap();
    assert!(Realm::verify_bytecode(&bytes).is_err());
}

#[test]
fn seeded_shape_refusals_identify_the_field_and_the_value() {
    let row = Shape::Record(vec![("due".into(), Shape::Option(Box::new(Shape::Number)))]);
    let list = Shape::List(Box::new(row));
    for (source, expected) in [
        (
            "[{}, {due:null}]",
            "save.arg0[0].due: missing key. Supply null or undefined for an absent value",
        ),
        (
            "[{due:1, extra:3}]",
            "save.arg0[0].extra: unexpected record field",
        ),
        (
            "[{due:0/0}]",
            "save.arg0[0].due: expected finite number, got NaN",
        ),
        (
            "[{due:1/0}]",
            "save.arg0[0].due: expected finite number, got Infinity",
        ),
        (
            "[{due:-1/0}]",
            "save.arg0[0].due: expected finite number, got -Infinity",
        ),
    ] {
        let mut r = realm(
            &format!("return save({source})"),
            std::slice::from_ref(&list),
        );
        let mut door = Door::default();
        let CallOutcome::Settled(Err(Failure::Refused(e))) =
            r.start_call("run", &[], &[], &Shape::Unit, &mut door)
        else {
            panic!("{source}")
        };
        assert_eq!(e.code, "Shape");
        assert!(e.message.contains(expected), "{source}: {}", e.message);
        assert!(door.0.is_empty());
    }
    let mut r = realm(
        "return save([{due:undefined},{due:null}])",
        std::slice::from_ref(&list),
    );
    let mut host = Door::default();
    assert!(matches!(
        r.start_call("run", &[], &[], &Shape::Unit, &mut host),
        CallOutcome::Pending(_)
    ));
    assert_eq!(
        host.0,
        [HostArg::Plan(
            Value::list(vec![Value::record(vec![Value::NONE]); 2]),
            list
        )]
    );
}

#[test]
fn seeded_root_unit_describes_both_accepted_values() {
    let mut r = realm("return 1", &[]);
    let CallOutcome::Settled(Err(Failure::Refused(e))) =
        r.start_call("run", &[], &[], &Shape::Unit, &mut Door::default())
    else {
        panic!("unit admitted number")
    };
    assert_eq!(
        e.message,
        "result: expected unit (null or undefined), got number"
    );
}

#[test]
fn seeded_date_save_and_root_string_refusals_name_the_value() {
    let mut r = realm("return save(new Date(0))", &[Shape::Record(vec![])]);
    let mut door = Door::default();
    let CallOutcome::Settled(Err(Failure::Refused(e))) =
        r.start_call("run", &[], &[], &Shape::Unit, &mut door)
    else {
        panic!("expected a shape refusal")
    };
    assert_eq!(e.message, "field save.arg0: expected record, got Date");
    assert!(door.0.is_empty());
    r.snapshot().unwrap();

    let mut r = realm(r#"return "\uD800""#, &[]);
    let CallOutcome::Settled(Err(Failure::Refused(e))) =
        r.start_call("run", &[], &[], &Shape::String, &mut door)
    else {
        panic!("expected a string refusal")
    };
    assert!(e.message.starts_with("result:"), "{}", e.message);
}

#[test]
fn ambiguous_option_declarations_are_refused_before_use() {
    use bytecode::{BytecodeArtifact, Function, Op};
    let mut id = Function::new("id", 1);
    id.emit(Op::Return, &[0]);
    let artifact = BytecodeArtifact::new(vec![id]);
    for (inner, value, name) in [
        (Shape::Unit, Value::Unit, "optional unit"),
        (
            Shape::Option(Box::new(Shape::String)),
            Value::NONE,
            "nested option",
        ),
    ] {
        let shape = Shape::Option(Box::new(inner));
        let mut realm = Realm::new(Default::default(), Default::default());
        realm
            .load(Realm::verify_bytecode(&artifact.encode()).unwrap())
            .unwrap();
        let call = realm.start_call(
            "id",
            &[Value::some(value)],
            std::slice::from_ref(&shape),
            &shape,
            &mut Door::default(),
        );
        assert!(
            matches!(&call, CallOutcome::Settled(Err(Failure::Refused(e))) if e.message.contains(name)),
            "{call:?}"
        );
        let nested = Shape::List(Box::new(shape));
        assert!(
            matches!(realm.register_shape(&nested), Err(Failure::Refused(e)) if e.message.contains(name))
        );
        let entry = DeclaredHostEntry {
            module: "store",
            name: "save",
            operation: 77,
            asynchronous: true,
            parameters: &[("values", nested)],
        };
        let refusal = Realm::encode_with_host_entries(&artifact, &[entry]).unwrap_err();
        assert!(
            refusal.message.contains(name) && refusal.message.contains("save.values"),
            "{refusal:?}"
        );
    }
}
