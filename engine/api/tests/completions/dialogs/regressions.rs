use super::*;
use crate::harness::Fixed;
use exact_engine_interim::{Linked, Links, DEFAULT_VIEWPORT, RECEIPTS, WALK};

const DELIVERY: &str = include_str!("../dialog-delivery.contract");
const LEAVING: &str = include_str!("../dialog-reveal-unmount.contract");
const INVOKER_POPOVER: &str = include_str!("../dialog-invoker.contract");

fn open(source: &str, publisher: exact_engine_interim::Publish) -> (Interim, Presented) {
    let plan = contract::compile(source).unwrap().encode();
    let engine = Interim::from_plan(
        &plan,
        23,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Linked(Links::ALL, publisher),
    )
    .unwrap();
    selected(engine, "/")
}

fn take(engine: &mut Interim, host: &mut Presented) -> Acknowledgement {
    host.apply(&engine.take_revision().unwrap().unwrap());
    let h = host.scene.header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

#[test]
fn dismissal_at_the_applied_revision_leaves_the_next_show_deliverable() {
    for publisher in [RECEIPTS, WALK] {
        let (mut engine, mut host) = open(DELIVERY, publisher);
        host.publish(&mut engine, &[]);
        assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
        let dialog = node(&mut engine, "confirm");
        host.publish(&mut engine, &[show(dialog)]);
        assert_eq!(press(&mut engine, "tick"), Verdict::Accepted);
        take(&mut engine, &mut host);
        platform_closed(&mut engine, &host.scene, dialog);
        host.ack(&mut engine, &[]);
        assert_eq!(press(&mut engine, "show"), Verdict::Accepted);
        host.publish(&mut engine, &[show(dialog)]);
    }
}

#[test]
fn activation_at_the_applied_revision_leaves_the_next_close_deliverable() {
    for publisher in [RECEIPTS, WALK] {
        let (mut engine, mut host) = open(DELIVERY, publisher);
        host.publish(&mut engine, &[]);
        assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
        let dialog = node(&mut engine, "confirm");
        let opening = take(&mut engine, &mut host);
        assert_eq!(engine.acknowledge(opening), Verdict::Accepted);
        assert_eq!(press(&mut engine, "tick"), Verdict::Accepted);
        take(&mut engine, &mut host);
        assert_eq!(
            native_press(&mut engine, &host, "invoker"),
            Verdict::Accepted
        );
        host.ack(&mut engine, &[]);
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        host.publish(&mut engine, &[close(dialog)]);
    }
}

#[test]
fn activation_uses_the_invocation_in_the_applied_revision() {
    for publisher in [RECEIPTS, WALK] {
        let (mut engine, mut host) = open(DELIVERY, publisher);
        host.publish(&mut engine, &[]);
        assert_eq!(press(&mut engine, "mount-invoker"), Verdict::Accepted);
        let dialog = node(&mut engine, "confirm");
        take(&mut engine, &mut host);
        assert_eq!(
            native_press(&mut engine, &host, "invoker"),
            Verdict::Accepted
        );
        host.ack(&mut engine, &[]);
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        host.publish(&mut engine, &[close(dialog)]);
    }
}

#[test]
fn dismissal_at_an_older_revision_leaves_the_next_close_idle() {
    for publisher in [RECEIPTS, WALK] {
        let (mut engine, mut host) = open(DELIVERY, publisher);
        host.publish(&mut engine, &[]);
        assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
        let dialog = node(&mut engine, "confirm");
        host.publish(&mut engine, &[show(dialog)]);
        let old = host.scene.clone();
        assert_eq!(press(&mut engine, "tick"), Verdict::Accepted);
        host.publish(&mut engine, &[]);
        assert!(host.scene.header.revision > old.header.revision);
        platform_closed(&mut engine, &old, dialog);
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        host.publish(&mut engine, &[]);
    }
}

#[test]
fn back_drops_when_the_live_visit_gains_a_guard_after_acknowledgement() {
    for publisher in [RECEIPTS, WALK] {
        for take_before_back in [false, true] {
            let (mut engine, mut host) = open(DELIVERY, publisher);
            host.publish(&mut engine, &[]);
            assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
            host.publish(&mut engine, &[]);
            assert_eq!(press(&mut engine, "toggle-guard"), Verdict::Accepted);
            let stamp = take_before_back.then(|| take(&mut engine, &mut host));
            let before = engine.walk().unwrap();
            assert_eq!(event(&mut engine, Event::Back), Verdict::Dropped);
            assert_eq!(engine.url(), "/next");
            assert_eq!(engine.walk().unwrap(), before);
            if stamp.is_some() {
                host.ack(&mut engine, &[]);
            } else {
                host.publish(&mut engine, &[]);
            }
            assert_eq!(event(&mut engine, Event::Back), Verdict::Accepted);
            assert_eq!(engine.state(&["guarded".into()]).unwrap(), ["1"]);
            assert_eq!(engine.url(), "/next");
            host.publish(&mut engine, &[]);
            assert_eq!(press(&mut engine, "toggle-guard"), Verdict::Accepted);
            assert_eq!(event(&mut engine, Event::Back), Verdict::Dropped);
            assert_eq!(engine.state(&["guarded".into()]).unwrap(), ["1"]);
            host.publish(&mut engine, &[]);
            assert_eq!(event(&mut engine, Event::Back), Verdict::Accepted);
            assert_eq!(engine.url(), "/");
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_stale_back_reads_only_the_live_guard_candidates() {
    for publisher in [RECEIPTS, WALK] {
        for retained in [8, 64] {
            let source = format!("{DELIVERY}{}", "      text \"Retained\"\n".repeat(retained));
            let (mut engine, mut host) = open(&source, publisher);
            host.publish(&mut engine, &[]);
            assert_eq!(press(&mut engine, "push"), Verdict::Accepted);
            host.publish(&mut engine, &[]);
            assert_eq!(press(&mut engine, "toggle-guard"), Verdict::Accepted);
            engine.take_dialog_delivery_work();
            let start = std::time::Instant::now();
            assert_eq!(event(&mut engine, Event::Back), Verdict::Dropped);
            let work = engine.take_dialog_delivery_work();
            assert_eq!(work, [0, 0, 0, 0, 1, 3]);
            println!(
                "{retained} retained rows, stale Back {work:?}, {:?}",
                start.elapsed()
            );
        }
    }
}

#[test]
fn reveal_reports_the_show_for_the_row_that_unmounted() {
    use exact_engine_api::{Answered, Question};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app.contract");
    std::fs::write(&source, LEAVING).unwrap();
    let development = selected(Interim::new(&source, 23).unwrap(), "/");
    for (mode, (mut engine, mut host)) in [
        ("development", development),
        ("release receipts", open(LEAVING, RECEIPTS)),
        ("release walk", open(LEAVING, WALK)),
    ] {
        let target = node(&mut engine, "leaving");
        host.publish(&mut engine, &[]);
        assert!(host.scene.row::<Dialog>(target).is_some());
        assert_eq!(press(&mut engine, "leave"), Verdict::Accepted, "{mode}");
        assert_eq!(engine.state(&["tick".into()]).unwrap(), ["1"], "{mode}");
        assert_eq!(
            engine.sync(Question::Find {
                test_id: "leaving".into()
            }),
            Ok(Answered::Node(None)),
            "{mode}"
        );
        host.publish(&mut engine, &[]);
        assert!(host.scene.row::<Dialog>(target).is_none(), "{mode}");
        assert_eq!(Some(host.scene.tables()), engine.walk().unwrap(), "{mode}");
        if mode == "development" {
            let turn = engine.turns(0).last().unwrap().index;
            let diagnostic = engine.detail(turn).unwrap().refusal.as_deref();
            assert_eq!(
                diagnostic,
                Some("showModal \"leaving\" dropped: its dialog is absent after the turn")
            );
        }
    }
}

#[test]
fn unselected_invoker_only_popover_keeps_the_scene_refusal() {
    let plan = contract::compile(INVOKER_POPOVER).unwrap().encode();
    for publisher in [RECEIPTS, WALK] {
        let mut engine = Interim::from_plan(
            &plan,
            23,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Linked(Links::ALL, publisher),
        )
        .unwrap();
        assert!(!engine.select_dialog_commands().unwrap());
        engine.open("/").unwrap();
        let error = engine.take_revision().unwrap_err();
        assert!(
            error.contains("popover commands are not presented by UIKit"),
            "{error}"
        );
    }
}

#[test]
#[ignore = "a presenter and its engine share a process lifetime"]
fn a_presenter_cannot_acknowledge_across_process_restart() {
    use std::process::Command;
    const SAVED: &str = "EXACT_DIALOG_ACKNOWLEDGEMENT_FILE";
    const RESTORE: &str = "EXACT_DIALOG_RESTORE_ACKNOWLEDGEMENT";
    let Some(path) = std::env::var_os(SAVED) else {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("acknowledgement.json");
        for restore in [false, true] {
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "dialogs::regressions::a_presenter_cannot_acknowledge_across_process_restart",
                ])
                .env(SAVED, &path)
                .env(RESTORE, if restore { "yes" } else { "no" })
                .output()
                .unwrap();
            assert!(
                child.status.success(),
                "{}",
                String::from_utf8_lossy(&child.stdout)
            );
        }
        return;
    };
    let (mut engine, mut host) = open(DELIVERY, RECEIPTS);
    host.publish(&mut engine, &[]);
    assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    let stamp = Acknowledgement::new(h.session, h.revision, h.generation);
    if std::env::var(RESTORE).unwrap() == "yes" {
        let saved: Acknowledgement = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            engine.acknowledge_dialogs(saved),
            Err(Verdict::StaleGeneration)
        );
    } else {
        std::fs::write(path, serde_json::to_vec(&stamp).unwrap()).unwrap();
    }
}

mod revision_cases {
    use super::super::doors::{self, Displayed, Door, Frame};
    use super::*;

    const SOURCE: &str = include_str!("../dialog-regressions.contract");

    fn cases(check: impl FnMut(&mut Door, &mut Displayed)) {
        cases_with_source(SOURCE, check);
    }

    fn cases_with_source(source: &str, mut check: impl FnMut(&mut Door, &mut Displayed)) {
        let plan = contract::compile(source).unwrap().encode();
        let canvas = contract::compile(&format!(
            "{source}      canvas surface=rectangle() width=20 height=10\n"
        ))
        .unwrap()
        .encode();
        let mut failures = Vec::new();
        for &kind in doors::ALL {
            for (publish, label) in [(RECEIPTS, "receipts"), (WALK, "walk")] {
                let mut door = kind.open(&plan, &canvas, publish, "/");
                let mut host = kind.displayed();
                settle(&mut door, &mut host, &[]);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    check(&mut door, &mut host);
                }));
                if result.is_err() {
                    failures.push((kind, label));
                } else {
                    println!("{kind:?} {label} revision case passed");
                }
            }
        }
        assert!(failures.is_empty(), "failed paths: {failures:?}");
    }

    fn apply(host: &mut Displayed, frame: &Frame) {
        host.apply(frame).unwrap();
    }

    fn settle(door: &mut Door, host: &mut Displayed, commands: &[DialogCommand]) {
        let frame = door.take().unwrap().expect("a publication");
        apply(host, &frame);
        assert_eq!(door.acknowledge(&frame.stamp()).unwrap(), commands);
        assert!(door.take().unwrap().is_none());
    }

    fn native(host: &Displayed, node: u32, kind: NativeEvent) -> Event {
        Event::Native {
            target: Target::new(host.revision(), node, host.generation(node).unwrap()),
            kind,
            request: 0,
            value: String::new(),
        }
    }

    fn guard_bits(host: &Displayed) -> Vec<bool> {
        match host {
            Displayed::Standard(scene) => scene
                .tables()
                .sides
                .entries
                .into_iter()
                .map(|(_, (row, _))| row.back_guarded())
                .collect(),
            Displayed::Image(scene) => scene
                .tables()
                .sides
                .entries
                .into_iter()
                .map(|(_, (row, _))| row.back_guarded())
                .collect(),
        }
    }

    #[test]
    fn delayed_activation_uses_the_invocation_at_its_own_revision() {
        cases(|door, host| {
            let a = door.find("a").unwrap();
            let invoker = door.find("invoker").unwrap();
            let delayed = native(host, invoker, NativeEvent::Activate);
            assert_eq!(door.press("retarget"), Verdict::Accepted);
            settle(door, host, &[]);
            assert_eq!(door.input(delayed.clone()), Verdict::Accepted);
            assert_eq!(door.press("close-b"), Verdict::Accepted);
            assert!(door.take().unwrap().is_none(), "the delayed event opened B");
            assert_eq!(door.press("close-a"), Verdict::Accepted);
            settle(
                door,
                host,
                &[DialogCommand {
                    target: a,
                    action: DialogAction::Close,
                }],
            );

            assert_eq!(door.press("tick"), Verdict::Accepted);
            settle(door, host, &[]);
            assert_eq!(door.input(delayed), Verdict::Dropped, "retired activation");
        });
    }

    #[test]
    fn dismissal_survives_refusal_of_its_authored_close_handler() {
        cases(|door, host| {
            let a = door.find("a").unwrap();
            assert_eq!(door.press("show-a"), Verdict::Accepted);
            settle(door, host, &[show(a)]);
            assert_eq!(
                door.input(native(host, a, NativeEvent::Close)),
                Verdict::CommitRefused
            );
            assert_eq!(door.core().state(&["tick".into()]).unwrap(), ["0"]);
            door.report(&[]);
            assert_eq!(door.press("show-a"), Verdict::Accepted);
            settle(door, host, &[show(a)]);
        });
    }

    #[test]
    fn back_uses_the_shared_header_when_the_entry_has_no_guard() {
        cases(|door, host| {
            let a = door.find("a").unwrap();
            assert_eq!(door.press("use-header"), Verdict::Accepted);
            assert_eq!(door.press("push"), Verdict::Accepted);
            settle(door, host, &[]);
            assert!(guard_bits(host).iter().all(|guarded| *guarded));
            assert_eq!(guard_bits(host).len(), 2);
            assert_eq!(door.input(Event::Back), Verdict::Accepted);
            assert_eq!(door.core().url(), "/next");
            assert_eq!(door.core().state(&["guarded".into()]).unwrap(), ["1"]);
            settle(door, host, &[show(a)]);
        });
    }

    #[test]
    fn an_id_only_guard_change_has_a_revision_to_acknowledge() {
        cases(|door, host| {
            let a = door.find("a").unwrap();
            assert_eq!(door.press("push"), Verdict::Accepted);
            settle(door, host, &[]);
            assert_eq!(guard_bits(host), [false, false]);
            assert_eq!(door.press("rename"), Verdict::Accepted);
            let frame = door.take().unwrap().expect("the guard bit must publish");
            assert_eq!(door.input(Event::Back), Verdict::Dropped);
            assert_eq!(door.core().state(&["guarded".into()]).unwrap(), ["0"]);
            apply(host, &frame);
            assert_eq!(guard_bits(host), [false, true]);
            assert!(door.acknowledge(&frame.stamp()).unwrap().is_empty());
            assert_eq!(door.input(Event::Back), Verdict::Accepted);
            assert_eq!(door.core().url(), "/next");
            assert_eq!(door.core().state(&["guarded".into()]).unwrap(), ["2"]);
            settle(door, host, &[show(a)]);
        });
    }

    #[test]
    fn replacing_a_guard_without_changing_its_bit_has_a_revision_to_acknowledge() {
        cases(|door, host| {
            let a = door.find("a").unwrap();
            assert_eq!(door.press("use-header"), Verdict::Accepted);
            assert_eq!(door.press("push"), Verdict::Accepted);
            settle(door, host, &[]);
            assert_eq!(guard_bits(host), [true, true]);
            assert_eq!(door.press("rename"), Verdict::Accepted);
            let frame = door
                .take()
                .unwrap()
                .expect("the guard replacement must publish");
            assert_eq!(door.input(Event::Back), Verdict::Dropped);
            apply(host, &frame);
            assert_eq!(guard_bits(host), [true, true]);
            assert!(door.acknowledge(&frame.stamp()).unwrap().is_empty());
            assert_eq!(door.input(Event::Back), Verdict::Accepted);
            assert_eq!(door.core().url(), "/next");
            assert_eq!(door.core().state(&["guarded".into()]).unwrap(), ["2"]);
            settle(door, host, &[show(a)]);
        });
    }

    #[test]
    #[cfg(debug_assertions)]
    fn delayed_activations_read_only_their_invocation_changes() {
        for retained in [8, 64] {
            let row = "      button commandfor=\"a\" command=\"show-modal\"\n        text \"Retained invocation\"\n";
            let source = format!("{SOURCE}{}", row.repeat(retained));
            cases_with_source(&source, |door, host| {
                let rows = match host {
                    Displayed::Standard(scene) => scene.tables().sides.invocations.len(),
                    Displayed::Image(scene) => scene.tables().sides.invocations.len(),
                };
                assert_eq!(rows, retained + 1);
                let invoker = door.find("invoker").unwrap();
                let delayed = native(host, invoker, NativeEvent::Activate);
                door.core_mut().take_dialog_delivery_work();
                let started = std::time::Instant::now();
                assert_eq!(door.press("retarget"), Verdict::Accepted);
                settle(door, host, &[]);
                let published = door.core_mut().take_dialog_delivery_work();
                assert_eq!([published[3], published[1]], [2, 0]);
                assert_eq!(door.input(delayed.clone()), Verdict::Accepted);
                let elapsed = started.elapsed();
                let one = door.core_mut().take_dialog_delivery_work();
                let bound = |work: [usize; 6]| work[3] <= 1 && work[1] <= 1;
                assert_eq!([one[3], one[1]], [1, 1]);
                assert!(bound(one), "one activation exceeded its count: {one:?}");
                println!(
                    "{retained} retained invocations: 3 row operations, 1 update, {elapsed:?}"
                );

                door.core_mut().seed_dialog_walk(true);
                assert_eq!(door.input(delayed), Verdict::Accepted);
                let seeded = door.core_mut().take_dialog_delivery_work();
                assert_eq!([seeded[3], seeded[1]], [2, 1]);
                assert!(
                    !bound(seeded),
                    "a duplicate lookup escaped its count: {seeded:?}"
                );
                println!("duplicate lookup refused by the count: {seeded:?}");
            });
        }
    }
}
