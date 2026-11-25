use super::doors::{Displayed, Door, Frame, Kind};
use super::*;
use exact_engine_interim::{Publish, RECEIPTS, WALK};
use exact_scene::{Observation, Observed, Phase};

const SOURCE: &str = include_str!("../dialog-regressions.contract");
const PUBLISHERS: [(Publish, &str); 2] = [(RECEIPTS, "receipts"), (WALK, "walk")];

struct Host {
    door: Door,
    displayed: Displayed,
}

impl Host {
    fn new(kind: Kind, publish: Publish, source: &str) -> Self {
        let plan = contract::compile(source).unwrap().encode();
        let drawing = contract::compile(&format!(
            "{source}      canvas surface=rectangle() width=20 height=10\n"
        ))
        .unwrap()
        .encode();
        Self::from_plans(kind, publish, &plan, &drawing)
    }

    fn from_plans(kind: Kind, publish: Publish, plan: &[u8], drawing: &[u8]) -> Self {
        Self {
            door: kind.open(plan, drawing, publish, "/"),
            displayed: kind.displayed(),
        }
    }

    fn take(&mut self) -> Frame {
        self.door.take().unwrap().expect("expected publication")
    }

    fn apply(&mut self, frame: &Frame) -> Vec<DialogCommand> {
        self.displayed.apply(frame).unwrap();
        self.door.acknowledge(&frame.stamp()).unwrap()
    }

    fn settle(&mut self) -> Vec<DialogCommand> {
        let frame = self.take();
        self.apply(&frame)
    }

    fn press(&mut self, id: &str) {
        assert_eq!(self.door.press(id), Verdict::Accepted, "{id}");
    }

    fn activation(&mut self) -> Event {
        let node = self.door.find("invoker").unwrap();
        Event::Native {
            target: Target::new(
                self.displayed.revision(),
                node,
                self.displayed.generation(node).unwrap(),
            ),
            kind: NativeEvent::Activate,
            request: 0,
            value: String::new(),
        }
    }
}

fn cases(mut check: impl FnMut(Publish)) {
    let mut failures = Vec::new();
    for (publish, name) in PUBLISHERS {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(publish))).is_err() {
            failures.push(name);
        } else {
            println!("{name}: passed");
        }
    }
    assert!(failures.is_empty(), "failed publishers: {failures:?}");
}

fn edit(source: &str, before: &str, after: &str) -> String {
    assert_eq!(source.matches(before).count(), 1, "{before}");
    source.replace(before, after)
}

fn no_release(result: Result<Vec<DialogCommand>, Verdict>) {
    assert!(
        result.is_err() || result == Ok(vec![]),
        "foreign release: {result:?}"
    );
}

#[cfg(exact_canvas_draw)]
fn finish_draw(host: &mut Host) {
    use exact_engine_api::{DrawList, Draws};
    let Door::Canvas(drawing) = &mut host.door else {
        unreachable!()
    };
    let draws = drawing.take_draws().unwrap();
    assert_eq!(draws.len(), 1);
    assert_eq!(
        drawing.deliver(
            &draws[0].capability,
            Reply::Drawn(Ok(DrawList {
                lists: vec![],
                wants_frame: false
            })),
        ),
        Verdict::Accepted
    );
}

#[cfg(exact_canvas_draw)]
#[test]
fn dimensions_canvas_accepts_its_predecessor() {
    cases(|publish| {
        let mut host = Host::new(Kind::Canvas, publish, SOURCE);
        assert!(host.settle().is_empty());
        let retired = host.activation();
        finish_draw(&mut host);
        let frame = host.take();
        let Door::Canvas(drawing) = &host.door else {
            unreachable!()
        };
        assert!(drawing.drawing_only());
        assert!(host.apply(&frame).is_empty());
        let predecessor = host.activation();
        host.press("retarget");
        assert!(host.settle().is_empty());
        assert_eq!(host.displayed.revision(), 3);
        assert_eq!(
            host.door.input(retired),
            Verdict::Dropped,
            "retired canvas activation"
        );
        assert_eq!(
            host.door.input(predecessor),
            Verdict::Accepted,
            "preceding canvas activation"
        );
        let a = host.door.find("a").unwrap();
        host.press("close-a");
        assert_eq!(host.settle(), [close(a)]);
    });
}

