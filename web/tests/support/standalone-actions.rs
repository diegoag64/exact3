use crate::{census::Census, prepare_checked, Build};
use exact_kernel::{Dimension, Kernel, NodeType, PropId};
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, SlotsId};
use exact_runner::{Event, Runner};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

struct Case<'a> {
    name: &'a str,
    source: &'a str,
    control: &'a str,
    event: Option<Event>,
    plan: Option<fn(&mut PlanBuilder) -> Asm>,
    browser_event: Value,
    reads: &'a [&'a str],
}

fn press<'a>(name: &'a str, source: &'a str, reads: &'a [&'a str]) -> Case<'a> {
    Case {
        name,
        source,
        control: "run",
        event: Some(Event::Press),
        plan: None,
        browser_event: json!({"kind":"press"}),
        reads,
    }
}

fn observe(runner: &Runner<()>, ids: &[&str]) -> Value {
    json!(ids
        .iter()
        .map(|id| {
            let key = runner.kernel().find_first_by_test_id(id)?;
            let node = runner.kernel().node_by_key(key)?;
            node.props
                .str(PropId::Value)
                .or_else(|| node.props.str(PropId::Text))
                .or_else(|| (node.node_type == NodeType::TextInput).then_some(""))
                .map(str::to_owned)
        })
        .collect::<Vec<_>>())
}

fn view(runner: &Runner<()>, id: &str) -> exact_kernel::ViewId {
    let key = runner.kernel().find_first_by_test_id(id).unwrap();
    runner.kernel().node_by_key(key).unwrap().id
}

fn read_case(scratch: &Path, case: Case<'_>) -> Value {
    read_case_with(scratch, case, |plan| plan)
}

fn read_case_with(
    scratch: &Path,
    case: Case<'_>,
    specialize: impl Fn(exact_plan::Plan) -> exact_plan::Plan,
) -> Value {
    // The publisher compares canonical paths, and a temporary directory can sit behind a symbolic link.
    let app = scratch.canonicalize().unwrap().join(case.name);
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Standalone actions","app":{"id":"dev.exact.web.standalone-actions","name":"Standalone actions"}}"#,
    )
    .unwrap();
    fs::write(app.join("app.contract"), case.source).unwrap();
    let entry = app.join("app.contract");
    let checked = |development| {
        let (plan, map) =
            contract::compile_path_mapped_with_omissions(&entry, development).unwrap();
        let plan = specialize(plan);
        let Some(replace) = case.plan else {
            return (plan, map);
        };
        let action = exact_plan::ActionsId(0);
        let mut builder = PlanBuilder::from_plan(plan);
        let body = replace(&mut builder);
        let body = builder.code(body);
        builder.set_action_body(action, body);
        (builder.finish().unwrap(), map)
    };
    let (plan, _) = checked(true);
    let boot = || {
        Runner::boot(
            plan.clone(),
            (),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap()
    };
    let mut runner = boot();
    let before = observe(&runner, case.reads);
    let width = |runner: &Runner<()>| {
        case.browser_event["width"].as_str().map(|id| {
            let kernel = runner.kernel();
            let child = kernel.node(view(runner, id)).unwrap();
            let parent = kernel.node(child.parent.unwrap()).unwrap();
            let Dimension::Points(points) = parent.style.width else {
                panic!("the runner did not apply a fixed width");
            };
            format!("{points}px")
        })
    };
    let before_width = width(&runner);
    let trusted = (case.browser_event["kind"] == "longEdit").then(|| {
        let mut runner = boot();
        runner
            .dispatch(view(&runner, case.control), Event::Input("a".into()))
            .unwrap();
        observe(&runner, case.reads)
    });
    let dispatch = case.event.map_or_else(
        || "no committed input".into(),
        |event| match runner.dispatch(view(&runner, case.control), event) {
            Ok(_) => "accepted".into(),
            Err(error) => format!("{error:?}"),
        },
    );
    let after = observe(&runner, case.reads);
    let followup = case.browser_event["edits"].as_array().map(|edits| {
        for text in edits {
            runner
                .dispatch(
                    view(&runner, case.control),
                    Event::Input(text.as_str().unwrap().into()),
                )
                .unwrap();
        }
        observe(&runner, case.reads)
    });
    let width = before_width.map(|before| {
        json!({"child":case.browser_event["width"], "before":before, "after":width(&runner)})
    });
    let publish = |rebuild| {
        [false, true].map(|development| {
            let (plan, map) = checked(development);
            let plan = if rebuild {
                let mut builder = PlanBuilder::from_plan(plan.clone());
                for (index, slot) in plan.slots.iter().enumerate() {
                    use exact_plan::Value as Data;
                    let Some(value) = runner.slot(plan.str(slot.name)) else {
                        continue;
                    };
                    let mut init = Asm::new();
                    match value {
                        Data::Number(number) => init.number(*number),
                        Data::Bool(flag) => init.bool(*flag),
                        value => init.str(builder.str(value.as_str().expect("scalar fixture"))),
                    };
                    let init = builder.code(init);
                    builder.set_slot_init(SlotsId(index as u32), init);
                }
                builder.finish().unwrap()
            } else {
                plan
            };
            let out = app.join(if development {
                "development"
            } else {
                "release"
            });
            let result = prepare_checked(
                &Build {
                    app: app.clone(),
                    out,
                    development,
                    fragment: None,
                },
                &mut Census::default(),
                Some(&(plan, map)),
            );
            match result {
                Ok(page) => {
                    json!({"html":std::str::from_utf8(&page.files["index.html"]).unwrap()})
                }
                Err(errors) => {
                    json!({"refusal":errors.iter().map(|d| &d.message).collect::<Vec<_>>()})
                }
            }
        })
    };
    let publications = publish(false);
    let rebuilt = (followup.as_ref().unwrap_or(&after) != &before).then(|| publish(true));
    json!({
        "name":case.name, "control":case.control, "event":case.browser_event, "reads":case.reads,
        "before":before, "after":after, "trusted":trusted, "runner":dispatch, "publications":publications,
        "followup":followup, "width":width, "rebuilt":rebuilt,
    })
}

fn compare_in_browser(case: Case<'_>) {
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), case);
    compare_records(scratch.path(), &[record]);
}

