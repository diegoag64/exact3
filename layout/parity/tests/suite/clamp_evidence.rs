//! A limit is evidence only when removing it restores lines in that paragraph.
use super::{attribution, corpus, engine, generated, Case};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Effect {
    /// Paragraph, kept lines, and lines with just this limit removed.
    witness: Option<(u32, usize, usize)>,
    own_box: bool,
    pub cause: Option<&'static str>,
}

pub fn effect(case: &Case, difference: Option<&str>) -> Effect {
    if !case.recording_clamp {
        return Effect::default();
    }
    let actual = engine::solved(case).expect("the compared turn was accepted");
    Controls::default().observed(case, &actual, difference)
}

/// One unclamped publication per paragraph in this document.
#[derive(Default)]
pub struct Controls(BTreeMap<u32, Result<engine::Solved, super::Outcome>>);

impl Controls {
    pub fn observed(
        &mut self,
        case: &Case,
        actual: &engine::Solved,
        difference: Option<&str>,
    ) -> Effect {
        let field = difference.map(|d| {
            let (node, rest) = d.split_once(' ').unwrap();
            let id = node.strip_prefix('#').unwrap().parse::<u32>().unwrap();
            (id, rest.split_once(" expected ").unwrap().0)
        });
        let mut effect = Effect::default();
        for (&paragraph, &lines) in &actual.lines {
            let full = self.0.entry(paragraph).or_insert_with(|| {
                let mut control = attribution::clone_case(case);
                control.disabled_paragraph_limit = Some(paragraph);
                engine::solved(&control)
            });
            let Ok(full) = full else {
                continue;
            };
            let unbounded = full.lines.get(&paragraph).copied().unwrap_or_default();
            if lines >= unbounded {
                continue;
            }
            effect.witness = Some((paragraph, lines, unbounded));
            if let Some((id, field)) = field {
                if id != paragraph
                    && actual.nodes.get(&id) == full.nodes.get(&id)
                    && actual.scroll_origins.get(&id) == full.scroll_origins.get(&id)
                {
                    continue;
                }
                effect.own_box = id == paragraph;
                effect.cause = Some(match field {
                    "height" | "content-height" if id == paragraph => "paragraph height",
                    "width" | "content-width" | "scrollport width" => "width",
                    _ => "other geometry",
                });
            } else {
                effect.cause = Some("agrees");
            }
            if effect.cause.is_some() {
                break;
            }
        }
        effect
    }
}