#[cfg(exact_canvas_draw)]
#[test]
fn dimensions_canvas_header_cannot_release_through_dereference() {
    cases(|publish| {
        let mut host = Host::new(Kind::Canvas, publish, SOURCE);
        let first = host.take();
        assert!(host.apply(&first).is_empty());
        finish_draw(&mut host);
        let previous = host.take();
        assert!(host.apply(&previous).is_empty());
        let a = host.door.find("a").unwrap();
        host.press("show-a");
        let current = host.take();
        let Door::Canvas(drawing) = &mut host.door else {
            unreachable!()
        };
        for frame in [&first, &previous, &current] {
            let Frame::Canvas(frame) = frame else {
                unreachable!()
            };
            let stamp = super::delivery::stamp(&frame.scene);
            let result = DialogCommands::acknowledge_dialogs(&mut **drawing, stamp);
            no_release(result);
            assert_ne!(
                Engine::acknowledge(&mut **drawing, stamp),
                Verdict::Accepted
            );
        }
        assert_eq!(host.apply(&current), [show(a)]);
        for frame in [&first, &previous, &current] {
            no_release(host.door.acknowledge(&frame.stamp()));
        }
    });
}

#[test]
fn dimensions_image_refusal_blocks_every_release() {
    cases(|publish| {
        for release_first in [false, true] {
            let mut host = Host::new(Kind::Image, publish, SOURCE);
            assert!(host.settle().is_empty());
            host.press("show-a");
            let frame = host.take();
            let Frame::Image(revision) = &frame else {
                unreachable!()
            };
            let shown = super::companion::image_stamp(revision);
            let Door::Image(image) = &mut host.door else {
                unreachable!()
            };
            assert_eq!(image.scene.refuse(shown), Verdict::Accepted);
            if release_first {
                assert!(
                    image.engine.release_companion_dialogs(shown).is_empty(),
                    "refused companion released a command"
                );
            }
            no_release(image.acknowledge_dialogs(shown));
            no_release(DialogCommands::acknowledge_dialogs(&mut **image, shown));
            assert!(
                image.engine.release_companion_dialogs(shown).is_empty(),
                "refused companion released a command"
            );
            assert!(host.settle().is_empty());
        }
    });
}

#[cfg(exact_canvas_draw)]
#[test]
fn dimensions_canvas_refused_whole_wakes_for_a_command() {
    cases(|publish| {
        let mut host = Host::new(Kind::Canvas, publish, SOURCE);
        let refused = host.take();
        assert!(refused.whole());
        assert_eq!(host.door.refuse(&refused.stamp()), Verdict::Accepted);
        assert!(host.door.take().unwrap().is_none());
        let a = host.door.find("a").unwrap();
        host.press("show-a");
        let current = host.take();
        assert!(current.whole());
        no_release(host.door.acknowledge(&refused.stamp()));
        assert_eq!(host.apply(&current), [show(a)]);
        no_release(host.door.acknowledge(&current.stamp()));
    });
}

#[test]
fn dimensions_publisher_switch_uses_its_own_delta_base() {
    cases(|publish| {
        let src = edit(SOURCE, "retargeted = true", "retargeted = !retargeted");
        let plan = contract::compile(&src).unwrap().encode();
        let mut plain = super::delivery::open(&plan, publish, "/");
        let mut ordinary = Presented::new();
        ordinary.publish(&mut plain, &[]);
        let h = ordinary.scene.header;
        let first = Acknowledgement::new(h.session, h.revision, h.generation);
        let mut image = exact_engine_images::ImageScene::new(h.session).unwrap();
        assert_eq!(press(&mut plain, "retarget"), Verdict::Accepted);
        let frame = image.take(&mut plain).unwrap().unwrap();
        let mut other = exact_scene_images::Snapshot::default();
        other.apply(&frame).unwrap();
        let image_stamp = super::companion::image_stamp(&frame);
        assert_eq!(
            image.acknowledge_dialogs(&mut plain, first),
            Err(Verdict::StaleGeneration)
        );
        assert_eq!(
            image.acknowledge_dialogs(&mut plain, image_stamp),
            Ok(vec![])
        );
        assert_eq!(
            plain.acknowledge_dialogs(image_stamp),
            Err(Verdict::StaleGeneration)
        );
        assert_eq!(press(&mut plain, "retarget"), Verdict::Accepted);
        assert_eq!(press(&mut plain, "tick"), Verdict::Accepted);
        ordinary.publish(&mut plain, &[]);
        let invoker = node(&mut plain, "invoker");
        let a = node(&mut plain, "a");
        let target = Target::new(
            ordinary.scene.header.revision,
            invoker,
            ordinary.scene.item(invoker).unwrap().node.generation,
        );
        assert_eq!(
            event(
                &mut plain,
                Event::Native {
                    target,
                    kind: NativeEvent::Activate,
                    request: 0,
                    value: String::new(),
                }
            ),
            Verdict::Accepted
        );
        assert_eq!(press(&mut plain, "close-a"), Verdict::Accepted);
        let frame = plain
            .take_revision()
            .unwrap()
            .expect("ordinary activation opened A");
        let stamp = super::delivery::stamp(&frame);
        no_release(image.acknowledge_dialogs(&mut plain, stamp));
        assert!(plain.release_companion_dialogs(stamp).is_empty());
        ordinary.apply(&frame);
        ordinary.ack(&mut plain, &[close(a)]);
        assert_eq!(press(&mut plain, "close-b"), Verdict::Accepted);
        assert!(
            plain.take_revision().unwrap().is_none(),
            "activation opened B"
        );
    });
}

