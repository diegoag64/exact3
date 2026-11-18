use super::*;
use exact_kernel::{style::Env, MonospaceMeasurer, TextMeasureRequest, TextMetrics};
use std::cell::Cell;

pub(super) struct Snapshot {
    pub(super) env: Env,
    pub scale: f32,
    quantum: Ratio,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            env: Env::default(),
            scale: 1.0,
            quantum: Ratio::ONE,
        }
    }
}

impl Snapshot {
    pub fn edges(&self, values: &Value, direction: Direction) -> Edges {
        let values = std::array::from_fn(|index| match values[index].as_str() {
            Some("safe-inline-start") => Err((Axis::Inline, false)),
            Some("safe-inline-end") => Err((Axis::Inline, true)),
            Some("safe-block-start") => Err((Axis::Block, false)),
            Some("safe-block-end") => Err((Axis::Block, true)),
            Some(other) => panic!("unknown inset edge {other}"),
            None => Ok(integer(&values[index])),
        });
        inset_edges(values, &self.env, None, direction, self.quantum).expect("valid inset")
    }
}

pub(super) fn decode_case(case: &Value) -> Node {
    let direction = direction(&case["direction"]);
    let authored = &case["environment"];
    let mut snapshot = Snapshot {
        quantum: ratio(&case["quantum"]),
        ..Snapshot::default()
    };
    if let Some(scale) = authored["font_scale"].as_f64() {
        snapshot.scale = scale as f32;
    }
    if let Some(safe) = authored["safe_area"].as_array() {
        let [start, top, end, bottom] =
            std::array::from_fn(|index| safe[index].as_f64().unwrap() as f32);
        let (left, right) = match direction {
            Direction::Ltr => (start, end),
            Direction::Rtl => (end, start),
        };
        snapshot.env = Env::new(top, right, bottom, left);
    }
    let mut root = decode_snapshot(&case["tree"], direction, &snapshot);
    if let Some(step) = case["cache_sequence"].get(0) {
        root.subtree_stamp = step["key"]["subtree"].as_u64().unwrap();
    }
    root
}

struct Measuring<'a> {
    inner: MonospaceMeasurer,
    pending: &'a Cell<bool>,
    revision: &'a Cell<u64>,
    calls: &'a Cell<usize>,
}

impl TextMeasurer for Measuring<'_> {
    fn measure_revision(&self) -> u64 {
        self.revision.get()
    }

    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        self.calls.set(self.calls.get() + 1);
        TextMetrics {
            pending: self.pending.get(),
            ..self.inner.measure(request)
        }
    }
}

pub(super) fn check_sequence(case: &Value, root: &Node, mode: Mode, seed: bool) -> Check {
    let Some(steps) = case["cache_sequence"].as_array() else {
        return Ok(());
    };
    let pending = Cell::new(true);
    let calls = Cell::new(0);
    let revision = Cell::new(0);
    let mut text = Measuring {
        inner: fixture_measurer(),
        pending: &pending,
        revision: &revision,
        calls: &calls,
    };
    let mut pass = Pass::new(root, &mut text, mode).with_settled_cache();
    pass.retain_provisional_answers = seed;
    for group in steps.chunk_by(|a, b| a["pass"] == b["pass"]) {
        let now_pending = group[0]["provisional"].as_bool().unwrap();
        if pending.replace(now_pending) != now_pending {
            revision.set(revision.get() + 1);
        }
        let mut failures = Vec::new();
        pass.snapshot(|pass| {
            for step in group {
                let key = &step["key"];
                let node = lookup(root, string(&key["node"])).unwrap();
                assert_eq!(node.subtree_stamp, key["subtree"].as_u64().unwrap());
                let q = Question {
                    axis: axis(string(&key["axis"])),
                    kind: kind(string(&key["kind"])),
                    cross: key["cross"].as_i64(),
                    context: context(
                        &key["percent"],
                        key["environment"].as_u64().unwrap(),
                        &key["quantum"],
                    ),
                };
                #[cfg(debug_assertions)]
                let before = pass.work().at(node);
                let answer = pass.ask(node, q)?;
                #[cfg(debug_assertions)]
                {
                    let after = pass.work().at(node);
                    let settled = after.settled_hits > before.settled_hits;
                    let local = after.hits > before.hits && !settled;
                    equal(
                        "pass-local hit",
                        &json!(local),
                        &step["local_hit"],
                        &mut failures,
                    );
                    equal(
                        "settled hit",
                        &json!(settled),
                        &step["settled_hit"],
                        &mut failures,
                    );
                }
                equal(
                    "provisional",
                    &json!(answer.provisional),
                    &step["provisional"],
                    &mut failures,
                );
                equal(
                    "computations",
                    &json!(calls.get()),
                    &step["computations"],
                    &mut failures,
                );
            }
            Ok(())
        })
        .map_err(|error| format!("{error:?}"))?;
        if !failures.is_empty() {
            return Err(format!(
                "environment snapshot {}: {}",
                group[0]["pass"],
                failures.join("; ")
            ));
        }
    }
    Ok(())
}

#[test]
fn authored_insets_use_logical_edges_only_once() {
    for id in ["environment-insets", "environment-insets-rtl"] {
        let case = fixture(id);
        let root = decode_case(&case);
        for mode in [Mode::Development, Mode::Release] {
            check_case(&case, &root, mode).unwrap();
        }
        let mut seeded = decode_case(&case);
        let Builtin::Padding(edges) = &mut seeded.builtin else {
            unreachable!()
        };
        edges.start[0] = 0;
        for mode in [Mode::Development, Mode::Release] {
            let refusal = check_case(&case, &seeded, mode).unwrap_err();
            assert!(refusal.contains("box a: actual"), "{refusal}");
            println!("{refusal}");
        }
    }
}

