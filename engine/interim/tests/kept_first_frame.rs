//! A declared source that says `keep` shows its last answer in commit 0 (LLP 1162.000 D2),
//! through the door, over `apps/notes`: session A opens with an empty image, takes the
//! `allNotes` reply and gives an image; session B opens with it and no reply, and its first
//! revision holds A's titles while the `allNotes` request is out. Each seed is an input the
//! check must refuse, kept as a test.
use exact_engine_api::*;
use exact_engine_interim::{Answering, Interim, KeptDeclared};
use exact_scene::Snapshot;

type Kept = Interim<KeptDeclared>;
use std::path::{Path, PathBuf};

fn notes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract")
}

fn engine(source: &Path) -> Kept {
    Kept::new_kept(source, 1).expect("the notes app compiles")
}

fn json_reply(body: serde_json::Value) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body: serde_json::to_vec(&body).unwrap(),
    }
}

fn list_reply(titles: &[(u32, &str)]) -> Reply {
    let notes: Vec<_> = (titles.iter())
        .map(|(id, title)| serde_json::json!({"id": id, "title": title}))
        .collect();
    json_reply(serde_json::Value::Array(notes))
}

/// The capability of the released GET to `url`, if one was released.
fn released<C>(work: &[Work<C>], url: &str) -> Option<usize> {
    work.iter().position(|w| w.url == url && w.method == "GET")
}

const LIST: &str = "https://notes.example/notes";

/// The texts of the node `test_id` names, or `None` when no node has it.
fn texts(engine: &mut impl Engine, test_id: &str) -> Option<Vec<String>> {
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: test_id.into(),
    }) else {
        return None;
    };
    match engine.sync(Question::Text { node }) {
        Ok(Answered::Texts(texts)) => Some(texts),
        other => panic!("{test_id}: {other:?}"),
    }
}

/// The titles the list shows for ids `1..=n`.
fn titles(engine: &mut impl Engine, n: u32) -> Vec<Option<Vec<String>>> {
    (1..=n)
        .map(|id| texts(engine, &format!("title-{id}")))
        .collect()
}

/// Present and acknowledge the next revision; its number.
fn present(engine: &mut impl Engine) -> Option<u64> {
    present_on(engine, None)
}

/// Present the next revision, on `shown` if given, and acknowledge it; its number.
fn present_on(engine: &mut impl Engine, shown: Option<&mut Snapshot>) -> Option<u64> {
    let revision = engine.take_revision().unwrap()?;
    if let Some(shown) = shown {
        shown.apply(&revision).unwrap();
    }
    let h = revision.header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    Some(h.revision)
}

/// Session A at `/`: an empty image, the `allNotes` reply, and the image it gives.
fn session_a(source: &Path, titles: &[(u32, &str)]) -> Result<Vec<u8>, String> {
    let mut a = engine(source);
    a.open_kept("/", &[])
        .map_err(|r| format!("A did not open: {r:?}"))?;
    present(&mut a);
    let work = a.take_work();
    let list = released(&work, LIST).ok_or("A asked no allNotes")?;
    let verdict = a.deliver(&work[list].capability, list_reply(titles));
    if verdict != Verdict::Accepted {
        return Err(format!("A's reply: {verdict:?}"));
    }
    present(&mut a);
    a.take_kept()
        .ok_or_else(|| "A's allNotes reply landed and A gave no kept image".into())
}

/// The check: B opens `/` with `image` and no reply. Its first revision holds A's titles and
/// its work holds the `allNotes` request; a reply with other titles shows in a later
/// revision and gives a new image, which a third session shows first.
fn first_frame(source: &Path, image: &[u8]) -> Result<(), String> {
    first_frame_over(source, image, engine, |_, _, _| Ok(()))
}

/// The engine over the kept source with the captured shown-input receiver, as a host whose
/// carrier captures its buttons and text field constructs it.
type Shown = Interim<KeptDeclared<(), false, true>>;

/// What a host does between B's kept frame and the fresh answer, given B's first revision.
type Between<E> = fn(&mut E, u64, &Snapshot) -> Result<(), String>;

