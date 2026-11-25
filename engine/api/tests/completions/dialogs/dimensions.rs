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
        let mut image = exact_engine_images::Imaged::new(plain, h.session).unwrap();
        assert_eq!(press(&mut image.engine, "retarget"), Verdict::Accepted);
        let frame = image.take_revision().unwrap().unwrap();
        let mut other = exact_scene_images::Snapshot::default();
        other.apply(&frame).unwrap();
        let image_stamp = super::companion::image_stamp(&frame);
        no_release(image.acknowledge_dialogs(first));
        assert_eq!(image.acknowledge_dialogs(image_stamp), Ok(vec![]));
        no_release(DialogCommands::acknowledge_dialogs(
            &mut *image,
            image_stamp,
        ));
        assert_eq!(press(&mut image.engine, "retarget"), Verdict::Accepted);
        assert_eq!(press(&mut image.engine, "tick"), Verdict::Accepted);
        ordinary.publish(&mut image.engine, &[]);
        let invoker = node(&mut image.engine, "invoker");
        let a = node(&mut image.engine, "a");
        let b = node(&mut image.engine, "b");
        let target = Target::new(
            ordinary.scene.header.revision,
            invoker,
            ordinary.scene.item(invoker).unwrap().node.generation,
        );
        assert_eq!(
            event(
                &mut image.engine,
                Event::Native {
                    target,
                    kind: NativeEvent::Activate,
                    request: 0,
                    value: String::new(),
                }
            ),
            Verdict::Accepted
        );
        assert_eq!(press(&mut image.engine, "close-a"), Verdict::Accepted);
        let frame = image.engine.take_revision().unwrap();
        let stamp = frame.as_ref().map(super::delivery::stamp);
        no_release(image.acknowledge_dialogs(image_stamp));
        if let Some(stamp) = stamp {
            no_release(image.acknowledge_dialogs(stamp));
            assert!(image.engine.release_companion_dialogs(stamp).is_empty());
        }
        ordinary.apply(&frame.expect("close A must use the ordinary publisher's invocation"));
        ordinary.ack(&mut image.engine, &[close(a)]);
        assert_eq!(press(&mut image.engine, "close-b"), Verdict::Accepted);
        assert!(
            image.engine.take_revision().unwrap().is_none(),
            "activation opened B ({b})"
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