fn compare_records(scratch: &Path, records: &[Value]) {
    let input = scratch.join("cases.json");
    fs::write(&input, serde_json::to_vec(records).unwrap()).unwrap();
    let browser = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/standalone-actions.mjs");
    let status = Command::new("bun")
        .arg(browser)
        .arg(input)
        .status()
        .unwrap();
    assert!(status.success(), "standalone action comparison failed");
}

const STRING_WRITES: &str = r#"component App
  state a = ""
  state b = ""
  action run
    a = "x"
    b = ""
  view
    main
      button press=run testId="run"
        text "Run"
      text b testId="b"
"#;

fn snapshot_read() -> Case<'static> {
    let authored = STRING_WRITES.replace(r#"    b = """#, "    b = a");
    let error = contract::compile(&authored).unwrap_err();
    assert_eq!(error.id, "analyze-read-after-assign");
    Case {
        plan: Some(|b| {
            let mut body = Asm::new();
            body.str(b.str("x"))
                .store_slot(SlotsId(0))
                .load_slot(SlotsId(0))
                .store_slot(SlotsId(1));
            body
        }),
        ..press("snapshot_read", STRING_WRITES, &["b"])
    }
}

fn identity_write() -> Case<'static> {
    press(
        "identity_write",
        r#"component App
  state a = 1
  state b = 0
  action run
    a = a
    b = a
  view
    main
      button press=run testId="run"
        text "Run"
      text a.toString() testId="a"
      text b.toString() testId="b"
"#,
        &["a", "b"],
    )
}

