use exact_js_api::{CallSignature, CompiledModule, JsEngine, RuntimeFault};
use exact_js_hermes::{BundleInput, HermesEngine};
use exact_js_value::Shape;
use exact_plan::Value;

fn record(fields: &[(&str, Shape)]) -> Shape {
    Shape::Record(
        fields
            .iter()
            .map(|(name, shape)| (name.to_string(), shape.clone()))
            .collect(),
    )
}

fn fixture(source: &str) -> (HermesEngine, CompiledModule) {
    let engine = HermesEngine::new(Default::default()).unwrap();
    let source = format!("{source}\nexport {{ run }};");
    let range = source.len() - "export { run };".len()..source.len();
    let bindings = [("run".into(), "run".into())];
    let bundle = BundleInput::admit(&source, range.clone(), &bindings).unwrap();
    let module = engine
        .compile_bundle("positional.js", &bundle, Some(range))
        .unwrap();
    (engine, module)
}

fn diagnostics(engine: &mut HermesEngine) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    let output = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    #[cfg(debug_assertions)]
    {
        let captured = output.clone();
        engine.record_diagnostics(move |_, message| captured.lock().unwrap().push(message.into()));
    }
    #[cfg(not(debug_assertions))]
    let _ = engine;
    output
}

fn result(shape: Shape) -> CallSignature {
    CallSignature {
        args: vec![],
        result: Some(shape),
    }
}

fn call(
    source: &str,
    args: &[Value],
    signature: Option<&CallSignature>,
) -> Result<Value, RuntimeFault> {
    let (mut engine, module) = fixture(source);
    let outcome = engine.call_stateless(&module, "run", args, signature)?;
    Ok(Value::from_bytes(&outcome.value_bytes).unwrap())
}

#[test]
fn a_declared_record_reads_only_its_fields() {
    let signature = CallSignature {
        args: vec![],
        result: Some(record(&[("a", Shape::Number), ("b", Shape::Number)])),
    };
    let (mut engine, module) = fixture(
        r#"function run() {
            const row = { b: 2, get extra() { throw 'extra was read'; }, a: 1 };
            Object.defineProperty(row, 'spare', { value: 0 });
            return row;
        }"#,
    );
    let warnings = diagnostics(&mut engine);
    let outcome = engine
        .call_stateless(&module, "run", &[], Some(&signature))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&outcome.value_bytes).unwrap(),
        Value::record(vec![Value::Number(1.0), Value::Number(2.0)])
    );
    #[cfg(debug_assertions)]
    assert_eq!(
        *warnings.lock().unwrap(),
        ["[warn] undeclared record field `extra`, `spare`"]
    );
    #[cfg(not(debug_assertions))]
    assert!(warnings.lock().unwrap().is_empty());
}

#[test]
fn a_symbol_key_is_extra_even_when_its_description_matches_a_field() {
    let (mut engine, module) =
        fixture("function run() { return { 'Symbol(n)': 1, [Symbol('n')]: 2 }; }");
    let sig = result(record(&[("Symbol(n)", Shape::Number)]));
    let warnings = diagnostics(&mut engine);
    let actual = engine
        .call_stateless(&module, "run", &[], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&actual.value_bytes).unwrap(),
        Value::record(vec![Value::Number(1.0)])
    );
    #[cfg(debug_assertions)]
    assert_eq!(
        *warnings.lock().unwrap(),
        ["[warn] undeclared record field `Symbol(n)`"]
    );
    #[cfg(not(debug_assertions))]
    assert!(warnings.lock().unwrap().is_empty());
}

