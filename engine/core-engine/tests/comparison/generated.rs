//! Generated programs, each run through the core and the current engine.
//!
//! Every program the census admits must publish the same scenes and turn outcomes in
//! both; a program it refuses is counted with its key. A generator whose forms the
//! census mostly refuses checks nothing, so each table asserts how many it admitted.
use super::*;

#[path = "absolute.rs"]
mod absolute;
#[path = "buttons.rs"]
mod buttons;
#[path = "columns.rs"]
mod columns;
#[path = "differences.rs"]
mod differences;
#[path = "edits.rs"]
mod edits;
#[path = "fit.rs"]
mod fit;
#[path = "lines.rs"]
mod lines;
#[path = "matrix.rs"]
mod matrix;
#[path = "measured.rs"]
mod measured;
#[path = "roots.rs"]
mod roots;
#[path = "shrink.rs"]
mod shrink;
#[path = "style_values.rs"]
mod style_values;
#[path = "themes.rs"]
mod themes;

pub enum Outcome {
    /// The compiler refused the source; neither engine sees it.
    Uncompiled,
    /// The census refused the plan, with its keys.
    Refused(String),
    Ran(Run),
}

/// One generated source and the number of edits sent to the node `label`.
pub fn outcome(source: &str, edits: usize) -> Outcome {
    scrolled(source, edits, &[])
}

/// As [`outcome`], then each scroll container named in `ports` moved to its end and to
/// an offset, so that both engines' scroll ranges reach the turn journal.
pub fn scrolled(source: &str, edits: usize, ports: &[&str]) -> Outcome {
    let Ok(plan) = contract::compile(source) else {
        return Outcome::Uncompiled;
    };
    compiled(plan, edits, ports)
}

/// As [`scrolled`], for a plan compiled with its files.
pub fn compiled(plan: exact_plan::Plan, edits: usize, ports: &[&str]) -> Outcome {
    match exact_core_link::admit(&plan) {
        Ok(a) if a.missing.is_empty() => {}
        Ok(a) => {
            let keys: Vec<_> = a.missing.keys().cloned().collect();
            return Outcome::Refused(keys.join(" "));
        }
        Err(e) => return Outcome::Refused(e),
    }
    let mut run = Run::default();
    let (mut core, mut interim) = match hosts(&plan, false) {
        Ok(pair) => pair,
        Err(e) => {
            run.difference("construct", e);
            return Outcome::Ran(run);
        }
    };
    open(&mut run, &mut core, &mut interim);
    for i in 0..edits {
        let step = format!("edit {i}");
        let found = [label(&mut core), label(&mut interim)];
        let [Some(a), Some(b)] = found else {
            run.difference(
                &step,
                format!("edit requires a target in both scenes: {found:?}"),
            );
            break;
        };
        let event = |node| Event::Text {
            node,
            text: i.to_string(),
        };
        let verdicts = (core.send(event(a)), interim.send(event(b)));
        run.compare(&step, "edit verdicts", verdicts.0, verdicts.1);
        if verdicts.0 != (Verdict::Queued, Verdict::Accepted) {
            run.difference(
                &step,
                format!("expected a committed edit, got {:?}", verdicts.0),
            );
        }
        run.checkpoint(&step, &mut core, &mut interim);
    }
    for port in ports {
        let found = [find(&mut core, port), find(&mut interim, port)];
        let [Some(a), Some(b)] = found else {
            if found != [None, None] {
                run.difference(port, format!("scroll target in one scene: {found:?}"));
            }
            continue;
        };
        compare_scroll(&mut run, port, a, b, &mut core, &mut interim);
    }
    Outcome::Ran(run)
}

fn label(host: &mut Host<impl Engine + Deadlines>) -> Option<u32> {
    find(host, "label")
}

fn find(host: &mut Host<impl Engine + Deadlines>, test_id: &str) -> Option<u32> {
    match host.engine.sync(Question::Find {
        test_id: test_id.into(),
    }) {
        Ok(Answered::Node(Some(node))) => Some(node),
        _ => None,
    }
}

