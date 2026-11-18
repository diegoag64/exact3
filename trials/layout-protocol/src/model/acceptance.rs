use super::*;
use serde_json::{json, Map, Value};
use std::{collections::BTreeSet, fs, path::Path, time::Instant};

type Check = Result<(), String>;

mod baselines;
mod environment;
mod fits;
mod fixed;
mod grid;
mod layer;
mod scroll;
mod text;
mod wrap;

fn fixtures() -> Vec<Value> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("model/fixtures");
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    let mut cases = Vec::new();
    for path in paths {
        let data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(data["format"], 1, "{}", path.display());
        let file_cases = data["cases"].as_array().unwrap();
        assert!(!file_cases.is_empty(), "{}", path.display());
        cases.extend(file_cases.iter().cloned());
    }
    cases
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn integer(value: &Value) -> Length {
    value.as_i64().unwrap()
}

fn axis(value: &str) -> Axis {
    match value {
        "inline" => Axis::Inline,
        "block" => Axis::Block,
        other => panic!("unknown axis {other}"),
    }
}

fn kind(value: &str) -> Kind {
    match value {
        "minimum" => Kind::Minimum,
        "ideal" => Kind::Ideal,
        "maximum" => Kind::Maximum,
        other => panic!("unknown intrinsic kind {other}"),
    }
}

fn direction(value: &Value) -> Direction {
    match string(value) {
        "ltr" => Direction::Ltr,
        "rtl" => Direction::Rtl,
        other => panic!("unknown direction {other}"),
    }
}

fn align(value: &Value) -> Align {
    match value.as_str() {
        None | Some("start") => Align::Start,
        Some("end") => Align::End,
        Some("center") => Align::Center,
        Some("stretch") => Align::Stretch,
        Some("first-baseline") => Align::FirstBaseline,
        Some("last-baseline") => Align::LastBaseline,
        Some(other) => panic!("unknown alignment {other}"),
    }
}

fn ratio(value: &Value) -> Ratio {
    if let Some(integer) = value.as_i64() {
        return Ratio::integer(integer);
    }
    let (numerator, denominator) = string(value).split_once('/').unwrap();
    Ratio {
        numerator: numerator.parse().unwrap(),
        denominator: denominator.parse().unwrap(),
    }
}

fn limits(value: &Value, maximum: bool) -> [Option<Sizing>; 2] {
    std::array::from_fn(|index| {
        let field = value.get(index)?;
        match field {
            Value::Null => maximum.then_some(Sizing::Infinity),
            Value::Number(_) => Some(Sizing::Ticks(integer(field))),
            Value::String(word) if word == "fill" => Some(Sizing::Fill),
            Value::String(word) => {
                let percent = word.strip_suffix('%').unwrap().parse().unwrap();
                Some(Sizing::Percent(Ratio {
                    numerator: percent,
                    denominator: 100,
                }))
            }
            _ => panic!("invalid frame sizing {field}"),
        }
    })
}

fn decode(node: &Value, inherited: Direction) -> Node {
    decode_snapshot(node, inherited, &environment::Snapshot::default())
}

fn decode_snapshot(node: &Value, inherited: Direction, env: &environment::Snapshot) -> Node {
    let props = &node["props"];
    let direction = props.get("direction").map_or(inherited, direction);
    let stack = || Stack {
        gap: props.get("gap").map_or(0, integer),
        align: align(&props["align"]),
        justify: align(&props["justify"]),
    };
    let builtin = match string(&node["kind"]) {
        "padding" | "margin" | "border" => {
            let edges = if let Some(edges) = props.get("edges") {
                env.edges(edges, direction)
            } else {
                Edges {
                    start: [integer(&props["inline"][0]), integer(&props["block"][0])],
                    end: [integer(&props["inline"][1]), integer(&props["block"][1])],
                }
            };
            Builtin::Padding(edges)
        }
        "frame" => Builtin::Frame(Frame {
            minimum: limits(&props["min"], false),
            ideal: limits(&props["ideal"], false),
            maximum: limits(&props["max"], true),
            align: [
                align(props.get("align_inline").unwrap_or(&props["align"])),
                align(props.get("align_block").unwrap_or(&props["align"])),
            ],
        }),
        "layer" => {
            let markers: Vec<_> = match &props["sizing"] {
                Value::Array(markers) => markers.iter().map(string).collect(),
                Value::String(id) => vec![id.as_str()],
                _ => Vec::new(),
            };
            let children = node["children"].as_array().unwrap();
            Builtin::Layer {
                sizing: markers
                    .iter()
                    .map(|id| {
                        children
                            .iter()
                            .position(|child| child["id"] == *id)
                            .unwrap_or(children.len())
                    })
                    .collect(),
            }
        }
        "fits" => Builtin::Fits,
        "grid" => Builtin::Grid(Box::new(grid::decode_grid(node, &env.env))),
        "scroll" => Builtin::Scroll {
            axis: props["axis"].as_str().map_or(Axis::Block, axis),
            cap: [props["cap"][0].as_i64(), props["cap"][1].as_i64()],
        },
        "text" => decode_text(props, direction, env.scale),
        "spacer" => Builtin::Spacer,
        "row" => Builtin::Row(stack()),
        "column" => Builtin::Column(stack()),
        "wrap" => Builtin::Wrap(Wrap {
            line: stack(),
            line_gap: props.get("line_gap").map_or(0, integer),
            last_align: align(&props["last_align"]),
        }),
        "control" => Builtin::Control {
            size: [integer(&props["size"][0]), integer(&props["size"][1])],
            baselines: [
                props["baselines"][0].as_i64(),
                props["baselines"][1].as_i64(),
            ],
        },
        "image" => Builtin::FixedBox([integer(&props["size"][0]), integer(&props["size"][1])]),
        name => panic!("unknown fixture built-in {name}"),
    };
    Node {
        id: string(&node["id"]).into(),
        subtree_stamp: 0,
        source: node["source"].as_str().map(str::to_owned),
        direction,
        grow: props.get("grow").map(ratio),
        align_self: props.get("align_self").map(align),
        layer_align: [
            align(props.get("align_inline").unwrap_or(&props["align"])),
            align(props.get("align_block").unwrap_or(&props["align"])),
        ],
        builtin,
        children: node["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| {
                let mut child = decode_snapshot(n, direction, env);
                if matches!(string(&node["kind"]), "row" | "wrap")
                    && matches!(
                        align(&props["align"]),
                        Align::FirstBaseline | Align::LastBaseline
                    )
                    && n["props"]["align"] == "stretch"
                {
                    child.align_self = Some(Align::Stretch);
                }
                child
            })
            .collect(),
    }
}

