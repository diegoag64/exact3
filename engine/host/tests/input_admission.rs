use exact_engine_api::{Acknowledgement, Event, Node, Observation, Verdict};
use exact_engine_host::Host;
use exact_kernel::{Kernel, NodeKey, NodeType, Op, PropId, PropValue};
use exact_scene::{Facts, Observed, Phase, Producer, Snapshot, Target};

const BUTTON: Node = 2;
const FIELD: Node = 3;

fn create(id: Node, node_type: NodeType) -> Op {
    Op::CreateView { id, node_type }
}

fn prop(id: Node, prop: PropId, value: impl Into<PropValue>) -> Op {
    Op::SetProp {
        id,
        prop,
        value: value.into(),
    }
}

fn children(id: Node, children: impl IntoIterator<Item = Node>) -> Op {
    Op::SetChildren {
        id,
        children: children.into_iter().collect(),
    }
}

fn scene(rows: Node) -> Kernel {
    let mut kernel = Kernel::with_monospace();
    let mut ops = vec![
        create(1, NodeType::View),
        create(BUTTON, NodeType::Control),
        prop(BUTTON, PropId::Type, "button"),
        create(FIELD, NodeType::TextInput),
        Op::AttachRoot { id: 1 },
    ];
    ops.extend((4..4 + rows).map(|id| create(id, NodeType::View)));
    ops.push(children(1, 2..4 + rows));
    kernel.apply(0, 1, &ops).unwrap();
    kernel
}

fn publish(host: &mut Host, kernel: &Kernel, facts: &Facts) -> Acknowledgement {
    let h = host.next(kernel, facts).unwrap().unwrap().header;
    Acknowledgement::new(h.session, h.revision, h.generation)
}

fn edit(stamp: Acknowledgement, generation: u32) -> Observation {
    let mut observation = Observation::new(
        stamp.session,
        stamp.revision,
        stamp.generation,
        FIELD,
        generation,
        1,
        Observed::Value as u32,
        Phase::Completed as u32,
    );
    observation.value_count = 1;
    observation
}

struct Subject {
    host: Host,
    kernel: Kernel,
    stamp: Acknowledgement,
    button: NodeKey,
    field: NodeKey,
}

impl Subject {
    fn new(kernel: Kernel, facts: &Facts) -> Self {
        Self::with_host(
            kernel,
            facts,
            Host::publishing(1, exact_engine_host::RECEIPTS).unwrap(),
        )
    }

    fn with_host(kernel: Kernel, facts: &Facts, mut host: Host) -> Self {
        host.retain_with(&kernel, facts);
        let stamp = publish(&mut host, &kernel, facts);
        let button = kernel.arena().key_of(BUTTON).unwrap();
        let field = kernel.arena().key_of(FIELD).unwrap();
        Self {
            host,
            kernel,
            stamp,
            button,
            field,
        }
    }

    fn apply(&mut self, batch: u64, ops: &[Op]) {
        self.apply_with(batch, ops, &Facts::default());
    }

    fn apply_with(&mut self, batch: u64, ops: &[Op], facts: &Facts) {
        self.kernel.apply(0, batch, ops).unwrap();
        self.host.retain_with(&self.kernel, facts);
    }

    fn walk(&self, facts: &Facts) -> Result<Snapshot, String> {
        let mut oracle = Producer::new(self.host.session(), 1)?;
        oracle.walked(self.host.walk(&self.kernel, facts)?)?;
        Ok(oracle.snapshot().clone())
    }

    fn press(&self, facts: &Facts) -> Result<Event, Verdict> {
        self.host.shown(
            self.stamp.revision,
            self.button.generation,
            Event::Press { node: BUTTON },
            &self.kernel,
            facts,
        )
    }

    fn observe(&mut self, facts: &Facts) -> Result<Option<Event>, Verdict> {
        self.host.observed(
            edit(self.stamp, self.field.generation),
            b"x",
            &self.kernel,
            facts,
        )
    }

    #[cfg(debug_assertions)]
    fn verdicts(&mut self, facts: &Facts) -> (bool, bool) {
        (self.press(facts).is_ok(), self.observe(facts).is_ok())
    }

    fn compare(&mut self, facts: &Facts) -> (bool, bool) {
        let expected = self.walk_verdicts(facts);
        self.check(facts, expected);
        expected
    }

    fn check(&mut self, facts: &Facts, expected: (bool, bool)) {
        let shown = self.press(facts).map(|_| ());
        let observed = self.observe(facts).map(|_| ());
        let verdict = |admitted| {
            if admitted {
                Ok(())
            } else {
                Err(Verdict::Dropped)
            }
        };
        assert_eq!(
            (shown, observed),
            (verdict(expected.0), verdict(expected.1))
        );
    }

    fn walk_verdicts(&self, facts: &Facts) -> (bool, bool) {
        let oracle = self.walk(facts).unwrap();
        let press = Target::new(0, BUTTON, self.button.generation);
        (
            oracle.resolve(&press).is_ok(),
            oracle
                .item(FIELD)
                .is_some_and(|i| i.node.generation == self.field.generation)
                && (!self.kernel.has_prop(PropId::Inert) || !oracle.inert(FIELD)),
        )
    }
}