fn entry_state(host: &Host, id: &str) -> (bool, bool) {
    match &host.displayed {
        Displayed::Standard(scene) => {
            let (row, _) = scene
                .tables()
                .sides
                .entries
                .into_iter()
                .map(|(_, row)| row)
                .find(|(_, path)| path == id)
                .unwrap();
            (row.back_guarded(), scene.inert(row.node))
        }
        Displayed::Image(scene) => {
            let (row, _) = scene
                .tables()
                .sides
                .entries
                .into_iter()
                .map(|(_, row)| row)
                .find(|(_, path)| path == id)
                .unwrap();
            (row.back_guarded(), scene.inert(row.node))
        }
    }
}

#[test]
fn dimensions_ineligible_local_does_not_hide_shared_back() {
    cases(|publish| {
        let source = edit(
            SOURCE,
            "            text entry.name",
            "            if entry.name == \"next\"\n              text \"Ineligible\" id=\"guard\"\n            text entry.name",
        );
        for &kind in super::doors::ALL {
            let mut host = Host::new(kind, publish, &source);
            host.settle();
            host.press("use-header");
            host.press("push");
            host.settle();
            assert_eq!(entry_state(&host, "/next"), (true, false), "{kind:?}");
            assert_eq!(host.door.input(Event::Back), Verdict::Accepted);
            assert_eq!(host.door.core().state(&["guarded".into()]).unwrap(), ["1"]);
            assert_eq!(host.door.core().url(), "/next");
        }
    });
}

#[test]
fn dimensions_back_skips_a_guard_under_a_covered_visit() {
    cases(|publish| {
        use exact_kernel::PropId;
        use exact_plan::BindingKind;

        let source = edit(
            SOURCE,
            "          column navigationKey=`${entry.id}`\n            button id=rename && entry.name == \"next\" ? \"guard\" : \"entry-control\" press=localGuard\n              text \"Entry Back\"\n            text entry.name",
            "          if entry.name == \"home\"\n            column navigationKey=`${entry.id}`\n              for child in tab.stack key=child.id\n                if child.name == \"next\"\n                  column testId=`${child.id}`\n                    button id=\"guard\" press=localGuard\n                      text \"Covered Back\"",
        );
        let authored = source.replace("testId=`${child.id}`", "navigationKey=`${child.id}`");
        assert_eq!(
            contract::compile(&authored).unwrap_err().id,
            "lower-route-place"
        );
        let nested = |source: &str| {
            let mut plan = contract::compile(source).unwrap();
            let dynamic = plan.bindings.iter().enumerate().filter_map(|(at, binding)| {
                let (code, _) = plan.read_code(plan.code(binding.expr));
                (binding.kind == BindingKind::Prop && binding.id == PropId::TestId as u16
                    && !matches!(code, [op, _, _, _, _, ret]
                        if *op == exact_plan::Opcode::Str as u8 && *ret == exact_plan::Opcode::Return as u8))
                    .then_some(at)
            }).collect::<Vec<_>>();
            let [at] = dynamic.as_slice() else {
                panic!("one dynamic id: {dynamic:?}")
            };
            plan.bindings.to_mut()[*at].id = PropId::NavigationKey as u16;
            plan.encode()
        };
        let plain = nested(&source);
        let drawing = nested(&format!(
            "{source}      canvas surface=rectangle() width=20 height=10\n"
        ));
        for &kind in super::doors::ALL {
            let mut host = Host::from_plans(kind, publish, &plain, &drawing);
            host.settle();
            host.press("push");
            host.settle();
            let (guarded, inert) = entry_state(&host, "/next");
            assert!(inert, "{kind:?}");
            assert!(host.door.take().unwrap().is_none(), "{kind:?}");
            let verdict = host.door.input(Event::Back);
            assert_eq!((guarded, verdict), (false, Verdict::Accepted), "{kind:?}");
            assert_eq!(host.door.core().url(), "/");
            assert_eq!(host.door.core().state(&["guarded".into()]).unwrap(), ["0"]);
        }
    });
}

