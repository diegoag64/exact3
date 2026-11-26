use super::*;
use exact_scene::{NativeEvent, Target};

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 20.,
            height: size,
            baseline: size,
        }
    }
}

type Captured = Interim<CapturedInputs<false, true>>;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(super) enum Seed {
    #[default]
    None,
    Revision,
    Latest,
    Generation,
    Raw,
    #[cfg(exact_canvas_draw)]
    Mount,
    CommitVerdict,
    ReaderRevision,
    ReaderGeneration,
    ReaderLive,
    ReaderDisabled,
    ReaderInert,
    ReaderCovered,
    ReaderHandler,
    KeyLength,
    KeyRecord,
    CaptureAgain,
    CaptureRequiresText,
    ForgetDeliveryPrivacy,
    ForgetLegacyPrivacy,
    LiveObservationOnly,
    TextOnlyPrivacy,
    ReaderWalk,
    #[cfg(debug_assertions)]
    RebuildReaderCoverage,
    #[cfg(debug_assertions)]
    Walk,
}

fn subject(retained: usize, id: &str) -> (Captured, ShownIdentity, Target) {
    let bytes = contract::compile(&format!(
        r#"component App
  state count = 0
  action add
    count = count + 1
  action cancel
    count = count + 1
    focus("add")
  view
    column
      button id="add" press=add testId="add"
        text `${{count}}`
      dialog id="dialog" cancel=cancel testId="dialog"
        text "Dialog"
      text "Plain" testId="plain"
      for row in range({retained}) key=row
        text `${{row}}`
"#
    ))
    .unwrap()
    .encode();
    let mut e = Captured::from_captured_plan::<false>(
        &bytes,
        7,
        Box::new(Fixed),
        DEFAULT_VIEWPORT,
        Links::ALL,
    )
    .unwrap();
    e.open("/").unwrap();
    let r = e.take_revision().unwrap().unwrap();
    assert!(r.nodes.len() >= retained);
    let h = r.header;
    assert_eq!(
        e.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(node))) = e.sync(Question::Find { test_id: id.into() }) else {
        panic!("the fixture target must be mounted");
    };
    let target = Target::new(
        h.revision,
        node,
        r.nodes.iter().find(|n| n.node == node).unwrap().generation,
    );
    let identity = e.shown_identity();
    (e, identity, target)
}

fn activate(target: Target) -> Event {
    Event::Native {
        target,
        kind: NativeEvent::Activate,
        request: 1,
        value: String::new(),
    }
}

fn post(e: &mut Captured, identity: ShownIdentity, target: Target, event: Event) {
    assert_eq!(
        e.post_shown(identity, target.revision, target.generation, event),
        Verdict::Queued
    );
}

#[cfg(debug_assertions)]
fn counted_admission(seed: Seed) -> Vec<(usize, bool, [usize; 2])> {
    let mut failures = Vec::new();
    for retained in [8, 128] {
        for refused in [false, true] {
            let (mut e, identity, mut target) = subject(retained, "add");
            e.seed_native(seed);
            if refused {
                target.revision += 1;
            }
            let before = e.scene.input_work();
            post(&mut e, identity, target, activate(target));
            let start = std::time::Instant::now();
            let verdict = e.run();
            let after = e.scene.input_work();
            let work = [after[0] - before[0], after[1] - before[1]];
            println!(
                "rows={retained}, refused={refused}, seed={seed:?}: {verdict:?}, {work:?}, {:?}",
                start.elapsed()
            );
            assert_eq!(
                verdict,
                if refused {
                    Verdict::Dropped
                } else {
                    Verdict::Accepted
                }
            );
            assert_eq!(e.turns(0).len(), 1 + usize::from(!refused));
            if work != [0, 0] {
                failures.push((retained, refused, work));
            }
        }
    }
    failures
}

