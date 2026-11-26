use super::*;
use exact_engine_images::Imaged;
use exact_scene::{Observed, Phase};

const SOURCE: &str = r#"component App
  state draft = "start"
  state saved = ""
  state edits = 0
  state changes = 0
  state visible = true
  state concealed = true
  state divisor = 1
  state result = 0
  action edit(value: string)
    draft = value
    edits = edits + 1
  action finish(value: string)
    saved = value
    changes = changes + 1
    result = 1 / divisor
  action setDraft
    draft = "B"
  action hide
    visible = false
  action show
    visible = true
  action reveal
    concealed = false
  action conceal
    concealed = true
  action deny
    divisor = 0
  action allow
    divisor = 1
  view
    column
      if visible
        input value=draft READERS TYPE testId="field" aria-label="Field"
      button "Set draft" press=setDraft testId="set"
      button "Hide" press=hide testId="hide"
      button "Show" press=show testId="show"
      button "Reveal" press=reveal testId="reveal"
      button "Conceal" press=conceal testId="conceal"
      button "Deny" press=deny testId="deny"
      button "Allow" press=allow testId="allow"
"#;

enum Door {
    Ordinary(EngineUnderTest, Snapshot),
    Image(Imaged<CapturedInputs<false, true>>),
}

#[derive(Clone, Copy)]
struct Display {
    header: Acknowledgement,
    field: Target,
}

impl Door {
    fn new(image: bool, readers: &str, field_type: &str) -> Self {
        Self::with_fields(image, readers, field_type, 0)
    }

    fn with_fields(image: bool, readers: &str, field_type: &str, additional: usize) -> Self {
        let source = SOURCE
            .replace("READERS", readers)
            .replace("TYPE", field_type);
        let fields = (0..additional)
            .map(|index| {
                format!(
                    "        input change=finish testId=\"extra-{index}\" aria-label=\"Extra\"\n"
                )
            })
            .collect::<String>();
        let source = source.replace(
            "      button \"Set draft\"",
            &format!("{fields}      button \"Set draft\""),
        );
        Self::from_engine(image, engine(&source, RECEIPTS))
    }

    fn from_engine(image: bool, engine: EngineUnderTest) -> Self {
        if image {
            Self::Image(Imaged::new(engine, 7).unwrap())
        } else {
            Self::Ordinary(engine, Snapshot::default())
        }
    }

    fn core(&mut self) -> &mut EngineUnderTest {
        match self {
            Self::Ordinary(engine, _) => engine,
            Self::Image(engine) => &mut engine.engine,
        }
    }

    fn run(&mut self) -> Verdict {
        match self {
            Self::Ordinary(engine, _) => engine.run(),
            Self::Image(engine) => engine.run(),
        }
    }

    fn node(&mut self, id: &str) -> Node {
        let question = Question::Find { test_id: id.into() };
        let found = match self {
            Self::Ordinary(engine, _) => engine.sync(question),
            Self::Image(engine) => engine.sync(question),
        };
        let Answered::Node(Some(node)) = found.unwrap() else {
            panic!("missing {id}");
        };
        node
    }

    fn take(&mut self) -> Acknowledgement {
        match self {
            Self::Ordinary(engine, snapshot) => {
                let revision = engine.take_revision().unwrap().unwrap();
                snapshot.apply(&revision).unwrap();
                let h = snapshot.header;
                Acknowledgement::new(h.session, h.revision, h.generation)
            }
            Self::Image(engine) => {
                let h = engine.take_revision().unwrap().unwrap().header;
                Acknowledgement::new(h.session, h.revision, h.generation)
            }
        }
    }

    fn acknowledge(&mut self, shown: Acknowledgement) {
        let verdict = match self {
            Self::Ordinary(engine, _) => engine.acknowledge(shown),
            Self::Image(engine) => engine.acknowledge(shown),
        };
        assert_eq!(verdict, Verdict::Accepted);
    }

    fn shown(&mut self, header: Acknowledgement, id: &str) -> Display {
        let node = self.node(id);
        let generation = match self {
            Self::Ordinary(_, snapshot) => snapshot.item(node).unwrap().node.generation,
            Self::Image(engine) => {
                engine
                    .scene
                    .producer
                    .snapshot()
                    .item(node)
                    .unwrap()
                    .node
                    .generation
            }
        };
        Display {
            header,
            field: Target::new(header.revision, node, generation),
        }
    }

    fn display(&mut self) -> Display {
        let header = self.take();
        self.acknowledge(header);
        self.shown(header, "field")
    }

