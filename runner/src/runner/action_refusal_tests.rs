//! Direct mounted binding refusals after action settlement.
use super::*;
use exact_kernel::Kernel;

fn compile(source: &str) -> exact_plan::Plan {
    let plan = contract::compile(source).unwrap();
    assert!(plan.derives.is_empty());
    plan
}

fn boot(source: &str) -> Runner<()> {
    Runner::boot(
        compile(source),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn view<D: DataSource>(runner: &Runner<D>, test_id: &str) -> exact_kernel::ViewId {
    let key = runner.kernel().find_by_test_id(test_id)[0];
    runner.kernel().node_by_key(key).unwrap().id
}

fn press(runner: &mut Runner<()>, test_id: &str) -> Result<(), RunnerError> {
    runner
        .dispatch(view(runner, test_id), Event::Press)
        .map(|_| ())
}

pub(super) fn mounted(error: RunnerError) {
    eprintln!("{error:?}");
    assert!(
        matches!(
            error,
            RunnerError::Instance(crate::instance::InstanceError::Evaluation {
                trap: crate::vm::Trap::RangeCount {
                    non_finite: true,
                    ..
                },
                ..
            })
        ),
        "expected a mounted binding refusal: {error:?}"
    );
}

const REFUSED_APPEARANCE: &str = r#"component App
  state n = 1
  action choose
    setScheme("light")
    setRootFontSize("125%")
  action zero
    n = 0
    setScheme("system")
    setRootFontSize(28)
    setScheme("dark")
    setRootFontSize(24)
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
      button "zero" press=zero testId="zero"
"#;

#[test]
fn take_held_leaves_appearance_as_it_was() {
    eprintln!(
        "checkpoint: {} B, action checkpoint: {} B",
        std::mem::size_of::<super::commit::Checkpoint>(),
        std::mem::size_of::<super::commit::ActionCheckpoint>()
    );
    let mut r = boot(REFUSED_APPEARANCE);
    r.hold_facts(Some((true, &[], true))).unwrap();
    let before = r.asked().clone();
    let root = r.root_font_size();
    let refused = press(&mut r, "zero").unwrap_err();
    mounted(refused);
    assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
    r.hold_facts(None).unwrap();
    let commands = r.take_commands();
    eprintln!(
        "take_held: before={before:?} after={:?} size={} commands={commands:?}",
        r.asked(),
        r.root_font_size()
    );
    assert_eq!(r.asked(), &before);
    assert_eq!(r.root_font_size(), root);
    assert!(commands.is_empty());
}

#[test]
fn take_held_releases_the_previously_accepted_appearance() {
    let mut r = boot(REFUSED_APPEARANCE);
    r.act("choose", vec![]).unwrap();
    let expected = r.take_commands();
    assert_eq!(expected.len(), 2);
    let before = r.asked().clone();

    r.hold_facts(Some((true, &[], true))).unwrap();
    assert_eq!(r.root_font_size(), 16.);
    mounted(press(&mut r, "zero").unwrap_err());
    assert_eq!(r.asked(), &before);
    assert_eq!(r.root_font_size(), 16.);
    assert!(r.take_commands().is_empty());

    r.hold_facts(None).unwrap();
    assert_eq!(r.root_font_size(), 20.);
    let released = r.take_commands();
    assert_eq!(released.len(), expected.len());
    for (released, expected) in released.iter().zip(expected) {
        assert_eq!(released.name, expected.name);
        assert_eq!(released.args, expected.args);
    }
}

#[test]
fn root_font_size_loop_restores_the_unheld_root_and_host_commands() {
    let mut r = boot(REFUSED_APPEARANCE);
    let root = r.root_font_size();
    let state = r.root_font;
    mounted(press(&mut r, "zero").unwrap_err());
    let commands = r.take_commands();
    eprintln!(
        "root font size loop: before={root} after={} state matches={} commands={commands:?}",
        r.root_font_size(),
        r.root_font == state
    );
    assert!(r.root_font == state);
    assert_eq!(r.root_font_size(), root);
    assert!(commands.is_empty());
    r.set_root_font_size(20.).unwrap();
    assert_eq!(r.root_font_size(), 20.);
}

#[test]
fn a_refused_tool_action_leaves_no_skipped_command_in_its_result() {
    let mut r = boot(
        r#"component App
  state n = 1
  action change(next: number)
    n = next
    focus("output")
  tool changeValue writes "Change the value" = change
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted" id="output"
"#,
    );
    for (args, outcome, skipped) in [
        (r#"{"next":0}"#, "failed", serde_json::json!([])),
        (r#"{"next":2}"#, "ok", serde_json::json!(["focus"])),
    ] {
        let id = r
            .call_tool(
                "changeValue",
                args,
                CallHow {
                    door: "agent".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let error = r.step_calls().1;
        let state = r.intents_state().unwrap();
        let calls = state["calls"].as_array().unwrap();
        let call = calls.iter().find(|call| call["id"] == id).unwrap();
        assert_eq!(call["outcome"], outcome);
        if outcome == "failed" {
            let error = error.expect("a refused action reports its error");
            assert_eq!(call["reason"], "refused-commit");
            mounted(error);
            assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
        }
        assert!(r.take_commands().is_empty());
        eprintln!("skip_in_call: {outcome} skipped={}", call["skipped"]);
        assert_eq!(call["skipped"], skipped);
    }
}

#[test]
fn a_refused_wake_leaves_no_host_command_or_slot_change() {
    let mut r = boot(
        r#"component App
  state n = 1
  action change(next: number)
    n = next
    focus()
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
"#,
    );
    for next in [0., 2.] {
        let result = r.as_origin(CallOrigin::Wake, |r| {
            r.act("change", vec![Value::Number(next)])
        });
        if next == 0. {
            mounted(result.unwrap_err());
            assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
        } else {
            result.unwrap();
        }
        let commands = r.take_commands();
        let logged = r
            .journal()
            .any(|line| line.contains("focus: refused: during a wake"));
        eprintln!(
            "refuse_in_wake: next={next} commands={} journaled={logged}",
            commands.len()
        );
        assert!(logged && commands.is_empty());
    }
}

#[test]
fn a_refused_world_post_does_not_escape() {
    let mut r = boot(
        r#"component App
  state n = 1
  action change(next: number)
    n = next
    postMessage("change", "world")
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
      canvas surface=world() width=40 height=40
"#,
    );
    for next in [0., 2.] {
        let result = r.as_origin(CallOrigin::Wake, |r| {
            r.act("change", vec![Value::Number(next)])
        });
        let commands = r.take_commands();
        eprintln!("mark_world_posts: next={next} commands={}", commands.len());
        if next == 0. {
            mounted(result.unwrap_err());
            assert!(commands.is_empty());
        } else {
            result.unwrap();
            let [command] = commands.as_slice() else {
                panic!("expected one marked message: {commands:?}");
            };
            assert_eq!(command.name, "postMessage");
            assert_eq!(
                super::world_origin::unmark(command.args[0].as_str().unwrap()),
                Some((CallOrigin::Wake, "change"))
            );
        }
    }
}

#[test]
fn a_module_effect_runs_only_after_the_mounted_read_accepts() {
    use exact_plan::{builder::PlanBuilder, TypeKind};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let plan = compile(
        r#"component App
  state n = 1
  action change(next: number)
    n = next
    focus()
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
"#,
    );
    let mut b = PlanBuilder::from_plan(plan);
    let unit = b.primitive(TypeKind::Unit);
    let source = b.source("focus", &[], unit);
    b.module(
        source,
        ("effect", "@fixture/effect"),
        "focus",
        true,
        false,
        "never",
        "",
        r#"{"effect":true,"takes":[]}"#,
    );
    let mut r = Runner::boot(
        b.finish().unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let sent = Arc::new(AtomicUsize::new(0));
    let observed = sent.clone();
    r.native_slot().host(Some(Arc::new(move |body: Vec<u8>, _| {
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        if body["send"] == "focus" {
            observed.fetch_add(1, Ordering::Relaxed);
        }
    })));
    r.bind_extensions(&["effect"], &[]);
    mounted(r.act("change", vec![Value::Number(0.)]).unwrap_err());
    assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
    eprintln!(
        "take_module_effects: refused sends={}",
        sent.load(Ordering::Relaxed)
    );
    assert_eq!(sent.load(Ordering::Relaxed), 0);
    assert!(r.take_commands().is_empty());
    r.act("change", vec![Value::Number(2.)]).unwrap();
    eprintln!(
        "take_module_effects: accepted sends={}",
        sent.load(Ordering::Relaxed)
    );
    assert_eq!(sent.load(Ordering::Relaxed), 1);
    assert!(r.take_commands().is_empty());
}

#[test]
fn a_refused_mounted_read_leaves_no_queued_list_reveal() {
    let mut r = boot(
        r#"component App
  state n = 1
  action seek(next: number)
    n = next
    scrollIntoView("feed", 80)
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
      list id="feed" virtualized=true height=60 estimated-item-height=20
        for i in range(100) key=i
          text `${i}`
"#,
    );
    let before = r.into_view_json();
    mounted(r.act("seek", vec![Value::Number(0.)]).unwrap_err());
    assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
    eprintln!(
        "list-reveal queue: refused queued={} result={}",
        r.into_view.len(),
        r.into_view_json()
    );
    assert!(r.into_view.is_empty());
    assert_eq!(r.into_view_json(), before);
    assert!(r.take_commands().is_empty());
    r.act("seek", vec![Value::Number(2.)]).unwrap();
    let result = r.into_view_json();
    eprintln!("list-reveal queue: accepted result={result}");
    assert_ne!(result, before);
}

#[test]
fn a_refused_mounted_read_leaves_the_written_row_and_its_view_as_they_were() {
    let mut r = boot(
        r#"component App
  view
    column
      for guard in [0] key=range(performanceNow() < 100 ? 1 : 1 / (performanceNow() - 100)).length
        text "Mounted"
      for id in [1] key=id
        Counter()

component Counter
  state count = 1
  action bump
    count = count + 1
  view
    text `${count}` press=bump testId="counter" role="button"
"#,
    );
    let shown = |r: &Runner<()>| {
        let k = r.kernel();
        let key = k.find_by_test_id("counter")[0];
        k.node_by_key(key)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap()
            .to_owned()
    };
    press(&mut r, "counter").unwrap();
    assert_eq!(shown(&r), "2");
    r.now_ms = 100.;
    for _ in 0..2 {
        let refused = press(&mut r, "counter").unwrap_err();
        mounted(refused);
        eprintln!(
            "row write markers: shown={} pending={:?}",
            shown(&r),
            r.row_writes
        );
        assert_eq!(shown(&r), "2");
        assert_eq!(r.row_writes, crate::instance::RowWrites::default());
    }
}

#[test]
fn a_refused_mounted_read_keeps_the_previous_pending_send() {
    struct Later;
    impl DataSource for Later {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!("the plan has no query")
        }

        fn answer(
            &mut self,
            _: &mut crate::Store,
            name: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            assert_eq!(name, "save");
            Ok(Answer::Later(crate::Request::get(
                "https://fixture.invalid/save",
            )))
        }
    }

    let source = r#"component App
  state n = 1
  mutation sent as shape number
  action change(next: number)
    n = next
    send sent = save(next)
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
"#;
    let mut r = Runner::boot(
        compile(source),
        Later,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.act("change", vec![Value::Number(2.)]).unwrap();
    let sent = r.take_requests();
    let [request] = sent.as_slice() else {
        panic!("expected one pending send");
    };
    for in_flight in [true, false] {
        if !in_flight {
            r.fulfill(
                request.ticket,
                crate::Outcome::Failed {
                    kind: crate::FailureKind::Network,
                    message: "offline".into(),
                },
            )
            .unwrap();
        }
        let pending = r.pending();
        let flags = (r.pending_mut.clone(), r.failed_mut.clone());
        assert_eq!(pending.len(), usize::from(in_flight));
        assert_eq!(flags.0, [in_flight]);
        assert_eq!(flags.1[0].is_some(), !in_flight);
        mounted(r.act("change", vec![Value::Number(0.)]).unwrap_err());
        assert_eq!(r.slot("n"), Some(&Value::Number(2.)));
        eprintln!(
            "mutation flags: pending={:?} failed={:?}",
            r.pending_mut, r.failed_mut
        );
        assert_eq!(r.pending(), pending);
        assert_eq!((r.pending_mut.clone(), r.failed_mut.clone()), flags);
        assert!(r.take_requests().is_empty());
    }
}

#[cfg(exact_native)]
#[test]
fn native_dialog_preparation_is_discarded_on_refusal() {
    let mut r = boot(
        r#"component App
  state n = 1
  action change(next: number)
    n = next
    showModal("confirm")
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
      dialog id="confirm"
        text "Confirm"
"#,
    );
    r.enable_dialog_commands();
    mounted(r.act("change", vec![Value::Number(0.)]).unwrap_err());
    assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
    let (start, queue) = r.dialog_commands();
    eprintln!("native dialog preparation: refused start={start}, queue={queue:?}");
    assert_eq!(start, 0);
    assert!(queue.unwrap().is_empty());
    assert!(r.take_commands().is_empty());
    r.act("change", vec![Value::Number(2.)]).unwrap();
    assert_eq!(r.dialog_commands().1.unwrap().len(), 1);
}

#[cfg(all(exact_canvas_draw, exact_native))]
#[test]
fn canvas_cancel_guard_is_cleared_after_a_mounted_refusal() {
    let plan = compile(
        r#"component App
  state n = 1
  action cancelled
    n = 0
    setScheme("dark")
    setRootFontSize(24)
    preventDefault()
  action blocked
    setScheme("dark")
    setRootFontSize(24)
    focus("target")
  action focusTarget
    focus("target")
  view
    column
      for guard in [0] key=range(2 / n).length
        text "Mounted"
      dialog cancel=cancelled testId="dialog"
        text "Confirm"
      dialog cancel=blocked testId="blocked"
        text "Blocked"
      input id="target" aria-label="Target"
"#,
    );
    let mut r = Runner::boot_with_canvas_draws(
        RunnerLinks::ALL,
        plan,
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
        &Default::default(),
    )
    .unwrap();
    r.hold_facts(Some((true, &[], true))).unwrap();
    let before = r.asked().clone();
    mounted(r.act("cancelled", vec![]).unwrap_err());
    assert_eq!(r.asked(), &before);
    mounted(r.dispatch_canvas_cancel(view(&r, "dialog")).unwrap_err());
    let blocked = r.dispatch_canvas_cancel(view(&r, "blocked")).unwrap_err();
    assert!(
        matches!(&blocked, RunnerError::InvalidValue { event: "cancel", reason }
            if reason.contains("native cancel command `focus`")),
        "{blocked:?}"
    );
    r.hold_facts(None).unwrap();
    assert_eq!(r.asked(), &before);
    assert_eq!(r.root_font_size(), 16.);
    assert_eq!(r.slot("n"), Some(&Value::Number(1.)));
    assert!(r.take_commands().is_empty());
    r.act("focusTarget", vec![]).unwrap();
    let commands = r.take_commands();
    eprintln!("check_canvas_cancel: follow-up commands={commands:?}");
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].name, "focus");
}
