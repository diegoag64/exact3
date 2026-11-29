//! The attribution run supplies the costly unclamped controls for generated turns.
use super::{corpus, generated, Digest, Outcome};
use std::{collections::BTreeMap, fmt::Write, path::PathBuf};

const HEADER: &str = "# case\tinput and verdict digest\tturns explained by the clamp";

fn path() -> PathBuf {
    super::ledger_path().with_file_name("clamp-verdicts.tsv")
}

#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    digest: u64,
    turns: Vec<usize>,
}

pub fn load() -> BTreeMap<String, Row> {
    let text = super::floor::live(&path());
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(HEADER));
    let mut rows = BTreeMap::new();
    for line in lines {
        let mut fields = line.split('\t');
        let id = fields.next().unwrap();
        let digest = u64::from_str_radix(fields.next().unwrap(), 16).unwrap();
        let turns = fields.next().unwrap();
        let turns = if turns == "-" {
            Vec::new()
        } else {
            turns.split(',').map(|t| t.parse().unwrap()).collect()
        };
        assert!(
            fields.next().is_none() && turns.windows(2).all(|p| p[0] < p[1]),
            "{id}"
        );
        assert!(
            rows.insert(id.to_owned(), Row { digest, turns }).is_none(),
            "duplicate clamp verdict: {id}"
        );
    }
    rows
}

#[derive(Clone, Copy)]
pub enum Source<'a> {
    Stored(Option<&'a Row>),
    Controls,
}

pub struct Turns {
    digest: Digest,
    candidates: usize,
    causes: Vec<usize>,
}

impl Default for Turns {
    fn default() -> Self {
        Self {
            digest: Digest::new(),
            candidates: 0,
            causes: Vec::new(),
        }
    }
}

impl Turns {
    pub fn observe(
        &mut self,
        source: Source<'_>,
        turn: usize,
        outcome: &Outcome,
        input: u64,
        control: impl FnOnce(Option<&str>) -> bool,
    ) -> bool {
        let difference = match outcome {
            Outcome::Matched => None,
            Outcome::Differs(why) => Some(why.as_str()),
            _ => return false,
        };
        let cause = match source {
            Source::Stored(row) => row.is_some_and(|r| r.turns.binary_search(&turn).is_ok()),
            Source::Controls => control(difference),
        };
        self.digest.add(&(turn as u64).to_le_bytes());
        self.digest.add(&input.to_le_bytes());
        self.digest.outcome(outcome);
        self.digest.add(&[u8::from(cause)]);
        self.candidates += 1;
        if cause {
            self.causes.push(turn);
        }
        cause
    }

    pub fn finish(self) -> Option<Row> {
        (self.candidates > 0).then_some(Row {
            digest: self.digest.0,
            turns: self.causes,
        })
    }
}

pub fn verify(id: &str, current: Option<&Row>, stored: Option<&Row>) -> Result<(), String> {
    if current == stored {
        return Ok(());
    }
    let why = if stored.is_none() { "missing" } else { "stale" };
    Err(format!(
        "{id}: {why} clamp verdict; refresh the hourly clamp controls"
    ))
}

#[test]
fn changed_inputs_changed_verdicts_and_missing_rows_are_named() {
    let id = "affected paragraph";
    let mut case = generated::document_case();
    case.recording_clamp = true;
    case.nodes.push(super::Node {
        kind: "Text".into(),
        text: "first\nsecond".into(),
        ..super::Node::view(1, None, "width:20px;white-space:pre;line-clamp:1".into())
    });
    fn observe(case: &super::Case, source: Source<'_>) -> Row {
        let frames = super::engine::frames(case).unwrap();
        let input = frames.clamp_input(case).unwrap();
        let mut turns = Turns::default();
        turns.observe(source, 3, &Outcome::Matched, input, |difference| {
            super::clamp_evidence::Controls::default()
                .observed(
                    case,
                    &super::engine::Solved::from_frames(&frames),
                    difference,
                )
                .cause
                .is_some()
        });
        turns.finish().unwrap()
    }
    let row = observe(&case, Source::Controls);
    assert_eq!(row.turns, [3]);
    let replay = |case: &super::Case, stored: Option<&Row>| {
        let current = observe(case, Source::Stored(stored));
        verify(id, Some(&current), stored)
    };
    assert_eq!(replay(&case, Some(&row)), Ok(()));
    assert!(replay(&case, None)
        .unwrap_err()
        .contains("affected paragraph: missing"));
    let moved = Row {
        digest: row.digest,
        turns: vec![2],
    };
    assert!(replay(&case, Some(&moved))
        .unwrap_err()
        .contains("affected paragraph: stale"));
    case.nodes[0].text.push('!');
    assert!(replay(&case, Some(&row))
        .unwrap_err()
        .contains("affected paragraph: stale"));
}

#[test]
#[ignore = "measures unclamped paragraph layouts across generated worlds"]
fn recorded_clamp_controls() {
    let mut text = format!("{HEADER}\n");
    let mut replay = generated::Replay::default();
    for entry in corpus::inventory() {
        let corpus::Input::Generated(family, seed, rounds, baseline) = entry.input else {
            continue;
        };
        if let Some(row) = replay.controls((family, seed, rounds, baseline)) {
            let turns = row
                .turns
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",");
            writeln!(
                text,
                "{}\t{:016x}\t{}",
                entry.id,
                row.digest,
                if turns.is_empty() { "-" } else { &turns }
            )
            .unwrap();
        }
    }
    if std::env::var("EXACT_ATTRIBUTION_REFRESH").as_deref() == Ok("1") {
        let path = path();
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&temporary, &text).unwrap();
        std::fs::rename(temporary, path).unwrap();
    }
    let stored = super::floor::live(&path());
    let current: std::collections::BTreeSet<_> = text.lines().collect();
    let recorded: std::collections::BTreeSet<_> = stored.lines().collect();
    let changed: Vec<_> = current.symmetric_difference(&recorded).collect();
    assert!(
        changed.is_empty() && text == stored,
        "clamp controls changed: {changed:?}"
    );
}