#[test]
fn missing_optional_and_nested_records_cross_both_ways() {
    let shape = record(&[
        (
            "rows",
            Shape::List(Box::new(record(&[("n", Shape::Number)]))),
        ),
        ("tail", Shape::Option(Box::new(Shape::String))),
    ]);
    let input = Value::record(vec![
        Value::list(vec![Value::record(vec![Value::Number(2.0)])]),
        Value::Option(None),
    ]);
    let signature = CallSignature {
        args: vec![shape.clone()],
        result: Some(shape),
    };
    for tail in ["", ", tail: undefined", ", tail: v.tail"] {
        let source =
            format!("function run(v) {{ return {{ rows: [{{ n: v.rows[0].n }}]{tail} }}; }}");
        assert_eq!(
            call(&source, std::slice::from_ref(&input), Some(&signature)).unwrap(),
            input
        );
    }
    let present = Value::record(vec![
        Value::list(vec![Value::record(vec![Value::Number(2.0)])]),
        Value::some(Value::str("tail")),
    ]);
    assert_eq!(
        call(
            "function run(v) { return v; }",
            std::slice::from_ref(&present),
            Some(&signature)
        )
        .unwrap(),
        present
    );
}

#[test]
fn a_throw_refuses_by_path_and_stops_before_the_next_field() {
    let (mut engine, module) = fixture(
        r#"function run() {
            return { rows: [{ a: 1, b: 2, c: 3, d: 4, extra: true }, {
                get d() { console.log('d'); return 4; },
                get c() { console.log('c'); throw 'third getter'; },
                get b() { console.log('b'); return 2; },
                get a() { console.log('a'); return 1; },
            }] };
        }"#,
    );
    let row = record(&[
        ("a", Shape::Number),
        ("b", Shape::Number),
        ("c", Shape::Number),
        ("d", Shape::Number),
    ]);
    let warnings = diagnostics(&mut engine);
    let signature = result(record(&[("rows", Shape::List(Box::new(row)))]));
    let mut refusal = None;
    let outcome = engine
        .call_with_shape_refusal(&module, "run", &[], Some(&signature), |why| {
            refusal = Some(why);
            Ok(Value::Unit.to_bytes())
        })
        .unwrap();
    assert!(refusal.unwrap().contains("$.rows[1].c"));
    assert_eq!(outcome.console_lines, ["[log] a", "[log] b", "[log] c"]);
    assert_eq!(outcome.value_bytes, Value::Unit.to_bytes());
    assert!(warnings.lock().unwrap().is_empty());
}

#[test]
fn missing_wrong_kind_and_nonfinite_results_name_the_field() {
    for (fields, message) in [
        ("", "required"),
        ("n: undefined", "required"),
        ("n: '3'", "expected"),
        ("n: NaN", "non-finite"),
        ("n: Infinity", "non-finite"),
        ("n: -Infinity", "non-finite"),
        ("n: 9007199254740993n", "expected"),
        ("n: -9007199254740993n", "expected"),
    ] {
        let source = format!("function run() {{ return {{ rows: [{{ {fields} }}] }}; }}");
        let signature = result(record(&[(
            "rows",
            Shape::List(Box::new(record(&[("n", Shape::Number)]))),
        )]));
        let fault = call(&source, &[], Some(&signature)).unwrap_err();
        assert!(
            matches!(fault, RuntimeFault::RuntimeError { ref detail } if detail.contains("$.rows[0].n") && detail.contains(message)),
            "{fields}: {fault}"
        );
    }
}

#[test]
fn a_long_field_path_survives_the_bridge_refusal() {
    let name = "field".repeat(150);
    let sig = result(record(&[("outer", record(&[(&name, Shape::Number)]))]));
    let source = format!("function run() {{ return {{ outer: {{ '{name}': false }} }}; }}");
    let fault = call(&source, &[], Some(&sig)).unwrap_err();
    assert_eq!(
        fault,
        RuntimeFault::RuntimeError {
            detail: format!("$.outer.{name}: expected number")
        }
    );
}

#[test]
fn malformed_arguments_refuse_before_running_the_export() {
    let row = record(&[("n", Shape::Number)]);
    let signature = CallSignature {
        args: vec![record(&[("rows", Shape::List(Box::new(row)))])],
        result: None,
    };
    for fields in [
        vec![],
        vec![Value::Unit],
        vec![Value::Bool(true)],
        vec![Value::Number(f64::NAN)],
        vec![Value::Number(f64::INFINITY)],
        vec![Value::Number(f64::NEG_INFINITY)],
    ] {
        let v = Value::record(vec![Value::list(vec![Value::record(fields)])]);
        let fault = call(
            "function run() { throw 'export was called'; }",
            &[v],
            Some(&signature),
        )
        .unwrap_err();
        assert!(
            matches!(fault, RuntimeFault::BadArguments { ref detail } if detail.contains("$[0].rows[0].n")),
            "{fault}"
        );
    }
}

