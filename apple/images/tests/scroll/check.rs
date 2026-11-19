use super::*;
use exact_engine_interim::Links;
use std::path::Path;

const SCROLL_ENTRY: unsafe fn(*mut c_void, u64, *const Target, f64) -> bool = scroll;

struct Measure;

impl Platform for Measure {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Metrics {
            width: (text.len() as f32 * size).min(width),
            height: size,
            baseline: size,
        }
    }
}

struct Host(*mut c_void);

impl Host {
    fn new() -> Self {
        let base = boot(true);
        let mut host = Self(unsafe { image_session(Box::into_raw(Box::new(base)).cast(), 28) });
        host.publish();
        host
    }

    fn session(&mut self) -> &mut ImageSession {
        unsafe { &mut *self.0.cast::<ImageSession>() }
    }

    fn publish(&mut self) {
        let raw = unsafe { exact_images_take(self.0) };
        assert!(!raw.is_null(), "expected a new publication");
        let revision = unsafe { Box::from_raw(raw.cast::<Revision>()) };
        let h = revision.header;
        assert!(unsafe {
            exact_images_acknowledge(
                self.0,
                &Acknowledgement::new(h.session, h.revision, h.generation),
            )
        });
    }

    fn target(&mut self, name: &str) -> Target {
        let s = self.session();
        let answer = s
            .base
            .engine()
            .unwrap()
            .sync(Question::Find {
                test_id: name.into(),
            })
            .unwrap();
        let Answered::Node(Some(id)) = answer else {
            panic!("missing {name}")
        };
        let shown = s.images.producer.snapshot();
        Target::new(
            shown.header.revision,
            id,
            shown.item(id).unwrap().node.generation,
        )
    }

    fn report(&self, target: Target) -> bool {
        unsafe { SCROLL_ENTRY(self.0, 28, &target, 10_000.) }
    }

    fn seeded_report<const SEED: u8>(&self, target: Target) -> bool {
        if SEED == 0 {
            self.report(target)
        } else {
            unsafe { scroll_checked::<SEED>(self.0, 28, &target, 10_000.) }
        }
    }

    fn turns(&mut self) -> Vec<Turn> {
        self.session().base.engine().unwrap().turns(0)
    }

    fn edges(&mut self, probe: Target) -> Vec<String> {
        let result = self
            .session()
            .base
            .engine()
            .unwrap()
            .sync(Question::Text { node: probe.node });
        let Ok(Answered::Texts(text)) = result else {
            panic!("missing edges: {result:?}")
        };
        text
    }
}

fn boot(image: bool) -> Session {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../images/tests/scroll/app.contract");
    let source = std::fs::read_to_string(fixture).unwrap();
    let image_row = "            image \"symbol:star\" width=16 height=16\n";
    assert_eq!(source.matches(image_row).count(), 1);
    let source = if image {
        source
    } else {
        source.replacen(image_row, "", 1)
    };
    let plan = contract::compile(&source).unwrap().encode();
    Session::boot::<true>(&plan, 28, 390., 844., 17., Box::new(Measure), Links::ALL).unwrap()
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe { exact_images_free(self.0) }
    }
}

fn replaced_rows<const SEED: u8>(publish_first: bool) -> Result<(), &'static str> {
    let mut host = Host::new();
    let first = host.target("first");
    let edges = host.target("edges");
    let replace = host.target("replace");
    assert!(unsafe { exact_images_press(host.0, &replace) });
    if publish_first {
        assert!(unsafe { exact_images_run(host.0) });
        host.publish();
    }
    let at = host.turns().len();
    assert!(unsafe { scroll_checked::<SEED>(host.0, 28, &first, 115.) });
    let turns = host.turns();
    let current = if publish_first {
        host.target("first")
    } else {
        let engine = &host.session().base.engine().unwrap().engine;
        assert!(engine
            .image_read(|kernel, _, _| {
                kernel
                    .node(first.node)
                    .is_some_and(|node| node.key.generation == first.generation)
            })
            .unwrap());
        first
    };
    assert_eq!(
        (current.node, current.generation),
        (first.node, first.generation)
    );
    if publish_first {
        assert!(current.revision > first.revision);
    } else {
        assert!(
            matches!(turns[at].cause, Cause::Event(Event::Press { node }) if node == replace.node)
        );
    }
    let report = turns.last().unwrap();
    let visible = host.edges(edges);
    if SEED == ALLOW_OLD_SCROLL {
        assert_eq!(visible, ["First: 1 Second: 0"]);
        assert_eq!(report.verdict, Verdict::Accepted);
        assert!(report.writes.iter().any(|write| write.slot == "firstEdges"));
    }
    if !dropped(report, first) || visible != ["First: 0 Second: 0"] {
        return Err("an old middle offset reached the replacement rows");
    }
    Ok(())
}