/// [`first_frame`] over the engine `make` gives, with `between` run after B's kept frame.
fn first_frame_over<S: Answering>(
    source: &Path,
    image: &[u8],
    make: fn(&Path) -> Interim<S>,
    between: Between<Interim<S>>,
) -> Result<(), String>
where
    Interim<S>: KeptAnswers,
{
    let engine = make;
    let mut b = engine(source);
    b.open_kept("/", image)
        .map_err(|r| format!("B did not open: {r:?}"))?;
    let mut on = Snapshot::default();
    let first = present_on(&mut b, Some(&mut on)).ok_or("B published no first revision")?;
    let shown = titles(&mut b, 2);
    let a = [
        Some(vec!["Groceries".to_string()]),
        Some(vec!["Ideas".to_string()]),
    ];
    if shown != a {
        return Err(format!(
            "B's first revision shows {shown:?}, not A's kept titles {a:?}"
        ));
    }
    let work = b.take_work();
    let Some(list) = released(&work, LIST) else {
        return Err("B's first turn did not ask allNotes again".into());
    };
    between(&mut b, first, &on)?;
    if b.take_kept().is_some() {
        return Err("B gave an image before any answer landed".into());
    }
    let reply = list_reply(&[(1, "Milk"), (2, "Plans")]);
    let verdict = b.deliver(&work[list].capability, reply);
    if verdict != Verdict::Accepted {
        return Err(format!("B's reply: {verdict:?}"));
    }
    let later = present(&mut b).ok_or("the reply published no revision")?;
    if later <= first {
        return Err(format!("revision {later} is not after {first}"));
    }
    let fresh = titles(&mut b, 2);
    if fresh != [Some(vec!["Milk".into()]), Some(vec!["Plans".into()])] {
        return Err(format!("B's later revision shows {fresh:?}"));
    }
    let next = b
        .take_kept()
        .ok_or("B's reply landed and gave no new image")?;
    if next == image {
        return Err("B's new image is A's".into());
    }
    if b.take_kept().is_some() {
        return Err("B gave a second image for one landed answer".into());
    }
    let mut c = engine(source);
    c.open_kept("/", &next)
        .map_err(|r| format!("C did not open: {r:?}"))?;
    present(&mut c);
    match titles(&mut c, 2) {
        shown if shown == fresh => Ok(()),
        shown => Err(format!(
            "C's first revision shows {shown:?}, not B's {fresh:?}"
        )),
    }
}

#[test]
fn a_kept_list_shows_in_the_first_revision_while_its_request_is_out() {
    let image = session_a(&notes(), &[(1, "Groceries"), (2, "Ideas")]).unwrap();
    first_frame(&notes(), &image).unwrap();
}

/// Seed: B opened with an empty image shows the placeholder, and the check refuses it.
#[test]
fn the_check_refuses_a_first_revision_opened_with_no_image() {
    let refused = first_frame(&notes(), &[]).unwrap_err();
    assert!(refused.contains("not A's kept titles"), "{refused}");
}

/// Seed: a truncated or wrong-tag image opens as an empty one, says so in the journal, and
/// the check refuses it.
#[test]
fn an_unreadable_image_opens_empty_with_a_journal_line_and_the_check_refuses_it() {
    let image = session_a(&notes(), &[(1, "Groceries"), (2, "Ideas")]).unwrap();
    let mut wrong_tag = image.clone();
    wrong_tag[0] ^= 0xff;
    for damaged in [image[..image.len() - 1].to_vec(), wrong_tag] {
        let refused = first_frame(&notes(), &damaged).unwrap_err();
        assert!(refused.contains("not A's kept titles"), "{refused}");
        let mut b = engine(&notes());
        b.open_kept("/", &damaged).unwrap();
        assert!(
            (b.journal_lines().iter()).any(|l| l.contains("the kept image is unreadable")),
            "{:?}",
            b.journal_lines()
        );
        assert_eq!(titles(&mut b, 1), [None], "the placeholder: no row");
    }
}

/// The title a note's screen shows after opening `url` with `image` and no reply.
fn detail_title(image: &[u8], url: &str) -> Option<Vec<String>> {
    let mut b = engine(&notes());
    b.open_kept(url, image).unwrap();
    present(&mut b);
    let work = b.take_work();
    let id = url.rsplit('/').next().unwrap();
    let detail = format!("{LIST}/{id}");
    assert!(
        released(&work, &detail).is_some(),
        "{url} asks its note at launch"
    );
    texts(&mut b, "title")
}

