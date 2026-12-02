//! The captured input checks, over each source that selects the captured receivers: the
//! captured source, and the kept source, whose input queue and clock are the captured source's
//! own (LLP 1162.000 D2). Each module runs every case of `input_identity_cases_tests.rs`.
use super::*;

mod captured {
    type Source<const CLOCK: bool, const SHOWN: bool> = super::CapturedInputs<CLOCK, SHOWN>;
    include!("input_identity_cases_tests.rs");
}

mod kept {
    type Source<const CLOCK: bool, const SHOWN: bool> = super::KeptDeclared<(), CLOCK, SHOWN>;
    include!("input_identity_cases_tests.rs");

    /// The kept source's constructor under the captured source's name, for the shared cases.
    trait FromCapturedApp: Sized {
        fn from_captured_app(app: &Path, session: u64) -> Result<Self, String>;
    }
    impl<const CLOCK: bool, const SHOWN: bool> FromCapturedApp for Interim<Source<CLOCK, SHOWN>>
    where
        Source<CLOCK, SHOWN>: Answering,
    {
        fn from_captured_app(app: &Path, session: u64) -> Result<Self, String> {
            Self::new_kept(app, session)
        }
    }
}

/// A press, a text edit, a timer and a raw clock, over a plan with no `keep`.
const APP: &str = r#"component App
  state count = 0
  state note = ""
  action add
    count = count + 1
  action edit(v: string)
    note = v
  task timer mount
    after(10, add)
  view
    column
      button "Add" press=add testId="add"
      input value=note input=edit aria-label="Note" testId="note"
      text `${count} ${note}` testId="shown"
"#;

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}

type Make<S> = fn(&[u8]) -> Result<Interim<S>, String>;
type Open<S> = fn(&mut Interim<S>) -> Result<String, Refusal>;

macro_rules! plan_built {
    ($source:ty) => {
        plan_built!($source, from_captured_plan::<true>)
    };
    ($source:ty, $constructor:ident $(::<$inputs:literal>)?) => {
        (|plan| {
            Interim::<$source>::$constructor $(::<$inputs>)? (
                plan,
                7,
                Box::new(Fixed),
                DEFAULT_VIEWPORT,
                Links::ALL,
            )
        }) as Make<$source>
    };
}

/// What a host sees over `APP`, as text: it lends a clock reading 5 ms, opens `/`, presses
/// the button through the shown door, edits the field, wakes the timer's arm where the host captures one, and posts a raw
/// clock. Each verdict, each published revision and every turn with its writes.
fn trace<S: Answering>(make: Make<S>, open: Open<S>) -> Vec<String>
where
    Interim<S>: Engine + ShownInputs + Deadlines,
{
    let app = tempfile::tempdir().unwrap();
    let source = app.path().join("app.contract");
    std::fs::write(&source, APP).unwrap();
    let mut engine = make(&Compiled::new(&source).unwrap().plan().encode()).unwrap();
    let lent = engine.live_clock(Box::new(|| 5.));
    let mut out = vec![
        format!("lend {lent:?}"),
        format!("open {:?}", open(&mut engine)),
    ];
    let mut shown = exact_scene::Snapshot::default();
    let mut publish = |engine: &mut Interim<S>, out: &mut Vec<String>| {
        let Some(revision) = engine.take_revision().unwrap() else {
            out.push("no revision".into());
            return None;
        };
        shown.apply(&revision).unwrap();
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        out.push(format!("{revision:?} {:?}", engine.acknowledge(ack)));
        Some((h.revision, shown.clone()))
    };
    let find = |engine: &mut Interim<S>, test_id: &str| match engine.sync(Question::Find {
        test_id: test_id.into(),
    }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("{test_id}: {other:?}"),
    };
    let run = |engine: &mut Interim<S>, posted: Verdict| match posted {
        Verdict::Queued => format!("queued, ran {:?}", engine.run()),
        verdict => format!("{verdict:?}"),
    };
    let (revision, at) = publish(&mut engine, &mut out).expect("the first revision");
    let add = find(&mut engine, "add");
    let identity = engine.shown_identity();
    let press = Event::Press { node: add };
    let generation = at.item(add).unwrap().node.generation;
    let posted = engine.post_shown(identity, revision, generation, press);
    out.push(format!("press {}", run(&mut engine, posted)));
    publish(&mut engine, &mut out);
    let node = find(&mut engine, "note");
    let posted = engine.post(Event::Text {
        node,
        text: "milk".into(),
    });
    out.push(format!("edit {}", run(&mut engine, posted)));
    publish(&mut engine, &mut out);
    if let Some(arm) = engine.armed_deadline() {
        let posted = engine.post_deadline(arm, arm.time.at_ms);
        out.push(format!("wake {}", run(&mut engine, posted)));
        publish(&mut engine, &mut out);
    }
    let posted = engine.post(Event::Clock { by_ms: Some(10.) });
    out.push(format!("raw clock {}", run(&mut engine, posted)));
    publish(&mut engine, &mut out);
    let state = engine.state(&["count".into(), "note".into()]);
    out.push(format!("state {state:?}"));
    out.push(format!("turns {:?}", engine.turns(0)));
    out.iter().map(|line| own_construction(line)).collect()
}

