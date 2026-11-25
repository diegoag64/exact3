use super::{close, show};
use crate::harness::{captured, node};
use exact_engine_api::{
    Acknowledgement, DialogCommand, DialogCommands, Engine, Event, ShownIdentity, ShownInputs,
    Verdict,
};
use exact_engine_images::ImageScene;
use exact_engine_interim::{CapturedInputs, Interim};
use exact_scene::{NativeEvent, Target};

const SESSION: u64 = 79;
const SOURCE: &str = r#"component App
  state closes = 0
  state tick = 0
  action showLower
    showModal("lower")
  action showUpper
    showModal("upper")
  action closeLower
    close("lower")
  action onUpperClose
    closes = closes + 1
  action tickLabel
    tick = tick + 1
  view
    column
      button "Show lower" press=showLower testId="show-lower"
      button "Show upper" press=showUpper testId="show-upper"
      button "Close lower" press=closeLower testId="close-lower"
      button "Tick" press=tickLabel testId="tick"
      text `${tick}`
      dialog id="lower" testId="lower"
        text "Lower"
      dialog id="upper" testId="upper" close=onUpperClose
        text "Upper"
"#;

enum Publication {
    Ordinary(exact_scene::Snapshot),
    Image(ImageScene, exact_scene_images::Snapshot),
}

type Core = Interim<CapturedInputs<false, true>>;

struct Host {
    engine: Core,
    publication: Publication,
}

impl Host {
    fn publish(&mut self, expected: &[DialogCommand]) {
        let commands = match &mut self.publication {
            Publication::Ordinary(shown) => {
                let revision = self
                    .engine
                    .take_revision()
                    .unwrap()
                    .expect("ordinary revision");
                shown.apply(&revision).unwrap();
                let h = shown.header;
                self.engine.acknowledge_dialogs(Acknowledgement::new(
                    h.session,
                    h.revision,
                    h.generation,
                ))
            }
            Publication::Image(image, shown) => {
                let revision = image
                    .take_with_access(&mut self.engine, None)
                    .unwrap()
                    .expect("image revision");
                shown.apply(&revision).unwrap();
                let h = shown.header;
                image.acknowledge_dialogs(
                    &mut self.engine,
                    Acknowledgement::new(h.session, h.revision, h.generation),
                )
            }
        };
        assert_eq!(commands.as_deref(), Ok(expected));
    }

    fn target(&mut self, id: &str) -> Target {
        let node = node(&mut self.engine, id);
        match &self.publication {
            Publication::Ordinary(shown) => Target::new(
                shown.header.revision,
                node,
                shown.item(node).unwrap().node.generation,
            ),
            Publication::Image(_, shown) => Target::new(
                shown.header.revision,
                node,
                shown.item(node).unwrap().node.generation,
            ),
        }
    }

    fn input(&mut self, identity: ShownIdentity, target: Target, event: Event) -> Verdict {
        match &mut self.publication {
            Publication::Ordinary(_) => {
                assert_eq!(
                    self.engine
                        .post_shown(identity, target.revision, target.generation, event),
                    Verdict::Queued
                );
                self.engine.run()
            }
            Publication::Image(image, _) => {
                assert_eq!(
                    self.engine.post(Event::Press { node: target.node }),
                    Verdict::Queued
                );
                assert_eq!(self.engine.take_posted().unwrap().len(), 1);
                image.dispatch_shown(&mut self.engine, identity, target, event)
            }
        }
    }

    fn press(&mut self, id: &str) {
        let target = self.target(id);
        let identity = self.engine.shown_identity();
        assert_eq!(
            self.input(identity, target, Event::Press { node: target.node }),
            Verdict::Accepted,
            "{id}"
        );
    }

    fn report_stack(&mut self, nodes: &[u32]) {
        match &mut self.publication {
            Publication::Ordinary(_) => self.engine.set_presented_dialogs(nodes),
            Publication::Image(image, _) => image.set_presented_dialogs(&mut self.engine, nodes),
        }
    }

    fn deliver_close(&mut self, identity: ShownIdentity, target: Target) -> Verdict {
        self.input(
            identity,
            target,
            Event::Native {
                target,
                kind: NativeEvent::Close,
                request: 0,
                value: String::new(),
            },
        )
    }
}

fn stacked_close(image: bool, retained: usize, seed: bool) -> usize {
    let source = format!("{SOURCE}{}", "      text \"Retained\"\n".repeat(retained));
    let mut engine = captured::<false, true>(&source, SESSION);
    assert!(engine.select_dialog_commands().unwrap());
    engine.open("/").unwrap();
    let publication = if image {
        Publication::Image(ImageScene::new(SESSION).unwrap(), Default::default())
    } else {
        Publication::Ordinary(Default::default())
    };
    let mut host = Host {
        engine,
        publication,
    };
    host.publish(&[]);
    let lower = host.target("lower").node;
    let upper = host.target("upper").node;
    host.press("show-lower");
    host.publish(&[show(lower)]);
    host.report_stack(&[lower]);
    host.press("show-upper");
    host.publish(&[show(upper)]);
    host.report_stack(&[lower, upper]);

    host.press("close-lower");
    #[cfg(debug_assertions)]
    {
        host.engine.take_dialog_delivery_work();
        host.engine.seed_dialog_walk(seed);
    }
    #[cfg(not(debug_assertions))]
    assert!(!seed);
    let start = std::time::Instant::now();
    host.publish(&[close(lower)]);
    #[cfg(debug_assertions)]
    let reads = {
        host.engine.seed_dialog_walk(false);
        let work = host.engine.take_dialog_delivery_work();
        assert_eq!(work[1], 2, "one pending record for each dismissed dialog");
        host.engine.take_close_stack_reads()
    };
    #[cfg(not(debug_assertions))]
    let reads = 0;
    println!("stacked close: image={image}, retained={retained}, seed={seed}, {reads} stack reads in {:?}", start.elapsed());
    let identity = host.engine.shown_identity();
    let lower = host.target("lower");
    let upper = host.target("upper");
    assert_eq!(upper.revision, lower.revision);
    host.report_stack(&[]);
    for _ in 0..2 {
        host.press("tick");
        host.publish(&[]);
    }
    let current = host.target("upper");
    assert_eq!(current.revision, upper.revision + 2);
    assert_eq!(current.generation, upper.generation);

    // UIKit reports the empty stack first and delivers close callbacks topmost first.
    let wrong = Target::new(upper.revision - 1, upper.node, upper.generation);
    assert_eq!(host.deliver_close(identity, wrong), Verdict::Dropped);
    assert_eq!(host.deliver_close(identity, upper), Verdict::Accepted);
    assert_eq!(host.deliver_close(identity, lower), Verdict::Accepted);
    assert_eq!(host.deliver_close(identity, upper), Verdict::Dropped);
    assert_eq!(host.deliver_close(identity, lower), Verdict::Dropped);
    assert_eq!(host.engine.state(&["closes".into()]).unwrap(), ["1"]);
    host.press("show-upper");
    host.publish(&[show(upper.node)]);
    reads
}

#[test]
fn deferred_commanded_close_settles_both_stacked_dialogs() {
    for image in [false, true] {
        for retained in [8, 64] {
            let _reads = stacked_close(image, retained, false);
            // One read for the target and two per dialog above it.
            #[cfg(debug_assertions)]
            assert_eq!(_reads, 3);
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn the_close_work_law_refuses_a_retained_scene_walk() {
    for image in [false, true] {
        for retained in [8, 64] {
            let reads = stacked_close(image, retained, true);
            assert!(reads > 3, "the seeded walk passed the three-read bound");
        }
    }
}
