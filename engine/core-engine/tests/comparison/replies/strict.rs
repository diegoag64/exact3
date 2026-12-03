//! The reply matrix pinned by name, and seeds that change what one engine observes
//! inside the comparison so each kind of difference is seen to fail.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Seed {
    None,
    SecondBody,
    LateRelease,
    DropCancellation,
    ExchangeReplies,
    ChangeFailure,
    /// The core's host reads a node the core keeps at the next generation
    /// (`scene::Seed::Renumbered`).
    Renumbered,
    WiderViewport,
    WrongUrl,
    /// Each request the core releases is read with the other `forced` flag.
    Forced,
    MoveFrame,
    /// The core's first measured text with a height stands two units taller.
    TallerText,
    /// The core's first text baseline stands at the next grid point up: on the stock
    /// host, whose measured baseline lies between the two, it is within the unit still.
    #[cfg(exact_typography)]
    NextBaseline,
}

/// Applies one seed to the core's side of a schedule.
pub(super) struct Seeding {
    seed: Seed,
    swapped: BTreeMap<usize, Answer>,
    bodies: usize,
    held: Vec<Release>,
    receipts: usize,
    done: bool,
}

impl Seeding {
    pub(super) fn new(seed: Seed, steps: &[Input]) -> Self {
        let mut swapped = BTreeMap::new();
        if seed == Seed::ExchangeReplies {
            let replies: Vec<_> = steps
                .iter()
                .filter_map(|input| match *input {
                    Input::Reply(index, answer) => Some((index, answer)),
                    _ => None,
                })
                .take(2)
                .collect();
            assert_eq!(replies.len(), 2, "exchange two replies");
            swapped.insert(replies[0].0, replies[1].1);
            swapped.insert(replies[1].0, replies[0].1);
        }
        Self {
            seed,
            swapped,
            bodies: 0,
            held: Vec::new(),
            receipts: 0,
            done: false,
        }
    }

    pub(super) fn answer_for(&self, index: usize, answer: Answer) -> Answer {
        if self.seed == Seed::ChangeFailure && matches!(answer, Answer::Failure(_)) {
            return Answer::Failure(FailureKind::Network);
        }
        self.swapped.get(&index).copied().unwrap_or(answer)
    }

    pub(super) fn receipt(&mut self, mut receipt: Receipt) -> Receipt {
        self.receipts += 1;
        match self.seed {
            Seed::None
            | Seed::ExchangeReplies
            | Seed::ChangeFailure
            | Seed::WiderViewport
            | Seed::Renumbered => {}
            Seed::WrongUrl => receipt.url.push_str("/changed"),
            Seed::Forced => {
                for release in &mut receipt.releases {
                    if let Release::Http(work) = release {
                        work.forced = !work.forced;
                    }
                }
            }
            Seed::MoveFrame => {
                if receipt.scene.published && !self.done {
                    let scene = &mut receipt.scene.scene;
                    if let Some((_, x)) = scene
                        .geometry
                        .iter_mut()
                        .find(|((_, field), _)| field == "x")
                    {
                        *x = (x.as_f64().unwrap() + 1.).into();
                        self.done = true;
                    }
                }
            }
            Seed::SecondBody => {
                for release in &mut receipt.releases {
                    if let Release::Http(work) = release {
                        if work.body.is_empty() {
                            continue;
                        }
                        self.bodies += 1;
                        if self.bodies == 2 {
                            let at = work
                                .body
                                .iter()
                                .rposition(u8::is_ascii_alphanumeric)
                                .expect("a field in the body");
                            work.body[at] ^= 1;
                        }
                    }
                }
            }
            Seed::LateRelease => {
                if !self.held.is_empty() {
                    let mut late = std::mem::take(&mut self.held);
                    late.append(&mut receipt.releases);
                    receipt.releases = late;
                } else if self.receipts > 1 && !self.done && !receipt.releases.is_empty() {
                    self.held.push(receipt.releases.pop().unwrap());
                    self.done = true;
                }
            }
            Seed::TallerText => {
                let scene = &mut receipt.scene.scene;
                let text = scene
                    .properties
                    .iter()
                    .filter(|((_, name), kind)| name == "kind" && **kind != 0)
                    .map(|((node, _), _)| (*node, "height".to_string()))
                    .find(|key| scene.geometry[key].as_f64().is_some_and(|h| h > 0.));
                if let Some(key) = text {
                    let height = scene.geometry[&key].as_f64().unwrap();
                    let taller = height + 2. * super::super::coordinate::UNIT;
                    scene.geometry.insert(key, taller.into());
                }
            }
            #[cfg(exact_typography)]
            Seed::NextBaseline => {
                let geometry = &mut receipt.scene.scene.geometry;
                let baseline = geometry
                    .iter_mut()
                    .find(|((_, field), _)| field == "text baseline");
                if let Some((_, baseline)) = baseline {
                    let up = baseline.as_f64().unwrap() + super::super::coordinate::UNIT;
                    *baseline = up.into();
                }
            }
            Seed::DropCancellation => {
                if self.receipts > 1 && !self.done && !receipt.cancelled.is_empty() {
                    receipt.cancelled.clear();
                    self.done = true;
                }
            }
        }
        receipt
    }
}