/// The column of this build's catalogue in the tables of cases equal on main: default,
/// native, fields, native with typography, images.
pub fn catalogue_column() -> usize {
    match exact_core_plan::CATALOGUE {
        "-images" => 4,
        "-fields" => 2,
        "-native" if cfg!(exact_typography) => 3,
        "-native" => 1,
        _ => 0,
    }
}

/// What a table of generated programs did, by outcome.
#[derive(Default)]
pub struct Tally {
    pub uncompiled: usize,
    pub refused: BTreeMap<String, usize>,
    pub equal: usize,
    pub unit: usize,
    /// Each admitted program the engines disagree on, with the first difference.
    pub differ: Vec<String>,
    pub lines: String,
    /// Programs the core refused at open while the current engine opened them: a
    /// difference, unless the table permits such a refusal and pins its count.
    pub open_refused: usize,
    /// The one fault a table permits the core to refuse an open with, by name.
    pub permit_open_refusal: Option<&'static str>,
}

/// The first difference of a run the core refused at open and the current engine did not.
const OPEN_REFUSAL: &str = "open\tcanonical URL or refusal reason: core Err(";

impl Tally {
    pub fn note(&mut self, name: &str, outcome: Outcome) {
        let (class, detail) = match outcome {
            Outcome::Uncompiled => {
                self.uncompiled += 1;
                ("uncompiled", String::new())
            }
            Outcome::Refused(keys) => {
                *self.refused.entry(keys.clone()).or_default() += 1;
                ("refused", keys)
            }
            Outcome::Ran(run) if run.refused => {
                let detail =
                    "both hosts refused a census-admitted generator input at boot".to_string();
                self.differ.push(format!("{name}\t{detail}"));
                ("differs", detail)
            }
            Outcome::Ran(run) => match (run.other, run.geometry) {
                (None, None) => {
                    self.equal += 1;
                    ("equal", String::new())
                }
                (None, Some(detail)) => {
                    self.unit += 1;
                    ("unit", detail)
                }
                (Some(d), _)
                    if d.starts_with(OPEN_REFUSAL)
                        && self
                            .permit_open_refusal
                            .is_some_and(|f| d.ends_with(&format!("Refused(Fault({f}))"))) =>
                {
                    self.open_refused += 1;
                    ("open-refused", d)
                }
                (Some(d), _) => {
                    self.differ.push(format!("{name}\t{d}"));
                    ("differs", d)
                }
            },
        };
        writeln!(self.lines, "{name}\t{class}\t{detail}").unwrap();
    }

    pub fn admitted(&self) -> usize {
        self.equal + self.unit + self.differ.len()
    }

    /// Writes the per-program lines where `EXACT_CORE_GENERATED_OUTPUT` names a
    /// directory, and returns a failure for any admitted difference or an admission
    /// under `floor`.
    pub fn check(&self, table: &str, floor: usize) -> Vec<String> {
        if let Some(dir) = std::env::var_os("EXACT_CORE_GENERATED_OUTPUT") {
            std::fs::write(Path::new(&dir).join(format!("{table}.tsv")), &self.lines).unwrap();
        }
        println!(
            "{table}: {} equal, {} unit, {} differs, {} refused at open, {} uncompiled, refused {:?}",
            self.equal,
            self.unit,
            self.differ.len(),
            self.open_refused,
            self.uncompiled,
            self.refused
        );
        let mut failures: Vec<_> = self
            .differ
            .iter()
            .map(|d| format!("{table}\t{d}"))
            .collect();
        // Every case this table read as equal on main is equal now, by name.
        let equal: std::collections::BTreeSet<_> = self
            .lines
            .lines()
            .filter_map(|l| l.strip_suffix("\tequal\t"))
            .collect();
        let column = catalogue_column();
        for line in include_str!("../equal-main.tsv").lines().skip(1) {
            let (row, flags) = line.rsplit_once('\t').unwrap();
            let (name, case) = row.split_once('\t').unwrap();
            if name == table && flags.as_bytes()[column] == b'1' && !equal.contains(case) {
                failures.push(format!("{table}\t{case}\twas equal on main and is not now"));
            }
        }
        if self.admitted() < floor {
            failures.push(format!(
                "{table}: admitted {} programs, under the floor {floor}",
                self.admitted()
            ));
        }
        failures
    }
}