fn negative_argument() -> Case<'static> {
    Case {
        name: "negative_argument",
        source: r#"component App
  state n = 0
  action adjust(step: number)
    n = n >= 0 ? n - step : 0
  view
    main
      input submit=adjust("x".indexOf("!")) aria-label="Adjust" testId="run"
      text n.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

const NUMERIC_WRITE: &str = r#"component App
  state output = 0
  action run
    output = 3
  view
    main
      button press=run testId="run"
        text "Run"
      text output.toString() testId="out"
"#;

fn branch_operand() -> Case<'static> {
    Case {
        plan: Some(|_| {
            let mut body = Asm::new();
            let no = body.label();
            let end = body.label();
            body.number(2.0)
                .bool(false)
                .jump_if_false(no)
                .simple(Opcode::Neg)
                .number(0.0)
                .jump(end)
                .place(no)
                .number(0.0)
                .place(end)
                .simple(Opcode::Add)
                .store_slot(SlotsId(0));
            body
        }),
        ..press("branch_operand", NUMERIC_WRITE, &["out"])
    }
}

fn branch_local() -> Case<'static> {
    Case {
        plan: Some(|b| {
            let mut body = Asm::new();
            let no = body.label();
            let end = body.label();
            let empty = b.str("");
            body.bool(true)
                .jump_if_false(no)
                .str(b.str("yes"))
                .bind_local()
                .str(empty)
                .jump(end)
                .place(no)
                .str(b.str("no"))
                .bind_local()
                .str(empty)
                .place(end)
                .load_local(0)
                .simple(Opcode::Concat)
                .drop_local()
                .store_slot(SlotsId(0));
            body
        }),
        ..press("branch_local", STRING_BRANCH, &["out"])
    }
}

fn option_argument() -> Case<'static> {
    press(
        "option_argument",
        r#"component App
  state n = 0
  state flag = false
  action run(p: option<number>)
    flag = p != p
  view
    main
      button press=run(some(n / n)) testId="run"
        text "Run"
      text flag.toString() testId="out"
"#,
        &["out"],
    )
}

fn unused_local() -> Case<'static> {
    let huge = "a".repeat((1 << 25) + 1);
    Case {
        name: "unused_local",
        source: r#"component App
  state done = false
  action edit(value: string)
    let size = (value + value).length
    done = true
  view
    main
      input input=edit aria-label="Edit" testId="run"
      text done.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Input(huge.into())),
        plan: None,
        browser_event: json!({"kind":"longEdit","length":(1 << 25) + 1}),
        reads: &["out"],
    }
}

fn refused_edit() -> Case<'static> {
    Case {
        name: "refused_edit",
        source: r#"component App
  state word = ""
  state n = 1
  action edit(value: string)
    word = value
    n = 1 / value.indexOf("a")
  view
    main
      input value=word input=edit aria-label="Word" testId="draft"
      text word testId="out"
      text n.toString() testId="n"
"#,
        control: "draft",
        event: Some(Event::Input("a".into())),
        plan: None,
        browser_event: json!({"kind":"edit","value":"a"}),
        reads: &["draft", "out", "n"],
    }
}

fn option_derive() -> Case<'static> {
    Case {
        name: "option_derive",
        source: r#"component App
  state n = 1
  derive ratio = some(1 / n)
  action submit
    n = n == 1 ? 0 : 1
  view
    main
      input submit=submit aria-label="Submit" testId="run"
      text (ratio == some(1)).toString() testId="out"
      text n.toString() testId="n"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out", "n"],
    }
}

fn derive_guard() -> Case<'static> {
    press(
        "derive_guard",
        r#"component App
  state n = 0
  state word = "x"
  derive product = n * word.length
  action run
    n = 1
  view
    main
      button press=run testId="run"
        text "Run"
      text n.toString() testId="out"
"#,
        &["out"],
    )
}

fn hidden_handler() -> Case<'static> {
    Case {
        name: "hidden_handler",
        source: r#"component App
  state flag = false
  action flip
    flag = not flag
  view
    main
      input submit=flip aria-label="Toggle" testId="run"
      if false
        button press=flip testId="hidden"
          text "Toggle"
      text flag.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["hidden", "out"],
    }
}