#[cfg(debug_assertions)]
#[test]
fn native_admission_counts_no_walks_or_temporary_revisions() {
    assert_eq!(counted_admission(Seed::None), []);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_native_admission_rejects_the_old_walk_and_build() {
    assert_eq!(
        counted_admission(Seed::Walk),
        [(8, false, [1, 1]), (128, false, [1, 1])]
    );
}

fn premature_callback(fault: Seed, seeded: bool) -> Result<(), Verdict> {
    let (mut e, identity, mut target) = subject(8, "plain");
    if seeded {
        e.seed_native(fault);
    }
    match fault {
        Seed::Revision => target.revision += 1,
        Seed::Generation => {
            use exact_kernel::{NodeType, Op};
            let kernel = e.runner.as_mut().unwrap().kernel_mut();
            kernel
                .apply(
                    1,
                    100,
                    &[
                        Op::DestroyView { id: target.node },
                        Op::CreateView {
                            id: target.node,
                            node_type: NodeType::Text,
                        },
                    ],
                )
                .unwrap();
            assert_ne!(
                kernel.node(target.node).unwrap().key.generation,
                target.generation
            );
        }
        _ => unreachable!("a captured callback exercises a revision or generation check"),
    }
    assert_eq!(
        e.scene
            .snapshot()
            .item(target.node)
            .unwrap()
            .node
            .generation,
        target.generation
    );
    post(
        &mut e,
        identity,
        target,
        Event::Native {
            target,
            kind: NativeEvent::RequestClose,
            request: 1,
            value: String::new(),
        },
    );
    let before = e.turns(0).len();
    let verdict = e.run();
    let admitted = verdict == Verdict::Accepted;
    assert_eq!(e.turns(0).len(), before + usize::from(admitted));
    assert_eq!(e.native_decision().request, u64::from(admitted));
    println!("{fault:?} seed={seeded}: {verdict:?}");
    if verdict == Verdict::Dropped {
        Ok(())
    } else {
        Err(verdict)
    }
}

#[test]
fn seeded_native_revision_and_generation_checks_refuse_the_same_input() {
    for fault in [Seed::Revision, Seed::Generation] {
        assert_eq!(premature_callback(fault, false), Ok(()));
        assert_eq!(premature_callback(fault, true), Err(Verdict::Accepted));
    }
}

#[test]
fn seeded_raw_post_is_rejected_after_capture() {
    let raw_post = |seed| {
        let (mut e, _, target) = subject(8, "add");
        e.seed_native(seed);
        let before = e.turns(0);
        let posted = e.post(activate(target));
        let drained = e.run();
        assert_eq!(e.turns(0), before);
        println!("{seed:?}: raw {posted:?}, drain {drained:?}");
        (posted, drained)
    };
    assert_eq!(raw_post(Seed::None), (Verdict::WrongSession, Verdict::Idle));
    assert_eq!(
        raw_post(Seed::Raw),
        (Verdict::Queued, Verdict::WrongSession)
    );
}

#[test]
fn seeded_latest_revision_only_refuses_a_still_live_target() {
    let previous = |seed| {
        let (mut e, identity, t) = subject(8, "add");
        e.seed_native(seed);
        assert_eq!(e.post(Event::Press { node: t.node }), Verdict::Queued);
        assert_eq!(e.run(), Verdict::Accepted);
        let newer = e.take_revision().unwrap().unwrap();
        assert!(newer.header.revision > t.revision);
        assert_eq!(
            e.scene.snapshot().item(t.node).unwrap().node.generation,
            t.generation
        );
        post(&mut e, identity, t, activate(t));
        let verdict = e.run();
        println!("{seed:?}: {verdict:?}");
        (verdict, e.state(&["count".into()]).unwrap().remove(0))
    };
    assert_eq!(previous(Seed::None), (Verdict::Accepted, "2".into()));
    assert_eq!(previous(Seed::Latest), (Verdict::Dropped, "1".into()));
}

#[test]
fn seeded_cancel_verdict_disagrees_with_the_standing_commit() {
    let request = |seed| {
        let (mut e, identity, t) = subject(8, "dialog");
        e.seed_native(seed);
        post(
            &mut e,
            identity,
            t,
            Event::Native {
                target: t,
                kind: NativeEvent::RequestClose,
                request: 1,
                value: String::new(),
            },
        );
        let verdict = e.run();
        assert_eq!(e.state(&["count".into()]).unwrap(), ["1"]);
        let decision = e.native_decision();
        println!("{seed:?}: {verdict:?}, decision {}", decision.request);
        (verdict, decision.request, decision.allowed)
    };
    assert_eq!(request(Seed::None), (Verdict::Accepted, 1, 0));
    assert_eq!(request(Seed::CommitVerdict), (Verdict::CommitRefused, 0, 0));
}

#[path = "input_slots_tests.rs"]
mod input_slots_tests;

#[test]
fn authored_inert_drops_shown_press_and_field_edit() {
    for inert in [false, true] {
        let bytes = contract::compile(&format!(
            r#"component App
  state count = 0
  state value = "start"
  action add
    count = count + 1
  action edit(text: string)
    value = text
  view
    column inert={inert}
      button press=add testId="press"
        text `${{count}}`
      input type="text" value=value input=edit testId="field" aria-label="Field"
"#
        ))
        .unwrap()
        .encode();
        let mut e = Captured::from_captured_plan::<false>(
            &bytes,
            7,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Links::ALL,
        )
        .unwrap();
        e.open("/").unwrap();
        let first = e.take_revision().unwrap().unwrap();
        let h = first.header;
        assert_eq!(
            e.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
        let identity = e.shown_identity();
        let target = |e: &mut Captured, test_id: &str| {
            let Ok(Answered::Node(Some(node))) = e.sync(Question::Find {
                test_id: test_id.into(),
            }) else {
                panic!("the fixture target must be mounted");
            };
            Target::new(
                h.revision,
                node,
                first
                    .nodes
                    .iter()
                    .find(|n| n.node == node)
                    .unwrap()
                    .generation,
            )
        };
        let button = target(&mut e, "press");
        let field = target(&mut e, "field");
        let turns = e.turns(0).len();
        let events = [
            (button, Event::Press { node: button.node }),
            (
                field,
                Event::Text {
                    node: field.node,
                    text: "edited".into(),
                },
            ),
        ];
        let verdicts = events.map(|(target, event)| {
            post(&mut e, identity, target, event);
            e.run()
        });
        assert_eq!(
            verdicts,
            [if inert {
                Verdict::Dropped
            } else {
                Verdict::Accepted
            }; 2]
        );
        assert_eq!(e.turns(0).len(), turns + if inert { 0 } else { 2 });
        let settled = e.state(&["count".into(), "value".into()]).unwrap();
        assert_eq!(
            settled,
            if inert {
                ["0", "\"start\""]
            } else {
                ["1", "\"edited\""]
            }
        );
        if inert {
            assert!(e.take_revision().unwrap().is_none());
        }
    }
}