/// Seed: a note kept at `/notes/1` and opened at `/notes/2` shows the placeholder, not
/// note 1's answer; at `/notes/1` it shows note 1's.
#[test]
fn a_note_kept_at_one_id_shows_only_at_that_id() {
    let mut a = engine(&notes());
    a.open_kept("/notes/1", &[]).unwrap();
    present(&mut a);
    let work = a.take_work();
    let note = released(&work, &format!("{LIST}/1")).expect("note 1 asked");
    let reply = json_reply(serde_json::json!({"id": 1, "title": "Groceries"}));
    assert_eq!(a.deliver(&work[note].capability, reply), Verdict::Accepted);
    present(&mut a);
    let image = a.take_kept().expect("note 1's answer gave an image");
    let same = detail_title(&image, "/notes/1");
    let other = detail_title(&image, "/notes/2");
    let empty = detail_title(&[], "/notes/1");
    assert_ne!(same, empty, "at /notes/1 the kept note shows: {same:?}");
    assert_eq!(
        other, empty,
        "at /notes/2 the placeholder shows, not note 1's: {other:?}"
    );
}

/// The plan without `keep`, as on `main`: the same door keeps nothing.
#[test]
fn notes_without_keep_keeps_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let text = std::fs::read_to_string(notes()).unwrap();
    assert_eq!(
        text.matches(" keep\n").count(),
        2,
        "both resources say keep"
    );
    let forma = notes().with_file_name("app.forma");
    std::fs::copy(forma, directory.path().join("app.forma")).unwrap();
    let source = directory.path().join("app.contract");
    std::fs::write(&source, text.replace(" keep\n", "\n")).unwrap();
    let refused = session_a(&source, &[(1, "Groceries"), (2, "Ideas")]).unwrap_err();
    assert!(refused.contains("gave no kept image"), "{refused}");
}

/// The cost law at the door (LLP 1177.010 W10): `take_kept` gives one image for a turn that
/// lands a kept answer and none for a turn that lands none, at 10 and 80 notes and over 100
/// input turns with no reply.
#[test]
fn take_kept_gives_one_image_per_landed_answer_and_none_per_input_turn() {
    for n in [10u32, 80] {
        let mut e = engine(&notes());
        e.open_kept("/notes/1", &[]).unwrap();
        present(&mut e);
        assert_eq!(e.take_kept(), None, "nothing landed at {n}");
        let work = e.take_work();
        let titles: Vec<String> = (1..=n).map(|i| format!("Note {i}")).collect();
        let rows: Vec<(u32, &str)> = (1..=n).zip(titles.iter().map(String::as_str)).collect();
        let list = released(&work, LIST).expect("the list is asked");
        assert_eq!(
            e.deliver(&work[list].capability, list_reply(&rows)),
            Verdict::Accepted
        );
        present(&mut e);
        assert!(e.take_kept().is_some(), "one image for the list at {n}");
        assert_eq!(e.take_kept(), None, "at most one at {n}");
        let Ok(Answered::Node(Some(node))) = e.sync(Question::Find {
            test_id: "title".into(),
        }) else {
            panic!("the note's title field");
        };
        for turn in 0..100 {
            let text = format!("draft {turn}");
            assert_eq!(e.post(Event::Text { node, text }), Verdict::Queued);
            assert_eq!(e.run(), Verdict::Accepted, "input turn {turn}");
            present(&mut e);
            assert_eq!(
                e.take_kept(),
                None,
                "input turn {turn} at {n} landed no answer"
            );
        }
    }
}

/// The bounds a host's bridge puts on its engine, over the kept source with each captured
/// input selection: the kept door beside the captured source's input queue and clock.
fn kept_engine<E: KeptAnswers + Engine + Deadlines>() {}
#[cfg(exact_native)]
fn inset<E: InsetViewport>() {}
fn shown<E: ShownInputs>() {}

#[test]
fn the_kept_source_carries_each_captured_input_selection() {
    use exact_engine_interim::Calling;
    macro_rules! each {
        ($($clock:literal, $shown:literal);*) => {$(
            kept_engine::<Interim<KeptDeclared<(), $clock, $shown>>>();
            #[cfg(exact_native)]
            inset::<Interim<KeptDeclared<(), $clock, $shown>>>();
        )*};
    }
    each!(false, false; false, true; true, false; true, true);
    shown::<Interim<KeptDeclared<(), false, true>>>();
    shown::<Calling<KeptDeclared<(), false, true>>>();
    shown::<Calling<KeptDeclared<(), true, true>>>();
    #[cfg(exact_canvas_draw)]
    shown::<exact_engine_interim::Drawing<KeptDeclared<(), false, true>>>();
}