#[test]
#[ignore = "replays the recording-only cases against their unclamped controls"]
fn every_recording_comparison_has_a_line_removed_at_its_difference() {
    let output = std::process::Command::new("git")
        .args(["show", "22d0e6dd2:layout/parity/ledger.tsv"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let base = String::from_utf8(output.stdout).unwrap();
    let by_id: BTreeMap<_, _> = base
        .lines()
        .skip(1)
        .map(|r| r.split_once('\t').unwrap())
        .collect();
    let entries = corpus::inventory();
    let mut counts = BTreeMap::new();
    let mut failures = 0;
    for line in std::fs::read_to_string(super::ledger_path())
        .unwrap()
        .lines()
        .skip(1)
    {
        let mut fields = line.split('\t');
        let id = fields.next().unwrap();
        let class = fields.next().unwrap();
        let old = by_id[id].split("\tturns=").next().unwrap();
        if matches!(old.split('\t').next(), Some("differs" | "departs"))
            && !matches!(class, "differs" | "departs" | "matched" | "recording")
        {
            failures += 1;
            println!("{id} lost its browser verdict: {old} to {class}");
        }
        if class != "recording" {
            continue;
        }
        let detail = fields.next().unwrap();
        let (family, seed, rounds, baseline) = attribution::world(id, &entries).unwrap();
        let mut observed = Effect::default();
        if let Some(diff) = detail.strip_prefix("differs turn ") {
            let (turn, difference) = diff.split_once(' ').unwrap();
            generated::walk_to(
                family,
                seed,
                rounds,
                baseline,
                turn.parse().unwrap(),
                |case| {
                    observed = effect(case, Some(difference));
                },
            );
        } else {
            assert!(detail.starts_with("matched"));
            generated::walk(family, seed, rounds, baseline, |_, case, _| {
                if observed.cause.is_none() && engine::solved(case).is_ok() {
                    observed = effect(case, None);
                }
            });
        }
        println!("{id}\t{old}\t{detail}\t{observed:?}");
        *counts
            .entry((observed.witness.is_some(), observed.own_box, observed.cause))
            .or_insert(0) += 1;
        failures += usize::from(observed.cause.is_none());
    }
    println!("recording controls {counts:?}");
    assert_eq!(failures, 0, "recording comparisons without a causal clamp");
}

#[test]
fn intrinsic_paragraph_width_comes_from_the_kept_lines() {
    use super::Node;
    use exact_kernel::{
        AxisOffer, MonospaceMeasurer, StyleProps, TextMeasureRequest, TextMeasurer, TextRun,
        TextStyle, WhiteSpace,
    };
    let recorded = |limit| {
        let mut style = StyleProps::default();
        style.font_size = 10.;
        style.white_space = WhiteSpace::Pre;
        style.line_clamp = limit;
        let runs = [TextRun::new("xx\nxxxxxxxx", TextStyle::from_style(&style))];
        let request = TextMeasureRequest {
            runs: &runs,
            paragraph: exact_kernel::text::Paragraph::from_style(&style),
            width: AxisOffer::MaxContent,
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        };
        f64::from(MonospaceMeasurer::default().measure(&request).width)
    };
    let expected = (recorded(1), recorded(0));
    assert_eq!(expected, (12., 48.));
    let mut failures = Vec::new();
    for (name, parent, child) in [
        ("shrink-to-fit", "display:inline-block", ""),
        ("float", "float:left", ""),
        ("positioned", "position:absolute", ""),
        ("flex row", "display:flex;position:absolute", "flex-grow:1"),
    ] {
        let mut case = generated::document_case();
        case.nodes = vec![
            Node::view(
                1,
                None,
                "display:block;position:relative;width:200px".into(),
            ),
            Node::view(2, Some(1), parent.into()),
            Node {
                id: 3,
                parent: Some(2),
                kind: "Text".into(),
                css: format!("display:block;font-size:10px;white-space:pre;{child};line-clamp:1"),
                text: "xx\nxxxxxxxx".into(),
            },
        ];
        // The recording measures two advances on the kept line, eight without the limit.
        let width = |case: &Case| engine::solved(case).unwrap().nodes[&2].0[2];
        let kept = width(&case);
        case.disabled_paragraph_limit = Some(3);
        let full = width(&case);
        if (kept, full) != expected {
            failures.push((name, kept, full));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn only_removed_lines_and_affected_boxes_supply_recording_evidence() {
    use super::Node;
    let mut case = generated::document_case();
    case.recording_clamp = true;
    case.nodes = vec![
        Node::view(1, None, "width:160px;position:relative".into()),
        Node {
            kind: "Text".into(),
            text: "first\nsecond".into(),
            ..Node::view(2, Some(1), String::new())
        },
        Node::view(3, Some(1), "height:10px".into()),
        Node::view(
            4,
            Some(1),
            "position:absolute;left:0px;top:0px;width:20px;height:20px".into(),
        ),
    ];
    for (display, limit, active) in [("block", 1, true), ("block", 2, false), ("none", 1, false)] {
        case.nodes[1].css = format!("display:{display};white-space:pre;line-clamp:{limit}");
        let own = effect(&case, Some("#2 height expected 0 got 1"));
        let sibling = effect(&case, Some("#3 y expected 0 got 1"));
        let unrelated = effect(&case, Some("#4 width expected 0 got 1"));
        assert_eq!(own.cause, active.then_some("paragraph height"));
        assert_eq!(own.own_box, active);
        assert_eq!(sibling.cause, active.then_some("other geometry"));
        assert_eq!(unrelated.cause, None);
        assert_eq!(unrelated.witness, active.then_some((2, 1, 2)));
    }
}

fn within_layout_bound(turns: usize, layouts: usize, most_per_turn: usize) -> bool {
    layouts <= turns && most_per_turn <= 1
}

#[test]
fn replay_lays_out_each_generated_turn_at_most_once() {
    let stored = super::clamp_verdicts::load();
    for size in [1, 8] {
        let start = std::time::Instant::now();
        let (mut turns, mut layouts, mut peak) = (0, 0, 0);
        for seed in 1..=size {
            let id = format!("layout_equality/size_cache.rs/panes/{seed:08x}/geometry");
            let world = generated::Replay::default().run(
                ("panes", seed, 40, false),
                false,
                stored.get(&id),
            );
            turns += world.turns;
            layouts += world.layouts;
            peak = peak.max(world.most_layouts_per_turn);
        }
        println!(
            "{size} cases, {turns} turns, {layouts} layouts, peak {peak}, {:?}",
            start.elapsed()
        );
        assert!(
            layouts > 0 && within_layout_bound(turns, layouts, peak),
            "{layouts} layouts, {turns} turns, peak {peak}"
        );
    }

    let mut case = generated::document_case();
    case.nodes
        .push(super::Node::view(1, None, "width:10px".into()));
    for _ in 0..2 {
        engine::solved(&case).unwrap();
    }
    assert!(!within_layout_bound(
        1,
        case.layout_starts.get(),
        case.layout_starts.get()
    ));
}