#[test]
fn the_number_shape_preserves_finite_f64_values() {
    let shape = record(&[("n", Shape::Number)]);
    let signature = CallSignature {
        args: vec![shape.clone()],
        result: Some(shape),
    };
    for number in [-0.0, 9_007_199_254_740_992.0, f64::MAX] {
        let arg = Value::record(vec![Value::Number(number)]);
        let got = call("function run(v) { return v; }", &[arg], Some(&signature)).unwrap();
        assert_eq!(got, Value::record(vec![Value::Number(number)]));
        let Value::Record(fields) = got else {
            unreachable!()
        };
        let Value::Number(got) = fields[0] else {
            unreachable!()
        };
        assert_eq!(got.to_bits(), number.to_bits());
    }
}

#[test]
fn declared_slots_agree_with_named_values_where_both_accept() {
    let source = "function run(v) { return { z: [{ s: v, n: 1 }], a: false }; }";
    let args = [Value::str("text")];
    let sig = result(record(&[
        ("a", Shape::Bool),
        (
            "z",
            Shape::List(Box::new(record(&[
                ("n", Shape::Number),
                ("s", Shape::String),
            ]))),
        ),
    ]));
    assert_eq!(
        call(source, &args, None).unwrap(),
        call(source, &args, Some(&sig)).unwrap()
    );
}

#[test]
fn settlement_reads_then_only_on_the_export_result() {
    let sig = result(record(&[("n", Shape::Number)]));
    for source in [
        "function run() { return { then(resolve) { resolve({ n: 7 }); } }; }",
        "function run() { return Promise.resolve({ n: 7 }); }",
    ] {
        assert_eq!(
            call(source, &[], Some(&sig)).unwrap(),
            Value::record(vec![Value::Number(7.0)])
        );
    }
    let source = "function run() { return { get then() { throw 'export then'; } }; }";
    let fault = call(source, &[], Some(&sig)).unwrap_err();
    assert_eq!(
        fault,
        RuntimeFault::RuntimeError {
            detail: "export then".into()
        }
    );
    let source = "function run() { return [{ n: 7, get then() { throw 'nested then'; } }]; }";
    let sig = result(Shape::List(Box::new(record(&[("n", Shape::Number)]))));
    assert_eq!(
        call(source, &[], Some(&sig)).unwrap(),
        Value::list(vec![Value::record(vec![Value::Number(7.0)])])
    );
}

#[test]
fn scalar_thenables_settle_as_on_the_named_wire() {
    let source = "function run() { return { then(resolve) { resolve(7); } }; }";
    assert_eq!(call(source, &[], None).unwrap(), Value::Number(7.0));
    assert_eq!(
        call(source, &[], Some(&result(Shape::Number))).unwrap(),
        Value::Number(7.0)
    );
}

#[test]
fn settlement_callbacks_accept_only_the_first_invocation() {
    let source = r#"function run() {
        return { then(resolve, reject) {
            resolve(new Proxy({
                get n() { reject('late rejection'); resolve({ n: 99 }); return 7; }
            }, {
                ownKeys() { reject('late diagnostic rejection'); resolve({ n: 99 }); return ['n']; }
            }));
            Promise.resolve().then(() => reject('second settlement'));
        } };
    }"#;
    for signature in [None, Some(result(record(&[("n", Shape::Number)])))] {
        assert_eq!(
            call(source, &[], signature.as_ref()).unwrap(),
            Value::record(vec![Value::Number(7.0)])
        );
    }
}