fn outlets(rows: Node) -> Kernel {
    let mut kernel = scene(rows);
    let last = 3 + rows;
    let [left, right, first, early, later] = std::array::from_fn(|i| last + 1 + i as Node);
    let mut ops = (left..=later)
        .map(|id| create(id, NodeType::View))
        .collect::<Vec<_>>();
    ops.extend([
        prop(left, PropId::NavigationBack, "back"),
        prop(right, PropId::NavigationBack, "back"),
        prop(first, PropId::NavigationKey, "1"),
        prop(later, PropId::NavigationKey, "2"),
        children(1, [left, right]),
        children(left, [first, early]),
        children(right, [later]),
        children(first, 2..=last),
    ]);
    kernel.apply(0, 2, &ops).unwrap();
    kernel
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn host_input_work_follows_target_depth() {
    assert!(bounded_work(false));
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn a_seeded_temporary_scene_fails_the_admission_bound() {
    assert!(!bounded_work(true));
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn a_seeded_admission_scan_exceeds_the_read_bound_without_building_a_scene() {
    let work = std::cell::Cell::new([0; 3]);
    let facts = Facts {
        work: Some(&work),
        ..Facts::default()
    };
    let mut counts = vec![];
    for rows in [8, 64, 512] {
        let subject = Subject::new(scene(rows), &facts);
        work.set([0; 3]);
        let start = std::time::Instant::now();
        let builds = subject.host.input_work()[1];
        let seeded = Facts {
            input_seed: Facts::READ_ARENA,
            ..facts
        };
        assert!(subject.press(&seeded).is_ok());
        let count = work.get()[0];
        assert_eq!(subject.host.input_work()[1], builds);
        counts.push(count);
        eprintln!(
            "arena scan seed, {rows} rows: {count} reads and zero builds in {:?}",
            start.elapsed()
        );
    }
    let bound = admission_bound(2, 0, 0);
    assert!(
        counts[2] > bound && counts[1] > bound,
        "{counts:?} against {bound}"
    );
}

#[cfg(all(exact_native, debug_assertions))]
fn admission_bound(depth: usize, entries: usize, bindings: usize) -> usize {
    let ordered = 1 + (entries.max(bindings) + 1).ilog2() as usize;
    10 * depth + (8 * entries + 2 * depth) * ordered
}

#[cfg(all(exact_native, debug_assertions))]
fn bounded_work(seed: bool) -> bool {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let roots = [1].into_iter().collect();
    let mut bounded = true;
    for (selection, depth, entries) in [
        ("unselected", 2, 0),
        ("plain", 2, 0),
        ("one visit", 4, 1),
        ("routed", 4, 2),
        ("tabbed", 4, 2),
    ] {
        let mut first = None;
        for rows in [8, 64, 512] {
            let work = std::cell::Cell::new([0; 3]);
            let facts = Facts {
                visits: &visits[..entries],
                presented: (selection == "tabbed").then_some(exact_scene::PresentedStack {
                    route: 1,
                    visits: &[1, 2],
                    roots: &roots,
                }),
                work: Some(&work),
                ..Facts::default()
            };
            let kernel = if entries == 0 {
                scene(rows)
            } else {
                outlets(rows)
            };
            let mut subject = if selection == "unselected" {
                Subject::with_host(
                    kernel,
                    &facts,
                    Host::unrouted(1, exact_engine_host::RECEIPTS).unwrap(),
                )
            } else {
                Subject::new(kernel, &facts)
            };
            assert_eq!(subject.host.acknowledge(subject.stamp), Verdict::Accepted);
            let mut pair = Vec::new();
            for press in [false, true] {
                work.set([0; 3]);
                let builds = subject.host.input_work()[1];
                let start = std::time::Instant::now();
                if seed {
                    subject
                        .host
                        .counted_input_oracle(&subject.kernel, &facts)
                        .unwrap();
                }
                let input = if press {
                    assert_eq!(subject.press(&facts), Ok(Event::Press { node: BUTTON }));
                    "shown press"
                } else {
                    assert_eq!(
                        subject.observe(&facts),
                        Ok(Some(Event::Text {
                            node: FIELD,
                            text: "x".into()
                        }))
                    );
                    "observed text"
                };
                let (builds, visits) = (subject.host.input_work()[1] - builds, work.get()[0]);
                eprintln!(
                    "{selection}, {rows} rows, {input}: {builds} builds, {visits} reads in {:?}",
                    start.elapsed()
                );
                bounded &= builds == 0 && visits <= admission_bound(depth, entries, 2);
                pair.push((builds, visits));
            }
            bounded &= first.get_or_insert_with(|| pair.clone()) == &pair;
        }
    }
    bounded
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn counted_admission_includes_ordered_entry_lookups() {
    for selected in [false, true] {
        for entries in [2, 16, 128] {
            let mut kernel = scene(8);
            let visits: Vec<_> = (1..=entries)
                .map(|id| (id as u64, format!("/{id}")))
                .collect();
            let stack: Vec<_> = visits.iter().map(|(id, _)| *id).collect();
            let roots = [1].into_iter().collect();
            let work = std::cell::Cell::new([0; 3]);
            let facts = Facts {
                visits: &visits,
                presented: selected.then_some(exact_scene::PresentedStack {
                    route: 1,
                    visits: &stack,
                    roots: &roots,
                }),
                work: Some(&work),
                ..Facts::default()
            };
            let mut ops = vec![];
            for (i, (visit, _)) in visits.iter().enumerate() {
                let outlet = 20 + i as u32 * 2;
                let entry = outlet + 1;
                ops.extend([
                    create(outlet, NodeType::View),
                    create(entry, NodeType::View),
                    prop(outlet, PropId::NavigationBack, "back"),
                    prop(entry, PropId::NavigationKey, visit.to_string()),
                    children(outlet, [entry]),
                ]);
            }
            ops.push(children(
                1,
                (2..12).chain((0..entries).map(|i| 20 + i as u32 * 2)),
            ));
            kernel.apply(0, 2, &ops).unwrap();
            let subject = Subject::new(kernel, &facts);
            work.set([0; 3]);
            let started = std::time::Instant::now();
            assert!(subject.press(&facts).is_ok());
            let actual = work.get()[0];
            let count = if selected { 2 * entries } else { entries };
            let bound = admission_bound(2, count, entries);
            assert!(
                (entries * (1 + entries.ilog2() as usize)..=bound).contains(&actual),
                "{actual} reads for {entries} entries, bound {bound}"
            );
            eprintln!("selected={selected}, visits={entries}: charged={actual}, bound={bound}, elapsed={:?}", started.elapsed());
        }
    }
}

#[cfg(exact_native)]
#[test]
fn a_native_unbound_visit_does_not_cover_a_bound_outlet() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut subject = Subject::new(outlets(8), &facts);
    subject.apply(
        3,
        &[Op::ClearProp {
            id: 16,
            prop: PropId::NavigationKey,
        }],
    );
    let walked = subject.walk(&facts).unwrap();
    let pending = &walked.entries()[1].0;
    assert_eq!((pending.node, pending.outlet), (0, 0));
    assert!(!walked.inert(BUTTON));
    subject.check(&facts, (true, true));
}

#[test]
fn a_scene_refusal_on_an_unrelated_row_drops_both_inputs() {
    let facts = Facts::default();
    let mut subject = Subject::new(scene(8), &facts);
    assert_eq!(subject.host.acknowledge(subject.stamp), Verdict::Accepted);
    subject.check(&facts, (true, true));
    let path = |kernel: &Kernel, node| {
        std::iter::successors(kernel.node(node), |n| n.parent.and_then(|p| kernel.node(p)))
            .map(|n| (n.key, n.parent, n.node_type, n.props.clone()))
            .collect::<Vec<_>>()
    };
    let target_paths = |kernel: &Kernel| (path(kernel, BUTTON), path(kernel, FIELD));
    let before = target_paths(&subject.kernel);
    subject.apply(
        2,
        &[prop(11, PropId::AccessibilityRole, "unknown-scene-role")],
    );
    assert_eq!(before, target_paths(&subject.kernel));
    let error = subject.walk(&facts).unwrap_err();
    assert!(
        error.contains("role `unknown-scene-role` is not in"),
        "{error}"
    );
    assert_eq!(
        subject.host.next(&subject.kernel, &facts).unwrap_err(),
        error
    );
    subject.check(&facts, (false, false));
    subject.apply(3, &[prop(11, PropId::AccessibilityRole, "group")]);
    subject.check(&facts, (true, true));
}

#[test]
fn reordering_changes_the_earliest_live_binding() {
    let visits = [(1, "/".to_owned()), (2, "/second".to_owned())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut subject = Subject::new(outlets(8), &facts);
    let before = subject.walk(&facts).unwrap();
    assert_eq!(before.entries()[1].0.node, 16);
    subject.check(&facts, (true, true));

    // The first binding can change outside the target path and the old binding.
    subject
        .kernel
        .apply(0, 3, &[prop(15, PropId::NavigationKey, "2")])
        .unwrap();
    let after = subject.walk(&facts).unwrap();
    assert_eq!(after.entries()[1].0.node, 15);
    assert!(after.inert(BUTTON));
    for node in [BUTTON, FIELD] {
        assert_eq!(
            after.item(node).unwrap().node,
            before.item(node).unwrap().node
        );
    }
    #[cfg(debug_assertions)]
    {
        let stale = Facts {
            input_seed: Facts::STALE_BINDINGS,
            ..facts
        };
        assert_eq!(subject.verdicts(&stale), (true, true));
    }
    subject.host.retain(&subject.kernel);
    assert_eq!(subject.compare(&facts), (false, true));

    // A refused batch cannot replace the winner. Clearing the earlier key can.
    let epoch = subject.kernel.epoch();
    assert!(subject
        .kernel
        .apply(
            0,
            4,
            &[
                Op::ClearProp {
                    id: 15,
                    prop: PropId::NavigationKey
                },
                children(15, [999]),
            ]
        )
        .is_err());
    assert_eq!(subject.kernel.epoch(), epoch);
    subject.host.retain(&subject.kernel);
    subject.check(&facts, subject.walk_verdicts(&facts));
    subject.apply(
        5,
        &[Op::ClearProp {
            id: 15,
            prop: PropId::NavigationKey,
        }],
    );
    assert_eq!(subject.walk(&facts).unwrap().entries()[1].0.node, 16);
    subject.check(&facts, subject.walk_verdicts(&facts));
    subject.apply(6, &[prop(15, PropId::NavigationKey, "2")]);
    subject.apply(7, &[children(1, [13, 12])]);
    assert_eq!(subject.walk(&facts).unwrap().entries()[1].0.node, 16);
    subject.check(&facts, subject.walk_verdicts(&facts));
    subject.apply(8, &[children(1, [12, 13])]);
    assert_eq!(subject.walk(&facts).unwrap().entries()[1].0.node, 15);
    subject.check(&facts, subject.walk_verdicts(&facts));

    subject.apply(9, &[children(14, 4..=11), children(15, [BUTTON, FIELD])]);
    assert_eq!(subject.kernel.arena().key_of(BUTTON), Some(subject.button));
    assert_eq!(subject.kernel.arena().key_of(FIELD), Some(subject.field));
    subject.check(&facts, (true, true));

    #[cfg(exact_native)]
    {
        let roots = [1, 2].into_iter().collect();
        let facts = Facts {
            presented: Some(exact_scene::PresentedStack {
                route: 1,
                visits: &[1],
                roots: &roots,
            }),
            ..facts
        };
        let after = subject.walk(&facts).unwrap();
        assert!(after.inert(BUTTON));
        assert!(after.item(BUTTON).is_some());
        subject.check(&facts, (false, true));
    }
}

#[test]
fn reordering_duplicate_bindings_keeps_the_next_winner() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let shown = Facts {
        visits: &visits[..1],
        ..Facts::default()
    };
    let live = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut kernel = outlets(8);
    kernel
        .apply(
            0,
            3,
            &[
                prop(15, PropId::NavigationKey, "2"),
                children(12, [14, 15, 16]),
            ],
        )
        .unwrap();
    let mut subject = Subject::new(kernel, &shown);
    assert_eq!(subject.compare(&live), (false, true));
    subject.apply(4, &[children(12, [14, 16, 15])]);
    assert_eq!(subject.compare(&live), (false, true));
    subject.apply(
        5,
        &[Op::ClearProp {
            id: 16,
            prop: PropId::NavigationKey,
        }],
    );
    assert_eq!(subject.compare(&live), (false, true));
}

#[test]
fn generated_live_changes_match_the_walk() {
    use exact_kernel::{StyleId, StyleProps, StyleValue};
    let mut compared = 0;
    #[cfg(debug_assertions)]
    let mut disagreements = [0; 3];
    for rows in [8, 64, 512] {
        let region = 4 + rows;
        let mount = [
            create(region, NodeType::View),
            children(1, [region]),
            children(region, 2..region),
        ];
        let mut changes = vec![
            prop(BUTTON, PropId::Disabled, PropValue::Bool(true)),
            prop(FIELD, PropId::Disabled, PropValue::Bool(true)),
            prop(region, PropId::Disabled, PropValue::Bool(true)),
            prop(region, PropId::Inert, PropValue::Bool(true)),
            children(1, []),
            Op::DestroyView { id: BUTTON },
            Op::DestroyView { id: FIELD },
        ];
        for id in [BUTTON, FIELD, region] {
            let mut style = StyleProps::default();
            style
                .set_dynamic(StyleId::PointerEvents, &StyleValue::Text("none".into()))
                .unwrap();
            style.written.set(StyleId::PointerEvents);
            changes.push(Op::SetStyle {
                id,
                patch: Box::new(style),
            });
        }
        let facts = Facts::default();
        for change in changes {
            let mut kernel = scene(rows);
            kernel.apply(0, 2, &mount).unwrap();
            let mut subject = Subject::new(kernel, &facts);
            subject.compare(&facts);
            subject.apply(3, &[change]);
            let expected = subject.compare(&facts);
            #[cfg(not(debug_assertions))]
            let _ = expected;
            #[cfg(debug_assertions)]
            for (i, input_seed) in [
                Facts::IGNORE_ANCESTRY,
                Facts::IGNORE_FLAGS,
                Facts::ADMIT_ATTACHED,
            ]
            .into_iter()
            .enumerate()
            {
                let actual = subject.verdicts(&Facts {
                    input_seed,
                    ..facts
                });
                disagreements[i] += usize::from(actual != expected);
            }
            subject.apply(
                4,
                &mount[1..]
                    .iter()
                    .cloned()
                    .filter_map(|op| match op {
                        Op::SetChildren {
                            id,
                            children: nodes,
                        } => Some(children(
                            id,
                            nodes
                                .into_iter()
                                .filter(|child| subject.kernel.node(*child).is_some()),
                        )),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            );
            subject.check(&facts, subject.walk_verdicts(&facts));
            compared += 3;
        }
    }
    assert_eq!(compared, 90);
    #[cfg(debug_assertions)]
    {
        assert!(
            disagreements.iter().all(|&count| count >= 3),
            "{disagreements:?}"
        );
        eprintln!("generated plain states={compared}; ancestry, flags, attached seed disagreements={disagreements:?}");
    }
}

#[cfg(debug_assertions)]
fn retention_readings(rebuild: bool) -> Vec<(usize, usize)> {
    let mut readings = vec![];
    for rows in [8, 64, 512] {
        let work = std::cell::Cell::new([0; 3]);
        let facts = Facts {
            work: Some(&work),
            ..Facts::default()
        };
        let [first, second] = [rows + 5, rows + 6];
        let mut kernel = scene(rows);
        let ops = [
            create(first, NodeType::View),
            create(second, NodeType::View),
            prop(1, PropId::NavigationBack, "back"),
            prop(first, PropId::NavigationKey, "1"),
            prop(second, PropId::NavigationKey, "1"),
            children(1, (2..4 + rows).chain([first, second])),
        ];
        let mut ops = ops.to_vec();
        for id in 4..4 + rows {
            ops.push(prop(id, PropId::NavigationKey, id.to_string()));
        }
        kernel.apply(0, 2, &ops).unwrap();
        let mut subject = Subject::new(kernel, &facts);
        let seed = if rebuild {
            Facts::REBUILD_BINDINGS
        } else {
            facts.input_seed
        };
        let facts = Facts {
            input_seed: seed,
            ..facts
        };
        let mut read = |batch, op| {
            work.set([0; 3]);
            let started = std::time::Instant::now();
            subject.apply_with(batch, &[op], &facts);
            let [count, validated, _] = work.get();
            if batch == 3 && !rebuild {
                assert_eq!(validated, 1, "only the edited record needs validation");
            }
            eprintln!(
                "{rows} siblings, {seed:?}, batch {batch}: {count} binding reads, {validated} validated records in {:?}",
                started.elapsed()
            );
            count
        };
        let unchanged = read(3, prop(1, PropId::AccessibilityLabel, "changed"));
        let changed = read(4, prop(first, PropId::NavigationKey, "2"));
        readings.push((unchanged, changed));
    }
    readings
}

#[cfg(debug_assertions)]
fn retention_is_local(readings: &[(usize, usize)]) -> bool {
    readings
        .iter()
        .all(|&(unchanged, changed)| unchanged == 0 && (1..=16).contains(&changed))
}

#[cfg(debug_assertions)]
#[test]
fn retention_does_no_binding_work_on_an_unrelated_edit() {
    let readings = retention_readings(false);
    assert!(retention_is_local(&readings), "{readings:?}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retention_rebuild_exceeds_the_binding_bound() {
    let readings = retention_readings(true);
    assert!(
        readings.iter().all(|&(unchanged, _)| unchanged > 0),
        "{readings:?}"
    );
    assert!(!retention_is_local(&readings), "{readings:?}");
}

#[test]
fn replacing_the_kernel_at_the_same_epoch_uses_the_walk() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut subject = Subject::new(outlets(8), &facts);
    subject.apply_with(3, &[], &facts);
    let mut replacement = outlets(8);
    replacement
        .apply(0, 3, &[prop(15, PropId::NavigationKey, "2")])
        .unwrap();
    subject
        .kernel
        .apply(0, 4, &[prop(11, PropId::AccessibilityLabel, "unchanged")])
        .unwrap();
    subject.host.retain_with(&subject.kernel, &facts);
    assert_eq!(replacement.epoch(), subject.kernel.epoch());
    assert_eq!(replacement.incarnation(), subject.kernel.incarnation());
    subject.check(&facts, (true, true));
    subject.kernel = replacement;
    assert_eq!(subject.compare(&facts), (false, true));
}

#[test]
fn generated_routes_exercise_coverage_on_the_admission_path() {
    let mut compared = 0;
    #[cfg(debug_assertions)]
    let mut disagreements = [0; 2];
    for rows in [8, 64, 512] {
        let ordinary = [(1, "/".into()), (2, "/second".into()), (3, "/third".into())];
        let facts = |n| Facts {
            visits: &ordinary[..n],
            ..Facts::default()
        };
        let [left, right, home, earlier, later] = std::array::from_fn(|i| 4 + rows + i as u32);
        let mut subject = Subject::new(outlets(rows), &facts(1));
        #[cfg(exact_native)]
        {
            let roots = [1, 2].into_iter().collect();
            for (visits, shown) in [(&[1][..], true), (&[2][..], false)] {
                let tab = Facts {
                    presented: Some(exact_scene::PresentedStack {
                        route: 1,
                        visits,
                        roots: &roots,
                    }),
                    ..facts(2)
                };
                assert_eq!(subject.compare(&tab), (shown, true));
                compared += 1;
            }
        }
        for (n, ops) in [
            (1, vec![]),
            (2, vec![prop(earlier, PropId::NavigationKey, "2")]),
            (3, vec![]),
            (
                3,
                vec![
                    create(later + 1, NodeType::View),
                    prop(later + 1, PropId::NavigationKey, "3"),
                    prop(later + 1, PropId::NavigationPresentation, "modal"),
                    children(left, [home, earlier, later + 1]),
                ],
            ),
            (3, vec![children(right, [later, later + 1])]),
            (3, vec![children(1, [left])]),
            (
                3,
                vec![
                    children(1, [right, left]),
                    children(home, []),
                    children(later, 2..4 + rows),
                ],
            ),
            (
                3,
                vec![
                    Op::DestroyView { id: BUTTON },
                    create(BUTTON, NodeType::Control),
                    prop(BUTTON, PropId::Type, "button"),
                    children(later, 2..4 + rows),
                ],
            ),
        ] {
            compared += 1;
            let facts = facts(n);
            subject.kernel.apply(0, 2 + compared, &ops).unwrap();
            #[cfg(debug_assertions)]
            let stale = subject.verdicts(&Facts {
                input_seed: Facts::STALE_BINDINGS,
                ..facts
            });
            subject.host.retain_with(&subject.kernel, &facts);
            let expected = subject.compare(&facts);
            #[cfg(debug_assertions)]
            {
                let uncovered = subject.verdicts(&Facts {
                    input_seed: Facts::IGNORE_COVERAGE,
                    ..facts
                });
                disagreements[0] += usize::from(expected != uncovered);
                disagreements[1] += usize::from(expected != stale);
            }
            #[cfg(not(debug_assertions))]
            let _ = expected;
        }

        let before = subject.kernel.epoch();
        assert!(subject
            .kernel
            .apply(0, 100, &[children(1, [u32::MAX])])
            .is_err());
        assert_eq!(subject.kernel.epoch(), before);
        subject.compare(&facts(3));
        compared += 1;

        #[cfg(exact_native)]
        {
            let roots = [3].into_iter().collect();
            let tab = Facts {
                presented: Some(exact_scene::PresentedStack {
                    route: 1,
                    visits: &[3],
                    roots: &roots,
                }),
                ..facts(3)
            };
            subject.compare(&tab);
            compared += 1;
        }
    }
    assert_eq!(compared, if cfg!(exact_native) { 36 } else { 27 });
    #[cfg(debug_assertions)]
    {
        assert!(
            disagreements.iter().all(|&count| count >= 3),
            "{disagreements:?}"
        );
        eprintln!("generated routed states={compared}; coverage, stale binding seed disagreements={disagreements:?}");
    }
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn a_held_path_can_be_deeper_than_the_live_path() {
    let mut kernel = scene(8);
    let mut ops: Vec<_> = (20..52).map(|id| create(id, NodeType::View)).collect();
    ops.extend((20..51).map(|id| children(id, [id + 1])));
    let [outlet, covered, top] = [52, 53, 54];
    ops.extend([
        create(outlet, NodeType::View),
        create(covered, NodeType::View),
        create(top, NodeType::View),
        prop(outlet, PropId::NavigationBack, "back"),
        prop(covered, PropId::NavigationKey, "1"),
        prop(top, PropId::NavigationKey, "2"),
        children(outlet, [covered, top]),
        children(1, [20, FIELD, outlet]),
        children(51, [BUTTON]),
    ]);
    kernel.apply(0, 2, &ops).unwrap();
    let work = std::cell::Cell::new([0; 3]);
    let facts = Facts {
        visits: &[(1, "/".into()), (2, "/top".into())],
        work: Some(&work),
        ..Facts::default()
    };
    let mut subject = Subject::new(kernel, &facts);
    assert!(subject.host.snapshot().inert(covered));
    subject.apply_with(3, &[children(1, [BUTTON, FIELD, 20, outlet])], &facts);
    work.set([0; 3]);
    assert!(subject.press(&facts).is_ok());
    let reads = work.get()[0];
    let bound = 10 * 34;
    assert!(reads <= bound, "{reads} reads exceed {bound}");
    assert!(
        reads > 10 * 2,
        "the held path did not exercise the former bound"
    );
    eprintln!("held depth=34, live depth=2, reads={reads}");
}

#[cfg(all(exact_native, debug_assertions))]
#[test]
fn binding_only_reads_the_first_direct_child_of_a_native_route() {
    for rows in [8, 64, 512] {
        let route = 4 + rows;
        let header = route + 1;
        let mut kernel = scene(rows);
        kernel
            .apply(
                0,
                2,
                &[
                    create(route, NodeType::View),
                    create(header, NodeType::View),
                    prop(1, PropId::NavigationBack, "back"),
                    prop(route, PropId::NavigationKey, "1"),
                    prop(route, PropId::NavigationBar, "none"),
                    prop(header, PropId::SemanticTag, "header"),
                    children(1, [route, FIELD]),
                    children(route, std::iter::once(header).chain(4..route)),
                    children(header, [BUTTON]),
                ],
            )
            .unwrap();
        let work = std::cell::Cell::new([0; 3]);
        let visits = [(1, "/".into())];
        let facts = Facts {
            visits: &visits,
            pressed: Some(&|id| id == BUTTON),
            work: Some(&work),
            ..Facts::default()
        };
        let mut subject = Subject::new(kernel, &facts);
        work.set([0; 3]);
        let started = std::time::Instant::now();
        subject.apply_with(3, &[prop(route, PropId::NavigationBar, "auto")], &facts);
        let count = work.get()[0];
        assert!(
            (1..=16).contains(&count),
            "{count} reads at {rows} children"
        );
        eprintln!(
            "native route with {rows} direct children: {count} binding reads in {:?}",
            started.elapsed()
        );
        assert_eq!(subject.compare(&facts), (false, true));
    }
}

#[cfg(exact_native)]
#[test]
fn covering_a_header_has_the_walks_input_verdict() {
    let mut kernel = scene(8);
    kernel
        .apply(
            0,
            2,
            &[
                create(12, NodeType::View),
                prop(12, PropId::SemanticTag, "header"),
                create(13, NodeType::Text),
                prop(13, PropId::AccessibilityRole, "heading"),
                children(1, [12, 4, 5, 6, 7, 8, 9, 10, 11]),
                children(12, [13, BUTTON, FIELD]),
            ],
        )
        .unwrap();
    let facts = Facts::default();
    let mut subject = Subject::new(kernel, &facts);
    subject.check(&facts, (true, true));
    subject.apply(3, &[prop(1, PropId::NavigationBar, "auto")]);
    assert!(subject.walk(&facts).unwrap().inert(BUTTON));
    subject.check(&facts, subject.walk_verdicts(&facts));
    subject.apply(4, &[prop(1, PropId::NavigationBar, "none")]);
    assert!(!subject.walk(&facts).unwrap().inert(BUTTON));
    subject.check(&facts, subject.walk_verdicts(&facts));
}
#[cfg(exact_native)]
#[test]
fn a_single_pressed_button_can_make_a_header_inert() {
    let mut kernel = scene(8);
    kernel
        .apply(
            0,
            2,
            &[
                create(12, NodeType::View),
                prop(12, PropId::SemanticTag, "header"),
                prop(1, PropId::NavigationBar, "none"),
                children(1, [12, 4, 5, 6, 7, 8, 9, 10, 11]),
                children(12, [BUTTON]),
                children(4, [FIELD]),
            ],
        )
        .unwrap();
    let facts = Facts {
        pressed: Some(&|id| id == BUTTON),
        ..Facts::default()
    };
    let mut subject = Subject::new(kernel, &facts);
    subject.check(&facts, (true, true));
    subject.apply_with(3, &[prop(1, PropId::NavigationBar, "auto")], &facts);
    assert!(subject.walk(&facts).unwrap().inert(BUTTON));
    subject.check(&facts, subject.walk_verdicts(&facts));
    subject.apply(4, &[prop(1, PropId::NavigationBar, "none")]);
    assert!(!subject.walk(&facts).unwrap().inert(BUTTON));
    subject.check(&facts, subject.walk_verdicts(&facts));
}

#[test]
fn removed_rebound_and_refused_revisions_keep_their_input_rules() {
    let facts = Facts::default();
    let mut subject = Subject::new(scene(8), &facts);
    let first = subject.stamp;
    assert_eq!(subject.host.acknowledge(first), Verdict::Accepted);
    subject.apply(2, &[Op::DestroyView { id: BUTTON }]);
    assert!(subject.kernel.node_by_key(subject.button).is_none());
    subject.check(&facts, (false, true));

    subject.apply(
        3,
        &[
            create(BUTTON, NodeType::Control),
            prop(BUTTON, PropId::Type, "button"),
            children(1, 2..=11),
        ],
    );
    let remount = subject.kernel.arena().key_of(BUTTON).unwrap();
    assert_eq!(remount.index, subject.button.index);
    assert_ne!(remount.generation, subject.button.generation);
    subject.check(&facts, (false, true));

    let second = publish(&mut subject.host, &subject.kernel, &facts);
    subject.button = remount;
    subject.check(&facts, (true, false));
    assert_eq!(subject.host.refuse(second), Verdict::Accepted);
    subject.stamp = second;
    subject.check(&facts, (true, true));
    subject.stamp = publish(&mut subject.host, &subject.kernel, &facts);
    assert!(subject.stamp.revision > second.revision);
    subject.check(&facts, (true, true));
}

#[test]
fn display_none_keeps_the_walks_press_and_observation_verdicts() {
    use exact_kernel::{Display, StyleId, StyleProps, StyleValue};
    let facts = Facts::default();
    let mut subject = Subject::new(scene(8), &facts);
    let mut style = StyleProps::default();
    style
        .set_dynamic(StyleId::Display, &StyleValue::Text("none".into()))
        .unwrap();
    style.written.set(StyleId::Display);
    subject.apply(
        2,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(style),
        }],
    );
    assert_eq!(subject.kernel.node(1).unwrap().style.display, Display::None);
    let walked = subject.walk(&facts).unwrap();
    assert!(walked.item(BUTTON).is_some());
    assert!(walked.item(FIELD).is_some());
    assert!(walked
        .resolve(&Target::new(0, BUTTON, subject.button.generation))
        .is_ok());
    subject.check(&facts, (true, true));
    let text = Event::Text {
        node: FIELD,
        text: "programmatic edit".into(),
    };
    assert_eq!(
        subject.host.shown(
            subject.stamp.revision,
            subject.field.generation,
            text.clone(),
            &subject.kernel,
            &facts,
        ),
        Ok(text),
    );
}

#[test]
fn removing_an_earlier_root_keeps_the_first_outlet_winner() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let mut facts = Facts {
        visits: &visits[..1],
        ..Facts::default()
    };
    let mut kernel = Kernel::with_monospace();
    kernel
        .apply(
            0,
            2,
            &[
                create(12, NodeType::View),
                create(13, NodeType::View),
                create(14, NodeType::View),
                create(15, NodeType::View),
                create(1, NodeType::View),
                create(BUTTON, NodeType::Control),
                prop(BUTTON, PropId::Type, "button"),
                create(FIELD, NodeType::TextInput),
                Op::AttachRoot { id: 12 },
                Op::AttachRoot { id: 1 },
                prop(1, PropId::NavigationBack, "back"),
                prop(13, PropId::NavigationKey, "1"),
                prop(14, PropId::NavigationKey, "2"),
                children(1, [13, 14]),
                children(13, [BUTTON, FIELD]),
            ],
        )
        .unwrap();
    let mut subject = Subject::new(kernel, &facts);
    subject.check(&facts, (true, true));
    facts.visits = &visits;
    subject.apply_with(
        3,
        &[
            Op::DestroyView { id: 12 },
            Op::AttachRoot { id: 15 },
            create(16, NodeType::View),
            prop(15, PropId::NavigationBack, "back"),
            prop(16, PropId::NavigationKey, "2"),
            children(15, [16]),
        ],
        &facts,
    );
    assert_eq!(subject.walk(&facts).unwrap().entries()[1].0.node, 14);
    assert_eq!(subject.compare(&facts), (false, true));
}

#[test]
fn an_inline_run_promoted_under_an_outlet_binds_its_visit() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let mut facts = Facts {
        visits: &visits[..1],
        ..Facts::default()
    };
    let mut kernel = scene(8);
    kernel
        .apply(
            0,
            2,
            &[
                create(12, NodeType::View),
                create(13, NodeType::Text),
                create(14, NodeType::Text),
                prop(1, PropId::NavigationBack, "back"),
                prop(12, PropId::NavigationKey, "1"),
                prop(14, PropId::NavigationKey, "2"),
                children(1, [12, 13]),
                children(12, 2..=11),
                children(13, [14]),
            ],
        )
        .unwrap();
    assert!(kernel.node(14).unwrap().is_inline_run());
    let mut subject = Subject::new(kernel, &facts);
    subject.check(&facts, (true, true));
    facts.visits = &visits;
    subject.apply_with(3, &[children(1, [12, 13, 14])], &facts);
    assert_eq!(subject.walk(&facts).unwrap().entries()[1].0.node, 14);
    assert_eq!(subject.compare(&facts), (false, true));
}

#[test]
fn skipping_a_refresh_uses_the_walk_then_recovers() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut subject = Subject::new(outlets(8), &facts);
    subject.check(&facts, (true, true));
    subject
        .kernel
        .apply(0, 3, &[prop(15, PropId::NavigationKey, "2")])
        .unwrap();
    let expected = subject.walk_verdicts(&facts);
    assert_eq!(expected, (false, true));
    #[cfg(all(exact_native, debug_assertions))]
    let [walks, builds] = subject.host.input_work();
    subject.check(&facts, expected);
    subject.check(&facts, expected);
    #[cfg(all(exact_native, debug_assertions))]
    assert_eq!(subject.host.input_work(), [walks + 1, builds + 1]);
}

#[cfg(exact_native)]
#[test]
#[ignore = "awaits checking live coverage for an observed edit"]
fn a_live_cover_drops_an_edit_against_the_previous_scene() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut subject = Subject::new(outlets(8), &facts);
    subject.apply_with(3, &[prop(15, PropId::NavigationKey, "2")], &facts);
    assert!(subject.walk(&facts).unwrap().inert(FIELD));
    assert_eq!(subject.observe(&facts), Err(Verdict::Dropped));
}

