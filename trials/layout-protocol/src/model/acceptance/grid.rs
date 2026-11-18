use super::super::grid::{bridge::Bridge, probe::Role, GridSeed, GridTrace};
use super::*;
use exact_kernel::{style::StyleValue, Env, StyleId, StyleProps, StyleValueError};
use taffy::{AvailableSpace, LayoutInput, RequestedAxis, RunMode, Size as CssSize, SizingMode};

pub(super) fn decode_grid(node: &Value, env: &Env) -> Grid {
    let props = &node["props"];
    let mut style = StyleProps::default();
    style.display = exact_kernel::Display::Grid;
    for (key, row) in [
        ("columns", StyleId::GridTemplateColumns),
        ("rows", StyleId::GridTemplateRows),
        ("auto_flow", StyleId::GridAutoFlow),
        ("justify_items", StyleId::JustifyItems),
    ] {
        if let Some(css) = props.get(key) {
            style
                .set_dynamic(row, &StyleValue::Text(string(css).into()))
                .expect("admitted CSS grid declaration");
        }
    }
    let gap = props["gap"].as_f64().unwrap_or(0.0) as f32;
    style.column_gap = gap;
    style.row_gap = gap;
    if let Some(value) = props.get("align_items") {
        style.align_items = match align(value) {
            Align::Start => exact_kernel::AlignItems::Start,
            Align::Center => exact_kernel::AlignItems::Center,
            Align::End => exact_kernel::AlignItems::End,
            Align::Stretch => exact_kernel::AlignItems::Stretch,
            Align::FirstBaseline => exact_kernel::AlignItems::Baseline,
            Align::LastBaseline => panic!("copied grid has no last-baseline alignment"),
        };
    }
    let items = node["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|child| {
            let props = &child["props"];
            let mut placement = StyleProps::default();
            for (key, row) in [
                ("grid_column", StyleId::GridColumn),
                ("grid_row", StyleId::GridRow),
            ] {
                if let Some(css) = props.get(key) {
                    placement
                        .set_dynamic(row, &StyleValue::Text(string(css).into()))
                        .expect("admitted CSS grid placement");
                }
            }
            let alignment = |key| {
                props.get(key).map(|value| match align(value) {
                    Align::Start => taffy::AlignSelf::START,
                    Align::Center => taffy::AlignSelf::CENTER,
                    Align::End => taffy::AlignSelf::END,
                    Align::Stretch => taffy::AlignSelf::STRETCH,
                    Align::FirstBaseline => taffy::AlignSelf::BASELINE,
                    Align::LastBaseline => panic!("copied grid has no last-baseline alignment"),
                })
            };
            GridItem {
                column: placement.rare.grid_column.clone(),
                row: placement.rare.grid_row.clone(),
                align: [alignment("justify_self"), alignment("align_self")],
            }
        })
        .collect();
    Grid {
        style,
        items,
        env: env.clone(),
    }
}

pub(super) fn fragment_at<'a>(root: &'a Fragment, id: &str) -> Option<&'a Fragment> {
    if root.node == id {
        return Some(root);
    }
    root.children
        .iter()
        .find_map(|child| fragment_at(&child.fragment, id))
}

fn input(query: &Value) -> LayoutInput {
    let numbers = |key| CssSize {
        width: query[key][0].as_f64().map(|x| x as f32),
        height: query[key][1].as_f64().map(|x| x as f32),
    };
    let available = |axis: usize| {
        let value = &query["available"][axis];
        match value.as_str() {
            Some("min-content") => AvailableSpace::MinContent,
            Some("max-content") => AvailableSpace::MaxContent,
            _ => AvailableSpace::Definite(value.as_f64().unwrap() as f32),
        }
    };
    LayoutInput {
        run_mode: RunMode::ComputeSize,
        sizing_mode: SizingMode::InherentSize,
        axis: RequestedAxis::Both,
        known_dimensions: numbers("known"),
        known_dimensions_are_definite: CssSize {
            width: true,
            height: true,
        },
        parent_size: numbers("percent"),
        available_space: CssSize {
            width: available(0),
            height: available(1),
        },
        vertical_margins_are_collapsible: taffy::Line::FALSE,
    }
}