#[test]
fn older_scroll_drops_when_the_same_list_replaces_its_rows() {
    for publish_first in [true, false] {
        replaced_rows::<0>(publish_first).unwrap();
        let cause = replaced_rows::<ALLOW_OLD_SCROLL>(publish_first).unwrap_err();
        assert_eq!(cause, "an old middle offset reached the replacement rows");
        eprintln!("older-offset seed refused (publish first: {publish_first}): {cause}");
    }
}

#[test]
fn core_also_drops_the_middle_offset_after_rows_are_replaced() {
    use exact_apple_inputs::entries::exact_session_scrolled;
    use exact_apple_session::exact_session_press;
    let mut base = boot(false);
    let raw = (&mut base as *mut Session).cast();
    let mut shown = exact_core_scene::Snapshot::default();
    let mut publish = |s: &mut Session| {
        let r = s.take().unwrap();
        shown.apply(&r).unwrap();
        let h = r.header;
        assert_eq!(
            s.engine().unwrap().acknowledge(Acknowledgement::new(
                h.session,
                h.revision,
                h.generation
            )),
            Verdict::Accepted
        );
        shown.clone()
    };
    let snapshot = publish(&mut base);
    let target = |s: &mut Session, name: &str| {
        let Answered::Node(Some(node)) = s
            .engine()
            .unwrap()
            .sync(Question::Find {
                test_id: name.into(),
            })
            .unwrap()
        else {
            panic!("missing {name}");
        };
        Target::new(
            snapshot.header.revision,
            node,
            snapshot.item(node).unwrap().node.generation,
        )
    };
    let first = target(&mut base, "first");
    let replace = target(&mut base, "replace");
    let edges = target(&mut base, "edges");
    assert!(unsafe { exact_session_press(raw, &replace) && exact_session_run(raw) });
    let current = publish(&mut base);
    assert!(current.header.revision > first.revision);
    assert_eq!(
        current.item(first.node).unwrap().node.generation,
        first.generation
    );
    assert!(unsafe { exact_session_scrolled(raw, 28, &first, 115.) });
    let engine = base.engine().unwrap();
    assert!(dropped(engine.turns(0).last().unwrap(), first));
    assert_eq!(
        engine.sync(Question::Text { node: edges.node }),
        Ok(Answered::Texts(vec!["First: 0 Second: 0".into()]))
    );
}

fn ordered_scroll<const SEED: u8>() -> Result<(), &'static str> {
    let mut host = Host::new();
    let edges = host.target("edges");
    let second = host.target("second");
    let remove = host.target("remove");
    let before = host.turns().len();
    assert!(unsafe { exact_images_press(host.0, &remove) });
    host.seeded_report::<SEED>(second);
    if host.edges(edges) != ["First: 0 Second: 0"] {
        return Err("the second edge ran before the queued Remove action");
    }
    let turns = host.turns();
    let [press, scroll] = &turns[before..] else {
        return Err("expected a press and a scroll observation");
    };
    if !matches!(press.cause, Cause::Event(Event::Press { node }) if node == remove.node)
        || press.verdict != Verdict::Accepted
        || !dropped(scroll, second)
    {
        return Err("the report was not dropped after the queued Remove action");
    }
    Ok(())
}

fn dropped(turn: &Turn, target: Target) -> bool {
    matches!(&turn.cause, Cause::Event(Event::Observed { record, .. })
        if (record.node, record.node_generation, record.revision) == (target.node, target.generation, target.revision))
        && turn.verdict == Verdict::Dropped
        && turn.writes.is_empty()
}

#[test]
fn scroll_resolves_after_an_earlier_queued_press() {
    ordered_scroll::<0>().unwrap();
    let cause = ordered_scroll::<SKIP_EARLIER_INPUT>().unwrap_err();
    assert_eq!(cause, "the second edge ran before the queued Remove action");
    eprintln!("queued-input seed refused: {cause}");
}