#[cfg(exact_native)]
#[test]
fn pointer_style_refusal_drops_inputs_until_the_commit_publishes() {
    use exact_kernel::{StyleId, StyleProps, StyleValue};
    let facts = Facts::default();
    for host in [
        Host::publishing(1, exact_engine_host::RECEIPTS).unwrap(),
        Host::new(1).unwrap(),
        Host::unrouted(1, exact_engine_host::RECEIPTS).unwrap(),
    ] {
        let mut subject = Subject::with_host(scene(8), &facts, host);
        subject.check(&facts, (true, true));
        for (batch, spelling, expected) in [
            (2, "visiblePainted", (false, false)),
            (3, "auto", (true, true)),
        ] {
            let mut style = StyleProps::default();
            style
                .set_dynamic(StyleId::PointerEvents, &StyleValue::Text(spelling.into()))
                .unwrap();
            style.written.set(StyleId::PointerEvents);
            subject.apply_with(
                batch,
                &[Op::SetStyle {
                    id: 11,
                    patch: Box::new(style),
                }],
                &facts,
            );
            if !expected.0 {
                assert!(subject
                    .walk(&facts)
                    .unwrap_err()
                    .contains("needs an SVG hit region"));
            }
            subject.check(&facts, expected);
        }
    }
}

fn commit_stamp(kernel: &Kernel) -> (u64, u64, std::sync::Arc<()>) {
    (
        kernel.incarnation(),
        kernel.epoch(),
        kernel.arena().allocation_stamp().0.clone(),
    )
}