fn decode_text(props: &Value, direction: Direction, scale: f32) -> Builtin {
    use exact_kernel::{
        text::Paragraph, Hyphens, OverflowWrap, StyleProps, TextOverflow, WhiteSpace,
    };
    assert_eq!(props["face"], "mono-10");
    let mut paragraph = Paragraph::from_style(&StyleProps::default());
    paragraph.strut.font_size = 10.0 * scale;
    paragraph.direction = match direction {
        Direction::Ltr => exact_kernel::Direction::Ltr,
        Direction::Rtl => exact_kernel::Direction::Rtl,
    };
    paragraph.white_space = match props["white_space"].as_str() {
        None | Some("normal") => WhiteSpace::Normal,
        Some("nowrap") => WhiteSpace::Nowrap,
        Some("pre-wrap") => WhiteSpace::PreWrap,
        Some("pre-line") => WhiteSpace::PreLine,
        Some("pre") => WhiteSpace::Pre,
        other => panic!("unknown white space {other:?}"),
    };
    paragraph.overflow_wrap = match props["overflow_wrap"].as_str() {
        None | Some("normal") => OverflowWrap::Normal,
        Some("break-word") => OverflowWrap::BreakWord,
        Some("anywhere") => OverflowWrap::Anywhere,
        other => panic!("unknown overflow-wrap {other:?}"),
    };
    paragraph.hyphens = match props["hyphens"].as_str() {
        None | Some("manual") => Hyphens::Manual,
        Some("none") => Hyphens::None,
        Some("auto") => Hyphens::Auto,
        other => panic!("unknown hyphens {other:?}"),
    };
    paragraph.line_clamp = props["lines"].as_u64().map_or(0, |count| {
        assert!(count > 0, "lines must be positive");
        count.try_into().unwrap()
    });
    paragraph.text_overflow = match props["truncate"].as_str() {
        None | Some("clip") => TextOverflow::Clip,
        Some("ellipsis") => TextOverflow::Ellipsis,
        other => panic!("unknown truncate {other:?}"),
    };
    Builtin::Text(Text {
        content: string(&props["text"]).into(),
        paragraph,
        clip: props.get("truncate").is_some(),
    })
}

fn fixture_measurer() -> exact_kernel::MonospaceMeasurer {
    exact_kernel::MonospaceMeasurer {
        advance_em: 1.0,
        line_height_em: 1.0,
        baseline_frac: 0.8,
    }
}

fn context(percent: &Value, environment: u64, quantum: &Value) -> Context {
    Context {
        percent: [percent[0].as_i64(), percent[1].as_i64()],
        environment,
        quantum: ratio(quantum),
    }
}

fn offer(case: &Value) -> Offer {
    let input = &case["offer"];
    Offer {
        axis: axis(string(&input["axis"])),
        definite: integer(&input["definite"]),
        cross: Range {
            lower: integer(&input["cross"]["lower"]),
            upper: input["cross"]["upper"].as_i64(),
        },
        context: context(&input["percent"], 1, &case["quantum"]),
    }
}

fn lookup<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|child| lookup(child, id))
}

#[derive(Default)]
struct Observed {
    boxes: Map<String, Value>,
    physical: Map<String, Value>,
    extents: Map<String, Value>,
    visible: Map<String, Value>,
    scrollable: Map<String, Value>,
    baselines: Map<String, Value>,
    baseline_metrics: Map<String, Value>,
    ranges: Map<String, Value>,
    bases: Map<String, Value>,
    marks: BTreeSet<String>,
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::Inline => "inline",
        Axis::Block => "block",
    }
}