/// B presses the first row through the shown door while `allNotes` is out: the press opens the
/// note, and its turn gives no image.
fn press_first_row(b: &mut Shown, revision: u64, on: &Snapshot) -> Result<(), String> {
    let Ok(Answered::Node(Some(row))) = b.sync(Question::Find {
        test_id: "row-1".into(),
    }) else {
        return Err("B's kept frame has no first row".into());
    };
    let generation = on.item(row).ok_or("the row is not shown")?.node.generation;
    let identity = b.shown_identity();
    let posted = b.post_shown(identity, revision, generation, Event::Press { node: row });
    if posted != Verdict::Queued {
        return Err(format!("the press was not taken: {posted:?}"));
    }
    match b.run() {
        Verdict::Accepted => {}
        verdict => return Err(format!("the press ran {verdict:?}")),
    }
    if b.url() != "/notes/1" {
        return Err(format!("the press left B at {}", b.url()));
    }
    if b.take_kept().is_some() {
        return Err("the press gave an image".into());
    }
    present(b).ok_or("the press published no revision")?;
    Ok(())
}

/// The first-frame check over the kept source a host whose carrier captures its buttons and
/// text field constructs, with a press between the kept frame and the fresh answer.
#[test]
fn a_kept_list_shows_first_over_the_shown_source_and_a_press_waits_for_nothing() {
    let image = session_a(&notes(), &[(1, "Groceries"), (2, "Ideas")]).unwrap();
    let shown = |source: &Path| Shown::new_kept(source, 1).expect("the notes app compiles");
    first_frame_over(&notes(), &image, shown, press_first_row).unwrap();
}

/// Seed: over the shown source with no image, the check refuses the first revision.
#[test]
fn seeded_the_shown_source_opened_with_no_image_is_refused() {
    let shown = |source: &Path| Shown::new_kept(source, 1).expect("the notes app compiles");
    let refused = first_frame_over(&notes(), &[], shown, press_first_row).unwrap_err();
    assert!(refused.contains("not A's kept titles"), "{refused}");
}

/// The kept witness's paragraph: the styled platform answers 47 points tall, the unstyled one 35.
fn kept_witness_height(
    construct: impl FnOnce(&[u8]) -> Result<Shown, String>,
) -> Result<(), String> {
    let plan = contract::compile(
        "component App\n  view\n    column\n      text \"Styled witness\" font-size=31 font-weight=800 testId=\"witness\"\n",
    )
    .unwrap();
    let mut engine = construct(&plan.encode())?;
    engine.open_kept("/", &[]).map_err(|e| e.detail)?;
    let Ok(Answered::Node(Some(witness))) = engine.sync(Question::Find {
        test_id: "witness".into(),
    }) else {
        return Err("the witness is not shown".into());
    };
    let mut shown = Snapshot::default();
    shown
        .apply(&engine.take_revision().unwrap().unwrap())
        .unwrap();
    match shown.item(witness).map(|item| item.node.height) {
        Some(47.) => Ok(()),
        height => Err(format!(
            "the witness was laid out at {height:?} points, not the styled 47"
        )),
    }
}

/// A host whose text is the platform's constructs the kept engine with its styled measurer and
/// the registry's selection; the paragraph lays out by the styled measure.
#[test]
fn the_kept_styled_selected_engine_lays_out_by_the_styled_measure() {
    use exact_engine_interim::{Links, ReplyEntry, SelectedLinks, DEFAULT_VIEWPORT};
    struct Styled;
    impl StyledPlatform for Styled {
        fn measure(&self, request: &Measurement<'_>) -> Metrics {
            let witness = request.runs.iter().any(|run| run.text == "Styled witness");
            assert!(!witness || request.runs[0].style.font_weight == 800);
            Metrics {
                width: 67.,
                height: 47.,
                baseline: 24.,
            }
        }
    }
    struct Plain;
    impl Platform for Plain {
        fn measure(&self, _: &str, _: f32, _: f32) -> Metrics {
            Metrics {
                width: 67.,
                height: 35.,
                baseline: 24.,
            }
        }
    }
    let selected =
        || SelectedLinks::from_registry(Links::ALL.into(), Some(ReplyEntry::LINKED), None, None);
    kept_witness_height(|plan| {
        Shown::from_kept_styled_selected::<true>(
            plan,
            7,
            Box::new(Styled),
            DEFAULT_VIEWPORT,
            selected(),
        )
    })
    .unwrap();
    // Seed: the unstyled sibling over the same plan lays the paragraph out by its own measure.
    let unstyled = kept_witness_height(|plan| {
        Shown::from_kept_selected(plan, 7, Box::new(Plain), DEFAULT_VIEWPORT, selected())
    });
    assert_eq!(
        unstyled.unwrap_err(),
        "the witness was laid out at Some(35.0) points, not the styled 47"
    );
}
