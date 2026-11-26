use super::*;
use exact_scene::Target;

const INVOKER: &str = r#"      button commandfor="confirm" command="show-modal" testId="invoker"
        text "Open"
"#;

fn native_plan() -> Vec<u8> {
    plan(&DIALOG.replace(
        "      text `${tick}`\n",
        &format!("{INVOKER}      text `${{tick}}`\n"),
    ))
}

fn native_event(target: Target, kind: NativeEvent) -> Event {
    Event::Native {
        target,
        kind,
        request: 0,
        value: String::new(),
    }
}

fn send(host: &mut Host, target: Target, kind: NativeEvent) -> Verdict {
    host.shown(target, native_event(target, kind))
}

fn label_revision(host: &mut Host) {
    host.expect_press("tick");
    assert_eq!(host.publish(), Some(vec![]));
}

fn invocation_target(host: &Host, node: u32) -> u32 {
    match &host.publication {
        Publication::Ordinary(shown) => {
            shown.row::<exact_scene::Invocation>(node).unwrap().0.target
        }
        Publication::Image(_, shown) => {
            shown
                .row::<exact_scene_images::Invocation>(node)
                .unwrap()
                .0
                .target
        }
    }
}

#[test]
fn refused_alert_revision_is_not_admitted() {
    let plan = plan(DIALOG);
    both(
        "A5",
        (Verdict::Dropped, "0".into(), Verdict::Accepted, "1".into()),
        |arrangement| {
            let mut host = Host::new(&plan, arrangement);
            let dialog = host.command("show", DialogAction::ShowModal);
            host.report_stack(&[dialog]);
            let acknowledged = host.target("accept");
            host.expect_press("tick");
            let refused = host.apply().unwrap();
            let target = host.target("accept");
            assert_eq!(target.revision, acknowledged.revision + 1);
            assert_eq!(target.generation, acknowledged.generation);
            assert_eq!(
                match &mut host.publication {
                    Publication::Ordinary(_) => host.engine.refuse(refused),
                    Publication::Image(image, _) => image.refuse(refused),
                },
                Verdict::Accepted
            );
            // Replay the whole resend into a fresh host snapshot.
            match &mut host.publication {
                Publication::Ordinary(shown) => *shown = Default::default(),
                Publication::Image(_, shown) => *shown = Default::default(),
            }
            assert_eq!(host.publish(), Some(vec![]));
            let current = host.target("accept");
            assert_eq!(current.revision, target.revision + 1);
            assert_eq!(current.generation, target.generation);
            let verdict = send(&mut host, target, NativeEvent::Activate);
            let after_refusal = host.count("pressed");
            let fresh = send(&mut host, current, NativeEvent::Activate);
            (verdict, after_refusal, fresh, host.count("pressed"))
        },
    );
}

#[test]
fn expired_button_is_dropped_when_retargeted() {
    let source = DIALOG
        .replace(
            "  state tick = 0",
            r#"  state tick = 0
  state destination = "b"
  action retarget
    destination = "c"
  action probe
    close("b")
    close("c")"#,
        )
        .replace(
            "      text `${tick}`",
            r#"      button press=retarget testId="retarget"
        text "Retarget"
      button press=probe testId="probe"
        text "Probe destinations"
      dialog id="b" testId="b"
        text "B"
      dialog id="c" testId="c"
        text "C"
      text `${tick}`"#,
        )
        .replace(
            r#"column id="confirm" role="alertdialog" popover="manual""#,
            r#"dialog id="confirm" role="alertdialog""#,
        )
        .replace(
            r#"popovertarget="confirm" popovertargetaction="hide""#,
            r#"commandfor=destination command="show-modal""#,
        );
    let plan = plan(&source);
    both(
        "A6",
        (Verdict::Dropped, "0".into(), vec![]),
        |arrangement| {
            let mut host = Host::new(&plan, arrangement);
            let alert = host.command("show", DialogAction::ShowModal);
            host.report_stack(&[alert]);
            let b = host.node("b");
            let c = host.node("c");
            let captured = host.target("accept");
            assert_eq!(invocation_target(&host, captured.node), b);
            host.expect_press("retarget");
            assert_eq!(host.publish(), Some(vec![]));
            label_revision(&mut host);
            let current = host.target("accept");
            assert_eq!(current.revision, captured.revision + 2);
            assert_eq!(current.generation, captured.generation);
            assert_eq!(invocation_target(&host, current.node), c);
            let verdict = send(&mut host, captured, NativeEvent::Activate);
            host.expect_press("probe");
            let destinations = host
                .publish()
                .unwrap_or_default()
                .into_iter()
                .map(|command| {
                    assert_eq!(command.action, DialogAction::Close);
                    match command.target {
                        node if node == b => "b",
                        node if node == c => "c",
                        _ => panic!("unexpected destination {}", command.target),
                    }
                })
                .collect();
            (verdict, host.count("pressed"), destinations)
        },
    );
}