fn single_submit() -> Case<'static> {
    Case {
        name: "single_submit",
        source: r#"component App
  state name = ""
  action send
    name = "ok"
  view
    main
      input submit=send aria-label="Name" testId="run"
      text name testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

fn composition_cancel() -> Case<'static> {
    Case {
        name: "composition_cancel",
        source: r#"component App
  state draft = ""
  state count = 0
  state sent = false
  action edit(value: string)
    draft = value
    count = count + 1
  action submit
    sent = not sent
  view
    main
      input value=draft input=edit aria-label="Draft" testId="draft"
      input submit=submit aria-label="Submit" testId="run"
      text count.toString() testId="count"
      text sent.toString() testId="sent"
"#,
        control: "draft",
        event: None,
        plan: None,
        browser_event: json!({"kind":"cancel"}),
        reads: &["draft", "count", "sent"],
    }
}

fn scoped_submit() -> Case<'static> {
    Case {
        name: "scoped_submit",
        source: r#"fn twice(x: string): string = x + x
component App
  state s = " a "
  action submit
    let t = twice(s.trim())
    s = t
  view
    main
      input submit=submit aria-label="Submit" testId="run"
      text s testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

#[test]
#[ignore = "Chrome compares the scoped submit and a finite bound length in both publications."]
fn standalone_action_scopes_a_submit_local_with_a_bound_length() {
    let case = Case {
        name: "scoped_submit_with_bound_length",
        source: r#"fn length(x: string): string = (x + x) + "px"
component App
  state s = " 1 "
  action submit
    let t = length(s == " 1 " ? "2" : "3")
    s = t
  view
    main
      input submit=submit aria-label="Submit" testId="run"
      box width=length(s == " 1 " ? "2" : "3")
        text s testId="out"
"#,
        browser_event: json!({"kind":"submit","width":"out"}),
        ..scoped_submit()
    };
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), case);
    assert_eq!(record["runner"], "accepted");
    assert_eq!(
        record["width"],
        json!({"child":"out","before":"22px","after":"33px"})
    );
    compare_records(scratch.path(), &[record]);
}

fn hidden_numeric_capture() -> Case<'static> {
    press(
        "hidden_numeric_capture",
        r#"component App
  state d = 0
  view
    main
      Capture(p=1 / d)
component Capture
  props
    p: number
  state output = ""
  action run
    output = p.toString()
  view
    column
      button press=run testId="run"
        text "Run"
      text output testId="out"
"#,
        &["out"],
    )
}

fn direct_concat_limit() -> Case<'static> {
    let length = (1 << 25) + 1;
    Case {
        name: "direct_concat_limit",
        source: r#"component App
  state n = 0
  action edit(v: string)
    n = (v + v).length
  view
    main
      input input=edit aria-label="Edit" testId="run"
      text n.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Input("a".repeat(length).into())),
        plan: None,
        browser_event: json!({"kind":"longEdit","length":length}),
        reads: &["out"],
    }
}

fn refused_derive_edit() -> Case<'static> {
    Case {
        name: "refused_derive_edit",
        source: r#"component App
  state word = ""
  derive inverse = 1 / word.indexOf("!")
  action edit(v: string)
    word = v
  action submit
    word = word.trim()
  view
    main
      input value=word input=edit aria-label="Word" testId="run"
      input submit=submit aria-label="Submit"
      text inverse.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Input("!".into())),
        plan: None,
        browser_event: json!({"kind":"edit","value":"!","edits":["ok"]}),
        reads: &["run", "out"],
    }
}

fn input_only_cancel() -> Case<'static> {
    Case {
        name: "input_only_cancel",
        source: r#"component App
  state draft = ""
  state count = 0
  action edit(v: string)
    draft = v
    count = count + (v == "" ? 1 : 0)
  view
    main
      input value=draft input=edit aria-label="Draft" testId="run"
      text count.toString() testId="out"
"#,
        control: "run",
        event: None,
        plan: None,
        browser_event: json!({"kind":"cancel","edits":["a",""]}),
        reads: &["run", "out"],
    }
}

