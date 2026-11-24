use super::regressions::{apply, eligible, rank, reading_order};
use super::*;
use exact_kernel::{NodeType, StyleMask};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seed {
    None,
    ZeroRank,
    NarrowRank,
    IgnoreInert,
    TreeMembers,
    PreviousFacts,
}

const SEEDS: [Seed; 5] =
    [Seed::ZeroRank, Seed::NarrowRank, Seed::IgnoreInert, Seed::TreeMembers, Seed::PreviousFacts];

struct Oracle<'a> {
    kernel: &'a Kernel,
    owner: BTreeMap<u32, u32>,
    members: BTreeMap<u32, Vec<u32>>,
}

impl<'a> Oracle<'a> {
    fn new(kernel: &'a Kernel, root: u32) -> Self {
        let mut oracle = Self { kernel, owner: BTreeMap::new(), members: BTreeMap::new() };
        for group in reading_order(kernel, root) {
            let node = kernel.node(group).unwrap();
            let members = match node.props.str(PropId::AccessibilityRole) {
                Some("tablist") => reading_order(kernel, group)
                    .into_iter()
                    .filter(|&id| {
                        kernel.node(id).unwrap().props.str(PropId::AccessibilityRole) == Some("tab")
                    })
                    .collect(),
                Some("radiogroup") => node
                    .children()
                    .first()
                    .map_or_else(Vec::new, |&first| kernel.radio_group(first)),
                Some("toolbar") => node
                    .child_nodes()
                    .filter(|child| {
                        Self::implicit(child)
                            || child.props.str(PropId::AccessibilityRole) == Some("tablist")
                    })
                    .map(|child| child.id)
                    .collect(),
                _ => continue,
            };
            for &member in &members {
                assert!(oracle.owner.insert(member, group).is_none());
            }
            oracle.members.insert(group, members);
        }
        oracle
    }

    fn implicit(node: &exact_kernel::NodeRef<'_>) -> bool {
        matches!(node.node_type, NodeType::Pressable | NodeType::Control | NodeType::TextInput)
    }

    fn stop(&self, node: u32) -> bool {
        let n = self.kernel.node(node).unwrap();
        eligible(self.kernel, node)
            && rank(self.kernel, node) >= 0
            && (Self::implicit(&n) || n.props.contains(PropId::TabIndex))
    }

    fn entry(&self, at: u32) -> Vec<u32> {
        let Some(members) = self.members.get(&at) else {
            return self.stop(at).then_some(at).into_iter().collect();
        };
        let Some(&first) = members.first() else { return vec![] };
        let node = self.kernel.node(at).unwrap();
        match node.props.str(PropId::AccessibilityRole) {
            Some("tablist") => self.kernel.role_tab_order(first, None).unwrap().order,
            Some("radiogroup") => {
                let mut order = self.kernel.radio_group(first);
                order.retain(|&id| self.stop(id));
                order.sort_by_key(|&id| {
                    self.kernel.node(id).unwrap().props.bool(PropId::Checked) != Some(true)
                });
                order
            }
            Some("toolbar") => members.iter().flat_map(|&member| self.entry(member)).collect(),
            _ => unreachable!(),
        }
    }

    fn sequence(&self, root: u32, inactive: Option<u32>) -> Vec<Vec<u32>> {
        fn walk(oracle: &Oracle<'_>, at: u32, inactive: Option<u32>, rows: &mut Vec<u32>) {
            if Some(at) == inactive || oracle.owner.contains_key(&at) {
                return;
            }
            let node = oracle.kernel.node(at).unwrap();
            rows.push(at);
            if node.props.contains(PropId::Popover) {
                return;
            }
            for child in node.children() {
                walk(oracle, child, inactive, rows);
            }
        }
        let mut rows = vec![];
        for child in self.kernel.node(root).unwrap().children() {
            walk(self, child, inactive, &mut rows);
        }
        rows.retain(|&id| eligible(self.kernel, id) && rank(self.kernel, id) >= 0);
        rows.sort_by_key(|&id| {
            let rank = rank(self.kernel, id);
            if rank > 0 {
                rank
            } else {
                i64::MAX
            }
        });
        let mut slots = vec![];
        for id in rows {
            let entry = self.entry(id);
            if !entry.is_empty() {
                slots.push(entry);
            }
            if self.kernel.node(id).unwrap().props.contains(PropId::Popover) {
                slots.extend(self.sequence(id, inactive));
            }
        }
        slots
    }