pub(super) fn check_observations(
    case: &Value,
    root: &Node,
    mode: Mode,
    fragment: &Fragment,
    trace: &GridTrace,
) -> Check {
    let Builtin::Grid(grid) = &root.builtin else {
        return Ok(());
    };
    let mut failures = Vec::new();
    let mut text = fixture_measurer();
    let mut pass = Pass::new(root, &mut text, mode);
    for query in case["bridge_queries"].as_array().into_iter().flatten() {
        let id = string(&query["node"]);
        let stage = string(&query["role"]);
        if stage == "final-placement" {
            let actual = trace
                .placements
                .iter()
                .filter(|(node, _)| node == id)
                .collect::<Vec<_>>();
            equal(
                "final grid measurements",
                &json!(actual.len()),
                &query["measurements"],
                &mut failures,
            );
            if let [(_, actual)] = actual.as_slice() {
                let expected = input(query);
                if actual.known_dimensions != expected.known_dimensions
                    || actual.parent_size != expected.parent_size
                    || actual.available_space != expected.available_space
                {
                    failures.push(format!("final grid callback {id}: actual {actual:?}, expected {expected:?} dimensions, percent and space"));
                }
            }
            let child = fragment_at(fragment, id).expect("placed grid child");
            equal(
                "final grid size",
                &json!(child.size),
                &query["result"],
                &mut failures,
            );
            equal(
                "final cell percentage bases",
                &json!(child.offer.context.percent),
                &query["percent"],
                &mut failures,
            );
            let actual = child.children.first().map(|child| &child.fragment.node);
            equal(
                "final grid choice",
                &json!(actual),
                &query["selected"],
                &mut failures,
            );
            continue;
        }
        let role = match stage {
            "intrinsic-contribution" => Role::Contribution,
            "final-size-probe" => Role::FinalSize,
            _ => panic!("unknown grid callback role {stage}"),
        };
        let child = lookup(root, id).unwrap();
        let result = pass
            .snapshot(|pass| {
                Bridge::new(pass, root, grid, offer(case).context)?.probe(child, role, input(query))
            })
            .map_err(|error| format!("{error:?}"))?;
        equal(
            stage,
            &json!([
                result.output.size.width as f64,
                result.output.size.height as f64
            ]),
            &json!([query["result"][0].as_f64(), query["result"][1].as_f64()]),
            &mut failures,
        );
        #[cfg(debug_assertions)]
        assert_eq!(totals(pass.work())[3], 0);
    }
    if let Some(lines) = case.get("bridge_lines") {
        let mut actual: Vec<_> = trace
            .lines
            .iter()
            .filter_map(|&(axis, px, ticks)| (axis == Axis::Inline).then_some((px, ticks)))
            .collect();
        actual.sort_by(|a, b| a.0.total_cmp(&b.0));
        let expected_physical = lines["physical"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_f64().unwrap() as f32)
            .collect::<Vec<_>>();
        let physical = actual.iter().map(|&(px, _)| px).collect::<Vec<_>>();
        if physical != expected_physical {
            failures.push(format!(
                "physical grid lines: actual {physical:?}, expected {expected_physical:?}"
            ));
        }
        let snapped = actual.iter().map(|&(_, ticks)| ticks).collect::<Vec<_>>();
        equal(
            "shared grid lines",
            &json!(snapped),
            &lines["snapped"],
            &mut failures,
        );
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

#[path = "../../../grid-engine/hooks.rs"]
mod hooks;

#[test]
fn attachment_rejects_missing_and_ambiguous_vendor_hooks() {
    let source = include_str!("../../../../../vendor/taffy/src/compute/grid/track_sizing.rs");
    let anchor = "            let measured_size_and_baselines = tree.perform_child_layout(";
    hooks::attach(source, anchor, anchor).unwrap();
    for (seed, matches) in [
        (source.replacen(anchor, "", 1), 0),
        (format!("{source}\n{anchor}"), 2),
    ] {
        let failure = hooks::attach(&seed, anchor, anchor).unwrap_err();
        assert!(failure.contains(&format!("found {matches}:")), "{failure}");
        println!("{failure}");
    }
}

#[test]
fn fixture_rejects_independent_rounding_of_stretched_sizes() {
    let case = fixture("grid-shared-line-rounding");
    let root = environment::decode_case(&case);
    for mode in [Mode::Development, Mode::Release] {
        check_case(&case, &root, mode).unwrap();
        let failure = check_seeded_case(&case, &root, mode, GridSeed::RoundExtent).unwrap_err();
        assert!(
            failure.contains("box b: actual [10,0,10,10], expected [10,0,11,10]"),
            "{failure}"
        );
        println!("{failure}");
    }
}

#[test]
fn grid_probes_use_definite_cell_bases_and_keep_failed_work_local() {
    let mut case = fixture("grid-tracks");
    let root_offer = offer(&case);
    case["tree"]["props"]["columns"] = json!("minmax(0px, 20px) 20px");
    case["tree"]["children"][0]["props"]["ideal"] = json!(["50%", 10]);
    let flexible = environment::decode_case(&case);
    case["tree"]["props"]["columns"] = json!("20px 20px");
    let fixed = environment::decode_case(&case);
    let check = |pass: &mut Pass<'_, '_>| match pass.measure(root_offer) {
        Err(error) if error.code == "percentage-needs-definite-base" && error.node == "a" => Ok(()),
        other => Err(format!(
            "expected a's missing definite inline percentage base, got {other:?}"
        )),
    };
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&flexible, &mut text, mode).with_settled_cache();
        check(&mut pass).unwrap();
        let settled = pass.settled.as_ref().unwrap();
        assert!(settled.answers.is_empty() && settled.evaluations.is_empty());
        assert!(pass.grid_probes.is_empty());
        let Builtin::Grid(grid) = &flexible.builtin else {
            unreachable!()
        };
        let query = input(&json!({
            "known": [20, null], "percent": [null, null], "available": [20, "min-content"]
        }));
        let probe = |pass: &mut Pass<'_, '_>| {
            pass.snapshot(|pass| {
                let root = pass.root;
                Bridge::new(pass, root, grid, root_offer.context)?.probe(
                    &root.children[0],
                    Role::Contribution,
                    query,
                )
            })
        };
        assert_eq!(
            probe(&mut pass).err().unwrap().code,
            "percentage-needs-definite-base"
        );
        pass.grid_seed = GridSeed::AvailablePercentage;
        let wrong = probe(&mut pass).ok().unwrap().output.size;
        assert_eq!([wrong.width, wrong.height], [20.0, 10.0]);
        println!(
            "percentage seed incorrectly accepts a's missing basis as a {wrong:?} contribution"
        );
        let mut pass = Pass::new(&fixed, &mut text, mode).with_settled_cache();
        let first = pass.measure(root_offer).unwrap();
        let cached = pass.measure(root_offer).unwrap();
        let cold = Pass::new(&fixed, &mut fixture_measurer(), mode)
            .measure(root_offer)
            .unwrap();
        assert_eq!(first, cold);
        assert_eq!(cached, cold);
    }
}