fn metric(baseline: Baseline) -> &'static str {
    match baseline.source {
        BaselineSource::Real => "real",
        BaselineSource::Synthesized => "synthesized",
    }
}

fn baseline_pair(first: Baseline, last: Baseline) -> Value {
    let sources = if first.source == last.source {
        json!(metric(first))
    } else {
        json!([metric(first), metric(last)])
    };
    json!([first.distance, last.distance, sources])
}

fn rectangle(rect: Rect) -> Value {
    json!([rect.start[0], rect.start[1], rect.end[0], rect.end[1]])
}

impl Observed {
    fn read(&mut self, fragment: &Fragment, offset: Size, physical: Size) {
        let id = &fragment.node;
        let [w, h] = fragment.size;
        self.boxes
            .insert(id.clone(), json!([offset[0], offset[1], w, h]));
        self.physical
            .insert(id.clone(), json!([physical[0], physical[1], w, h]));
        let visible = fragment.visible_overflow;
        self.extents.insert(
            id.clone(),
            json!(fragment.scrollable.unwrap_or(visible).end),
        );
        self.visible.insert(id.clone(), rectangle(visible));
        if let Some(scrollable) = fragment.scrollable {
            self.scrollable.insert(id.clone(), rectangle(scrollable));
        }
        let Fragment {
            first, last, offer, ..
        } = *fragment;
        self.baselines
            .insert(id.clone(), baseline_pair(first, last));
        self.baseline_metrics.insert(
            id.clone(),
            json!({
                "first": {"distance": first.distance, "source": metric(first)},
                "last": {"distance": last.distance, "source": metric(last)},
            }),
        );
        self.ranges.insert(
            id.clone(),
            json!({
                "axis": axis_name(offer.axis.other()),
                "range": [Some(offer.cross.lower), offer.cross.upper],
            }),
        );
        self.bases.insert(id.clone(), json!(offer.context.percent));
        self.marks.extend(
            fragment
                .diagnostics
                .iter()
                .map(|mark| format!("{}:{}", mark.node, mark.code)),
        );
        for child in &fragment.children {
            let mut physical = child.offset;
            if fragment.direction == Direction::Rtl {
                physical[0] = w - physical[0] - child.fragment.size[0];
            }
            self.read(&child.fragment, child.offset, physical);
        }
    }
}

fn equal(label: &str, actual: &Value, expected: &Value, failures: &mut Vec<String>) {
    if actual != expected {
        failures.push(format!("{label}: actual {actual}, expected {expected}"));
    }
}

fn compare_map(
    label: &str,
    actual: &Map<String, Value>,
    expected: &Value,
    failures: &mut Vec<String>,
) {
    for (id, want) in expected.as_object().into_iter().flatten() {
        equal(
            &format!("{label} {id}"),
            actual.get(id).unwrap_or(&Value::Null),
            want,
            failures,
        );
    }
}

fn compare(case: &Value, seen: &Observed, mode: Mode) -> Vec<String> {
    let mut failures = Vec::new();
    let expected = &case["expected"];
    compare_map("box", &seen.boxes, &expected["boxes"], &mut failures);
    for id in seen.boxes.keys() {
        if expected["boxes"].get(id).is_none() {
            failures.push(format!("unexpected box {id}"));
        }
    }
    compare_map(
        "physical box",
        &seen.physical,
        &expected["physical"],
        &mut failures,
    );
    compare_map(
        "visible overflow",
        &seen.visible,
        &expected["visible_overflow"],
        &mut failures,
    );
    compare_map(
        "scrollable",
        &seen.scrollable,
        &expected["scrollable"],
        &mut failures,
    );
    compare_map(
        "baselines",
        &seen.baselines,
        &case["baselines"],
        &mut failures,
    );
    compare_map(
        "baseline metrics",
        &seen.baseline_metrics,
        &case["baseline_metrics"],
        &mut failures,
    );
    compare_map(
        "child range",
        &seen.ranges,
        &case["child_ranges"],
        &mut failures,
    );
    compare_map(
        "percentage bases",
        &seen.bases,
        &case["percentage_bases"],
        &mut failures,
    );
    if mode == Mode::Development {
        for mark in case["marks"].as_array().into_iter().flatten() {
            let mark_matches = if mark == "minimum-overflow" {
                seen.marks.iter().any(|mark| {
                    mark.ends_with(":inline-minimum") || mark.ends_with(":block-minimum")
                })
            } else {
                seen.marks.contains(string(mark))
            };
            if !mark_matches {
                failures.push(format!("expected mark {mark}, got {:?}", seen.marks));
            }
        }
    }
    for assertion in case["assert"]["extent"].as_array().into_iter().flatten() {
        let id = string(&assertion["parent"]);
        equal(
            &format!("extent {id}"),
            seen.extents.get(id).unwrap_or(&Value::Null),
            &assertion["size"],
            &mut failures,
        );
    }
    failures
}