#[test]
fn data_properties_are_written_in_declared_order() {
    let sig = CallSignature {
        args: vec![record(&[
            ("z", Shape::Number),
            ("__proto__", Shape::Number),
            ("a", Shape::Number),
        ])],
        result: Some(Shape::String),
    };
    let arg = Value::record(vec![
        Value::Number(1.0),
        Value::Number(2.0),
        Value::Number(3.0),
    ]);
    let actual = call(
        "function run(v) { return Object.keys(v).join(',') + ';' + v.__proto__ + ';' + (Object.getPrototypeOf(v) === Object.prototype); }",
        &[arg], Some(&sig),
    ).unwrap();
    assert_eq!(actual, Value::str("z,__proto__,a;2;true"));
}

#[test]
fn diagnostic_traps_run_after_the_entire_reply_and_mute_host_effects() {
    let sig = result(record(&[
        ("a", record(&[("n", Shape::Number)])),
        ("b", Shape::Number),
    ]));
    let (mut engine, module) = fixture(
        r#"function run() {
        let n = 2;
        const row = { n: 1 };
        const a = new Proxy(row, { ownKeys() {
            row.n = 99;
            n = -1;
            console.log('own keys');
            try { crypto.randomUUID(); } catch (_) {}
            return ['n', 'extra'];
        } });
        return { a, get b() { return n; } };
    }"#,
    );
    let warnings = diagnostics(&mut engine);
    let actual = engine
        .call_stateless(&module, "run", &[], Some(&sig))
        .unwrap();
    assert_eq!(actual.entropy_draws, 0);
    #[cfg(debug_assertions)]
    assert_eq!(
        *warnings.lock().unwrap(),
        ["[warn] undeclared record field `extra`"]
    );
    #[cfg(not(debug_assertions))]
    assert!(warnings.lock().unwrap().is_empty());
    assert_eq!(
        Value::from_bytes(&actual.value_bytes).unwrap(),
        Value::record(vec![
            Value::record(vec![Value::Number(1.0)]),
            Value::Number(2.0)
        ])
    );
}

#[test]
fn a_watchdog_abort_is_not_a_shape_refusal() {
    let source = "function run() { return { get n() { while (true) {} } }; }";
    let (_, module) = fixture(source);
    let mut engine = HermesEngine::new(exact_js_api::EngineConfig {
        runaway_timeout_ms: 200,
        ..Default::default()
    })
    .unwrap();
    let mut refused = false;
    let fault = engine
        .call_with_shape_refusal(
            &module,
            "run",
            &[],
            Some(&result(record(&[("n", Shape::Number)]))),
            |_| {
                refused = true;
                Ok(Value::Unit.to_bytes())
            },
        )
        .unwrap_err();
    assert_eq!(fault, RuntimeFault::TurnTimeout { timeout_ms: 200 });
    assert!(!refused);
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
}

#[test]
fn a_proxy_with_a_declared_then_field_has_one_extra_settlement_read() {
    let (mut engine, module) = fixture(
        r#"function run() {
        return new Proxy({ then: 3, n: 7 }, {
            getPrototypeOf(obj) { obj.n = 99; return Object.prototype; },
            get(obj, name) { console.log(name); return obj[name]; }
        });
    }"#,
    );
    let sig = result(record(&[("n", Shape::Number), ("then", Shape::Number)]));
    let actual = engine
        .call_stateless(&module, "run", &[], Some(&sig))
        .unwrap();
    assert_eq!(
        actual.console_lines,
        ["[log] then", "[log] n", "[log] then"]
    );
    assert_eq!(
        Value::from_bytes(&actual.value_bytes).unwrap(),
        Value::record(vec![Value::Number(7.0), Value::Number(3.0)])
    );
}