    fn publication_pending(&mut self) -> bool {
        match self {
            Self::Ordinary(engine, _) => engine.take_revision().unwrap().is_some(),
            Self::Image(engine) => engine.take_revision().unwrap().is_some(),
        }
    }

    fn press(&mut self, id: &str) {
        let node = self.node(id);
        assert_eq!(self.core().post(Event::Press { node }), Verdict::Queued);
        assert_eq!(self.run(), Verdict::Accepted);
    }

    fn text(&mut self, shown: Display, value: &str) -> Verdict {
        let core = self.core();
        let identity = core.shown_identity();
        assert_eq!(
            core.post_shown(
                identity,
                shown.header.revision,
                shown.field.generation,
                Event::Text {
                    node: shown.field.node,
                    text: value.into(),
                },
            ),
            Verdict::Queued
        );
        self.run()
    }

    fn post(&mut self, record: Observation, value: &str, secure: bool) {
        assert_eq!(
            self.core().post_observation(ShownInput::observation(
                record,
                value.as_bytes().to_vec(),
                secure,
            )),
            Verdict::Queued
        );
    }

    fn observe(&mut self, record: Observation, value: &str, secure: bool) -> Verdict {
        self.post(record, value, secure);
        self.run()
    }

    fn state(&mut self) -> Vec<String> {
        self.core()
            .state(&[
                "draft".into(),
                "saved".into(),
                "edits".into(),
                "changes".into(),
            ])
            .unwrap()
    }
}

impl Display {
    fn value(self, value: &str) -> Observation {
        Observation {
            session: self.header.session,
            generation: self.header.generation,
            revision: self.header.revision,
            node: self.field.node,
            node_generation: self.field.generation,
            interaction: 11,
            kind: Observed::Value as u32,
            phase: Phase::Completed as u32,
            value_count: value.len() as u32,
            ..Observation::default()
        }
    }
}

#[test]
fn baseline_change_only_text_and_completion_share_the_accepted_value() {
    for image in [false, true] {
        let mut door = Door::new(image, "change=finish", "");
        let shown = door.display();
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state()[1..], ["\"B\"", "0", "1"], "image={image}");
    }
}

fn computed_field(image: bool) -> Door {
    let source = SOURCE
        .replace("value=draft", r#"value=(draft + "")"#)
        .replace(r#"state draft = "start""#, r#"state draft = "A""#)
        .replace("READERS", "input=edit change=finish")
        .replace("TYPE", "");
    Door::from_engine(image, engine(&source, RECEIPTS))
}

#[test]
fn baseline_computed_field_changes_back_to_its_displayed_value() {
    for image in [false, true] {
        let mut door = computed_field(image);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"A\"", "\"B\"", "0", "1"]);
        assert!(!door.publication_pending());
        assert_eq!(door.text(shown, "A"), Verdict::Accepted);
        assert_eq!(
            door.observe(shown.value("A"), "A", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"A\"", "\"A\"", "1", "2"], "image={image}");
    }
}

#[test]
fn baseline_computed_field_keeps_an_unchanged_completion_after_text() {
    for image in [false, true] {
        let mut door = computed_field(image);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("hello"), "hello", false),
            Verdict::Accepted
        );
        assert!(!door.publication_pending());
        assert_eq!(door.text(shown, "x"), Verdict::Accepted);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("hello"), "hello", false),
            Verdict::Accepted
        );
        assert_eq!(
            door.state(),
            ["\"x\"", "\"hello\"", "1", "1"],
            "image={image}"
        );
    }
}

fn observation_opens_edit(kind: Observed, phase: Phase) {
    let mut door = Door::new(false, "input=edit change=finish", "");
    let shown = door.display();
    let record = Observation {
        kind: kind as u32,
        phase: phase as u32,
        ..shown.value("B")
    };
    assert_eq!(door.observe(record, "B", false), Verdict::Accepted);
    assert_eq!(door.state(), ["\"B\"", "\"\"", "1", "0"]);
    let shown = door.display();
    assert_eq!(
        door.observe(shown.value("B"), "B", false),
        Verdict::Accepted
    );
    assert_eq!(door.state(), ["\"B\"", "\"B\"", "1", "1"]);
}

#[test]
fn baseline_completed_composition_preserves_the_display_before_it() {
    observation_opens_edit(Observed::Composition, Phase::Completed);
}

#[test]
fn baseline_changed_value_observation_preserves_the_display_before_it() {
    observation_opens_edit(Observed::Value, Phase::Changed);
}