    fn rove(&self, at: u32, query: Query) -> Vec<u32> {
        if !eligible(self.kernel, at) {
            return vec![];
        }
        let Some(group) = self.owner.get(&at) else { return vec![] };
        let node = self.kernel.node(*group).unwrap();
        let members = &self.members[group];
        let rtl =
            node.computed_row(StyleId::Direction, |s| s.direction) == exact_kernel::Direction::Rtl;
        let raw = match query {
            Query::Home(_) => "Home",
            Query::End(_) => "End",
            Query::Arrow(_, Arrow::Left, _) => "ArrowLeft",
            Query::Arrow(_, Arrow::Right, _) => "ArrowRight",
            Query::Arrow(_, Arrow::Up, _) => "ArrowUp",
            Query::Arrow(_, Arrow::Down, _) => "ArrowDown",
            _ => unreachable!(),
        };
        match node.props.str(PropId::AccessibilityRole) {
            Some("tablist") => {
                self.kernel.role_step_order(at, raw, None).map_or_else(Vec::new, |step| step.order)
            }
            Some("radiogroup") => {
                let forward = match raw {
                    "ArrowRight" => !rtl,
                    "ArrowLeft" => rtl,
                    "ArrowDown" => true,
                    "ArrowUp" => false,
                    _ => return vec![],
                };
                let native = self.kernel.radio_group(at);
                let index = native.iter().position(|&id| id == at).unwrap();
                (1..native.len())
                    .map(|offset| {
                        native[(index + if forward { offset } else { native.len() - offset })
                            % native.len()]
                    })
                    .filter(|&id| eligible(self.kernel, id))
                    .collect()
            }
            Some("toolbar") => {
                let index = members.iter().position(|&id| id == at).unwrap();
                let mut order = match raw {
                    "Home" | "End" => members.as_slice(),
                    "ArrowRight" if !rtl => &members[index + 1..],
                    "ArrowLeft" if rtl => &members[index + 1..],
                    "ArrowRight" | "ArrowLeft" => &members[..index],
                    _ => return vec![],
                }
                .to_vec();
                if raw == "End" || raw == if rtl { "ArrowRight" } else { "ArrowLeft" } {
                    order.reverse();
                }
                order.into_iter().flat_map(|id| self.entry(id)).collect()
            }
            _ => unreachable!(),
        }
    }
}

fn expect(
    applied: &Applied,
    kernel: &Kernel,
    query: Query,
    order: impl IntoIterator<Item = u32>,
) -> Result<usize, String> {
    let expected: Vec<_> = order.into_iter().map(|id| Target::Mounted(key(kernel, id))).collect();
    let mut actual = vec![];
    let found = find(applied, query, |target| {
        actual.push(target);
        false
    });
    if found != Ok(None) || actual != expected {
        return Err(format!("{query:?}: {found:?}, {actual:?} instead of {expected:?}"));
    }
    Ok(1)
}

