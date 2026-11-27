use crate::{
    captures::{atomic_write, data_path, frames_digest, load_both, Expected},
    document::Node,
    engine::{read, Reading},
    generate::{generate, Family, Set},
    geometry::{compare, Difference},
    property::{Kind, Property},
};
use exact_layout::{Direction, Display, FlexDirection, FlexWrap};
use std::{fmt::Write, fs};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Matched,
    /// The first difference, where the stored capture has frames.
    Differs(Option<Difference>),
    Refused(String),
    Trapped(String),
}

impl Outcome {
    pub fn from_reading(expected: &Expected, reading: Reading) -> Self {
        match (reading, expected) {
            (Reading::Frames(actual), Expected::Frames(expected)) => compare(expected, &actual)
                .map_or(Self::Matched, |difference| Self::Differs(Some(difference))),
            (Reading::Frames(actual), Expected::Digest(digest)) => {
                if frames_digest(&actual) == *digest {
                    Self::Matched
                } else {
                    Self::Differs(None)
                }
            }
            (Reading::Fragments { node, count }, expected) => Self::Differs(match expected {
                Expected::Frames(frames) => Some(Difference {
                    node,
                    edge: "fragments",
                    expected: Some(i32::from(frames[node].is_some())),
                    actual: Some(count as i32),
                }),
                Expected::Digest(_) => None,
            }),
            (Reading::Refused(reason), _) => Self::Refused(reason),
            (Reading::Trapped(reason), _) => Self::Trapped(reason),
        }
    }

    fn index(&self) -> usize {
        match self {
            Self::Matched => 0,
            Self::Differs(_) => 1,
            Self::Refused(_) => 2,
            Self::Trapped(_) => 3,
        }
    }

    fn row(&self) -> String {
        match self {
            Self::Matched => "matched".into(),
            Self::Differs(Some(d)) => format!("differs\t{d}"),
            Self::Differs(None) => "differs".into(),
            Self::Refused(reason) => format!("refused\t{reason}"),
            Self::Trapped(reason) => format!("trapped\t{reason}"),
        }
    }
}

/// The strata that move the matched share, each a predicate over the
/// generated document alone, so both sets are divided alike.
pub const STRATA: [&str; 7] = [
    "one visible box",
    "an authored zero width or height",
    "an empty leaf box",
    "text at line-height: normal",
    "a percentage that is not a binary fraction",
    "right-to-left",
    "a reversed flex axis",
];

/// The boxes that generate a principal box, each with whether a line height
/// is declared on it or an ancestor.
fn generating<'a>(node: &'a Node, line_height: bool, boxes: &mut Vec<(&'a Node, bool)>) {
    let display = node.display();
    if display == Display::None {
        return;
    }
    let line_height = line_height || node.get(Kind::LineHeight).is_some();
    if display != Display::Contents {
        boxes.push((node, line_height));
    }
    for child in &node.children {
        generating(child, line_height, boxes);
    }
}

pub fn strata(document: &Node) -> [bool; 7] {
    let mut boxes = Vec::new();
    generating(document, false, &mut boxes);
    let any = |test: &dyn Fn(&Node, bool) -> bool| boxes.iter().any(|&(n, l)| test(n, l));
    [
        boxes.len() == 1,
        any(&|n, _| {
            n.properties.iter().any(|p| match p {
                Property::Width(size) | Property::Height(size) => size.is_zero(),
                _ => false,
            })
        }),
        any(&|n, _| n.children.is_empty() && n.text.is_empty()),
        any(&|n, line_height| !n.text.is_empty() && !line_height),
        any(&|n, _| n.properties.iter().any(Property::inexact_percent)),
        any(&|n, _| n.get(Kind::Direction) == Some(&Property::Direction(Direction::Rtl))),
        any(&|n, _| {
            matches!(n.display(), Display::Flex)
                && n.properties.iter().any(|p| {
                    matches!(
                        p,
                        Property::FlexDirection(
                            FlexDirection::RowReverse | FlexDirection::ColumnReverse
                        ) | Property::FlexWrap(FlexWrap::WrapReverse)
                    )
                })
        }),
    ]
}

#[derive(Default)]
struct Summary {
    counts: [[usize; 4]; 6],
    strata: [[usize; 4]; 7],
}

fn table(output: &mut String, title: &str, rows: impl Iterator<Item = (String, [usize; 4])>) {
    writeln!(output, "# {title}\tmatched\tdiffers\trefused\ttrapped").unwrap();
    for (name, [m, d, r, t]) in rows {
        writeln!(output, "{name}\t{m}\t{d}\t{r}\t{t}").unwrap();
    }
}

impl Summary {
    fn add(&mut self, family: Family, outcome: &Outcome, document: &Node) {
        self.counts[family as usize][outcome.index()] += 1;
        for (stratum, member) in self.strata.iter_mut().zip(strata(document)) {
            if member {
                stratum[outcome.index()] += 1;
            }
        }
    }

    fn assert_admission(&self, set: Set) -> Result<(), String> {
        let failures: Vec<_> = Family::ALL
            .into_iter()
            .zip(self.counts)
            .filter_map(|(family, [matched, differs, refused, trapped])| {
                let accepted = matched + differs;
                (accepted < 400 || accepted + refused + trapped != 500).then(|| {
                    format!(
                        "{} {family}: accepted {accepted} of 500, requires at least 400",
                        set.name()
                    )
                })
            })
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }

    fn render(&self) -> String {
        let mut output = String::new();
        let mut total = [0; 4];
        for counts in self.counts {
            for (all, n) in total.iter_mut().zip(counts) {
                *all += n;
            }
        }
        let families = Family::ALL.into_iter().map(|f| f.to_string());
        table(
            &mut output,
            "family",
            families.zip(self.counts).chain([("all".into(), total)]),
        );
        table(
            &mut output,
            "stratum",
            STRATA.iter().map(|s| s.to_string()).zip(self.strata),
        );
        output
    }
}