#[test]
fn baseline_change_only_returns_to_the_start_after_an_accepted_text_edit() {
    for image in [false, true] {
        let mut door = Door::new(image, "change=finish", "");
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("hello"), "hello", false),
            Verdict::Accepted
        );
        assert_eq!(door.text(shown, "x"), Verdict::Accepted);
        assert_eq!(door.state()[1..], ["\"x\"", "0", "2"]);
        assert_eq!(
            door.observe(shown.value("start"), "start", false),
            Verdict::Accepted
        );
        assert_eq!(door.state()[1..], ["\"start\"", "0", "3"], "image={image}");
    }
}

#[test]
fn a_newly_acknowledged_display_replaces_a_settled_editor_value() {
    for image in [false, true] {
        let mut door = computed_field(image);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("hello"), "hello", false),
            Verdict::Accepted
        );
        door.press("set");
        let shown = door.display();
        assert_eq!(door.text(shown, "x"), Verdict::Accepted);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"x\"", "\"hello\"", "1", "1"]);
    }
}

#[test]
fn a_rebuilt_field_opens_from_its_own_display() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let old = door.display();
        assert_eq!(door.text(old, "B"), Verdict::Accepted);
        door.press("hide");
        let removal = door.take();
        door.acknowledge(removal);
        door.press("show");
        let shown = door.display();
        assert_ne!(
            (shown.field.node, shown.field.generation),
            (old.field.node, old.field.generation)
        );
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"B\"", "\"\"", "1", "0"]);
    }
}

#[test]
fn completed_value_runs_only_the_selected_reader() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let shown = door.display();
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        assert_eq!(door.state(), ["\"B\"", "\"\"", "1", "0"]);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"B\"", "\"B\"", "1", "1"]);
        let turn = door.core().turns(0).pop().unwrap();
        assert_eq!(
            turn.cause,
            Cause::Event(Event::Observed {
                record: shown.value("B"),
                value: b"B".to_vec(),
            })
        );
    }
    for (readers, verdict, state) in [
        ("input=edit", Verdict::Accepted, ["\"B\"", "\"\"", "1", "0"]),
        (
            "change=finish",
            Verdict::Accepted,
            ["\"start\"", "\"B\"", "0", "1"],
        ),
        ("", Verdict::CommitRefused, ["\"start\"", "\"\"", "0", "0"]),
    ] {
        let mut door = Door::new(false, readers, "");
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            verdict,
            "{readers}"
        );
        assert_eq!(door.state(), state, "{readers}");
    }
    for readers in ["input=edit", ""] {
        // A neighbouring field selects Change for this publication.
        let mut door = Door::with_fields(true, readers, "", 1);
        let shown = door.display();
        assert_eq!(door.observe(shown.value("B"), "B", false), Verdict::Dropped);
        assert_eq!(door.state(), ["\"start\"", "\"\"", "0", "0"]);
    }
}

#[test]
fn unchanged_value_and_repeated_completion_never_dispatch_change() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("start"), "start", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"start\"", "\"\"", "0", "0"]);
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        assert_eq!(door.text(shown, "start"), Verdict::Accepted);
        assert_eq!(
            door.observe(shown.value("start"), "start", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"start\"", "\"\"", "2", "0"]);
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        let shown = door.display();
        let mut record = shown.value("B");
        assert_eq!(door.observe(record, "B", false), Verdict::Accepted);
        record.interaction += 1;
        assert_eq!(door.observe(record, "B", false), Verdict::Accepted);
        assert_eq!(door.state(), ["\"B\"", "\"B\"", "3", "1"]);
    }
}

#[test]
fn field_completion_refuses_foreign_stale_and_retired_targets() {
    for image in [false, true] {
        let mut other = Door::new(image, "change=finish", "");
        let foreign = other.display();
        let mut door = Door::new(image, "change=finish", "");
        let shown = door.display();
        let record = shown.value("B");
        let stale = Observation {
            generation: record.generation - 1,
            ..record
        };
        let rebound = Observation {
            node_generation: record.node_generation + 1,
            ..record
        };
        for invalid in [foreign.value("B"), stale, rebound] {
            assert_eq!(door.observe(invalid, "B", false), Verdict::Dropped);
        }
        door.press("hide");
        assert_eq!(door.observe(record, "B", false), Verdict::Dropped);
        let removal = door.take();
        door.acknowledge(removal);
        assert_eq!(door.observe(record, "B", false), Verdict::Dropped);
        assert_eq!(door.state(), ["\"start\"", "\"\"", "0", "0"]);
    }
}