pub(super) fn check(
    applied: &Applied,
    kernel: &Kernel,
    root: u32,
    inactive: u32,
    removed: Option<(Key, u32)>,
) -> Result<usize, String> {
    let oracle = Oracle::new(kernel, root);
    let slots = oracle.sequence(root, Some(inactive));
    let mut count = expect(applied, kernel, Query::First, slots.iter().flatten().copied())?;
    count += expect(applied, kernel, Query::Last, slots.iter().rev().flatten().copied())?;
    for (i, slot) in slots.iter().enumerate() {
        for &at in slot {
            count += expect(
                applied,
                kernel,
                Query::Next(key(kernel, at)),
                slots[i + 1..].iter().flatten().copied(),
            )?;
            count += expect(
                applied,
                kernel,
                Query::Previous(key(kernel, at)),
                slots[..i].iter().rev().flatten().copied(),
            )?;
            count += expect(
                applied,
                kernel,
                Query::NextField(key(kernel, at)),
                slots[i + 1..]
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|&id| kernel.node(id).unwrap().node_type == NodeType::TextInput),
            )?;
        }
    }
    let sources: BTreeSet<_> =
        slots.iter().flatten().copied().chain(oracle.owner.keys().copied()).collect();
    for at in sources {
        let k = key(kernel, at);
        let direction =
            if kernel.node(at).unwrap().computed_row(StyleId::Direction, |s| s.direction)
                == exact_kernel::Direction::Rtl
            {
                Direction::Rtl
            } else {
                Direction::Ltr
            };
        for query in [
            Query::Home(k),
            Query::End(k),
            Query::Arrow(k, Arrow::Left, direction),
            Query::Arrow(k, Arrow::Right, direction),
            Query::Arrow(k, Arrow::Up, direction),
            Query::Arrow(k, Arrow::Down, direction),
        ] {
            count += expect(applied, kernel, query, oracle.rove(at, query))?;
        }
    }
    if let Some((key, successor)) = removed {
        let tail = reading_order(kernel, root);
        let start = tail.iter().position(|&id| id == successor).unwrap();
        // A removed stop resumes in reading order at its surviving successor.
        count += expect(
            applied,
            kernel,
            Query::Next(key),
            tail[start..].iter().copied().filter(|&id| oracle.stop(id)),
        )?;
    }
    Ok(count)
}

fn generated(size: usize, variation: usize) -> Runner<()> {
    let horizontal = variation & 1 == 0;
    let mut source = concat!(
        "component App\n  view\n    column testId=\"outlet\"\n",
        "      column testId=\"page\"\n",
        "        column testId=\"left\"\n",
    )
    .to_owned();
    let mut indent = String::from("          ");
    for _ in 0..variation % 3 {
        source += &format!("{indent}column\n");
        indent.push_str("  ");
    }
    let wide = 4_294_967_297 + variation as i64 * 4_294_967_296;
    source += &format!("{indent}button \"Wide rank\" tabindex={wide}\n");
    source += &format!(concat!(
        "        column testId=\"right\"\n          button \"Small rank\" testId=\"small\" tabindex=2\n",
        "        row role=\"toolbar\" testId=\"toolbar\"\n",
        "          button \"Before\"\n",
        "          view tabindex=3 testId=\"free\"\n",
        "          view tabindex=0\n",
        "          row role=\"tablist\" aria-orientation=\"{}\" testId=\"tabs\"\n",
        "            column testId=\"wrapper\"\n              button \"Nested tab\" testId=\"nested\" role=\"tab\"\n",
    ), if horizontal { "horizontal" } else { "vertical" });
    for i in 0..size {
        source += &format!(
            "            button \"Tab {i}\" role=\"tab\" testId=\"tab{i}\" aria-selected={}\n",
            i == variation % size
        );
    }
    source += concat!(
        "          button \"After\"\n",
        "        row role=\"radiogroup\"\n",
        "          input type=\"radio\" name=\"choice\" aria-label=\"One\"\n",
        "          input type=\"radio\" name=\"choice\" aria-label=\"Two\" checked=true\n",
        "        column display=\"none\" popover=\"manual\" testId=\"scope\" tabindex=0\n",
        "          button \"Local later rank\" tabindex=5\n",
        "          button \"Local earlier rank\" tabindex=1\n",
    );
    if !variation.is_multiple_of(2) {
        source += "        input type=\"text\" aria-label=\"Editor\"\n";
    }
    source += concat!(
        "        column testId=\"tail\"\n",
        "          button \"Last\" testId=\"last\"\n",
        "      column testId=\"sheet\"\n        button \"Close\" testId=\"done\"\n",
    );
    boot(&source)
}

fn display_none(id: u32) -> Op {
    let mut hidden = StyleProps::default();
    hidden.set_dynamic(StyleId::Display, &StyleValue::Text("none".into())).unwrap();
    Op::SetStyle { id, patch: Box::new(hidden) }
}