#[test]
fn dimensions_completed_image_navigation_runs_back() {
    cases(|publish| {
        let mut host = Host::new(Kind::Image, publish, SOURCE);
        host.settle();
        host.press("use-header");
        host.press("push");
        host.settle();
        let node = host.door.find("header-control").unwrap();
        let Displayed::Image(ref snapshot) = host.displayed else {
            unreachable!()
        };
        let h = snapshot.header;
        let record = Observation::new(
            h.session,
            h.revision,
            h.generation,
            node,
            snapshot.item(node).unwrap().node.generation,
            1,
            Observed::Navigation as u32,
            Phase::Completed as u32,
        );
        let input = |record| Event::Observed {
            record,
            value: vec![],
        };
        for (refused, verdict) in [
            (
                Observation {
                    session: h.session + 1,
                    ..record
                },
                Verdict::WrongSession,
            ),
            (
                Observation {
                    generation: h.generation + 1,
                    ..record
                },
                Verdict::StaleGeneration,
            ),
            (
                Observation {
                    revision: h.revision - 1,
                    ..record
                },
                Verdict::Dropped,
            ),
            (
                Observation {
                    node_generation: record.node_generation + 1,
                    ..record
                },
                Verdict::Dropped,
            ),
            (
                Observation {
                    phase: Phase::Cancelled as u32,
                    ..record
                },
                Verdict::Accepted,
            ),
        ] {
            assert_eq!(host.door.input(input(refused)), verdict);
            assert_eq!(host.door.core().state(&["guarded".into()]).unwrap(), ["0"]);
            assert_eq!(host.door.core().url(), "/next");
            assert!(host.door.take().unwrap().is_none());
        }
        assert_eq!(host.door.input(input(record)), Verdict::Accepted);
        assert_eq!(host.door.core().url(), "/next");
        assert_eq!(host.door.core().state(&["guarded".into()]).unwrap(), ["1"]);
        let a = host.door.find("a").unwrap();
        assert_eq!(host.settle(), [show(a)]);
        assert_eq!(host.door.input(input(record)), Verdict::Dropped);
        assert_eq!(host.door.core().state(&["guarded".into()]).unwrap(), ["1"]);
    });
}

fn navigation_key_plan(source: &str, extra: Option<&str>) -> Vec<u8> {
    let mut plan = contract::compile(source).unwrap();
    let found: Vec<_> = plan
        .bindings
        .iter()
        .enumerate()
        .filter_map(|(at, binding)| {
            if binding.kind != exact_plan::BindingKind::Prop
                || binding.id != exact_kernel::PropId::TestId as u16
            {
                return None;
            }
            let (code, _) = plan.read_code(plan.code(binding.expr));
            match code {
                [op, a, b, c, d, ret]
                    if *op == exact_plan::Opcode::Str as u8
                        && *ret == exact_plan::Opcode::Return as u8 =>
                {
                    (extra
                        == Some(plan.str(exact_plan::StrId(u32::from_le_bytes([*a, *b, *c, *d])))))
                    .then_some(at)
                }
                _ => Some(at),
            }
        })
        .collect();
    assert_eq!(
        found.len(),
        1 + usize::from(extra.is_some()),
        "decoded keys: {found:?}"
    );
    for at in found {
        plan.bindings.to_mut()[at].id = exact_kernel::PropId::NavigationKey as u16;
    }
    plan.encode()
}