include!("strict_schedules.rs");

/// The generated (plan, schedule, class) list must equal the recorded one line for line:
/// a schedule that stops running, changes class or appears fails until recorded.
pub(super) fn check_reply_ledger(actual: &str) {
    if let Some(path) = std::env::var_os("EXACT_CORE_REPLY_LEDGER_OUTPUT") {
        let stored = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/replies-ledger.tsv");
        assert_ne!(
            Path::new(&path).canonicalize().ok(),
            stored.canonicalize().ok()
        );
        std::fs::write(path, actual).unwrap();
    }
    let catalogue = ["portable", "native", "fields", "typography", "images"]
        [super::super::generated::catalogue_column()];
    let mut recorded = String::new();
    for line in include_str!("../../replies-ledger.tsv").lines() {
        let row = match line.strip_prefix('[').and_then(|l| l.split_once("]\t")) {
            Some((cats, row)) if cats.split(',').any(|c| c == catalogue) => row,
            Some(_) => continue,
            None => line,
        };
        recorded.push_str(row);
        recorded.push('\n');
    }
    let problems = ledger_problems(actual, &recorded);
    assert!(
        problems.is_empty(),
        "reply ledger: {} lines differ\n{}",
        problems.len(),
        problems.join("\n")
    );
}

pub(crate) fn ledger_problems(actual: &str, recorded: &str) -> Vec<String> {
    let key = |line: &str| {
        let (plan, rest) = line.split_once('\t')?;
        Some((plan.to_owned(), rest.split_once('\t')?.0.to_owned()))
    };
    let observed: BTreeMap<_, _> = actual.lines().filter_map(|l| Some((key(l)?, l))).collect();
    let stored: BTreeMap<_, _> = recorded
        .lines()
        .filter_map(|l| Some((key(l)?, l)))
        .collect();
    let mut problems = Vec::new();
    for (name, line) in &stored {
        match observed.get(name) {
            None => problems.push(format!("recorded, not run: {line}")),
            Some(seen) if seen != line => {
                problems.push(format!("recorded {line:?}, observed {seen:?}"))
            }
            Some(_) => {}
        }
    }
    for (name, line) in &observed {
        if !stored.contains_key(name) {
            problems.push(format!("run, not recorded: {line}"));
        }
    }
    if problems.is_empty() && actual != recorded {
        problems.push("the recorded order differs from the generated order".into());
    }
    problems
}

#[test]
fn the_reply_ledger_refuses_a_lost_a_changed_and_an_unrecorded_schedule() {
    let recorded = "a\tone\tequal\na\ttwo\tequal\n";
    assert!(ledger_problems(recorded, recorded).is_empty());
    let lost = ledger_problems("a\tone\tequal\n", recorded);
    assert!(lost[0].contains("recorded, not run"), "{lost:?}");
    let changed = ledger_problems("a\tone\tequal\na\ttwo\tunit\n", recorded);
    assert!(changed[0].contains("observed"), "{changed:?}");
    let refused = ledger_problems("a\tone\tequal\na\ttwo\trefused k\n", recorded);
    assert!(refused[0].contains("refused k"), "{refused:?}");
    let added = ledger_problems("a\tone\tequal\na\ttwo\tequal\na\tthree\tequal\n", recorded);
    assert!(added[0].contains("run, not recorded"), "{added:?}");
}

#[test]
fn each_comparison_seed_differs_at_its_own_property() {
    use Answer::Value;
    use Input::{Press, Reply};
    let fixtures = plans::fixtures();
    let find = |name: &str| fixtures.iter().find(|f| f.name == name).unwrap();
    let cases: [(&str, &str, Vec<Input>, Seed, &str); 5] = [
        (
            "state-arguments",
            "forced-at-open",
            vec![],
            Seed::Forced,
            "released work 0 forced: core true, interim false",
        ),
        (
            "post/parallel/keep",
            "two-bodies",
            vec![Press("send"), Press("send")],
            Seed::SecondBody,
            "released work 0 body",
        ),
        (
            "state-arguments",
            "late-refresh",
            vec![Press("refresh"), Reply(0, Value(1))],
            Seed::LateRelease,
            "released work count",
        ),
        (
            "state-arguments",
            "dropped-cancellation",
            vec![Press("refresh"), Reply(0, Value(1))],
            Seed::DropCancellation,
            "cancelled tickets",
        ),
        (
            "state-arguments",
            "exchanged",
            vec![Reply(0, Value(1)), Reply(1, Value(2))],
            Seed::ExchangeReplies,
            "number",
        ),
    ];
    for (name, label, steps, seed, expected) in cases {
        let fixture = find(name);
        let Ran::Class(class, unseeded) = run_named(fixture, label, &steps, true, Seed::None)
        else {
            panic!("{name} is admitted")
        };
        assert_ne!(class, "differs", "{name} {label}: {unseeded:?}");
        let Ran::Class(class, detail) = run_named(fixture, label, &steps, true, seed) else {
            panic!("{name} is admitted")
        };
        let detail = detail.unwrap_or_default();
        assert_eq!(class, "differs", "{seed:?}");
        assert!(detail.contains(expected), "{seed:?}: {detail}");
        println!("seed {seed:?}: {detail}");
    }
}