#[test]
fn a_throwing_list_index_refuses_by_path_and_stops_before_the_next_index() {
    for (wrapped, first, element, path) in [
        (false, "1", Shape::Number, "$[1]"),
        (false, "{ n: 1 }", record(&[("n", Shape::Number)]), "$[1]"),
        (true, "1", Shape::Number, "$.rows[1]"),
    ] {
        let body = if wrapped {
            "return { rows };"
        } else {
            "return rows;"
        };
        let (mut engine, module) = fixture(&format!(
            r#"
            function run() {{
                const rows = [{first}, 2, 3];
                Object.defineProperty(rows, '1', {{ get() {{ throw new Error('index'); }} }});
                Object.defineProperty(rows, '2', {{ get() {{ console.log('too far'); return 3; }} }});
                {body}
            }}"#
        ));
        let list = Shape::List(Box::new(element));
        let shape = if wrapped {
            record(&[("rows", list)])
        } else {
            list
        };
        let mut refusal = None;
        let actual = engine
            .call_with_shape_refusal(&module, "run", &[], Some(&result(shape)), |why| {
                refusal = Some(why);
                Ok(Vec::new())
            })
            .unwrap();
        let refusal = refusal.unwrap();
        assert!(
            refusal.starts_with(path) && refusal.contains("index"),
            "{refusal:?}"
        );
        assert!(actual.value_bytes.is_empty());
        assert!(actual.console_lines.is_empty());
    }
}