fn queued_input<const SEED: u8>(earlier: usize, later: usize) -> Result<(), &'static str> {
    let mut host = Host::new();
    let removed = host.target("second");
    let press = host.target("remove");
    let other = host.target("replace");
    let edges = host.target("edges");
    let before = host.turns().len();
    let post = |host: &mut Host| {
        assert_eq!(
            host.session()
                .base
                .engine()
                .unwrap()
                .post(Event::Press { node: other.node }),
            Verdict::Queued
        );
    };
    for _ in 0..earlier {
        post(&mut host);
    }
    assert!(unsafe { exact_images_press(host.0, &press) });
    for _ in 0..later {
        post(&mut host);
    }
    if !host.seeded_report::<SEED>(removed) {
        return Err("a full engine queue refused the earlier companion press");
    }
    let turns = host.turns();
    if turns[before..turns.len() - 1]
        .iter()
        .map(|turn| match turn {
            Turn {
                cause: Cause::Event(Event::Press { node }),
                verdict: Verdict::Accepted,
                ..
            } => Some(*node),
            _ => None,
        })
        .ne(std::iter::repeat_n(Some(other.node), earlier)
            .chain(std::iter::once(Some(press.node)))
            .chain(std::iter::repeat_n(Some(other.node), later)))
    {
        return Err("later engine inputs overtook the companion press or were lost");
    }
    assert!(dropped(turns.last().unwrap(), removed));
    assert_eq!(host.edges(edges), ["First: 0 Second: 0"]);
    assert!(host.session().pending.is_empty());
    assert!(host
        .session()
        .base
        .engine()
        .unwrap()
        .engine
        .posted()
        .is_empty());
    Ok(())
}

#[test]
fn companion_press_precedes_later_engine_inputs_even_at_capacity() {
    for (later, seeded_failure) in [
        (
            2,
            "later engine inputs overtook the companion press or were lost",
        ),
        (
            16,
            "a full engine queue refused the earlier companion press",
        ),
    ] {
        let start = std::time::Instant::now();
        queued_input::<0>(0, later).unwrap();
        queued_input::<0>(1, later).unwrap();
        eprintln!(
            "queue: {later} later inputs, {} and {} total recorded turns, {:?}",
            later + 2,
            later + 3,
            start.elapsed()
        );
        let cause = queued_input::<POP_THEN_POST>(0, later).unwrap_err();
        assert_eq!(cause, seeded_failure);
        eprintln!("pop-then-post seed refused: {cause}");
        let cause = queued_input::<DUPLICATE_INPUT>(0, later).unwrap_err();
        assert_eq!(
            cause,
            "later engine inputs overtook the companion press or were lost"
        );
        eprintln!("extra-transfer seed refused: {cause}");
    }
}

#[test]
fn companion_edit_refuses_a_full_engine_queue_at_post() {
    check_full_queue(|host, target, text| unsafe {
        exact_images_text(host.0, &target, text.as_ptr(), text.len())
    })
    .unwrap();
    let seed = check_full_queue(|host, target, text| {
        let session = host.session();
        let queued = session.base.engine().unwrap().engine.posted();
        session
            .pending
            .extend(queued.drain(..).map(Pending::Engine));
        session.pending.push_back(Pending::Shown(
            target,
            Event::Text {
                node: target.node,
                text: std::str::from_utf8(text).unwrap().into(),
            },
        ));
        true
    });
    assert_eq!(seed, Err("the companion accepted an edit at capacity"));
    eprintln!("queue seed refused: {}", seed.unwrap_err());
}

fn check_full_queue(
    edit: impl FnOnce(&mut Host, Target, &[u8]) -> bool,
) -> Result<(), &'static str> {
    let mut host = Host::new();
    let target = host.target("replace");
    let before = host.turns().len();
    let session = host.session();
    let engine = session.base.engine().unwrap();
    let event = Event::Press { node: target.node };
    while engine.post(event.clone()) == Verdict::Queued {}
    let count = engine.engine.posted().len();
    assert_eq!(count, 16);
    if edit(&mut host, target, b"Refused") {
        return Err("the companion accepted an edit at capacity");
    }
    let session = host.session();
    assert!(session.base.image_error().contains("QueueFull"));
    assert!(session.pending.is_empty());
    assert_eq!(session.base.engine().unwrap().engine.posted().len(), count);
    assert!(unsafe { drain_input(host.0) });
    assert_eq!(host.turns().len() - before, count);
    Ok(())
}

