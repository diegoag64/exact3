//! Known limits of the verdict's correspondence (LLP 1190 C10): two correspondence errors
//! the verdict does not refuse. Each `known_limit_` test holds today's outcome of one, so
//! that a repair turns it over, and each ignored test beside it is the law the repair
//! must meet. `1190/turn-equivalence` is not `holds` while either stands: the two laws
//! are the row's command, and fail.
use super::*;

/// An eager list (`virtualized=false`) with an authored view that holds nothing as its
/// direct child, after a text. The core admits the plan whole: admission asks the literal
/// `true` of a windowed list and lets `false` pass as no option.
fn eager() -> Subject {
    let source = "component App\n  view\n    column\n      list virtualized=false\n        text \"row\"\n        view\n";
    let plan = contract::compile(source).unwrap_or_else(|e| panic!("{e:?}"));
    Subject::of(
        "an eager list that holds an empty view",
        Plan::decode(&plan.encode()).unwrap(),
    )
}

/// The eager list's plan, and the first differing turn where neither engine states the
/// place of its empty view, with what the first turn counts as placed.
fn unplaced_under_an_eager_list() -> (Option<(String, String)>, [usize; 4]) {
    let subject = eager();
    let view = subject.plan.nodes.len() as u32 - 1;
    let sound = turns::run(&subject.plan, "schedule", &[], &|core| core, &|interim| {
        interim
    });
    let differing = |turn: &turns::Judged| matches!(turn.class, Class::Differs(_));
    assert!(!sound.judged.iter().any(differing), "without a seed");
    // Stated, the view is one more node placed alike and no gap is read.
    let stated = sound.judged[0].placed;
    assert_eq!(stated[1..], [0; 3], "without a seed: {stated:?}");
    let fired = Rc::new(Cell::new(0));
    let omitted = Defect::Unplaced([view, view]);
    let core = |core| Seeded::new(core, omitted, fired.clone());
    let beside = |interim| Seeded::new(interim, omitted, fired.clone());
    let seeded = turns::run(&subject.plan, "schedule", &[], &core, &beside);
    assert!(fired.get() >= 2, "each engine placed the view");
    let placed = seeded.judged[0].placed;
    assert_eq!(placed[0] + 1, stated[0], "the view alone is omitted");
    let found = seeded.judged.into_iter().find_map(|turn| match turn.class {
        Class::Differs(detail) => Some((turn.step, detail)),
        _ => None,
    });
    (found, placed)
}

/// A KNOWN LIMIT, kept so that the law below stays the failure it records and its repair
/// has a test to turn over. Each assertion is today's outcome. The comparison takes a
/// list for windowed where its site declares the `virtualized` binding, whatever the
/// binding's value, where admission asks the literal `true`. So an authored view that
/// holds nothing, under an eager list, that both engines omit from their places is read
/// as a gap of a windowed list and the turn agrees.
#[test]
fn known_limit_an_omitted_view_under_an_eager_list_is_read_as_a_gap() {
    let (found, placed) = unplaced_under_an_eager_list();
    assert_eq!(
        found, None,
        "the omitted view differs: the limit is repaired"
    );
    assert_eq!(placed[1..], [0, 1, 0], "read as one gap: {placed:?}");
    println!("known limit\tan eager list's empty view, placed by neither engine, agrees as a gap\t{placed:?}");
}

/// The law (LLP 1190 C10): a node neither engine places passes only as the row holder or
/// the gap of a windowed list, which is a list whose `virtualized` is the literal `true`.
/// An authored view both engines omit under an eager list differs in the turn that
/// mounts it.
#[test]
#[ignore = "awaited: the comparison takes a list for windowed by the presence of `virtualized`, so an authored node both engines omit under an eager list agrees as a gap"]
fn an_authored_view_neither_engine_places_under_an_eager_list_differs() {
    let (found, placed) = unplaced_under_an_eager_list();
    let (step, detail) = found.expect("an authored view neither engine places read as a gap");
    assert!(
        step.contains("Open") && detail.contains("placed by neither engine"),
        "{step}: {detail}"
    );
    assert_eq!(placed[1..], [0; 3], "no gap is read: {placed:?}");
}