impl Tally {
    /// A failure for each named case whose class is not the one stated: `equal`, `unit`,
    /// or a refusal that carries the stated key.
    pub fn expect(&self, table: &str, cases: &[(&str, &str)]) -> Vec<String> {
        let mut failures = vec![];
        for &(case, want) in cases {
            let found = self.lines.lines().find_map(|l| {
                let (class, detail) = l.strip_prefix(case)?.strip_prefix('\t')?.split_once('\t')?;
                (!class.contains('\t')).then_some((class, detail))
            });
            let met = match found {
                Some(("equal", _)) => want == "equal",
                Some(("unit", _)) => want == "unit",
                Some(("open-refused", _)) => want == "open-refused",
                Some(("refused", keys)) => keys.split(' ').any(|k| k == want),
                _ => false,
            };
            if !met {
                failures.push(format!("{table}\t{case}\twants {want}, was {found:?}"));
            }
        }
        failures
    }

    /// A failure unless the table admitted exactly the count pinned for this build's
    /// catalogue (`None` where no row runs the table on that catalogue).
    pub fn pinned(&self, table: &str, counts: [Option<usize>; 5]) -> Vec<String> {
        let want = counts[catalogue_column()];
        if want.is_some_and(|n| n == self.admitted()) {
            return vec![];
        }
        vec![format!(
            "{table}: admitted {} programs, pinned at {want:?} for this catalogue",
            self.admitted()
        )]
    }
}

/// Seed: a pinned count one over what was admitted, a named case wanted equal that was
/// refused and a refusal wanted under another key each fail.
#[test]
fn a_pinned_count_or_a_named_case_that_moved_is_refused() {
    let mut tally = Tally::default();
    tally.note("a\tb", Outcome::Refused("layout.flex-shrink".into()));
    tally.equal += 1;
    writeln!(tally.lines, "c\tequal\t").unwrap();
    assert!(tally
        .expect("t", &[("a\tb", "layout.flex-shrink"), ("c", "equal")])
        .is_empty());
    assert_eq!(tally.expect("t", &[("a\tb", "equal")]).len(), 1);
    assert_eq!(
        tally
            .expect("t", &[("a\tb", "layout.absolute-geometry")])
            .len(),
        1
    );
    assert_eq!(tally.expect("t", &[("missing", "equal")]).len(), 1);
    assert!(tally.pinned("t", [Some(1); 5]).is_empty());
    assert_eq!(tally.pinned("t", [Some(2); 5]).len(), 1);
}

/// Seed: a case equal on main noted as one unit off is refused by name.
#[test]
fn a_case_equal_on_main_and_unit_now_is_refused() {
    let column = catalogue_column();
    let (case, table) = include_str!("../equal-main.tsv")
        .lines()
        .skip(1)
        .find_map(|line| {
            let (row, flags) = line.rsplit_once('\t')?;
            let (table, case) = row.split_once('\t')?;
            (flags.as_bytes()[column] == b'1').then_some((case, table))
        })
        .unwrap();
    let mut tally = Tally::default();
    tally.unit += 1;
    writeln!(tally.lines, "{case}\tunit\tseeded").unwrap();
    let failures = tally.check(table, 0);
    assert!(
        failures.iter().any(|f| f.contains("was equal on main")),
        "{failures:?}"
    );
}

#[test]
#[ignore = "prints the outcome of the source in EXACT_FIT_PROBE"]
fn outcome_probe() {
    let source = std::env::var("EXACT_FIT_PROBE").unwrap().replace('|', "\n");
    let mut tally = Tally::default();
    tally.note("probe", outcome(&source, 2));
    print!("{}", tally.lines);
}