/// `line` with each construction's identity, which every engine mints for itself, left out.
fn own_construction(line: &str) -> String {
    const AT: &str = "construction: Construction {";
    let mut rest = line;
    let mut out = String::new();
    while let Some(at) = rest.find(AT) {
        out.push_str(&rest[..at + AT.len()]);
        rest = &rest[at..];
        rest = &rest[rest.find('}').expect("a construction closes") + 1..];
        out.push_str(" .. }");
    }
    out + rest
}

fn kept<const CLOCK: bool, const SHOWN: bool>() -> Vec<String>
where
    KeptDeclared<(), CLOCK, SHOWN>: Answering,
    Interim<KeptDeclared<(), CLOCK, SHOWN>>: ShownInputs,
{
    let make = plan_built!(KeptDeclared<(), CLOCK, SHOWN>, from_kept_plan);
    trace(make, |engine| engine.open_kept("/", &[]))
}

#[test]
fn the_kept_source_takes_a_press_an_edit_and_a_timer_as_the_captured_source_does() {
    let open: Open<_> = |engine| engine.open("/");
    let shown = trace(plan_built!(CapturedInputs<false, true>), open);
    let open: Open<_> = |engine| engine.open("/");
    let clock = trace(plan_built!(CapturedInputs<true, true>), open);
    assert_eq!(kept::<false, true>(), shown);
    assert_eq!(kept::<true, true>(), clock);
    let state = |trace: &[String]| trace[trace.len() - 2].clone();
    assert_eq!(
        state(&shown),
        r#"state Ok(["1", "\"milk\""])"#,
        "{shown:#?}"
    );
    assert_eq!(
        state(&clock),
        r#"state Ok(["2", "\"milk\""])"#,
        "{clock:#?}"
    );
    assert!(clock.iter().any(|line| line == "wake queued, ran Accepted"));
    assert_eq!(
        (&shown[0][..], &clock[0][..]),
        ("lend AppRefused", "lend Accepted")
    );
}

/// Seed: a kept source whose clock selection is the other pair's is refused, both ways.
#[test]
fn seeded_a_kept_source_with_the_other_clock_selection_is_refused() {
    let open: Open<_> = |engine| engine.open("/");
    let shown = trace(plan_built!(CapturedInputs<false, true>), open);
    let open: Open<_> = |engine| engine.open("/");
    let clock = trace(plan_built!(CapturedInputs<true, true>), open);
    let state = |trace: &[String]| trace[trace.len() - 2].clone();
    assert_ne!(
        state(&kept::<true, true>()),
        state(&shown),
        "the timer fires"
    );
    assert_ne!(
        state(&kept::<false, true>()),
        state(&clock),
        "no timer fires"
    );
}