#[test]
fn field_completion_uses_the_displayed_edit_baseline() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let shown = door.display();
        door.press("set");
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        let shown = door.display();
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"B\"", "\"B\"", "1", "1"]);
    }
}

#[test]
fn unacknowledged_invalid_and_aborted_completions_leave_the_edit_available() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let shown = door.display();
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        let pending = door.take();
        let shown = door.shown(pending, "field");
        let record = shown.value("B");
        assert_eq!(door.observe(record, "B", false), Verdict::Dropped);
        door.acknowledge(pending);
        let invalid = Observation {
            value_offset: 1,
            ..record
        };
        assert_eq!(door.observe(invalid, "B", false), Verdict::Dropped);
        let before = door.core().turns(0).len();
        door.post(record, "B", false);
        drop(door.core().take_posted().unwrap());
        assert_eq!(door.run(), Verdict::Idle);
        assert_eq!(door.core().turns(0).len(), before);
        assert_eq!(door.state(), ["\"B\"", "\"\"", "1", "0"]);
        assert_eq!(door.observe(record, "B", false), Verdict::Accepted);
        assert_eq!(door.state(), ["\"B\"", "\"B\"", "1", "1"]);
    }
}

#[test]
fn other_value_phases_and_composition_keep_their_dispatch() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let shown = door.display();
        let mut record = shown.value("B");
        let verdict = if image {
            Verdict::Dropped
        } else {
            Verdict::Accepted
        };
        for phase in [Phase::Began, Phase::Changed, Phase::Cancelled] {
            record.phase = phase as u32;
            assert_eq!(door.observe(record, "B", false), verdict);
        }
        assert_eq!(
            door.state()[2..],
            if image { ["0", "0"] } else { ["2", "0"] }
        );
        record.kind = Observed::Composition as u32;
        for phase in [
            Phase::Began,
            Phase::Changed,
            Phase::Cancelled,
            Phase::Began,
            Phase::Changed,
            Phase::Completed,
        ] {
            record.phase = phase as u32;
            assert_eq!(door.observe(record, "B", false), verdict);
        }
        assert_eq!(
            door.state()[2..],
            if image { ["0", "0"] } else { ["3", "0"] }
        );
    }
}

fn completion_work(seed: bool) {
    for image in [false, true] {
        for retained in [8, 64] {
            let mut door = Door::with_fields(image, "change=finish", "", retained);
            let target = door.display();
            for index in 0..retained {
                let other = door.shown(target.header, &format!("extra-{index}"));
                assert_eq!(door.text(other, "A"), Verdict::Accepted);
            }
            let before = door.core().turns(0).len();
            let start = std::time::Instant::now();
            let record = target.value("B");
            assert_eq!(door.observe(record, "B", false), Verdict::Accepted);
            let duplicate = if seed {
                door.text(target, "B")
            } else {
                door.observe(record, "B", false)
            };
            assert_eq!(duplicate, Verdict::Accepted);
            let turns = door.core().turns(before as u64);
            let changes = door.state()[3].parse::<usize>().unwrap() - retained;
            let publications = usize::from(door.publication_pending());
            eprintln!("image={image} retained={retained} turns={} changes={changes} publications={publications} elapsed={:?}", turns.len(), start.elapsed());
            assert_eq!(
                (turns.len(), changes, publications),
                (2, 1, 0),
                "one Change and no publication for an unchanged scene"
            );
            assert!(turns[1].writes.is_empty());
        }
    }
}

#[test]
fn a_duplicate_completion_adds_no_change_or_publication() {
    completion_work(false);
}

#[test]
#[should_panic(expected = "one Change and no publication for an unchanged scene")]
fn a_second_change_exceeds_the_completion_work_bound() {
    completion_work(true);
}

fn capture_privacy(lose_capture: bool) {
    for image in [false, true] {
        let mut door = Door::new(
            image,
            "change=finish",
            r#"type=(concealed ? "password" : "text")"#,
        );
        door.display();
        door.press("reveal");
        let shown = door.display();
        for (value, secure) in [("sample-λ", true), ("public-λ", false)] {
            assert_eq!(
                door.observe(shown.value(value), value, secure && !lose_capture),
                Verdict::Accepted
            );
            let turn = door.core().turns(0).pop().unwrap();
            let Cause::Event(Event::Observed {
                record,
                value: bytes,
            }) = turn.cause
            else {
                panic!("expected a recorded observation");
            };
            assert_eq!(
                bytes,
                if secure { &[] } else { value.as_bytes() },
                "completion capture privacy"
            );
            assert_eq!(
                record.value_count,
                if secure { 0 } else { value.len() as u32 }
            );
            let write = turn.writes.iter().find(|w| w.slot == "saved").unwrap();
            assert_eq!(write.value.contains(value), !secure);
            assert_eq!(door.state()[1], format!("\"{value}\""));
        }
    }
}