#[test]
fn environment_cache_work_and_provisional_seed() {
    let case = fixture("environment-cache");
    let root = decode_case(&case);
    for mode in [Mode::Development, Mode::Release] {
        check_sequence(&case, &root, mode, false).unwrap();
        // The real measurement revision may stay unchanged until the next host turn.
        for count in [8, 64] {
            let tree = json!({
                "id": "root", "kind": "row", "props": {},
                "children": (0..count).map(|i| {
                    let mut node = case["tree"].clone();
                    node["id"] = json!(format!("text-{i}"));
                    node
                }).collect::<Vec<_>>(),
            });
            let root = decode(&tree, Direction::Ltr);
            assert_cache_law(&root, offer(&case).context, mode, false).unwrap();
            let refusal = assert_cache_law(&root, offer(&case).context, mode, true).unwrap_err();
            assert_eq!(
                refusal,
                format!("provisional cold pass: computed 0, limit {count}..={count}")
            );
            println!("{refusal}");
        }
    }
}

fn assert_cache_law(root: &Node, context: Context, mode: Mode, seed: bool) -> Check {
    let pending = Cell::new(true);
    let calls = Cell::new(0);
    let revision = Cell::new(1);
    let mut text = Measuring {
        inner: fixture_measurer(),
        pending: &pending,
        revision: &revision,
        calls: &calls,
    };
    let mut pass = Pass::new(root, &mut text, mode).with_settled_cache();
    pass.retain_provisional_answers = seed;
    let n = root.children.len();
    for (label, settled, geometry, expected) in [
        ("provisional initial pass", false, 1, n),
        ("provisional cold pass", false, 1, n),
        ("settlement", true, 1, n),
        ("unchanged and paint", true, 1, 0),
        ("geometry revision", true, 2, n),
    ] {
        if pending.replace(!settled) == settled {
            revision.set(2);
        }
        let q = Question {
            axis: Axis::Inline,
            kind: Kind::Ideal,
            cross: None,
            context: Context {
                environment: geometry,
                ..context
            },
        };
        let questions: Vec<_> = root
            .children
            .iter()
            .flat_map(|node| [(node, q); 2])
            .collect();
        let before = calls.get();
        let now = Instant::now();
        let answers = pass
            .intrinsic_batch(&questions)
            .map_err(|error| format!("{error:?}"))?;
        let computed = calls.get() - before;
        if computed != expected {
            return Err(format!(
                "{label}: computed {computed}, limit {expected}..={expected}"
            ));
        }
        assert_eq!(answers.len(), 2 * n);
        assert!(answers
            .iter()
            .all(|answer| answer.size == Some(10) && answer.provisional != settled));
        #[cfg(debug_assertions)]
        {
            assert_eq!(totals(pass.work()), [2 * n, expected, 0, 0]);
            let settled_hits = root
                .children
                .iter()
                .map(|child| pass.work().at(child).settled_hits)
                .sum::<usize>();
            assert_eq!(settled_hits, if expected == 0 { n } else { 0 }, "{label}");
        }
        println!(
            "environment {mode:?} {label} children {n} {:?} {:?}",
            now.elapsed(),
            [2 * n, computed, 0]
        );
    }

    // The first answer of the batch would enter the settled cache if the second question
    // did not refuse the transaction. Retry with that same key and compare a cold run.
    let q = Question {
        axis: Axis::Inline,
        kind: Kind::Ideal,
        cross: None,
        context: Context {
            environment: 3,
            ..context
        },
    };
    let first = &root.children[0];
    let invalid = Question {
        cross: Some(-1),
        ..q
    };
    assert_eq!(
        pass.intrinsic_batch(&[(first, q), (first, invalid)])
            .unwrap_err()
            .code,
        "negative-length"
    );
    let before = calls.get();
    let retried = pass.intrinsic(first, q).unwrap();
    assert_eq!(calls.get() - before, 1);
    let cold = Pass::new(root, &mut fixture_measurer(), mode)
        .intrinsic(first, q)
        .unwrap();
    assert_eq!(retried, cold);

    // Reference leg through the real service, without the settlement driver.
    let questions: Vec<_> = root
        .children
        .iter()
        .flat_map(|node| [(node, q); 2])
        .collect();
    let mut real = fixture_measurer();
    let mut pass = Pass::new(root, &mut real, mode);
    assert_eq!(pass.intrinsic_batch(&questions).unwrap(), vec![cold; 2 * n]);
    #[cfg(debug_assertions)]
    assert_eq!(totals(pass.work()), [2 * n, n, 0, 0]);
    Ok(())
}

#[test]
fn settled_dry_snapshot_replays_the_same_metrics_in_the_pass_local_memo() {
    let case = fixture("environment-cache");
    let node = decode_case(&case);
    let input = offer(&case);
    let question = Evaluate {
        inline: input.definite,
        block: BlockQuestion::Range(input.cross),
        context: input.context,
        selection: Selection::Offered,
    };
    for mode in [Mode::Development, Mode::Release] {
        let mut text = fixture_measurer();
        let mut pass = Pass::new(&node, &mut text, mode).with_settled_cache();
        let cold = pass.evaluate(&node, question).unwrap();
        let [first, second] = pass
            .snapshot(|pass| {
                Ok([
                    pass.eval(&node, question)?.value,
                    pass.eval(&node, question)?.value,
                ])
            })
            .unwrap();
        assert_eq!((first, second), (cold.clone(), cold));
        #[cfg(debug_assertions)]
        {
            let work = pass.work().at(&node);
            assert_eq!(
                [work.requests, work.settled_hits, work.hits, work.computed],
                [2, 1, 2, 0]
            );
        }
    }
}