fn assert_stamp_changed(earlier: (u64, u64, std::sync::Arc<()>), kernel: &Kernel, operation: &str) {
    let (incarnation, epoch, domain) = commit_stamp(kernel);
    assert!(
        (incarnation, epoch) != (earlier.0, earlier.1)
            || !std::sync::Arc::ptr_eq(&earlier.2, &domain),
        "{operation} changes the live input answer without moving the stamp",
    );
}

#[test]
fn kernel_mutations_have_an_admission_stamp_class() {
    // Keep the public mutable entry points in this inventory. Reads below
    // the document boundary affect frames, measurements and paint ownership.
    macro_rules! neutral {
        ($reason:literal; $($name:ident),+ $(,)?) => {
            $(
                let _ = Kernel::$name;
                assert!(!$reason.is_empty(), "classify {}", stringify!($name));
            )+
        };
    }
    neutral!("stages sizes or frame inputs; keeps the authored values and tree";
        set_host_block, set_host_cover, set_list_margins, set_grouped_margins,
        set_intrinsic_size, set_local_insets, set_root_local_insets,
        restore_display_scale_report, set_display_scale, set_root_font_size,
        set_env, set_segments, set_cell_borders, set_pixel_borders, set_cell_spaces,
        set_popover_source_visible, set_alert_prefix, project_bar_symbols,
    );
    neutral!("publishes frames and paragraph metrics without replacing scene identities";
        compute_layout, compute_layout_presented, measure_height_targets,
        measure_auto_height, fit_content_height, measure_block,
        set_content_region, set_content_region_profile, compute_region_layout,
        resolve_region_text, invalidate_text_metrics, remeasure_text,
        set_bold_text, set_system_stacks, format_time,
    );
    neutral!("tracks motion, reuses storage or records work without authoring input facts";
        trim, set_row_layout_memo, set_size_cache_policy, wide_mark, await_view, reveal,
    );

    let mut kernel = scene(8);
    let before = commit_stamp(&kernel);
    kernel
        .apply(0, 2, &[prop(BUTTON, PropId::Disabled, true)])
        .unwrap();
    assert_stamp_changed(before, &kernel, "apply");

    let before = commit_stamp(&kernel);
    kernel
        .apply_document(0, 3, &[prop(BUTTON, PropId::Disabled, false)], None)
        .unwrap();
    assert_stamp_changed(before, &kernel, "apply_document");

    let before = commit_stamp(&kernel);
    let frame = exact_kernel::wire::encode(0, 4, &[prop(BUTTON, PropId::Disabled, true)]);
    kernel.apply_frame(&frame).unwrap();
    assert_stamp_changed(before, &kernel, "apply_frame");

    let before = commit_stamp(&kernel);
    kernel.begin_document_commit(0, 5, &[], None).unwrap();
    kernel
        .continue_document_commit(&[prop(BUTTON, PropId::Disabled, false)])
        .unwrap();
    kernel.finish_document_commit().unwrap();
    assert_stamp_changed(before, &kernel, "finish_document_commit");

    let before = commit_stamp(&kernel);
    kernel.reset();
    assert_stamp_changed(before, &kernel, "reset");
    let before = commit_stamp(&kernel);
    let replacement = kernel.rehydrate(Box::new(exact_kernel::MonospaceMeasurer::default()));
    assert_stamp_changed(before, &replacement, "rehydrate");
}