/// Whether a request is forced is compared on every request either engine releases
/// (`compare_releases`). Each plan of the reply matrix runs each of its schedules twice:
/// as it is, where no request differs in the flag, and with the core's requests read with
/// the other flag, where each of them does. A plan that declares an HTTP request releases
/// one in some schedule, and no other plan has a flag to read.
#[test]
#[ignore = "runs the generated reply schedules in the hourly suite"]
fn a_request_read_with_the_other_forced_flag_differs_on_every_plan_that_issues_one() {
    let mut fixtures = plans::fixtures();
    fixtures.extend(plans::catalogue());
    let (mut plans, mut schedules, mut requests) = (0, 0, 0);
    for fixture in &fixtures {
        let mut read = 0;
        for (label, steps) in extra_schedules(fixture) {
            let flags = |seed| match run_named(fixture, label, &steps, true, seed) {
                Ran::Class(_, detail) => {
                    Some(detail.unwrap_or_default().matches(" forced: core ").count())
                }
                Ran::Refused(_) => None,
                Ran::Summary(_) => unreachable!(),
            };
            let Some(unseeded) = flags(Seed::None) else {
                break;
            };
            assert_eq!(
                unseeded, 0,
                "{} {label}: a request differs in the flag",
                fixture.name
            );
            let seeded = flags(Seed::Forced).unwrap();
            schedules += usize::from(seeded > 0);
            read += seeded;
        }
        assert_eq!(
            read > 0,
            !fixture.kind.calls()
                && !fixture.plan.fetches.is_empty()
                && exact_core_link::admit(&fixture.plan)
                    .unwrap()
                    .missing
                    .is_empty(),
            "{}: {read} requests read with the other flag",
            fixture.name
        );
        plans += usize::from(read > 0);
        requests += read;
    }
    println!("forced flag: {plans} plans, {schedules} schedules, {requests} requests");
}

/// A host that cannot apply a revision refuses it and is sent the whole scene in its
/// place, and the turns after it compare as they do when the host applied it.
#[test]
fn a_refused_revision_is_resent_whole_and_the_turns_after_it_agree() {
    use Answer::Value;
    use Input::{RefuseNext, Reply};
    let fixtures = plans::fixtures();
    let fixture = (fixtures.iter())
        .find(|f| f.name == "state-arguments")
        .unwrap();
    let steps = [RefuseNext, Reply(0, Value(1)), Reply(1, Value(2))];
    // On the current engine alone the first answer publishes, so a revision is refused
    // there: the summary names the open, the input and then each answer.
    let Ran::Summary(summary) = run_named(fixture, "refused", &steps, false, Seed::None) else {
        panic!("the current engine runs every schedule")
    };
    println!("{summary}");
    let turns: Vec<_> = summary.split(" | ").collect();
    assert!(turns[2].contains("publish"), "{summary}");
    let Ran::Class(class, detail) = run_named(fixture, "refused", &steps, true, Seed::None) else {
        panic!("state-arguments is admitted")
    };
    assert_ne!(class, "differs", "{detail:?}");
}

/// The nine summed cases stand on the texts the comparison finds in the two scenes (the
/// ledger holds them `summed` on the default build). One text two units taller is
/// refused, though the scene has measured texts enough for the coordinate to fall
/// within a unit for each.
#[test]
fn a_summed_case_with_one_text_two_units_off_differs() {
    let fixtures = plans::catalogue();
    for name in [
        "web-fixture/requests/reuse.contract",
        "web-fixture/tabs/app",
    ] {
        let fixture = fixtures.iter().find(|f| f.name == name).unwrap();
        let (label, steps) = extra_schedules(fixture).remove(0);
        let ran = |seed| match run_named(fixture, label, &steps, true, seed) {
            Ran::Class(class, detail) => (class, detail.unwrap_or_default()),
            _ => panic!("{name} is admitted"),
        };
        let (class, detail) = ran(Seed::None);
        assert_ne!(class, "differs", "{name} {label}: {detail}");
        let (class, detail) = ran(Seed::TallerText);
        assert_eq!(class, "differs", "{name} {label}: {detail}");
        assert!(detail.contains("past the unit"), "{name} {label}: {detail}");
        println!("seed {:?} {name}: {detail}", Seed::TallerText);
    }
}