#[test]
fn field_completion_withholds_capture_time_secure_value() {
    capture_privacy(false);
}

#[test]
#[should_panic(expected = "completion capture privacy")]
fn a_lost_capture_bit_exposes_the_completion_value() {
    capture_privacy(true);
}

fn delivery_privacy(image: bool, wrapped: bool, outcome: Verdict) {
    let field_type = if outcome == Verdict::Dropped {
        ""
    } else {
        r#"type=(concealed ? "password" : "text")"#
    };
    let source = SOURCE
        .replace("READERS", "change=finish")
        .replace("TYPE", field_type);
    let mut door = if outcome == Verdict::CommitRefused {
        let app = tempfile::tempdir().unwrap();
        let path = app.path().join("app.contract");
        std::fs::write(&path, source).unwrap();
        let (plan, map) = contract::compile_path_mapped(&path).unwrap();
        let plan = plan.encode();
        let mut engine = prepared_plan(&plan, RECEIPTS, 7);
        engine
            .development_sites(&map.development_table(&plan, app.path()).unwrap())
            .unwrap();
        engine.open("/").unwrap();
        Door::from_engine(image, engine)
    } else {
        Door::from_engine(image, engine(&source, RECEIPTS))
    };
    if outcome != Verdict::Dropped {
        door.press("reveal");
    }
    let shown = door.display();
    if outcome == Verdict::Dropped {
        door.press("hide");
    } else {
        door.press("conceal");
        if outcome == Verdict::CommitRefused {
            door.press("deny");
        }
    }
    let sample = "late-value-λ";
    let record = shown.value(sample);
    if wrapped {
        door.post(record, sample, false);
    } else {
        assert_eq!(
            door.core().post(Event::Observed {
                record,
                value: sample.as_bytes().to_vec(),
            }),
            Verdict::Queued
        );
    }
    assert_eq!(door.run(), outcome);
    let turn = door.core().turns(0).pop().unwrap();
    assert_eq!(turn.verdict, outcome);
    let Cause::Event(Event::Observed { record, value }) = turn.cause else {
        panic!("expected a recorded completion");
    };
    let writes: Vec<_> = turn
        .writes
        .iter()
        .map(|write| write.value.as_str())
        .collect();
    let refusal = door
        .core()
        .detail(turn.index)
        .and_then(|detail| detail.refusal.as_deref());
    assert_eq!(
        (
            record.value_offset,
            record.value_count,
            value.as_slice(),
            refusal
        ),
        (
            0,
            0,
            &[][..],
            (outcome == Verdict::CommitRefused).then_some("secure input was refused"),
        ),
        "delivery privacy in cause and refusal, writes={writes:?}"
    );
    if outcome == Verdict::Accepted {
        assert!(!writes.is_empty());
        assert!(writes.iter().all(|value| *value == "\"•••\""));
        assert!(turn.writes.iter().any(|write| write.slot == "saved"));
        assert_eq!(door.state()[1], format!("\"{sample}\""));
    } else {
        assert!(writes.is_empty());
        assert_eq!(door.state()[1], "\"\"");
        assert_eq!(door.state()[3], "0");
    }
}

macro_rules! delivery_privacy_cases {
    ($($name:ident, $image:expr, $wrapped:expr, $outcome:ident;)*) => {
        $(
            #[test]
            fn $name() {
                delivery_privacy($image, $wrapped, Verdict::$outcome);
            }
        )*
    };
}

delivery_privacy_cases! {
    delivery_privacy_ordinary_wrapped_accepted, false, true, Accepted;
    delivery_privacy_ordinary_raw_accepted, false, false, Accepted;
    delivery_privacy_ordinary_wrapped_refused, false, true, CommitRefused;
    delivery_privacy_ordinary_raw_refused, false, false, CommitRefused;
    delivery_privacy_ordinary_wrapped_retired, false, true, Dropped;
    delivery_privacy_ordinary_raw_retired, false, false, Dropped;
    delivery_privacy_image_wrapped_accepted, true, true, Accepted;
    delivery_privacy_image_raw_accepted, true, false, Accepted;
    delivery_privacy_image_wrapped_refused, true, true, CommitRefused;
    delivery_privacy_image_raw_refused, true, false, CommitRefused;
    delivery_privacy_image_wrapped_retired, true, true, Dropped;
    delivery_privacy_image_raw_retired, true, false, Dropped;
}

