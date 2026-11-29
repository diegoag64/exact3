use super::{ComparisonRule, Outcome};
use exact_layout::{Fragment, FragmentArena, LayoutTree, LayoutUnit};
use std::collections::BTreeMap;

pub struct Capture {
    pub(super) raw_scroll: bool,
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
            raw_scroll: false,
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
                let getter = |s: [f64; 2]| {
                    if self.raw_scroll {
                        s
                    } else {
                        s.map(f64::round)
                    }
                };
                if pieces.len() == 1 {
                    return Some(getter(first.scroll));
                }
                Some(getter(
                    pieces.values().fold([0_f64; 2], |[width, height], piece| {
                        [width.max(piece.scroll[0]), height + piece.scroll[1]]
                    }),
                ))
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
    pub fn add(
        &mut self,
        id: u32,
        arena: &FragmentArena,
        tree: &dyn LayoutTree,
        fragment: &Fragment,
        edges: [f64; 6],
        raw: bool,
    ) {
        let [x, y, width, height, _, _] = edges;
        let scroll = fragment
            .scroll
            .map_or_else(
                || {
                    if raw {
                        [fragment.overflow.width, fragment.overflow.height]
                    } else {
                        visible_scroll(arena, tree, fragment)
                    }
                },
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

/// The CSSOM getter starts at the padding edge. Border-box overflow includes
/// the border itself, so content reaching into an end border is measured
/// separately when the border hides that endpoint.
fn visible_scroll(arena: &FragmentArena, tree: &dyn LayoutTree, f: &Fragment) -> [LayoutUnit; 2] {
    let reverse = tree.style(f.node).writing.reversed_physical_axes();
    let origin = [f.overflow.x, f.overflow.y];
    let span = [f.overflow.width, f.overflow.height];
    let size = [f.size.width, f.size.height];
    let borders = [
        (f.border.left, f.border.right),
        (f.border.top, f.border.bottom),
    ];
    std::array::from_fn(|axis| {
        let (lo, hi) = borders[axis];
        let floor = (size[axis] - lo - hi).max(LayoutUnit::ZERO);
        let endpoint = if reverse[axis] {
            size[axis] - hi - origin[axis]
        } else {
            origin[axis] + span[axis] - lo
        };
        if (reverse[axis] && origin[axis] < LayoutUnit::ZERO)
            || (!reverse[axis] && origin[axis] + span[axis] > size[axis])
        {
            return endpoint.max(floor);
        }
        if (if reverse[axis] { lo } else { hi }) == LayoutUnit::ZERO {
            return floor;
        }
        let ink = f.lines.map_or(floor, |id| {
            let bytes = arena.lines(id);
            let lines = if axis == 0 {
                exact_layout_block::lines::line_inline_extents(&bytes)
            } else {
                exact_layout_block::lines::line_boxes(&bytes)
            };
            lines.into_iter().fold(floor, |extent, (start, span)| {
                extent.max(if reverse[axis] {
                    size[axis] - hi - start
                } else {
                    start + span - lo
                })
            })
        });
        f.children.iter().fold(ink, |extent, p| {
            let child = arena.get(p.fragment);
            let r = child.overflow_for_parent(tree.style(child.node));
            let start = [p.offset.x + r.x, p.offset.y + r.y][axis];
            let end = start + [r.width, r.height][axis];
            extent.max(if reverse[axis] {
                size[axis] - hi - start
            } else {
                end - lo
            })
        })
    })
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

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_column_scroll_extents() {
    use super::{attribution::Browser, corpus, departures, engine};
    let mut browser = Browser::with_args(&["--fixture-viewport"]).unwrap();
    // The last row or spanner can extend below the definite scrollport.
    for tail in [None, Some(0), Some(1), Some(10), Some(30)] {
        let last = tail.map_or_else(String::new, |height| {
            format!(" & 4>1>height:{height}px;break-inside:avoid>")
        });
        let row = format!("spanner\twidth:100px;height:32px;column-count:2;column-gap:0px;overflow:auto;padding-bottom:8px\t2>1>height:20px> & 3>1>height:40px;column-span:all>{last}\t-\t1=0,0\t-");
        let mut case = corpus::fixture("browser_columns.tsv", &row, corpus::Variant::Original);
        let observed = browser.measure(&[departures::page(&case)]).unwrap();
        if tail == Some(1) {
            assert_eq!(observed[0][&4].rects, 1);
        }
        let scroll = observed[0][&1].scroll;
        case.columns.as_mut().unwrap().scroll[0].1[0] = scroll;
        assert_eq!(
            engine::evaluate(&case, 0.),
            Outcome::Matched,
            "tail {tail:?}, browser {scroll:?}"
        );
    }
    let mut rows = 0;
    let mut failures = Vec::new();
    for entry in corpus::inventory() {
        let corpus::Input::Fixture(line, variant) = entry.input else {
            continue;
        };
        if !matches!(
            entry.id.as_str(),
            "browser_columns_aligned.tsv/padding and borders"
                | "browser_columns.tsv/balanced with a border"
                | "browser_columns.tsv/balanced with padding and border"
                | "browser_columns.tsv/D10.1 percent height under an auto height"
        ) {
            continue;
        }
        let mut case = corpus::fixture(&entry.file, &line, variant);
        let page = browser.measure(&[departures::page(&case)]).unwrap();
        for (id, expected) in &case.columns.as_ref().unwrap().scroll {
            assert_eq!(page[0][id].scroll, expected[0], "{}", entry.id);
        }
        // This family measures only getters. The ledger also compares every
        // recorded line start and border rectangle.
        let capture = case.columns.as_mut().unwrap();
        capture.lines.clear();
        capture.boxes.clear();
        let outcome = engine::evaluate(&case, 0.);
        if outcome != Outcome::Matched {
            failures.push((entry.id, outcome));
        } else {
            case.columns.as_mut().unwrap().raw_scroll = true;
            assert!(matches!(engine::evaluate(&case, 0.), Outcome::Differs(_)));
        }
        rows += 1;
    }
    assert_eq!(rows, 4);
    assert!(failures.is_empty(), "{failures:?}");
}