fn wake_after_press(
    wake: unsafe extern "C" fn(*mut c_void, f64) -> bool,
) -> Result<(), &'static str> {
    let mut host = Host::new();
    let arm = host.target("arm");
    let remove = host.target("remove");
    assert!(unsafe { exact_images_press(host.0, &arm) && exact_images_run(host.0) });
    let (mut at, mut leeway) = (0., 0.);
    assert!(unsafe { inputs::exact_session_deadline(host.0, 0., &mut at, &mut leeway) });
    let before = host.turns().len();
    assert!(unsafe { exact_images_press(host.0, &remove) && wake(host.0, at) });
    if !matches!(&host.turns()[before..], [press, clock]
        if matches!(press.cause, Cause::Event(Event::Press { node }) if node == remove.node)
            && matches!(clock.cause, Cause::Event(Event::Clock { .. }))
            && press.verdict == Verdict::Accepted && clock.verdict == Verdict::Accepted)
    {
        return Err("the clock overtook the queued companion press");
    }
    Ok(())
}

#[test]
fn wake_keeps_its_order_after_companion_input() {
    wake_after_press(exact_images_wake).unwrap();
    let cause = wake_after_press(inputs::exact_session_wake).unwrap_err();
    assert_eq!(cause, "the clock overtook the queued companion press");
    eprintln!("direct clock seed refused: {cause}");
}

fn covered_scroll<const SEED: u8>() -> Result<(), &'static str> {
    let mut host = Host::new();
    let first = host.target("first");
    let edges = host.target("edges");
    let s = host.session();
    assert!(s.base.open("/detail"));
    let engine = &s.base.engine().unwrap().engine;
    assert!(engine
        .image_read(|kernel, _, _| {
            kernel
                .node(first.node)
                .is_some_and(|node| node.key.generation == first.generation)
        })
        .unwrap());
    let before = host.turns().len();
    host.seeded_report::<SEED>(first);
    let turns = host.turns();
    if !matches!(&turns[before..], [scroll] if dropped(scroll, first)) {
        return Err("the report targeted a list covered by the detail route");
    }
    assert_eq!(host.edges(edges), ["First: 0 Second: 0"]);
    Ok(())
}

#[test]
fn scroll_drops_a_covered_node_still_in_its_kernel_slot() {
    covered_scroll::<0>().unwrap();
    let cause = covered_scroll::<KERNEL_SLOT_ONLY>().unwrap_err();
    assert_eq!(
        cause,
        "the report targeted a list covered by the detail route"
    );
    eprintln!("kernel-slot seed refused: {cause}");
}
fn batch<const SEED: u8>() -> Result<(), &'static str> {
    let mut host = Host::new();
    let first = host.target("first");
    let second = host.target("second");
    let edges = host.target("edges");
    assert!(
        first.node < second.node,
        "the flush orders its scrolls by node"
    );
    assert!(host.report(first), "the first scroll fires its edge");
    if !host.seeded_report::<SEED>(second) {
        return Err("the obsolete second scroll caused a host refusal");
    }
    assert!(host.session().base.image_error().is_empty());
    assert_eq!(host.edges(edges), ["First: 1 Second: 0"]);
    assert!(dropped(host.turns().last().unwrap(), second));
    Ok(())
}

#[test]
fn a_second_report_in_the_same_batch_drops_without_refusal() {
    batch::<0>().unwrap();
    let cause = batch::<REFUSE_DROPPED_SCROLL>().unwrap_err();
    assert_eq!(cause, "the obsolete second scroll caused a host refusal");
    eprintln!("stale-refusal seed refused: {cause}");
}

#[test]
fn malformed_scroll_refuses_before_running_earlier_input() {
    let mut host = Host::new();
    let first = host.target("first");
    let remove = host.target("remove");
    assert!(unsafe { exact_images_press(host.0, &remove) });
    let before = host.turns().len();
    assert!(!unsafe { SCROLL_ENTRY(host.0, 28, &first, f64::NAN) });
    assert_eq!(host.turns().len(), before);
    assert_eq!(host.session().pending.len(), 1);
    assert!(host.session().base.image_error().contains("finite offset"));
}