fn unbound_input_cancel() -> Case<'static> {
    Case {
        name: "unbound_input_cancel",
        source: r#"component App
  state count = 0
  action edit(v: string)
    count = count + (v == "" ? 1 : 0)
  view
    main
      input input=edit aria-label="Draft" testId="run"
      text count.toString() testId="out"
"#,
        ..input_only_cancel()
    }
}

fn unread_derive() -> Case<'static> {
    Case {
        name: "unread_derive",
        source: r#"component App
  state n = 1
  derive limit = floor(1 / n)
  action toggle
    n = n == 1 ? 0 : 1
  view
    main
      input submit=toggle aria-label="Toggle" testId="run"
      text n.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit"}),
        reads: &["out"],
    }
}

#[test]
#[ignore = "Chrome compares the compact form when a baked arm owns an unread derive."]
fn standalone_action_ignores_an_unread_derive_in_an_unreachable_arm() {
    let case = Case {
        name: "unreachable_derive",
        source: r#"shape GuardAnswer
  visible: bool

component App
  resource guard = visibility() as shape GuardAnswer
  state n = 1
  derive limit = floor(1 / n)
  action toggle
    n = n == 1 ? 0 : 1
  view
    main
      input submit=toggle aria-label="Toggle" testId="run"
      if guard.visible
        text "Unreachable" testId="hidden"
      text n.toString() testId="out"
"#,
        reads: &["hidden", "out"],
        ..unread_derive()
    };
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case_with(scratch.path(), case, |plan| {
        use exact_plan::{DerivesId, Value};
        let mut builder = PlanBuilder::from_plan(plan);
        let arm = builder.plan().regions[0].arms.iter().next().unwrap();
        builder.set_derive_unsettled(DerivesId(0), Some(arm));
        let plan = builder.finish().unwrap();
        let entry = crate::RustBakeEntry::new(&plan).unwrap();
        let baked = entry
            .evaluate(|_| {
                Ok(Value::record(vec![
                    Value::list(vec![Value::list(vec![Value::str("visible")])]),
                    Value::record(vec![Value::Bool(false)]),
                ]))
            })
            .unwrap();
        let mut folded = entry.fold(baked).unwrap();
        folded.sources.clear();
        let plan = crate::plan::Plan::new(&folded);
        assert!(!plan.baked_arm(arm));
        assert_eq!(plan.derives[0].owner, Some(arm));
        assert!(crate::active::form(&plan), "keep the compact form writer");
        assert!(!crate::resource::live(&plan, false));
        folded
    });
    assert_eq!(record["runner"], "accepted");
    assert_eq!(record["after"], json!([null, "0"]));
    compare_records(scratch.path(), &[record]);
}

fn repeated_fixed_width() -> Case<'static> {
    Case {
        name: "repeated_fixed_width",
        source: r#"component App
  state w = "12px"
  state flag = false
  action toggle
    flag = not flag
  view
    main
      for i in [0] key=i
        box width=w
          text "Box" testId="box"
      input submit=toggle aria-label="Toggle" testId="run"
      text flag.toString() testId="out"
"#,
        control: "run",
        event: Some(Event::Submit),
        plan: None,
        browser_event: json!({"kind":"submit","width":"box"}),
        reads: &["box", "out"],
    }
}

fn old_numeric_argument() -> Case<'static> {
    press(
        "old_numeric_argument",
        r#"component App
  state n = 0
  action set(p: number)
    n = p
  view
    main
      button press=set(n + 1) testId="run"
        text "Set"
      text n.toString() testId="out"
"#,
        &["out"],
    )
}

const STRING_BRANCH: &str = r#"component App
  state output = ""
  action run
    output = "start"
  view
    main
      button press=run testId="run"
        text "Run"
      text output testId="out"
"#;

macro_rules! browser_case {
    ($test:ident, $case:ident, $reason:literal) => {
        #[test]
        #[ignore = $reason]
        fn $test() {
            compare_in_browser($case());
        }
    };
}