#[cfg(debug_assertions)]
fn check_work(node: &Node, work: &Work, parent: Option<&Node>, max_requests: usize) -> Check {
    let count = work.at(node);
    if count.measurements > parent.map_or(1, |parent| work.at(parent).measurements)
        || count.measurements > 1
    {
        return Err(format!(
            "{}: final measurements {}, limit 1 per selected node",
            node.id, count.measurements
        ));
    }
    let allowed = parent.map_or(usize::from(count.measurements == 0), |parent| {
        let p = work.at(parent);
        if matches!(parent.builtin, Builtin::Grid(_)) {
            return 576 * p.grid.invocations;
        }
        let (question, measure) = match parent.builtin {
            Builtin::Padding(_) => (1, 0),
            Builtin::Frame(_) => (9, 9),
            Builtin::Layer { .. } => (2, 4),
            Builtin::Fits => (2, 2),
            Builtin::Scroll { .. } => (2, 3),
            Builtin::Row(_) | Builtin::Wrap(_) => (5, 6),
            Builtin::Column(_) => (3, 6),
            _ => (0, 0),
        };
        question.min(max_requests) * (p.computed - p.computed_evaluations)
            + measure.min(max_requests) * p.measurements
            + 9 * p.computed_evaluations
    });
    let evaluation_limit = parent.map_or(1, |parent| {
        let p = work.at(parent);
        if matches!(parent.builtin, Builtin::Grid(_)) {
            192 * p.grid.invocations
        } else {
            3 * (p.computed + p.measurements)
        }
    });
    if count.evaluations > evaluation_limit
        || count.requests > allowed
        || count.computed + count.hits != count.requests
        || count.computed + count.settled_hits != count.distinct_keys
        || count.dry_allocations > count.computed
    {
        return Err(format!("{}: {count:?}, request limit {allowed}", node.id));
    }
    for child in &node.children {
        check_work(child, work, Some(node), max_requests)?;
    }
    Ok(())
}

fn check_case(case: &Value, root: &Node, mode: Mode) -> Check {
    check_seeded_case(case, root, mode, super::grid::GridSeed::None)
}