/// Every count of a reading: its schedules and turns by class, its checkpoints by class,
/// the nodes it read and the points at which a tap selects unlike.
type Counts = ([usize; 7], [usize; 6], [usize; 4], [[usize; 3]; 4]);

fn counts(r: &Reading) -> Counts {
    let turns = [
        r.schedules,
        r.turns,
        r.equal,
        r.unit,
        r.summed,
        r.differing,
        r.unjudged,
    ];
    (turns, r.checkpoints, r.placed, r.hits)
}

/// `web-fixture/form/items/app`, whose rows `Orders` and `Returns` each hold one text of
/// one site, through the five schedules every plan runs: read as it is, and with a core
/// that states the `Orders` text at the `Returns` place as well as its own, the claim that
/// conflicts before its own place or `after` it.
fn stated_twice(after: bool) -> (Reading, Reading) {
    let subjects = turns::subjects();
    let name = "web-fixture/form/items/app";
    let subject = subjects.iter().find(|s| s.name == name).unwrap();
    let quick = Draws {
        drawn: 0,
        body: 0,
        length: 0,
    };
    let sound = turns::read(subject, &|core| core, quick);
    assert!(sound.findings.is_empty(), "{name} without a seed");
    let fired = Rc::new(Cell::new(0));
    let twice = Defect::Twice(["s:Orders", "s:Returns"], after);
    let seeded = turns::read(
        subject,
        &|core| Seeded::new(core, twice, fired.clone()),
        quick,
    );
    assert!(fired.get() > 0, "the core stated the node once");
    (sound, seeded)
}

/// The turns and checkpoints of a reading that differ.
fn differing(r: &Reading) -> usize {
    r.differing + r.checkpoints[4]
}

/// A KNOWN LIMIT, kept so that the law below stays the failure it records and its repair
/// has a test to turn over. Each assertion is today's outcome. A host holds an engine's
/// answer as one place for each node, the last the engine stated, so a second place
/// stated for one live node is gone before the verdict asks whether each place is one
/// node's. Stated before the node's own place, the claim that conflicts leaves no trace:
/// every turn agrees and every count of the reading is as it was. Stated after it, the
/// claim is the one held: each schedule differs at its first publication, by the place
/// of that node and not by its two places.
#[test]
fn known_limit_a_node_stated_at_two_places_is_read_at_the_last() {
    let (sound, seeded) = stated_twice(false);
    assert!(
        seeded.findings.is_empty(),
        "a node stated at two places differs: the limit is repaired"
    );
    assert_eq!(counts(&seeded), counts(&sound), "a count moved");
    let (_, seeded) = stated_twice(true);
    let fields: Vec<&String> = seeded.findings.keys().collect();
    assert_eq!(fields, ["place of node"], "the place stated last is held");
    let finding = &seeded.findings["place of node"];
    let (step, detail) = (&finding.step, &finding.detail);
    assert_eq!(differing(&seeded), seeded.schedules, "each schedule");
    assert!(
        step.contains("Open")
            && detail.contains("core site")
            && detail.contains("in rows [\"s:Returns\"], interim site")
            && detail.ends_with("in rows [\"s:Orders\"]"),
        "{step}: {detail}"
    );
    println!(
        "known limit\ta node stated at a second place before its own agrees in {} of {} schedules, each count as it was; after its own, {} of {} differ\t{step}\t{detail}",
        sound.schedules,
        sound.schedules,
        differing(&seeded),
        seeded.schedules
    );
}

/// The law (LLP 1190 C10): a place is the engine's whole answer at the revision examined,
/// and one live node stated at two places is a difference of the turn that states them,
/// in whichever order the engine states them.
#[test]
#[ignore = "awaited: a host holds the last place an engine states for a node, so a second place stated for one live node is dropped before the verdict reads it"]
fn a_node_an_engine_states_at_two_places_differs() {
    for after in [false, true] {
        let (_, seeded) = stated_twice(after);
        assert_eq!(
            differing(&seeded),
            seeded.schedules,
            "a node stated at two places read as agreeing (its own place stated last: {})",
            !after
        );
        for finding in seeded.findings.values() {
            let step = &finding.step;
            assert!(step.contains("Open"), "the turn that states them: {step}");
        }
    }
}