browser_case!(
    standalone_action_reads_the_turn_snapshot,
    snapshot_read,
    "Chrome applies the runner's turn snapshot in both publications."
);
browser_case!(
    standalone_action_self_assignment_preserves_value,
    identity_write,
    "Chrome retains the value of a self-assigned slot in both publications."
);
browser_case!(
    standalone_action_subtracts_folded_negative_argument,
    negative_argument,
    "Chrome executes subtraction of a folded negative argument in both publications."
);
browser_case!(
    standalone_action_keeps_each_arms_operand_stack,
    branch_operand,
    "Chrome applies the runner's operand-stack join in both publications."
);
browser_case!(
    standalone_action_keeps_each_arms_live_locals,
    branch_local,
    "Chrome applies the runner's local join in both publications."
);
browser_case!(
    standalone_action_validates_option_arguments,
    option_argument,
    "Chrome compares refusal of an invalid option argument with the runner."
);
browser_case!(standalone_action_validates_unused_local_evaluation, unused_local, "Chrome compares refusal of an oversized unused local with the runner, alongside trusted input.");
browser_case!(
    standalone_action_restores_refused_edit,
    refused_edit,
    "Chrome compares the settled value of a refused edit with the runner."
);
browser_case!(
    standalone_action_settles_option_derives_before_writing,
    option_derive,
    "Chrome compares rollback after an invalid option derive with the runner."
);
browser_case!(
    standalone_action_declares_guard_dependencies,
    derive_guard,
    "Chrome runs the derive guard with its declared dependencies."
);
browser_case!(
    standalone_action_omits_handlers_in_static_false_arms,
    hidden_handler,
    "Chrome compares live submission beside a statically absent handler with the runner."
);
browser_case!(
    standalone_action_submits_a_single_handler,
    single_submit,
    "Chrome Enter delivery through the native submit path requires a browser."
);
browser_case!(
    standalone_action_cancelling_composition_delivers_no_edit,
    composition_cancel,
    "Chrome IME cancellation delivers no runner event and requires a browser."
);
browser_case!(
    standalone_action_scopes_checks_in_a_submit_local,
    scoped_submit,
    "Chrome compares a checked function argument scoped inside a submit local."
);
browser_case!(
    standalone_action_accepts_a_nonfinite_hidden_capture,
    hidden_numeric_capture,
    "Chrome compares a compiler capture that retains the runner's infinity."
);
browser_case!(
    standalone_action_checks_concat_in_a_direct_assignment,
    direct_concat_limit,
    "Chrome compares the 64 MiB concatenation limit inside a direct assignment."
);
browser_case!(
    standalone_action_restores_the_field_after_a_derive_refuses,
    refused_derive_edit,
    "Chrome compares rollback of a field whose dependent derive refused."
);
browser_case!(
    standalone_action_input_only_cancel_delivers_no_edit,
    unbound_input_cancel,
    "Chrome cancels IME on a page with only an input handler."
);
browser_case!(
    standalone_action_checks_an_unread_derive_before_commit,
    unread_derive,
    "Chrome compares an unread derive that refuses the turn."
);
browser_case!(
    standalone_action_accepts_a_fixed_width_in_a_repeated_row,
    repeated_fixed_width,
    "Chrome compares a repeated fixed width beside a live submit handler."
);
browser_case!(
    standalone_action_commits_an_authored_numeric_argument,
    old_numeric_argument,
    "Chrome compares the previously admitted numeric argument in both publications."
);

fn emitted_script(publication: &Value) -> &str {
    let html = publication["html"]
        .as_str()
        .unwrap_or_else(|| panic!("publication refused: {publication}"));
    let (_, tail) = html.split_once("<script>").expect("inline action script");
    let (script, _) = tail.split_once("</script>").expect("closed action script");
    script
}

fn recorded_once(script: &str, fragment: &str) -> bool {
    script.matches(fragment).count() == 1
}