fn mutations(seed: &'static str) -> impl Iterator<Item = Option<&'static str>> {
    #[cfg(debug_assertions)]
    let mutation = Some(seed);
    #[cfg(not(debug_assertions))]
    let mutation = {
        let _ = seed;
        None
    };
    std::iter::once(None).chain(mutation.map(Some))
}

fn seed(host: &mut Host, seed: Option<&'static str>) {
    #[cfg(debug_assertions)]
    if let Some(seed) = seed {
        host.door.core_mut().seed_dialog_publisher(seed);
    }
    #[cfg(not(debug_assertions))]
    let _ = (host, seed);
}

#[test]
fn numeric_ancestor_without_a_retained_visit_leaves_back_guard_enabled() {
    cases(|publish| {
        let source = edit(SOURCE, "          column navigationKey=`${entry.id}`\n            button id=rename && entry.name == \"next\" ? \"guard\" : \"entry-control\" press=localGuard\n              text \"Entry Back\"\n            text entry.name", "          column testId=\"98765\"\n            column testId=`${entry.id}`\n              button id=rename && entry.name == \"next\" ? \"guard\" : \"entry-control\" press=localGuard\n                text \"Entry Back\"\n              text entry.name");
        let plain = navigation_key_plan(&source, Some("98765"));
        let canvas = navigation_key_plan(
            &format!("{source}      canvas surface=rectangle() width=20 height=10\n"),
            Some("98765"),
        );
        for &kind in super::doors::ALL {
            for mutation in mutations("numeric ancestor") {
                let mut host = Host::from_plans(kind, publish, &plain, &canvas);
                host.settle();
                seed(&mut host, mutation);
                host.press("push");
                host.press("rename");
                host.settle();
                let entry = entry_state(&host, "/next");
                let verdict = host.door.input(Event::Back);
                let count = host.door.core().state(&["guarded".into()]).unwrap();
                let url = host.door.core().url();
                if mutation.is_none() {
                    assert_eq!(
                        (entry, verdict, url.as_str(), count[0].as_str()),
                        ((true, false), Verdict::Accepted, "/next", "2"),
                        "{kind:?}"
                    );
                } else {
                    assert_eq!(
                        (entry, verdict, url.as_str(), count[0].as_str()),
                        ((false, false), Verdict::Accepted, "/", "0"),
                        "{kind:?}"
                    );
                    println!("the numeric ancestor seed cleared the guard and popped the visit");
                }
            }
        }
    });
}

#[test]
fn nested_outlet_below_covered_entry_leaves_plain_back_available() {
    cases(|publish| {
        let source = edit(
            SOURCE,
            "    next \"/next\"",
            "    next \"/next\"\n    third \"/third\"",
        );
        let source = edit(
            &source,
            "  action guard\n",
            "  action pushThird\n    nav = push(nav, \"/third\")\n  action guard\n",
        );
        let source = edit(&source, "          column navigationKey=`${entry.id}`\n            button id=rename && entry.name == \"next\" ? \"guard\" : \"entry-control\" press=localGuard\n              text \"Entry Back\"\n            text entry.name", "          if entry.name != \"third\"\n            column navigationKey=`${entry.id}`\n              if entry.name == \"home\"\n                column navigationBack=\"nested-guard\"\n                  for child in tab.stack key=child.id\n                    if child.name == \"third\"\n                      column testId=`${child.id}`\n                        button id=\"nested-guard\" press=localGuard\n                          text \"Covered Back\"\n              text entry.name");
        let source = format!(
            "{source}      button press=pushThird testId=\"push-third\"\n        text \"Third\"\n"
        );
        let plain = navigation_key_plan(&source, None);
        let canvas = navigation_key_plan(
            &format!("{source}      canvas surface=rectangle() width=20 height=10\n"),
            None,
        );
        for &kind in super::doors::ALL {
            for mutation in mutations("covered ancestor") {
                let mut host = Host::from_plans(kind, publish, &plain, &canvas);
                host.settle();
                seed(&mut host, mutation);
                host.press("push");
                host.settle();
                host.press("push-third");
                host.settle();
                let entry = entry_state(&host, "/third");
                let verdict = host.door.input(Event::Back);
                if mutation.is_none() {
                    assert_eq!(
                        (entry, verdict, host.door.core().url().as_str()),
                        ((false, true), Verdict::Accepted, "/next"),
                        "{kind:?}"
                    );
                } else {
                    assert_eq!(
                        (entry, verdict, host.door.core().url().as_str()),
                        ((true, true), Verdict::Dropped, "/third"),
                        "{kind:?}"
                    );
                    println!("the covered ancestor seed published a guard and stranded Back");
                }
                assert_eq!(host.door.core().state(&["guarded".into()]).unwrap(), ["0"]);
            }
        }
    });
}

#[test]
fn close_command_leaves_authored_close_for_one_dismissal() {
    cases(|publish| {
        let source = edit(
            SOURCE,
            "  action refuseClose\n    tick = tick + 1\n    showModal(\"missing\")",
            "  action refuseClose\n    tick = tick + 1",
        );
        for &kind in super::doors::ALL {
            for mutation in mutations("dismissal") {
                let mut host = Host::new(kind, publish, &source);
                host.settle();
                seed(&mut host, mutation);
                let a = host.door.find("a").unwrap();
                host.press("show-a");
                assert_eq!(host.settle(), [show(a)]);
                #[cfg(debug_assertions)]
                host.door.core_mut().take_dialog_delivery_work();
                host.press("close-a");
                assert_eq!(host.settle(), [close(a)]);
                #[cfg(debug_assertions)]
                assert_eq!(host.door.core_mut().take_dialog_delivery_work()[1], 1);
                assert_eq!(host.door.core().state(&["tick".into()]).unwrap(), ["0"]);
                let dismissal = Event::Native {
                    target: Target::new(
                        host.displayed.revision(),
                        a,
                        host.displayed.generation(a).unwrap(),
                    ),
                    kind: NativeEvent::Close,
                    request: 1,
                    value: String::new(),
                };
                assert_eq!(host.door.input(dismissal.clone()), Verdict::Accepted);
                let duplicate = host.door.input(dismissal);
                #[cfg(debug_assertions)]
                assert_eq!(host.door.core_mut().take_dialog_delivery_work()[1], 0);
                let ticks = host.door.core().state(&["tick".into()]).unwrap();
                if mutation.is_none() {
                    assert_eq!(duplicate, Verdict::Dropped);
                    assert_eq!(ticks, ["1"]);
                } else {
                    assert_eq!(duplicate, Verdict::Accepted);
                    assert_eq!(ticks, ["2"]);
                    println!("the dismissal seed ran the handler twice");
                }
                assert!(host.settle().is_empty());
                host.press("close-a");
                assert!(host.door.take().unwrap().is_none());
                host.press("show-a");
                assert_eq!(host.settle(), [show(a)]);
            }
        }
    });
}

#[cfg(exact_canvas_draw)]
#[test]
fn canvas_captured_activation_uses_the_acknowledged_predecessor() {
    canvas_activation_after_drawing("invoker", true);
}

#[cfg(exact_canvas_draw)]
#[test]
fn canvas_drops_an_unrelated_activation_from_a_superseded_mount() {
    canvas_activation_after_drawing("tick", false);
}

#[cfg(exact_canvas_draw)]
fn canvas_activation_after_drawing(button: &str, invocation: bool) {
    use exact_engine_api::{DrawList, DrawSession, Draws, ShownInputs};
    use exact_engine_interim::{Calling, CapturedInputs, Drawing, Links, DEFAULT_VIEWPORT};
    cases(|publish| {
        let source = format!("{SOURCE}      canvas surface=rectangle() width=20 height=10\n");
        let plan = contract::compile(&source).unwrap().encode();
        let mut core = Calling::<CapturedInputs<false, true>>::new(
            &plan,
            super::delivery::SESSION,
            Box::new(crate::harness::Fixed),
            DEFAULT_VIEWPORT,
            exact_engine_interim::Linked(Links::ALL, publish),
        )
        .unwrap();
        core.select_dialog_commands().unwrap();
        let mut host = Drawing::new(
            core,
            DrawSession::new(super::delivery::SESSION).advance(),
            &["rectangle"],
            1.,
        )
        .unwrap();
        host.open("/").unwrap();
        let first = host.take_canvas_revision().unwrap().unwrap();
        let mut shown = Snapshot::default();
        shown.apply(&first.scene).unwrap();
        assert_eq!(
            host.acknowledge_canvas_dialogs(&first.acknowledgement),
            Ok(vec![])
        );
        let button = node(&mut host, button);
        let target = Target::new(
            shown.header.revision,
            button,
            shown.item(button).unwrap().node.generation,
        );
        let capture = host.shown_identity();
        let draw = host.take_draws().unwrap().pop().unwrap();
        assert_eq!(
            host.deliver(
                &draw.capability,
                Reply::Drawn(Ok(DrawList {
                    lists: vec![],
                    wants_frame: false
                }))
            ),
            Verdict::Accepted
        );
        let second = host.take_canvas_revision().unwrap().unwrap();
        assert!(host.drawing_only());
        shown.apply(&second.scene).unwrap();
        if invocation {
            assert_eq!(
                host.acknowledge_canvas_dialogs(&second.acknowledgement),
                Ok(vec![])
            );
        }
        assert_eq!(
            host.post_shown(
                capture,
                target.revision,
                target.generation,
                Event::Native {
                    target,
                    kind: NativeEvent::Activate,
                    request: 0,
                    value: String::new(),
                }
            ),
            Verdict::Queued
        );
        let verdict = host.run();
        if !invocation {
            assert_eq!(verdict, Verdict::Dropped);
            assert_eq!(host.state(&["tick".into()]).unwrap(), ["0"]);
            return;
        }
        assert_eq!(verdict, Verdict::Accepted);
        let a = node(&mut host, "a");
        assert_eq!(press(&mut host, "close-a"), Verdict::Accepted);
        let closing = host.take_canvas_revision().unwrap().unwrap();
        shown.apply(&closing.scene).unwrap();
        assert_eq!(
            host.acknowledge_canvas_dialogs(&closing.acknowledgement),
            Ok(vec![close(a)])
        );
    });
}

#[test]
fn image_without_a_dialog_carrier_runs_completed_navigation() {
    cases(|publish| {
        let source = SOURCE
            .replace(" navigationBack=\"guard\"", "")
            .replace("    showModal(\"a\")\n  action", "\n  action")
            .replace(
                "  action showA\n\n",
                "  action showA\n    guarded = guarded + 1\n",
            )
            .replace("showModal(\"missing\")", "guarded = guarded + 1")
            .replace("close(\"a\")", "guarded = guarded + 1")
            .replace("close(\"b\")", "guarded = guarded + 1");
        let plan = contract::compile(&source).unwrap().encode();
        use exact_engine_interim::{Linked, Links, DEFAULT_VIEWPORT};
        let mut engine = Interim::from_plan(
            &plan,
            super::delivery::SESSION,
            Box::new(crate::harness::Fixed),
            DEFAULT_VIEWPORT,
            Linked(Links::ALL, publish),
        )
        .unwrap();
        assert!(!engine.select_dialog_commands().unwrap());
        engine.open("/next").unwrap();
        let mut host = exact_engine_images::Imaged::new(engine, super::delivery::SESSION).unwrap();
        let first = host.take_revision().unwrap().unwrap();
        let mut snapshot = exact_scene_images::Snapshot::default();
        snapshot.apply(&first).unwrap();
        assert_eq!(
            host.acknowledge(super::companion::image_stamp(&first)),
            Verdict::Accepted
        );
        let node = node(&mut host.engine, "header-control");
        let h = snapshot.header;
        let record = Observation::new(
            h.session,
            h.revision,
            h.generation,
            node,
            snapshot.item(node).unwrap().node.generation,
            1,
            Observed::Navigation as u32,
            Phase::Completed as u32,
        );
        for verdict in [Verdict::Accepted, Verdict::Dropped] {
            assert_eq!(
                host.post(Event::Observed {
                    record,
                    value: vec![]
                }),
                Verdict::Queued
            );
            assert_eq!(host.run(), verdict);
            assert_eq!(host.url(), "/");
        }
    });
}

#[cfg(exact_canvas_draw)]
#[test]
fn canvas_plain_acknowledgement_consumes_the_batch() {
    cases(|publish| {
        let mut host = Host::new(Kind::Canvas, publish, SOURCE);
        host.settle();
        host.press("show-a");
        let frame = host.take();
        host.displayed.apply(&frame).unwrap();
        assert_eq!(host.door.silent(&frame.stamp()), Verdict::Accepted);
        assert_eq!(host.door.acknowledge(&frame.stamp()), Ok(vec![]));
        host.press("close-a");
        assert!(host.door.take().unwrap().is_none());
    });
}