fn path(set: Set) -> &'static str {
    match set {
        Set::Development => "development.tsv",
        Set::HeldOut => "held-out-counts.tsv",
    }
}

/// Both ledgers as they read now. An instrument failure is an error.
fn run() -> Result<[String; 2], String> {
    let stored = load_both()?;
    let mut ledgers = Vec::new();
    for (set, captures) in [Set::Development, Set::HeldOut].into_iter().zip(stored) {
        let mut summary = Summary::default();
        let mut rows = String::from("# seed\tfamily\toutcome\tfirst difference or diagnostic\n");
        for (seed, expected) in captures {
            let document = generate(seed);
            let family = Family::for_seed(seed);
            let reading = read(&document).map_err(|error| format!("seed {seed}: {error}"))?;
            let outcome = Outcome::from_reading(&expected, reading);
            if set == Set::Development {
                writeln!(rows, "{seed}\t{family}\t{}", outcome.row()).unwrap();
            }
            summary.add(family, &outcome, &document);
        }
        let mut output = summary.render();
        println!("{}\n{output}", set.name());
        summary.assert_admission(set)?;
        if set == Set::Development {
            output.push_str(&rows);
        }
        ledgers.push(output);
    }
    Ok([ledgers.remove(0), ledgers.remove(0)])
}

fn ledger_difference(before: &str, after: &str) -> Option<String> {
    if before == after {
        return None;
    }
    let mut lines = Vec::new();
    let mut before = before.lines();
    let mut after = after.lines();
    loop {
        match (before.next(), after.next()) {
            (None, None) => break,
            (old, new) if old != new => {
                lines.push(format!("  {} -> {}", old.unwrap_or(""), new.unwrap_or("")))
            }
            _ => (),
        }
    }
    if lines.is_empty() {
        lines.push("  final newline changed".into());
    }
    Some(lines.join("\n"))
}

pub fn verify() -> Result<(), String> {
    let live = run()?;
    let mut failures = Vec::new();
    for (set, live) in [Set::Development, Set::HeldOut].into_iter().zip(live) {
        let stored = fs::read_to_string(data_path(path(set)))
            .map_err(|error| format!("read ledger: {error}"))?;
        if let Some(difference) = ledger_difference(&stored, &live) {
            failures.push(format!("{} ledger changed\n{difference}", set.name()));
        } else if set == Set::Development {
            let clusters = fs::read_to_string(data_path("development-clusters.tsv"))
                .map_err(|error| format!("read clusters: {error}"))?;
            if let Err(error) = crate::reduce::verify_clusters(&clusters, &stored)
                .and_then(|()| crate::representatives::verify(&clusters).map(drop))
            {
                failures.push(error);
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

pub fn refresh() -> Result<(), String> {
    let [development, held_out] = run()?;
    atomic_write(&data_path(path(Set::Development)), &development)?;
    atomic_write(&data_path(path(Set::HeldOut)), &held_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_matches_ledger() {
        verify().unwrap();
    }

    #[test]
    fn seeded_ledger_refuses_a_changed_detail_even_with_equal_totals() {
        let original = "all\t1\t1\t0\t0\n2\tblock\tdiffers\t1 x 0 64\n";
        let moved = "all\t1\t1\t0\t0\n2\tblock\tdiffers\t1 x 0 65\n";
        assert!(ledger_difference(original, moved)
            .unwrap()
            .contains("1 x 0 64 -> 2\tblock\tdiffers\t1 x 0 65"));
        assert!(ledger_difference(original, original).is_none());
        assert!(ledger_difference(original, original.trim_end())
            .unwrap()
            .contains("newline"));
    }

    #[test]
    fn seeded_outcomes_keep_refusals_distinct_and_held_out_differences_bare() {
        let frames = Expected::Frames(vec![None, None]);
        let mut wide_grid = Node::default().with(Property::Display(Display::Grid));
        wide_grid
            .children
            .push(Node::default().with(Property::GridColumnEnd(crate::property::Line::span(5000))));
        let refused = Outcome::from_reading(&frames, read(&wide_grid).unwrap());
        assert!(
            refused.row().starts_with("refused\tGridTrackLimit"),
            "{refused:?}"
        );
        let leaf = Node::default();
        let Ok(Reading::Frames(actual)) = read(&leaf) else {
            panic!("an empty box lays out")
        };
        let mut wrong = actual.clone();
        wrong[0].as_mut().unwrap().rect[2] += 1;
        let held_out = |frames| Expected::Digest(frames_digest(frames));
        let reading = || read(&leaf).unwrap();
        assert_eq!(
            Outcome::from_reading(&held_out(&actual), reading()),
            Outcome::Matched
        );
        assert_eq!(
            Outcome::from_reading(&held_out(&wrong), reading()).row(),
            "differs"
        );
    }

    #[test]
    fn strata_are_read_from_the_document() {
        use crate::property::Size;
        let mut document = Node::default().with(Property::Direction(Direction::Rtl));
        document.children.push(Node {
            text: "X".into(),
            ..Node::default().with(Property::Width(Size::Percent(37)))
        });
        document
            .children
            .push(Node::default().with(Property::Display(Display::None)));
        assert_eq!(
            strata(&document),
            [false, false, false, true, true, true, false]
        );
        let mut single = Node::default().with(Property::Height(Size::Px(0)));
        single
            .children
            .push(Node::default().with(Property::Display(Display::Contents)));
        assert_eq!(
            strata(&single),
            [true, true, false, false, false, false, false]
        );
    }
}