fn show(id: u32) -> Op {
    Op::ClearStyle { id, mask: StyleMask::of(StyleId::Display), written: false }
}

fn rows(mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes = bytes.get(8..).unwrap_or_default();
    std::iter::from_fn(move || {
        let header = bytes.get(..16)?;
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let (row, rest) = bytes.split_at(16 + len);
        bytes = rest;
        Some(row)
    })
}

fn seed_publication(
    publication: &mut Publication,
    prior: Option<&Publication>,
    seed: Seed,
    step: usize,
    group: Key,
) {
    if (seed, step) == (Seed::IgnoreInert, 2) {
        for row in &mut publication.scene.nodes {
            row.flags &= !(1 << 28);
        }
        return;
    }
    let mutate = matches!(
        (seed, step),
        (Seed::ZeroRank | Seed::NarrowRank, 0) | (Seed::PreviousFacts, 1) | (Seed::TreeMembers, 8)
    );
    if !mutate {
        return;
    }
    let mut bytes = publication.focus[..8].to_vec();
    let mut edited = 0;
    for row in rows(&publication.focus) {
        let kind = row[0];
        let owner = u64::from_le_bytes(row[8..16].try_into().unwrap());
        match (kind, seed) {
            (1, Seed::ZeroRank) => {
                edited += 1;
                continue;
            }
            (1, Seed::NarrowRank) => {
                bytes.extend(&row[..20]);
                bytes.extend(0u32.to_le_bytes());
                edited += 1;
            }
            (1, Seed::PreviousFacts) => {
                let before = rows(&prior.expect("initial projection").focus)
                    .find(|prev| prev[0] == kind && prev[8..16] == row[8..16])
                    .expect("rank exists in previous revision");
                bytes.extend(before);
                edited += 1;
            }
            (2, Seed::TreeMembers) if owner == group => {
                // With its preferred member erased, entry reads the current
                // tree order instead of the kernel's priority order.
                bytes.extend(&row[..16]);
                bytes.extend(0u64.to_le_bytes());
                bytes.extend(&row[24..]);
                edited += 1;
            }
            _ => bytes.extend(row),
        }
    }
    assert!(edited > 0, "{seed:?} did not change a row");
    assert_ne!(bytes, publication.focus, "{seed:?} left the facts unchanged");
    let len = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&len.to_le_bytes());
    publication.focus = bytes;
}