#[test]
fn native_recordless_reply_tags_are_checked_before_the_export_runs() {
    use exact_hermes_sys::{
        exact_hermes_call_export, exact_hermes_create, exact_hermes_destroy, exact_hermes_eval_hbc,
        ExactBytesOut, ExactHostCallbacks, EXACT_HERMES_INTERNAL_ERROR, EXACT_HERMES_OK,
        EXACT_WIRE_F64, EXACT_WIRE_RECORD,
    };
    use std::ffi::c_char;
    let mut error = [0; 256];
    let (_, module) = fixture("let calls = 0; function run() { return ++calls; }");
    let rt = unsafe {
        exact_hermes_create(
            16 * 1024 * 1024,
            true,
            false,
            ExactHostCallbacks {
                ctx: std::ptr::null_mut(),
                console_fn: None,
                diagnostic_fn: None,
                random_bytes_fn: None,
                random_uuid_fn: None,
                sha_digest_fn: None,
                url_parse_fn: None,
            },
            std::ptr::null(),
            0,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert!(!rt.is_null());
    assert_eq!(
        unsafe {
            exact_hermes_eval_hbc(
                rt,
                module.bytes.as_ptr(),
                module.bytes.len(),
                c"tags.js".as_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        },
        EXACT_HERMES_OK
    );
    let call = |export: &[u8], tags: &[u8; 65], out: &mut ExactBytesOut, err: &mut [c_char]| unsafe {
        exact_hermes_call_export(
            rt,
            export.as_ptr(),
            export.len(),
            [0; 4].as_ptr(),
            4,
            tags.as_ptr(),
            out,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    let mut out = ExactBytesOut::default();
    let mut tags = [u8::MAX; 65];
    tags[0] = EXACT_WIRE_RECORD;
    let reply = call(b"run", &tags, &mut out, &mut error);
    let detail = unsafe { std::ffi::CStr::from_ptr(error.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    tags[0] = EXACT_WIRE_F64;
    let count = call(b"run", &tags, &mut out, &mut error);
    assert!(unsafe { exact_hermes_destroy(rt) });
    assert_eq!(reply, EXACT_HERMES_INTERNAL_ERROR, "{detail}");
    assert_eq!(
        detail,
        "reply tags cannot declare a record; register a wire schema"
    );
    assert_eq!(count, EXACT_HERMES_OK);
    assert_eq!(
        out.as_slice(),
        &[&[EXACT_WIRE_F64][..], &1.0f64.to_le_bytes()].concat()
    );
}

#[test]
fn duplicate_fields_refuse_the_signature_before_javascript_runs() {
    let duplicate = record(&[("n", Shape::Number), ("n", Shape::Bool)]);
    for signature in [
        result(Shape::List(Box::new(duplicate.clone()))),
        CallSignature {
            args: vec![duplicate],
            result: None,
        },
    ] {
        assert_eq!(
            call(
                "function run() { throw 'export ran'; }",
                &[],
                Some(&signature)
            )
            .unwrap_err(),
            RuntimeFault::BadArguments {
                detail: "duplicate record field \"n\"".into()
            }
        );
    }
}

#[test]
fn quoted_refusals_distinguish_path_syntax_in_field_names() {
    let sig = result(record(&[(r#"a.b[0]"\"#, Shape::Number)]));
    let (mut engine, module) = fixture(r#"function run() { return { "a.b[0]\"\\": false }; }"#);
    let mut refusal = None;
    let actual = engine
        .call_with_shape_refusal(&module, "run", &[], Some(&sig), |why| {
            refusal = Some(why);
            Ok(Vec::new())
        })
        .unwrap();
    assert!(actual.value_bytes.is_empty());
    assert_eq!(
        refusal.as_deref(),
        Some(r#"$["a.b[0]\"\\"]: expected number"#)
    );
    let fault = engine
        .call_stateless(&module, "run", &[], Some(&sig))
        .unwrap_err();
    assert_eq!(
        fault,
        RuntimeFault::RuntimeError {
            detail: r#"$["a.b[0]\"\\"]: expected number"#.into()
        }
    );
}

#[test]
fn the_shape_refusal_callback_preserves_literal_control_bytes() {
    let sig = result(record(&[("a\0b\nc\t", Shape::Number)]));
    let (mut engine, module) = fixture(r#"function run() { return { "a\0b\nc\t": false }; }"#);
    let mut refusal = None;
    engine
        .call_with_shape_refusal(&module, "run", &[], Some(&sig), |why| {
            refusal = Some(why);
            Ok(Vec::new())
        })
        .unwrap();
    assert_eq!(
        refusal.as_deref(),
        Some("$[\"a\0b\nc\t\"]: expected number")
    );
}

#[test]
fn argument_paths_distinguish_literal_and_nested_fields() {
    for (shape, argument, path) in [
        (
            record(&[("a.b", Shape::Number)]),
            Value::record(vec![Value::Bool(false)]),
            r#"$[0]["a.b"]"#,
        ),
        (
            record(&[("a", record(&[("b", Shape::Number)]))]),
            Value::record(vec![Value::record(vec![Value::Bool(false)])]),
            "$[0].a.b",
        ),
    ] {
        let sig = CallSignature {
            args: vec![shape],
            result: None,
        };
        let fault = call(
            "function run() { throw 'export ran'; }",
            &[argument],
            Some(&sig),
        );
        assert_eq!(
            fault,
            Err(RuntimeFault::BadArguments {
                detail: format!("{path}: expected Number")
            })
        );
    }
}

#[test]
fn a_callable_record_matches_the_named_road() {
    let source = "function run() { return Object.assign(() => {}, {n: 7}); }";
    let signature = result(record(&[("n", Shape::Number)]));
    let expected = Value::record(vec![Value::Number(7.0)]);
    assert_eq!(call(source, &[], None).unwrap(), expected);
    assert_eq!(call(source, &[], Some(&signature)).unwrap(), expected);
}

#[test]
fn cached_shape_depth_is_independent_of_field_order() {
    let short = Shape::List(Box::new(Shape::Number));
    let deep = (1..64).fold(short.clone(), |shape, _| Shape::List(Box::new(shape)));
    let (mut engine, module) = fixture("function run() { return { short: [], deep: [] }; }");
    let mut fields = [("short", short), ("deep", deep)];
    for _ in 0..2 {
        let actual = engine.call_stateless(&module, "run", &[], Some(&result(record(&fields))));
        assert_eq!(
            actual,
            Err(RuntimeFault::BadArguments {
                detail: "a wire shape nests deeper than 64".into()
            })
        );
        fields.reverse();
    }
}

#[test]
fn oversized_extra_keys_leave_room_for_the_warning_and_omissions() {
    let key = "x".repeat(64);
    let (mut engine, module) = fixture(
        "function run() { return [{n: 1, ['x'.repeat(131072)]: 2}, {n: 2, ['y'.repeat(131072)]: 3}, {n: 3, ['z'.repeat(131072)]: 4}, ...Array.from({length: 20}, (_, i) => ({n: i, ['p'.repeat(128) + i]: 1}))]; }",
    );
    let sig = result(Shape::List(Box::new(record(&[("n", Shape::Number)]))));
    let warnings = diagnostics(&mut engine);
    let outcome = engine
        .call_stateless(&module, "run", &[], Some(&sig))
        .unwrap();
    let expected = [1, 2, 3]
        .into_iter()
        .chain(0..20)
        .map(|n| Value::record(vec![Value::Number(f64::from(n))]))
        .collect();
    assert_eq!(
        Value::from_bytes(&outcome.value_bytes).unwrap(),
        Value::list(expected)
    );
    if cfg!(debug_assertions) {
        let warning = warnings.lock().unwrap().join("\n");
        assert!(
            warning.len() <= 1024,
            "warning length was {}",
            warning.len()
        );
        assert!(
            warning.contains(&key) && !warning.contains(&"x".repeat(65)),
            "{warning:?}"
        );
        assert!(
            warning.contains("more undeclared record fields"),
            "{warning:?}"
        );
        let previews = warning.split('`').skip(1).step_by(2).count();
        assert!(
            warning.ends_with(&format!(
                "; {} more undeclared record fields",
                23 - previews
            )),
            "{warning:?}"
        );
    } else {
        assert!(warnings.lock().unwrap().is_empty());
    }
}

#[test]
fn diagnostic_keys_share_the_conversion_deadline() {
    let (_, module) = fixture(
        r#"function run() {
        return new Proxy({ n: 1 }, { ownKeys() { while (true) {} } });
    }"#,
    );
    let mut engine = HermesEngine::new(exact_js_api::EngineConfig {
        runaway_timeout_ms: 200,
        ..Default::default()
    })
    .unwrap();
    let warnings = diagnostics(&mut engine);
    let actual = engine.call_with_shape_refusal(
        &module,
        "run",
        &[],
        Some(&result(record(&[("n", Shape::Number)]))),
        |why| panic!("diagnostic timeout became a shape refusal: {why}"),
    );
    if cfg!(debug_assertions) {
        assert_eq!(
            actual.unwrap_err(),
            RuntimeFault::TurnTimeout { timeout_ms: 200 }
        );
        assert!(engine.is_retired());
    } else {
        assert_eq!(
            Value::from_bytes(&actual.unwrap().value_bytes).unwrap(),
            Value::record(vec![Value::Number(1.0)])
        );
    }
    assert_eq!(engine.live_vm_count(), 0);
    assert!(warnings.lock().unwrap().is_empty());
}

#[test]
fn only_the_first_32_converted_records_are_inspected() {
    let (_, module) = fixture(
        r#"function run() {
        const rows = new Array(96);
        for (let i = 0; i < rows.length; i++) {
            Object.defineProperty(rows, i, { get() {
                const row = { n: i, ['extra' + i]: true };
                if (i < 32) return row;
                return new Proxy(row, { ownKeys() { while (true) {} } });
            } });
        }
        return rows;
    }"#,
    );
    let mut engine = HermesEngine::new(exact_js_api::EngineConfig {
        memory_limit_bytes: 8 * 1024 * 1024,
        runaway_timeout_ms: 500,
        ..Default::default()
    })
    .unwrap();
    let sig = result(Shape::List(Box::new(record(&[("n", Shape::Number)]))));
    let warnings = diagnostics(&mut engine);
    let actual = engine
        .call_stateless(&module, "run", &[], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&actual.value_bytes).unwrap(),
        Value::list(
            (0..96)
                .map(|i| Value::record(vec![Value::Number(f64::from(i))]))
                .collect()
        )
    );
    #[cfg(debug_assertions)]
    {
        let names = (0..16).map(|i| format!("`extra{i}`")).collect::<Vec<_>>();
        let expected = format!(
            "[warn] undeclared record field {}; 16 more undeclared record fields; 64 records not inspected",
            names.join(", ")
        );
        assert_eq!(*warnings.lock().unwrap(), [expected]);
    }
    #[cfg(not(debug_assertions))]
    assert!(warnings.lock().unwrap().is_empty());
}

#[cfg(debug_assertions)]
#[path = "positional_wire/work.rs"]
mod work;