#[cfg(debug_assertions)]
fn grid_work_bound(trace: &GridTrace, n: usize) -> Check {
    for run in &trace.runs {
        if run.callbacks > 64 * n {
            return Err(format!(
                "grid callbacks {}, limit {}",
                run.callbacks,
                64 * n
            ));
        }
        if run.mapped_requests > 576 * n {
            return Err(format!(
                "grid requests {}, limit {}",
                run.mapped_requests,
                576 * n
            ));
        }
        let setup = 2 * run.track_entries + 2 * run.spans + 4 * n;
        if run.records > setup {
            return Err(format!("grid records {}, limit {setup}", run.records));
        }
        assert!(run.computed_callbacks <= run.callbacks);
        assert!(run.mapped_requests <= 9 * run.computed_callbacks);
        assert!(run.final_placements == 0 || run.final_placements == n);
        assert_eq!(run.line_reads, 4 * run.final_placements);
        assert!(run.line_conversions <= run.track_entries);
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn grid_work_counts_dry_probes_final_placements_and_cache_hits() {
    for n in [8, 64] {
        for dynamic in [false, true] {
            let mut case = fixture("grid-tracks");
            case["offer"]["definite"] = json!(80);
            case["tree"]["props"] = if dynamic {
                json!({"columns": "repeat(4, auto)", "align_items": "first-baseline"})
            } else {
                json!({"columns": "repeat(4, 20px)"})
            };
            case["tree"]["children"] = json!((0..n).map(|i| {
                let props = if i % 8 == 0 {
                    json!({"text": "aa aa", "face": "mono-10", "grid_column": "1 / span 2"})
                } else {
                    json!({"text": "aa aa", "face": "mono-10"})
                };
                json!({"id": format!("leaf-{i}"), "kind": "text", "props": props, "children": []})
            }).collect::<Vec<_>>());
            for dir in ["ltr", "rtl"] {
                case["direction"] = json!(dir);
                let root = environment::decode_case(&case);
                let input = offer(&case);
                for mode in [Mode::Development, Mode::Release] {
                    let mut text = fixture_measurer();
                    let mut pass = Pass::new(&root, &mut text, mode);
                    pass.grid_trace = Some(GridTrace::default());
                    let now = Instant::now();
                    let fragment = pass.measure(input).unwrap();
                    assert_eq!(fragment.children.len(), n);
                    let trace = pass.grid_trace.as_ref().unwrap();
                    assert_eq!(trace.runs.len(), 2);
                    assert_eq!(trace.placements.len(), n);
                    grid_work_bound(trace, n).unwrap();
                    check_work(&root, pass.work(), None, 9).unwrap();
                    assert_eq!(totals(pass.work())[3], n + 1);
                    println!(
                        "grid {mode:?} {dir} dynamic={dynamic} children={n} {:?} {:?} {:?}",
                        now.elapsed(),
                        totals(pass.work()),
                        trace.runs,
                    );
                    pass.grid_trace = Some(GridTrace::default());
                    baselines::check_range(&mut pass, &root, &fragment).unwrap();
                    let trace = pass.grid_trace.as_ref().unwrap();
                    assert!(trace.placements.is_empty());
                    grid_work_bound(trace, n).unwrap();
                }
                if !dynamic {
                    let mut text = fixture_measurer();
                    let mut pass = Pass::new(&root, &mut text, Mode::Development);
                    pass.grid_trace = Some(GridTrace::default());
                    pass.repeat_grid_probe = true;
                    pass.measure(input).unwrap();
                    let failure =
                        grid_work_bound(pass.grid_trace.as_ref().unwrap(), n).unwrap_err();
                    assert!(failure.starts_with("grid callbacks "), "{failure}");
                    println!("{failure}");
                }
            }
        }
    }
}

#[test]
fn grid_keeps_the_copied_admission_and_places_nonstretched_items_at_their_size() {
    let mut style = StyleProps::default();
    let row = StyleId::GridTemplateColumns;
    for css in ["subgrid", "masonry", "repeat(10001, 1px)"] {
        let refusal = style
            .set_dynamic(row, &StyleValue::Text(css.into()))
            .unwrap_err();
        assert!(matches!(refusal, StyleValueError::BadGridTracks { style } if style == row));
    }
    let mut calculated = fixture("grid-tracks");
    calculated["tree"]["props"]["columns"] = json!("calc(25% + 2px) 20px");
    let calculated_root = environment::decode_case(&calculated);
    for mode in [Mode::Development, Mode::Release] {
        let refusal = Pass::new(&calculated_root, &mut fixture_measurer(), mode)
            .measure(offer(&calculated))
            .unwrap_err();
        assert_eq!(refusal.code, "grid-calculation-resolver");
        println!("admitted calculated track: {}", refusal.detail);
    }

    let mut case = fixture("grid-tracks");
    case["tree"]["children"][0]["props"] = json!({
        "min": [5, 5], "ideal": [8, 10], "max": [50, 10], "justify_self": "start"
    });
    let root = environment::decode_case(&case);
    for mode in [Mode::Development, Mode::Release] {
        let tree = Pass::new(&root, &mut fixture_measurer(), mode)
            .measure(offer(&case))
            .unwrap();
        let item = &tree.children[0].fragment;
        assert_eq!(item.size, [8, 10]);
        assert_eq!(item.offer.context.percent, [Some(20), Some(10)]);
    }
}

#[test]
fn grid_discards_a_late_refusal_with_an_item_already_staged() {
    let mut case = fixture("grid-tracks");
    case["tree"]["props"]["rows"] = json!("10px");
    case["offer"]["cross"] = json!({"lower":10, "upper":10});
    case["tree"]["children"][1]["props"]["max"] = json!([0, 10]);
    let root = environment::decode_case(&case);
    for mode in [Mode::Development, Mode::Release] {
        let mut measurer = fixture_measurer();
        let mut pass = Pass::new(&root, &mut measurer, mode).with_settled_cache();
        pass.grid_trace = Some(GridTrace::default());
        let error = pass.measure(offer(&case)).unwrap_err();
        assert_eq!(
            (error.node.as_str(), error.code),
            ("b", "minimum-exceeds-maximum")
        );
        assert_eq!(pass.grid_trace.as_ref().unwrap().placements.len(), 1);
        assert!(
            pass.answers.is_empty() && pass.evaluations.is_empty() && pass.grid_probes.is_empty()
        );
        let kept = pass.settled.as_ref().unwrap();
        assert!(kept.answers.is_empty() && kept.evaluations.is_empty());
        let question = Question {
            axis: Axis::Inline,
            kind: Kind::Ideal,
            cross: None,
            context: offer(&case).context.with_percent([Some(20), Some(10)]),
        };
        let reread = pass.intrinsic(&root.children[0], question).unwrap();
        #[cfg(debug_assertions)]
        assert_eq!(pass.work().at(&root.children[0]).computed, 1);
        let cold = Pass::new(&root, &mut fixture_measurer(), mode)
            .intrinsic(&root.children[0], question)
            .unwrap();
        assert_eq!(reread, cold);
        println!("grid abort at b discards a's staged layout and dry answers");
    }
}
