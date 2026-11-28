use super::{ComparisonRule, Outcome};
use exact_layout::{Fragment, FragmentArena, LayoutUnit};
use std::collections::BTreeMap;

pub struct Capture {
    boxes: Vec<(u32, Vec<[f64; 4]>)>,
    scroll: Vec<(u32, Vec<[f64; 2]>)>,
    lines: Vec<(u32, Vec<[f64; 2]>)>,
}

fn rows<const N: usize>(field: &str, separator: char, between: char) -> Vec<(u32, Vec<[f64; N]>)> {
    if field == "-" {
        return Vec::new();
    }
    field
        .split_whitespace()
        .map(|item| {
            let (id, entries) = item.split_once(separator).unwrap();
            let values = entries
                .split(between)
                .map(|entry| {
                    entry
                        .split(',')
                        .map(|v| v.parse().unwrap())
                        .collect::<Vec<_>>()
                        .try_into()
                        .expect("recorded geometry dimensions")
                })
                .collect();
            (id.parse().unwrap(), values)
        })
        .collect()
}

impl Capture {
    pub fn parse(fields: &[&str]) -> Self {
        Self {
            boxes: rows(fields[0], '=', '/'),
            scroll: rows(fields[1], '=', '/'),
            lines: rows(fields[2], ':', ';'),
        }
    }

    pub fn compare(&self, actual: &Observations, rule: ComparisonRule) -> Outcome {
        let unit = &mut None;
        let lookup = |id: &u32| actual.nodes.get(id);
        for (id, expected) in &self.boxes {
            let got = lookup(id)
                .into_iter()
                .flat_map(|pieces| pieces.values())
                .map(|p| p.rect);
            if let Some(difference) = compare(
                *id,
                expected,
                got,
                ["x", "y", "width", "height"],
                rule,
                unit,
            ) {
                return difference;
            }
        }
        for (id, expected) in &self.scroll {
            let got = lookup(id).and_then(|pieces| {
                let first = pieces.values().next()?;
                if pieces.len() == 1 {
                    return Some(first.scroll);
                }
                Some(pieces.values().fold([0_f64; 2], |[width, height], piece| {
                    [width.max(piece.scroll[0]), height + piece.scroll[1]]
                }))
            });
            if let Some(difference) = compare(
                *id,
                expected,
                got.into_iter(),
                ["content-width", "content-height"],
                rule,
                unit,
            ) {
                return difference;
            }
        }
        for (id, expected) in &self.lines {
            let lines = lookup(id)
                .into_iter()
                .flat_map(|pieces| pieces.values())
                .flat_map(|piece| piece.lines.iter().copied());
            if let Some(difference) =
                compare(*id, expected, lines, ["line-x", "line-y"], rule, unit)
            {
                return difference;
            }
        }
        assert!(!self.boxes.is_empty() || !self.scroll.is_empty() || !self.lines.is_empty());
        unit.take().map_or(Outcome::Matched, Outcome::Unit)
    }
}

fn compare<const N: usize>(
    id: u32,
    expected: &[[f64; N]],
    mut actual: impl Iterator<Item = [f64; N]>,
    names: [&str; N],
    rule: ComparisonRule,
    unit: &mut Option<String>,
) -> Option<Outcome> {
    for (index, want) in expected.iter().enumerate() {
        let Some(got) = actual.next() else {
            return Some(Outcome::Differs(format!(
                "#{id} {} record {index} is absent",
                names[0]
            )));
        };
        for (field, (want, got)) in names.into_iter().zip(want.iter().zip(got)) {
            match super::engine::field(rule, id, field, *want, Some(got)) {
                None => (),
                Some(Ok(detail)) => {
                    unit.get_or_insert(detail);
                }
                Some(Err(detail)) => return Some(Outcome::Differs(detail)),
            }
        }
    }
    actual
        .next()
        .map(|_| Outcome::Differs(format!("#{id} unexpected {} record", names[0])))
}

struct Piece {
    rect: [f64; 4],
    scroll: [f64; 2],
    lines: Vec<[f64; 2]>,
}

#[derive(Default)]
pub struct Observations {
    nodes: BTreeMap<u32, BTreeMap<u32, Piece>>,
}

impl Observations {
    pub fn add(&mut self, id: u32, arena: &FragmentArena, fragment: &Fragment, edges: [f64; 6]) {
        let [x, y, width, height, _, _] = edges;
        let scroll = fragment
            .scroll
            .map_or_else(
                || [fragment.overflow.width, fragment.overflow.height],
                |scroll| [scroll.overflow.width, scroll.overflow.height],
            )
            .map(LayoutUnit::to_f64);
        let lines = fragment
            .lines
            .map_or_else(Vec::new, |lines| line_starts(&arena.lines(lines), [x, y]));
        let piece = Piece {
            rect: [x, y, width, height],
            scroll,
            lines,
        };
        assert!(self
            .nodes
            .entry(id)
            .or_default()
            .insert(fragment.index, piece)
            .is_none());
    }
}

fn line_starts(mut bytes: &[u8], [x, y]: [f64; 2]) -> Vec<[f64; 2]> {
    let pos = |bytes: &[u8]| {
        LayoutUnit::from_raw(i32::from_le_bytes(bytes[..4].try_into().unwrap())).to_f64()
    };
    let count =
        |bytes: &[u8]| usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let mut result = Vec::new();
    while !bytes.is_empty() {
        result.push([x + pos(&bytes[32..]), y + pos(&bytes[36..])]);
        bytes = &bytes[69 + 48 * count(&bytes[53..])..];
        bytes = &bytes[8 + 40 * count(bytes)..];
    }
    result
}

#[test]
fn recorded_column_comparison_refuses_an_extra_piece() {
    let capture = Capture::parse(&["2=0,0,10,30", "-", "-"]);
    let mut actual = Observations::default();
    let piece = |x| Piece {
        rect: [x, 0., 10., 30.],
        scroll: [10., 30.],
        lines: vec![],
    };
    actual.nodes.insert(2, BTreeMap::from([(0, piece(0.))]));
    assert_eq!(
        capture.compare(&actual, ComparisonRule::Exact),
        Outcome::Matched
    );
    actual.nodes.get_mut(&2).unwrap().insert(1, piece(10.));
    assert_eq!(
        capture.compare(&actual, ComparisonRule::Exact),
        Outcome::Differs("#2 unexpected x record".into())
    );
}