#[test]
#[ignore = "Chrome counts settlement writes on compact forms and input-only pages."]
fn standalone_action_settlement_work_follows_the_edited_field() {
    let scratch = tempfile::tempdir().unwrap();
    let mut records = vec![];
    // One attempted edit visits its own field. A refusal can restore that
    // field once. Release skips the write when a cancelled composition has
    // already restored its value. The development row patcher restores it
    // explicitly once. Neither writes another field or a retained text.
    for count in [8, 64] {
        for (mut case, field_writes) in [(refused_derive_edit(), 1), (input_only_cancel(), 0)] {
            let name = format!("{}_{count}", case.name);
            let mut source = case.source.to_owned();
            let state = if field_writes == 1 { "word" } else { "draft" };
            for index in 0..count {
                source.push_str(&format!("      text {state} testId=\"retained-{index}\"\n"));
            }
            if field_writes == 0 {
                source.push_str("      text \"node.value=node.model;\" testId=\"marker\"\n");
                case.reads = &["run", "out", "marker"];
            }
            case.name = &name;
            case.source = &source;
            case.browser_event["writes"] = json!([field_writes, 1]);
            let record = read_case(scratch.path(), case);
            if count == 64 && field_writes == 1 {
                let mut seeded = record.clone();
                seeded["name"] = json!("redundant_settlement_write");
                seeded["event"]["seed"] = json!(true);
                seeded["publications"].as_array_mut().unwrap().truncate(1);
                let publication = &mut seeded["publications"][0]["html"];
                let anchor = "n1.ending=false;if(!n1.composing&&n1.value!==s0)n1.value=s0;return;";
                *publication = json!(crate::events::replace_once(
                    publication.as_str().unwrap(),
                    anchor,
                    &anchor.replace("n1.value=s0;return;", "{n1.value=s0;n1.value=s0;}return;"),
                )
                .unwrap());
                records.push(seeded);
            }
            records.push(record);
        }
    }
    compare_records(scratch.path(), &records);
}

#[test]
fn standalone_action_keeps_the_existing_numeric_argument_script() {
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), old_numeric_argument());
    assert_eq!(record["after"], json!(["1"]));
    assert_eq!(
        emitted_script(&record["publications"][0]),
        concat!(
            "(()=>{const r=document.currentScript.parentElement;let s0=0;",
            "const n1=r.querySelector('[data-x=\"1\"]');",
            "const n3=r.querySelector('[data-x=\"3\"]');",
            "n1.onclick=e=>{e.stopPropagation();const v0=(s0+1);",
            "if(!isFinite(v0))return;s0=v0;",
            "n3.firstChild.data=String(s0);};})();"
        )
    );
}

const FOLDED_NEGATIVE: &str = "((s0>=0)?(s0-(-1)):0)";
const OPERAND_JOIN: &str = "((false?(-2):2)+(false?0:0))";
const OPTION_CHECK: &str = "if(!isFinite((s0/s0)))return;s1=((s0/s0)!==(s0/s0));";