#[test]
fn refused_change_does_not_spend_the_completion() {
    for image in [false, true] {
        let mut door = Door::new(image, "change=finish", "");
        let shown = door.display();
        door.press("deny");
        let record = shown.value("B");
        assert_eq!(door.observe(record, "B", false), Verdict::CommitRefused);
        assert_eq!(door.state(), ["\"start\"", "\"\"", "0", "0"]);
        door.press("allow");
        assert_eq!(door.observe(record, "B", false), Verdict::Accepted);
        assert_eq!(door.state(), ["\"start\"", "\"B\"", "0", "1"]);
    }
}

#[test]
fn a_refused_completion_preserves_an_open_edit_after_the_display_changes() {
    for image in [false, true] {
        let mut door = Door::new(image, "input=edit change=finish", "");
        let shown = door.display();
        assert_eq!(door.text(shown, "B"), Verdict::Accepted);
        let shown = door.display();
        door.press("deny");
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::CommitRefused
        );
        assert_eq!(door.state(), ["\"B\"", "\"\"", "1", "0"]);
        assert!(door.core().turns(0).last().unwrap().writes.is_empty());
        door.press("allow");
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::Accepted
        );
        assert_eq!(door.state(), ["\"B\"", "\"B\"", "1", "1"]);
    }
}

#[test]
fn a_superseded_completion_holds_no_value_after_its_field_became_public() {
    for image in [false, true] {
        let source = SOURCE
            .replace("READERS", "change=finish")
            .replace("TYPE", r#"type=(concealed ? "password" : "text")"#);
        let mut door = Door::from_engine(image, engine(&source, RECEIPTS));
        let concealed = door.display();
        let reveal = door.node("reveal");
        assert_eq!(
            door.core().post(Event::Press { node: reveal }),
            Verdict::Queued
        );
        let sample = "late-value-λ";
        assert_eq!(
            door.core().post(Event::Observed {
                record: concealed.value(sample),
                value: sample.as_bytes().to_vec(),
            }),
            Verdict::Queued
        );
        assert_eq!(door.run(), Verdict::Accepted);
        let revealed = door.take();
        door.acknowledge(revealed);
        assert_eq!(door.run(), Verdict::Dropped, "image={image}");
        let turn = door.core().turns(0).pop().unwrap();
        let Cause::Event(Event::Observed { record, value }) = turn.cause else {
            panic!("expected a recorded completion");
        };
        assert_eq!(
            (record.value_count, value.as_slice()),
            (0, &[][..]),
            "image={image}"
        );
        assert!(turn.writes.is_empty());
        assert_eq!(door.state()[1], "\"\"");
    }
}

#[test]
fn a_text_edit_under_an_unacknowledged_revision_opens_the_edit() {
    let source = SOURCE
        .replace("READERS", "input=edit change=finish")
        .replace("TYPE", "")
        .replace(
            "      button \"Set draft\"",
            "      input type=(concealed ? \"password\" : \"text\") testId=\"other\" aria-label=\"Other\"\n      button \"Set draft\"",
        );
    let mut door = Door::from_engine(false, engine(&source, RECEIPTS));
    let shown = door.display();
    door.press("reveal");
    let unrelated = door.take();
    assert_eq!(door.text(shown, "B"), Verdict::Accepted);
    door.acknowledge(unrelated);
    let edited = door.display();
    assert_eq!(
        door.observe(edited.value("B"), "B", false),
        Verdict::Accepted
    );
    assert_eq!(door.state(), ["\"B\"", "\"B\"", "1", "1"]);
}

#[test]
#[ignore = "awaits the value at the start of an edit from the host"]
fn a_refused_first_completion_keeps_the_display_before_it() {
    for image in [false, true] {
        let mut door = Door::new(image, "change=finish", "");
        let shown = door.display();
        door.press("deny");
        assert_eq!(
            door.observe(shown.value("B"), "B", false),
            Verdict::CommitRefused
        );
        door.press("allow");
        door.press("set");
        let set = door.display();
        assert_eq!(door.observe(set.value("B"), "B", false), Verdict::Accepted);
        assert_eq!(door.state(), ["\"B\"", "\"B\"", "0", "1"], "image={image}");
    }
}