fn run(size: usize, variation: usize, seed: Seed) -> Result<(usize, usize), String> {
    let mut runner = generated(size, variation);
    let (home, covered) = selected_state(runner.kernel_mut());
    let kernel = runner.kernel();
    let page = id(kernel, "page");
    let sheet = id(kernel, "sheet");
    let children = kernel.node(page).unwrap().children();
    let left = id(kernel, "left");
    let right = id(kernel, "right");
    let small = id(kernel, "small");
    let tabs = id(kernel, "tabs");
    let wrapper = id(kernel, "wrapper");
    let nested = id(kernel, "nested");
    let first_tab = id(kernel, &format!("tab{}", variation % size));
    let last_tab = id(kernel, &format!("tab{}", (variation + 1) % size));
    let scope = id(kernel, "scope");
    let tail = id(kernel, "tail");
    let last = id(kernel, "last");
    let extra = 100_000 + variation as u32;
    let mut swapped = children.clone();
    swapped.swap(0, 1);
    let mut reordered = tab_ids(kernel);
    reordered.swap(0, size);
    let mut steps = vec![
        (vec![], false),
        (vec![prop(small, PropId::TabIndex, 4i64)], false),
        (vec![prop(wrapper, PropId::Inert, true)], false),
        (vec![Op::ClearProp { id: wrapper, prop: PropId::Inert }], false),
        (vec![Op::SetChildren { id: page, children: swapped }], false),
        (vec![prop(left, PropId::Inert, true)], false),
        (vec![Op::ClearProp { id: left, prop: PropId::Inert }], false),
        (vec![Op::SetChildren { id: tabs, children: reordered }], false),
        (
            vec![
                prop(first_tab, PropId::AccessibilitySelected, false),
                prop(last_tab, PropId::AccessibilitySelected, true),
            ],
            false,
        ),
        (vec![display_none(right)], false),
        (vec![show(right)], false),
        (vec![show(scope)], false),
        (vec![display_none(scope)], false),
        (
            vec![
                Op::SetChildren { id: wrapper, children: vec![] },
                Op::SetChildren { id: right, children: vec![small, nested] },
            ],
            false,
        ),
        (vec![Op::SetChildren { id: wrapper, children: vec![nested] }], false),
        (
            vec![
                Op::CreateView { id: extra, node_type: NodeType::Pressable },
                Op::SetChildren { id: tail, children: vec![extra, last] },
            ],
            false,
        ),
        (
            vec![
                Op::CreateView { id: extra, node_type: NodeType::Pressable },
                prop(extra, PropId::TabIndex, 1i64),
                Op::SetChildren { id: tail, children: vec![extra, last] },
            ],
            false,
        ),
        (vec![Op::DestroyView { id: extra }], false),
        (vec![], true),
        (vec![], false),
    ];
    if !variation.is_multiple_of(2) {
        steps[9..13].rotate_left(2);
    }
    if variation % 3 == 1 {
        let toolbar = id(kernel, "toolbar");
        let mut rtl = StyleProps::default();
        rtl.set_dynamic(StyleId::Direction, &StyleValue::Text("rtl".into())).unwrap();
        steps[0].0.push(Op::SetStyle { id: toolbar, patch: Box::new(rtl) });
    }
    let mut publisher = Publisher::new(7, 1).unwrap();
    let mut applied = Applied::default();
    let mut counts = (0, 0);
    let mut prior = None;
    let mut removed = None;
    for (step, (ops, modal)) in steps.into_iter().enumerate() {
        let old = (step == 16).then(|| key(runner.kernel(), extra));
        if old.is_some() {
            apply(runner.kernel_mut(), &[Op::DestroyView { id: extra }]);
        }
        if step == 17 {
            removed = Some((key(runner.kernel(), extra), last));
        }
        apply(runner.kernel_mut(), &ops);
        let kernel = runner.kernel();
        if let Some(old) = old {
            assert_ne!(key(kernel, extra), old);
        }
        let facts = Facts { visits: if modal { &covered } else { &home }, ..Facts::default() };
        let publication =
            publisher.publish(kernel, &facts).unwrap().expect("generated step publishes");
        let mut actual = publication.clone();
        seed_publication(&mut actual, prior.as_ref(), seed, step, key(kernel, tabs));
        applied.apply(&actual).map_err(|err| format!("step {step} apply: {err}"))?;
        let (root, inactive) = if modal { (sheet, page) } else { (page, sheet) };
        counts.1 += check(&applied, kernel, root, inactive, removed.take())
            .map_err(|err| format!("step {step} query: {err}"))?;
        counts.0 += 1;
        publisher.acknowledge(&ack(&publication)).unwrap();
        prior = Some(publication);
    }
    Ok(counts)
}

#[test]
fn generated_updates_and_trees_agree_with_the_kernel() {
    let mut totals = (0, 0, 0);
    let mut failures = vec![];
    for size in 2..=5 {
        for variation in 0..size {
            match run(size, variation, Seed::None) {
                Ok((published, queries)) => {
                    totals.0 += 1;
                    totals.1 += published;
                    totals.2 += queries;
                }
                Err(error) => {
                    failures.push(format!("{size} members, variation {variation}: {error}"))
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("{} trees, {} publications, {} kernel queries", totals.0, totals.1, totals.2);
    assert_eq!((totals.0, totals.1), (14, 280));
    assert!(totals.2 >= 20_000);
}

#[test]
fn seeded_kernel_comparison_refuses_five_wrong_projections() {
    for (seed, step) in SEEDS.into_iter().zip([0, 0, 2, 8, 1]) {
        let error = run(3, 0, seed).unwrap_err();
        eprintln!("{seed:?}: {error}");
        assert!(error.starts_with(&format!("step {step} query: ")), "{seed:?}: {error}");
    }
}