fn check_seeded_case(case: &Value, root: &Node, mode: Mode, seed: super::grid::GridSeed) -> Check {
    let mut text = fixture_measurer();
    let mut pass = Pass::new(root, &mut text, mode);
    pass.grid_seed = seed;
    if case.get("bridge_queries").is_some() || case.get("bridge_lines").is_some() {
        pass.grid_trace = Some(super::grid::GridTrace::default());
    }
    let start = Instant::now();
    let result = pass.measure(offer(case));
    let id = string(&case["id"]);
    let elapsed = start.elapsed();
    #[cfg(debug_assertions)]
    {
        println!(
            "{id} {mode:?} {elapsed:?} totals {:?} nodes {:?}",
            totals(pass.work()),
            pass.work().0
        );
        check_work(root, pass.work(), None, 9)?;
    }
    #[cfg(not(debug_assertions))]
    println!("{id} {mode:?} {elapsed:?}");

    let expected_error = if mode == Mode::Development {
        case["error"]
            .as_str()
            .or(case["development_error"].as_str())
    } else {
        case["error"].as_str()
    };
    let fragment = match result {
        Err(error) if expected_error == Some(error.code) => return Ok(()),
        Err(error) => {
            return Err(format!(
                "{} at {}: {}",
                error.code, error.node, error.detail
            ));
        }
        Ok(_) if expected_error.is_some() => {
            return Err(format!("expected refusal {expected_error:?}"));
        }
        Ok(fragment) => fragment,
    };
    let mut seen = Observed::default();
    seen.read(&fragment, [0, 0], [0, 0]);
    #[cfg(debug_assertions)]
    check_measured_boxes(&seen, pass.work())?;
    let mut failures = compare(case, &seen, mode);
    if let Some(trace) = pass.grid_trace.take() {
        if let Err(error) = grid::check_observations(case, root, mode, &fragment, &trace) {
            failures.push(error);
        }
    }
    for (id, axes) in case["expected"]["answers"]
        .as_object()
        .into_iter()
        .flatten()
    {
        let node = lookup(root, id).unwrap();
        for (name, triple) in axes.as_object().unwrap() {
            for name_kind in ["minimum", "ideal", "maximum"] {
                let mut context = offer(case).context;
                let bases = &seen.bases[id];
                context.percent = [bases[0].as_i64(), bases[1].as_i64()];
                let question = Question {
                    axis: axis(name),
                    kind: kind(name_kind),
                    cross: triple["cross"].as_i64(),
                    context,
                };
                let now = Instant::now();
                let mut pass = Pass::new(root, &mut text, mode);
                let answer = pass.intrinsic(node, question);
                #[cfg(debug_assertions)]
                {
                    println!(
                        "{} {id} {question:?} {:?} {:?}",
                        case["id"],
                        now.elapsed(),
                        pass.work().0
                    );
                    if totals(pass.work())[3] != 0 {
                        failures.push(format!(
                            "{id} {question:?}: dry question measured a fragment"
                        ));
                    }
                }
                #[cfg(not(debug_assertions))]
                let _ = now;
                match answer {
                    Ok(answer) => equal(
                        &format!("{name} {name_kind} {id}"),
                        &json!(answer.size),
                        &triple[name_kind],
                        &mut failures,
                    ),
                    Err(error) => failures.push(format!(
                        "{id} {question:?}: {} {}",
                        error.code, error.detail
                    )),
                }
            }
        }
    }
    for query in case["queries"].as_array().into_iter().flatten() {
        let node = lookup(root, string(&query["node"])).unwrap();
        let mut pass = Pass::new(root, &mut text, mode);
        if let Err(error) = baselines::check_query(&mut pass, node, query) {
            failures.push(error);
        }
    }
    if fragment.offer.axis == Axis::Inline {
        let mut pass = Pass::new(root, &mut text, mode);
        if let Err(error) = baselines::check_range(&mut pass, root, &fragment) {
            failures.push(error);
        }
    }
    if let Some(expected) = case.get("selected") {
        if let Some(alternatives) = expected.as_object() {
            for (id, expected) in alternatives {
                let actual =
                    grid::fragment_at(&fragment, id).and_then(|node| node.children.first());
                equal(
                    &format!("selected alternative {id}"),
                    &json!(actual.map(|child| &child.fragment.node)),
                    expected,
                    &mut failures,
                );
            }
        } else {
            let actual = fragment
                .children
                .first()
                .map(|placed| &placed.fragment.node);
            equal(
                "selected alternative",
                &json!(actual),
                expected,
                &mut failures,
            );
        }
    }
    for id in case["unmeasured"].as_array().into_iter().flatten() {
        if seen.boxes.contains_key(string(id)) {
            failures.push(format!("unselected alternative {id} has a fragment"));
        }
    }
    if let Err(error) = scroll::check_presentation(case, root, &fragment) {
        failures.push(error);
    }
    if let Err(error) = environment::check_sequence(case, root, mode, false) {
        failures.push(error);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

#[cfg(debug_assertions)]
fn check_measured_boxes(seen: &Observed, work: &Work) -> Check {
    let measured: BTreeSet<_> = work
        .0
        .iter()
        .filter(|(_, count)| count.measurements == 1)
        .map(|(id, _)| id)
        .collect();
    let placed = seen.boxes.keys().collect();
    if measured != placed {
        return Err(format!("measured {measured:?}, placed {placed:?}"));
    }
    Ok(())
}

fn fixture(id: &str) -> Value {
    fixtures()
        .into_iter()
        .find(|case| case["id"] == id)
        .unwrap()
}

#[test]
fn fixture_check_refuses_a_lost_start_edge() {
    let case = fixture("padding-inside");
    check_box_seed(
        &case,
        "box a: actual [0,2,22,10], expected [3,2,22,10]",
        |fragment| {
            fragment.children[0].offset[0] = 0;
        },
    );
}

fn check_box_seed(case: &Value, expected: &str, mutate: impl FnOnce(&mut Fragment)) {
    let root = decode(&case["tree"], Direction::Ltr);
    let mut text = fixture_measurer();
    let mut fragment = Pass::new(&root, &mut text, Mode::Development)
        .measure(offer(&case))
        .unwrap();
    let observe = |fragment: &Fragment| {
        let mut seen = Observed::default();
        seen.read(fragment, [0; 2], [0; 2]);
        compare(&case, &seen, Mode::Development)
    };
    assert!(observe(&fragment).is_empty());
    mutate(&mut fragment);
    let refused = observe(&fragment);
    println!("{refused:?}");
    assert!(
        refused.iter().any(|failure| failure == expected),
        "{refused:?}"
    );
}

#[test]
fn fixture_check_refuses_a_percentage_used_as_the_whole_base() {
    check_box_seed(
        &fixture("frame-percent"),
        "box r: actual [0,0,80,10], expected [0,0,40,10]",
        |fragment| {
            fragment.size[0] = 80;
        },
    );
}

#[test]
fn spacer_uses_only_a_definite_assignment_or_cross_lower_bound() {
    let case = fixture("spacer-zero");
    let root = decode(&case["tree"], Direction::Ltr);
    let mut text = fixture_measurer();
    let mut offer = offer(&case);
    let question = Question {
        axis: Axis::Block,
        kind: Kind::Maximum,
        cross: None,
        context: offer.context,
    };
    let mut pass = Pass::new(&root, &mut text, Mode::Release);
    assert_eq!(pass.intrinsic(&root, question).unwrap().size, None);

    for ticks in [1, 8] {
        offer.definite = ticks;
        offer.cross = Range {
            lower: ticks,
            upper: Some(2 * ticks),
        };
        let mut pass = Pass::new(&root, &mut text, Mode::Release);
        let start = Instant::now();
        let fragment = pass.measure(offer).unwrap();
        assert_eq!(fragment.size, [ticks, ticks]);
        #[cfg(debug_assertions)]
        {
            let work = pass.work();
            println!("spacer {ticks} ticks {:?} {:?}", start.elapsed(), work.0);
            check_work(&root, work, None, 0).unwrap();
            assert_eq!(work.at(&root).measurements, 1);
        }
        #[cfg(not(debug_assertions))]
        let _ = start;
    }
}

#[test]
fn fixture_check_refuses_a_spacer_that_takes_unoffered_space() {
    check_box_seed(
        &fixture("spacer-zero"),
        "box r: actual [0,0,0,1], expected [0,0,0,0]",
        |fragment| {
            fragment.size[1] = 1;
        },
    );
}

#[test]
fn fixture_check_refuses_row_remainders_in_reverse_order() {
    check_box_seed(
        &fixture("row-remainder"),
        "box a: actual [0,0,3,10], expected [0,0,4,10]",
        |fragment| {
            fragment.children[0].fragment.size[0] = 3;
            fragment.children[2].fragment.size[0] = 4;
            fragment.children[1].offset[0] = 3;
            fragment.children[2].offset[0] = 7;
        },
    );
}

#[test]
fn fixture_check_refuses_equal_shrink_for_unequal_column_bases() {
    check_box_seed(
        &fixture("column-unequal-bases"),
        "box a: actual [0,0,10,4], expected [0,0,10,3]",
        |fragment| {
            fragment.children[0].fragment.size[1] = 4;
            fragment.children[1].fragment.size[1] = 5;
            fragment.children[1].offset[1] = 4;
        },
    );
}

#[test]
fn column_places_center_and_end_in_logical_coordinates() {
    let mut case = fixture("column-rtl");
    case["offer"]["definite"] = json!(31);
    for (align, offsets) in [("center", [10, 5]), ("end", [21, 11])] {
        case["tree"]["props"]["align"] = json!(align);
        let root = decode(&case["tree"], Direction::Rtl);
        let mut text = fixture_measurer();
        for mode in [Mode::Development, Mode::Release] {
            let fragment = Pass::new(&root, &mut text, mode)
                .measure(offer(&case))
                .unwrap();
            assert_eq!(fragment.children[0].offset, [offsets[0], 0]);
            assert_eq!(fragment.children[1].offset, [offsets[1], 10]);
        }
    }
}

#[test]
fn a_clamped_fixed_frame_gives_its_used_size_as_the_percentage_base() {
    let mut case = fixture("frame-percent-nested");
    case["offer"]["axis"] = json!("block");
    case["offer"]["definite"] = json!(10);
    case["offer"]["cross"]["upper"] = json!(60);
    let root = decode(&case["tree"], Direction::Ltr);
    let mut text = fixture_measurer();
    for mode in [Mode::Development, Mode::Release] {
        let fragment = Pass::new(&root, &mut text, mode)
            .measure(offer(&case))
            .unwrap();
        let a = &fragment.children[0].fragment;
        let b = &a.children[0].fragment;
        assert_eq!(fragment.size, [60, 10]);
        assert_eq!(a.size, [30, 10]);
        assert_eq!(b.size, [15, 10]);
    }
}

#[test]
fn a_refused_or_aborted_pass_can_be_retried_cold() {
    let case = fixture("unbounded-grow");
    let root = decode(&case["tree"], Direction::Ltr);
    let mut text = fixture_measurer();
    let mut pass = Pass::new(&root, &mut text, Mode::Development);
    let mut input = offer(&case);
    assert_eq!(pass.measure(input).unwrap_err().code, "unbounded-grow");
    assert!(pass.answers.is_empty());
    #[cfg(debug_assertions)]
    assert_eq!(totals(pass.work())[3], 1);
    input.cross.upper = Some(10);
    let retried = pass.measure(input).unwrap();
    let cold = Pass::new(&root, &mut text, Mode::Development)
        .measure(input)
        .unwrap();
    assert_eq!(retried, cold);

    let case = fixture("padding-inside");
    let mut tree = case["tree"].clone();
    tree["props"]["edges"] = json!([0, Length::MAX, 0, 0]);
    let root = decode(&tree, Direction::Ltr);
    let mut input = offer(&case);
    let mut pass = Pass::new(&root, &mut text, Mode::Release);
    assert_eq!(pass.measure(input).unwrap_err().code, "length-overflow");
    assert!(pass.answers.is_empty());
    #[cfg(debug_assertions)]
    assert_eq!(totals(pass.work())[3], 2);
    input.cross = Range::exact(0);
    let retried = pass.measure(input).unwrap();
    let cold = Pass::new(&root, &mut text, Mode::Release)
        .measure(input)
        .unwrap();
    assert_eq!(retried, cold);
}

#[cfg(debug_assertions)]
#[test]
fn block_cross_zero_is_distinct_and_inline_cross_is_ignored() {
    let case = fixture("spacer-zero");
    let root = decode(&case["tree"], Direction::Ltr);
    let mut text = fixture_measurer();
    let mut pass = Pass::new(&root, &mut text, Mode::Development);
    for axis in Axis::ALL {
        for cross in [None, Some(0)] {
            let q = Question {
                axis,
                cross,
                kind: Kind::Ideal,
                context: offer(&case).context,
            };
            assert_eq!(pass.ask(&root, q).unwrap().size, Some(0));
        }
    }
    let count = pass.work().at(&root);
    assert_eq!(
        [
            count.requests,
            count.hits,
            count.distinct_keys,
            count.computed
        ],
        [4, 1, 3, 3]
    );
}

#[cfg(debug_assertions)]
#[test]
fn column_work_at_two_child_counts() {
    for count in [8, 64] {
        for grow in [0, 1] {
            for stretch in [false, true] {
                let case = stack_case(Axis::Block, count, grow, stretch);
                let root = decode(&case["tree"], Direction::Ltr);
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, Mode::Development);
                let start = Instant::now();
                let fragment = pass.measure(offer(&case)).unwrap();
                let elapsed = start.elapsed();
                assert_eq!(fragment.children.len(), count);
                let work = pass.work();
                check_work(&root, work, None, 6).unwrap();
                let requests = if stretch { 5 } else { 6 };
                assert_eq!(totals(work), [requests * count, 5 * count, 0, count + 1]);
                println!(
                    "column children {count} grow {grow} stretch {stretch} {elapsed:?} {:?}",
                    totals(work)
                );
            }
        }
        let case = stack_case(Axis::Block, count, 0, false);
        let root = decode(&case["tree"], Direction::Ltr);
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, Mode::Development);
        let start = Instant::now();
        let question = Question {
            axis: Axis::Block,
            kind: Kind::Ideal,
            cross: Some(10),
            context: offer(&case).context,
        };
        assert_eq!(
            pass.intrinsic(&root, question).unwrap().size,
            Some(10 * count as Length)
        );
        let elapsed = start.elapsed();
        assert_eq!(totals(pass.work()), [1 + 2 * count, 1 + 2 * count, 1, 0]);
        println!(
            "column dry children {count} {elapsed:?} {:?}",
            totals(pass.work())
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn row_work_at_two_child_counts() {
    for count in [8, 64] {
        for grow in [0, 1] {
            for stretch in [false, true] {
                let case = stack_case(Axis::Inline, count, grow, stretch);
                let root = decode(&case["tree"], Direction::Ltr);
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, Mode::Development);
                let start = Instant::now();
                let fragment = pass.measure(offer(&case)).unwrap();
                let used = pass.work();
                check_work(&root, used, None, 5).unwrap();
                assert_eq!(fragment.children.len(), count);
                assert_eq!(totals(used), [5 * count, 5 * count, 0, count + 1]);
                println!(
                    "row children {count} grow {grow} stretch {stretch} {:?} {:?}",
                    start.elapsed(),
                    totals(used)
                );
            }
        }
        let case = stack_case(Axis::Inline, count, 1, false);
        let root = decode(&case["tree"], Direction::Ltr);
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, Mode::Development);
        let start = Instant::now();
        let offer = offer(&case);
        let question = Question {
            axis: Axis::Block,
            kind: Kind::Ideal,
            cross: Some(offer.definite),
            context: offer.context,
        };
        assert_eq!(pass.intrinsic(&root, question).unwrap().size, Some(10));
        assert_eq!(totals(pass.work()), [1 + 4 * count, 1 + 4 * count, 1, 0]);
        println!(
            "row dry children {count} {:?} {:?}",
            start.elapsed(),
            totals(pass.work())
        );
    }
}

#[cfg(debug_assertions)]
fn totals(work: &Work) -> [usize; 4] {
    work.0
        .values()
        .fold([0; 4], |[requests, computed, dry, measured], node| {
            [
                requests + node.requests,
                computed + node.computed,
                dry + node.dry_allocations,
                measured + node.measurements,
            ]
        })
}

fn stack_case(main: Axis, count: usize, grow: i32, stretch: bool) -> Value {
    let mut children = Vec::with_capacity(count);
    let mut maximum = [10; 2];
    maximum[main.index()] = 30;
    for index in 0..count {
        children.push(json!({
            "id": format!("leaf-{index}"), "kind": "frame", "children": [],
            "props": {"min": [10,10], "ideal": [10,10], "max": maximum, "grow": grow}
        }));
    }
    let (name, cross) = match main {
        Axis::Inline => ("row", stretch.then_some(10)),
        Axis::Block => ("column", Some(10)),
    };
    json!({
        "quantum": 1,
        "offer": {"axis": axis_name(main), "definite": 20 * count,
            "cross": {"lower": 0, "upper": cross}, "percent": [null, null]},
        "tree": {"id": "root", "kind": name, "children": children,
            "props": {"align": if stretch { "stretch" } else { "start" }}},
    })
}

#[cfg(debug_assertions)]
#[test]
fn fixed_frame_work_at_two_depths() {
    let case = fixture("frame-assigned");
    for depth in [1, 8] {
        let mut tree = case["tree"].clone();
        for index in 1..depth {
            tree = json!({"id": format!("frame-{index}"), "kind": "frame",
                "props": {"min": [12, 10], "ideal": [12, 10], "max": [12, 10]}, "children": [tree]});
        }
        let root = decode(&tree, Direction::Ltr);
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, Mode::Development);
        let start = Instant::now();
        pass.measure(offer(&case)).unwrap();
        let work = pass.work();
        println!(
            "fixed frame depth {depth} {:?} {:?}",
            start.elapsed(),
            work.0
        );
        check_work(&root, work, None, 3).unwrap();
        assert_eq!(
            work.0
                .values()
                .map(|count| count.measurements)
                .sum::<usize>(),
            depth + 1
        );
        assert_eq!(
            work.0.values().map(|count| count.computed).sum::<usize>(),
            3 * depth
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn padding_work_and_doubled_measurement_seed() {
    let case = fixture("padding-inside");
    for depth in [1, 8] {
        let mut tree = case["tree"].clone();
        for index in 1..depth {
            tree = json!({"id": format!("pad-{index}"), "kind": "padding",
                "props": {"edges": [0, 0, 0, 0]}, "children": [tree]});
        }
        let root = decode(&tree, Direction::Ltr);
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&root, &mut text, Mode::Development);
        let start = Instant::now();
        pass.measure(offer(&case)).unwrap();
        let work = pass.work();
        println!("padding depth {depth} {:?} {:?}", start.elapsed(), work.0);
        check_work(&root, work, None, 0).unwrap();
        assert_eq!(
            work.0
                .values()
                .map(|count| count.measurements)
                .sum::<usize>(),
            depth + 1
        );
    }

    let root = decode(&case["tree"], Direction::Ltr);
    let mut text = fixture_measurer();
    let mut pass = Pass::new(&root, &mut text, Mode::Development);
    pass.double_child_measurement = true;
    pass.measure(offer(&case)).unwrap();
    let refused = check_work(&root, pass.work(), None, 0).unwrap_err();
    println!("{refused}");
    assert_eq!(
        refused,
        "a: final measurements 2, limit 1 per selected node"
    );
}

#[test]
fn fixture_check_refuses_ignored_line_clamp() {
    check_box_seed(
        &fixture("text-lines"),
        "box r: actual [0,0,20,30], expected [0,0,20,20]",
        |fragment| fragment.size[1] = 30,
    );
}

#[test]
fn text_visible_ink_is_independent_of_the_box_and_minimum() {
    for (id, width, block, ink) in [
        ("text-nowrap", 5, 5, [10, 10]),
        ("text-wrap", 10, 5, [20, 20]),
        ("text-break-word", 10, 40, [10, 40]),
    ] {
        let mut case = fixture(id);
        case["offer"]["definite"] = json!(width);
        case["offer"]["cross"]["upper"] = json!(block);
        let root = decode(&case["tree"], Direction::Ltr);
        let mut text = fixture_measurer();
        for mode in [Mode::Development, Mode::Release] {
            let f = Pass::new(&root, &mut text, mode)
                .measure(offer(&case))
                .unwrap();
            assert_eq!(f.size, [width, block], "{id}");
            assert_eq!(f.visible_overflow.end, ink, "{id}");
            assert_eq!(
                f.diagnostics
                    .iter()
                    .any(|mark| mark.code == "inline-minimum"),
                mode == Mode::Development,
                "{id}"
            );
        }
    }
}

#[test]
fn every_closed_fixture() {
    let mut found = BTreeSet::new();
    let mut failures = Vec::new();
    let mut counts = std::collections::BTreeMap::<String, (usize, usize)>::new();
    for case in fixtures() {
        let id = string(&case["id"]);
        if !matches!(case["status"].as_str(), Some("closed" | "refusal")) {
            failures.push(format!("{id}: expected a closed geometry or refusal case"));
        }
        assert!(found.insert(id.to_owned()), "duplicate fixture {id}");
        let count = counts
            .entry(string(&case["builtin"]).to_owned())
            .or_default();
        count.1 += 1;
        let root = environment::decode_case(&case);
        let errors: Vec<_> = [Mode::Development, Mode::Release]
            .into_iter()
            .filter_map(|mode| {
                check_case(&case, &root, mode)
                    .err()
                    .map(|error| format!("{mode:?}: {error}"))
            })
            .collect();
        if errors.is_empty() {
            count.0 += 1;
        } else {
            failures.push(format!("{id}: {}", errors.join(" / ")));
        }
    }
    let (green, total) = counts
        .values()
        .fold((0, 0), |(green, total), (g, t)| (green + g, total + t));
    println!("fixtures: {green}/{total} green; {counts:?}");
    if total != 105 {
        failures.push(format!("expected 105 closed fixtures, found {total}"));
    }
    assert!(
        failures.is_empty(),
        "{} fixture failures\n{}",
        failures.len(),
        failures.join("\n")
    );
}