#[test]
fn standalone_actions_match_recorded_turns() {
    let scratch = tempfile::tempdir().unwrap();
    let accepted = "accepted";
    for (fixture, verdict, before, after, release, development) in [
        (
            snapshot_read as fn() -> Case<'static>, accepted, json!([""]), json!([""]),
            r#"const v0="x";const v1=s0;s0=v0;s1=v1;"#,
            r#"turn(()=>{write(0,"x");write(1,s0);})"#,
        ),
        (
            identity_write, accepted, json!(["1", "0"]), json!(["1", "1"]),
            "s0=s0;s1=s0;", "turn(()=>{write(0,s0);write(1,s0);})",
        ),
        (
            negative_argument, accepted, json!(["0"]), json!(["1"]),
            FOLDED_NEGATIVE,
            r#"((p0)=>{write(0,finite(((s0>=0)?(s0-p0):0),"n"));})(-1);"#,
        ),
        (
            branch_operand, accepted, json!(["0"]), json!(["2"]),
            OPERAND_JOIN, OPERAND_JOIN,
        ),
        (
            branch_local, accepted, json!([""]), json!(["yes"]),
            r#"((true?"":"")+(true?"yes":"no"))"#, r#"((true?"":"")+(true?"yes":"no"))"#,
        ),
        (
            option_argument, r#"NonFiniteValue { name: "p" }"#, json!(["false"]), json!(["false"]),
            OPTION_CHECK,
            r#"((p0)=>{write(1,finite((!equal(p0,p0)),"flag"));})(finite((s0/s0),"p"));"#,
        ),
        (
            unused_local, r#"Trap(StringTooLong { pc: 6 }) in action "edit": past the 64 MiB a string may hold"#,
            json!(["false"]), json!(["false"]),
            "if(!$fits(e.target.value,e.target.value,67108864))return;s0=true;",
            "if(!($fits(p0,p0,67108864)))throw Error('StringTooLong');write(0,true);",
        ),
        (
            refused_edit, r#"NonFiniteValue { name: "n" }"#, json!(["","","1"]), json!(["","","1"]),
            "if(!isFinite(v1)){n1.ending=false;if(!n1.composing&&n1.value!==s0)n1.value=s0;return;}s0=v0;s1=v1;",
            "})==='CommitRefused'){const n=e.target;if(n.model!==undefined&&!n.composing&&!n._eventComposing&&n.value!==n.model)n.value=n.model;",
        ),
        (
            option_derive, r#"NonFiniteValue { name: "ratio" }"#, json!(["true","1"]), json!(["true","1"]),
            "if(!isFinite((1/v0)))return;s0=v0;",
            r#"finite((1/s0),"ratio")"#,
        ),
        (
            derive_guard, accepted, json!(["0"]), json!(["1"]),
            "const v0=1;if(!isFinite((v0*s1.length)))return;s0=v0;",
            "derived(0,k,[s0,s1],",
        ),
        (
            hidden_handler, accepted, json!([null,"false"]), json!([null,"true"]),
            "...(false?[{tag:'button',key:'n2'+k", "...(false?[{tag:'button',key:'n2'+k",
        ),
        (
            single_submit, accepted, json!([""]), json!(["ok"]),
            r#"event:["submit","Form"]"#, r#"event:["submit","Form"]"#,
        ),
        (
            composition_cancel, "no committed input", json!(["","0","false"]), json!(["","0","false"]),
            "if(e.type==='compositionend'&&e.data===''&&n1.value===n1.beforeComposition){if(!n1.composing&&n1.value!==s0)n1.value=s0;return;}",
            "if(e.data===''){node.value=node.model;}else node._door(e);",
        ),
    ] {
        let record = read_case(scratch.path(), fixture());
        let name = &record["name"];
        assert_eq!(record["runner"], verdict, "{name}");
        assert_eq!(record["before"], before, "{name} before the event");
        assert_eq!(record["after"], after, "{name} after the event");
        for (index, (mode, expected)) in [("release", release), ("development", development)]
            .into_iter()
            .enumerate()
        {
            let script = emitted_script(&record["publications"][index]);
            assert!(
                recorded_once(script, expected),
                "{name} {mode} must emit {expected:?} exactly once"
            );
        }
    }
}

#[test]
fn seeded_standalone_emission_regressions_break_the_recorded_text() {
    let scratch = tempfile::tempdir().unwrap();
    for (fixture, expected, anchor, regression) in [
        (
            negative_argument as fn() -> Case<'static>,
            FOLDED_NEGATIVE,
            "s0-(-1)",
            "s0--1",
        ),
        (
            branch_operand,
            OPERAND_JOIN,
            "false?(-2):2",
            "false?(-2):(-2)",
        ),
        (
            option_argument,
            OPTION_CHECK,
            "if(!isFinite((s0/s0)))return;",
            "",
        ),
    ] {
        let record = read_case(scratch.path(), fixture());
        let script = emitted_script(&record["publications"][0]);
        assert!(recorded_once(script, expected));
        let seeded = crate::events::replace_once(script, anchor, regression).unwrap();
        assert!(!recorded_once(&seeded, expected), "{}", record["name"]);
        eprintln!("{}: refused a change to {expected:?}", record["name"]);
    }
}