#[test]
#[ignore = "awaits a kernel stamp that detects an unpublished document phase"]
fn a_refused_document_phase_cannot_leave_the_previous_admission_stamp_current() {
    let facts = Facts::default();
    let mut subject = Subject::new(scene(8), &facts);
    subject.check(&facts, (true, true));
    let before = commit_stamp(&subject.kernel);
    subject
        .kernel
        .begin_document_commit(
            0,
            2,
            &[prop(11, PropId::AccessibilityRole, "unknown-phase-role")],
            None,
        )
        .unwrap();
    assert!(subject
        .kernel
        .continue_document_commit(&[children(1, [999])])
        .is_err());
    assert!(subject.kernel.finish_document_commit().is_err());
    assert!(subject
        .walk(&facts)
        .unwrap_err()
        .contains("unknown-phase-role"));
    assert_stamp_changed(
        before,
        &subject.kernel,
        "begin_document_commit before a later refusal",
    );
}

#[test]
fn a_refused_entry_record_drops_inputs_outside_its_outlet() {
    let visits = [(1, "/".into()), (2, "/second".into())];
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut subject = Subject::new(outlets(8), &facts);
    subject.check(&facts, (true, true));
    subject.apply_with(
        3,
        &[prop(16, PropId::NavigationPresentation, "unknown")],
        &facts,
    );
    assert!(subject
        .walk(&facts)
        .unwrap_err()
        .contains("presentation unknown"));
    subject.check(&facts, (false, false));
    subject.apply_with(
        4,
        &[prop(16, PropId::NavigationPresentation, "modal")],
        &facts,
    );
    subject.check(&facts, (true, true));
}

#[cfg(debug_assertions)]
#[test]
fn initial_publication_validates_each_scene_record_once() {
    for rows in [8, 64, 512] {
        let work = std::cell::Cell::new([0; 3]);
        let facts = Facts {
            work: Some(&work),
            ..Facts::default()
        };
        let kernel = scene(rows);
        let mut host = Host::publishing(1, exact_engine_host::RECEIPTS).unwrap();
        let started = std::time::Instant::now();
        host.retain_with(&kernel, &facts);
        assert_eq!(work.get()[1], 0, "no held input at {rows} rows");
        publish(&mut host, &kernel, &facts);
        assert_eq!(
            work.get()[1],
            kernel.live_count(),
            "one publication at {rows} rows"
        );
        eprintln!(
            "{rows} rows: {} validated records in {:?}",
            work.get()[1],
            started.elapsed()
        );
    }
}

#[path = "input_admission/authored_inert.rs"]
mod authored_inert;

#[cfg(any(debug_assertions, exact_native))]
#[path = "input_admission/no_inert_work.rs"]
mod no_inert_work;