#[test]
#[ignore = "the host can repeat shown native input within a revision on main"]
fn same_revision_reopen_shares_callbacks() {
    let plan = native_plan();
    both(
        "A7",
        (
            Verdict::Accepted,
            Verdict::Dropped,
            "1".into(),
            Verdict::Dropped,
            "0".into(),
        ),
        |arrangement| {
            let reopen = || {
                let mut host = Host::new(&plan, arrangement);
                let invoker = host.target("invoker");
                let close = host.target("confirm");
                let button = host.target("accept");
                assert_eq!(invoker.revision, close.revision);
                let first = send(&mut host, invoker, NativeEvent::Activate);
                assert_eq!(first, Verdict::Accepted);
                host.report_stack(&[close.node]);
                let dismissed = send(&mut host, close, NativeEvent::Close);
                assert_eq!(dismissed, Verdict::Accepted);
                host.report_stack(&[]);
                assert_eq!(
                    send(&mut host, invoker, NativeEvent::Activate),
                    Verdict::Accepted
                );
                host.report_stack(&[close.node]);
                assert_eq!(host.target("confirm").revision, close.revision);
                (host, close, button, dismissed)
            };
            let (mut host, close, _, first) = reopen();
            let second = send(&mut host, close, NativeEvent::Close);
            let (mut button_host, _, button, _) = reopen();
            let activation = send(&mut button_host, button, NativeEvent::Activate);
            (
                first,
                second,
                host.count("closes"),
                activation,
                button_host.count("pressed"),
            )
        },
    );
}

#[test]
fn delayed_opening_and_its_close_keep_the_issuing_revision() {
    let plan = native_plan();
    both(
        "B1",
        (Verdict::Accepted, Verdict::Accepted, "1".into()),
        |arrangement| {
            let mut host = Host::new(&plan, arrangement);
            let invoker = host.target("invoker");
            let close = host.target("confirm");
            label_revision(&mut host);
            assert_eq!(host.target("confirm").revision, close.revision + 1);
            let opened = send(&mut host, invoker, NativeEvent::Activate);
            let closed = send(&mut host, close, NativeEvent::Close);
            (opened, closed, host.count("closes"))
        },
    );
}

#[test]
fn replacing_an_image_publisher_retires_its_presentation() {
    let plan = native_plan();
    for abort in [false, true] {
        let mut host = Host::new(&plan, Arrangement::Image);
        let old = host.generation();
        let dialog = host.node("confirm");
        assert_eq!(
            host.native("invoker", NativeEvent::Activate),
            Verdict::Accepted
        );
        host.report_stack(&[dialog]);
        if abort {
            host.expect_press("tick");
            let pending = host.apply().unwrap();
            assert_eq!(pending.generation, old);
        }
        host.publication = Publication::Image(
            exact_engine_images::ImageScene::new(SESSION).unwrap(),
            Default::default(),
        );
        assert_eq!(host.publish(), Some(vec![]));
        assert_ne!(host.generation(), old);
        assert_eq!(host.node("confirm"), dialog);
        let opened = host.native("invoker", NativeEvent::Activate);
        let closed = host.native("confirm", NativeEvent::Close);
        let actual = (opened, closed, host.count("closes"));
        println!("CLAIM | C1 | Image | abort={abort} | {actual:?}");
        assert_eq!(actual, (Verdict::Accepted, Verdict::Accepted, "1".into()));
    }
}

#[test]
fn an_expired_button_cannot_activate_after_dismissal_or_reopen() {
    let plan = plan(DIALOG);
    for arrangement in ARRANGEMENTS {
        let mut host = Host::new(&plan, arrangement);
        let alert = host.command("show", DialogAction::ShowModal);
        host.report_stack(&[alert]);
        let old = host.target("accept");

        host.command("close", DialogAction::Close);
        host.report_stack(&[]);
        assert_eq!(
            host.native("confirm", NativeEvent::Close),
            Verdict::Accepted
        );
        label_revision(&mut host);
        assert!(host.target("accept").revision >= old.revision + 2);
        assert_eq!(
            send(&mut host, old, NativeEvent::Activate),
            Verdict::Dropped
        );
        assert_eq!(host.count("pressed"), "0");
        assert_eq!(host.count("closes"), "1");

        assert_eq!(host.command("show", DialogAction::ShowModal), alert);
        host.report_stack(&[alert]);
        assert_eq!(host.target("accept").generation, old.generation);
        assert_eq!(
            send(&mut host, old, NativeEvent::Activate),
            Verdict::Dropped
        );
        assert_eq!(host.count("pressed"), "0");
        assert_eq!(
            host.native("accept", NativeEvent::Activate),
            Verdict::Accepted
        );
        assert_eq!(host.count("pressed"), "1");
    }
}

#[test]
fn coverage_of_the_original_two_schedules() {
    assert!(matches!(
        ARRANGEMENTS,
        [Arrangement::Ordinary, Arrangement::Image]
    ));
    let plan = plan(DIALOG);
    for arrangement in ARRANGEMENTS {
        let mut host = Host::new(&plan, arrangement);
        let alert = host.command("show", DialogAction::ShowModal);
        host.report_stack(&[alert]);
        let button = host.target("accept");
        ticks(&mut host);
        assert_eq!(host.target("accept").revision, button.revision + 2);
        assert_eq!(host.count("tick"), "2");
        assert_eq!(host.target("accept").generation, button.generation);

        let mut host = Host::new(&plan, arrangement);
        host.expect_press("reopen");
        let alert = host.command("show", DialogAction::ShowModal);
        host.report_stack(&[alert]);
        host.command("close", DialogAction::Close);
        let close = host.target("confirm");
        host.report_stack(&[]);
        assert_eq!(
            send(&mut host, close, NativeEvent::Close),
            Verdict::Accepted
        );
        let commands = host.publish().unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].action, DialogAction::ShowModal);
        assert_eq!(host.target("confirm").revision, close.revision + 1);
        println!("CLAIM | F2 | {arrangement:?} | label acknowledgements +2, reopen +1");
    }
}
