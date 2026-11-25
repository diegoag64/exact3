use crate::{census::Census, prepare_checked, Build};
use exact_kernel::{Kernel, PropId};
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
                .map(str::to_owned)
        })
        .collect::<Vec<_>>())
}

fn view(runner: &Runner<()>, id: &str) -> exact_kernel::ViewId {
    let key = runner.kernel().find_first_by_test_id(id).unwrap();
    runner.kernel().node_by_key(key).unwrap().id
}

fn read_case(scratch: &Path, case: Case<'_>) -> Value {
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
    let publications: Vec<_> = [false, true]
        .into_iter()
        .map(|development| {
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
                Some(&checked(development)),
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
        .collect();
    json!({
        "name":case.name, "control":case.control, "event":case.browser_event, "reads":case.reads,
        "before":before, "after":after, "trusted":trusted, "runner":dispatch, "publications":publications,
    })
}

fn compare_in_browser(case: Case<'_>) {
    let scratch = tempfile::tempdir().unwrap();
    let record = read_case(scratch.path(), case);
    let input = scratch.path().join("cases.json");
    fs::write(&input, serde_json::to_vec(&[record]).unwrap()).unwrap();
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
