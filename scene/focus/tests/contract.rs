#[path = "support/tree.rs"]
mod tree;

use exact_scene_focus::{
    find, Address, Axis, Child, Composite, Key, Node, Position, Query, ReadError, Target,
};
use std::cell::Cell;
use std::time::Instant;
use tree::{control, key, mounted, Counts, Reader, Seed, Tree};

fn gated_tree() -> Tree {
    let mut tree = Tree { active: Some(1), ..Tree::default() };
    tree.add(1, None, Node::default());
    tree.add(2, Some(1), Node { hidden: true, tab_index: 1, ..control() });
    tree.add(3, Some(1), Node { inert: true, ..Node::default() });
    tree.add(4, Some(3), Node { tab_index: 1, ..control() });
    tree.add(5, Some(1), Node { disabled: true, tab_index: 1, ..control() });
    tree.add(6, Some(1), Node { hidden: true, tab_index: 1, ..control() });
    tree.add(7, Some(1), Node { boundary: true, ..Node::default() });
    tree.add(8, Some(7), control());
    tree.add(9, Some(1), Node { editable: true, ..control() });
    tree.add(10, Some(1), Node { tab_index: 2, ..control() });
    tree.add(11, Some(1), Node { tab_index: 2, editable: true, ..control() });
    tree.add(12, Some(1), Node { tab_index: 4_294_967_297, ..control() });
    tree.add(13, Some(1), Node { tab_index: i64::MIN, ..control() });
    tree.add(14, Some(1), control());
    tree
}

fn gated_contract(seed: Seed) -> Result<(), String> {
    let tree = gated_tree();
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    for (query, expected) in [
        (Query::First, Some(10)),
        (Query::Next(10), Some(11)),
        (Query::Next(11), Some(12)),
        (Query::Next(12), Some(9)),
        (Query::Next(9), Some(14)),
        (Query::Next(14), None),
        (Query::Last, Some(14)),
        (Query::Previous(10), None),
        (Query::Previous(9), Some(12)),
        (Query::Previous(14), Some(9)),
        (Query::NextField(10), Some(11)),
        (Query::NextField(11), Some(9)),
        (Query::Next(13), Some(14)),
        (Query::Previous(13), Some(12)),
    ] {
        let actual = find(&reader, query, |_| true);
        let actual = actual.map(|answer| answer.map(key));
        if actual != Ok(expected) {
            return Err(format!("{query:?} expected {expected:?}, got {actual:?}"));
        }
    }
    Ok(())
}

#[test]
fn first_tab_stop_is_the_lowest_eligible_positive_rank() {
    assert_eq!(gated_contract(Seed::None), Ok(()));
}

#[test]
fn seeded_each_gate_and_rank_order_is_refused() {
    for (seed, message) in [
        (Seed::Hidden, "First expected Some(10), got Ok(Some(2))"),
        (Seed::Inert, "First expected Some(10), got Ok(Some(4))"),
        (Seed::Disabled, "First expected Some(10), got Ok(Some(5))"),
        (Seed::Boundary, "Next(12) expected Some(9), got Ok(Some(8))"),
        (Seed::Negative, "Next(9) expected Some(14), got Ok(Some(13))"),
        (Seed::NarrowRank, "First expected Some(10), got Ok(Some(12))"),
        (Seed::Field, "NextField(11) expected Some(9), got Ok(Some(12))"),
        (Seed::Rank, "First expected Some(10), got Ok(Some(12))"),
    ] {
        let result = gated_contract(seed);
        eprintln!("gate or rank seed: {result:?}");
        assert_eq!(result, Err(message.into()));
    }
}

fn flat(buttons: Key) -> Tree {
    let mut tree = Tree { active: Some(1), ..Tree::default() };
    tree.add(1, None, Node::default());
    for key in 2..buttons + 2 {
        tree.add(key, Some(1), control());
    }
    tree
}

#[derive(Clone, Copy)]
enum Close {
    Accept,
    Refuse,
    Abort,
}

#[derive(Clone, Copy)]
enum SheetSeed {
    None,
    Rewrite,
    CopyIndex,
}

fn publish_sheet(
    tree: &mut Tree,
    sheet: Key,
    counts: &Cell<Counts>,
    outcome: Close,
    seed: SheetSeed,
) {
    if !matches!(outcome, Close::Accept) {
        return;
    }
    let mut new = counts.get();
    if matches!(seed, SheetSeed::Rewrite) {
        for item in tree.items.range_mut(2..sheet).map(|(_, item)| item) {
            new.covered_reads += 1;
            item.node.inert = true;
            new.covered_writes += 1;
        }
    }
    if matches!(seed, SheetSeed::CopyIndex) {
        let covered: Vec<_> = tree.items[&1].children.to_vec();
        new.covered_copies += u32::try_from(covered.len()).unwrap();
    }
    tree.active = Some(sheet);
    new.scopes += 1;
    counts.set(new);
}

fn sheet_contract(buttons: Key, seed: SheetSeed) -> Result<(), String> {
    let mut tree = flat(buttons);
    let sheet = buttons + 2;
    tree.add(sheet, None, Node { boundary: true, ..Node::default() });
    tree.add(sheet + 1, Some(sheet), control());

    let counts = Cell::default();
    let before = tree.clone();
    for outcome in [Close::Refuse, Close::Abort] {
        publish_sheet(&mut tree, sheet, &counts, outcome, seed);
        assert!(tree == before);
        assert_eq!(counts.get(), Counts::default());
    }

    let started = Instant::now();
    publish_sheet(&mut tree, sheet, &counts, Close::Accept, seed);
    let result = {
        let mut reader = Reader::new(&tree, &counts);
        reader.covered = Some(1..sheet);
        find(&reader, Query::First, |_| true)
    };
    let measured = counts.get();
    eprintln!("sheet over {buttons}: {measured:?}, {:?}", started.elapsed());
    if (measured.covered_reads, measured.covered_writes, measured.covered_copies) != (0, 0, 0) {
        return Err(format!("covered work over {buttons}: {measured:?}"));
    }
    if (measured.scopes, result) != (1, Ok(Some(mounted(sheet + 1)))) {
        return Err(format!(
            "sheet over {buttons}: expected one scope and landing {}, got {result:?}",
            sheet + 1
        ));
    }
    assert_eq!(measured.prepared, 2, "sheet rank preparation must stay in the active scope");
    assert!(tree.items == before.items);
    let mut cold = before;
    cold.active = Some(sheet);
    assert_eq!(result, find(&Reader::new(&cold, &Cell::default()), Query::First, |_| true));
    Ok(())
}

#[test]
fn sheet_switches_scope_without_covered_work() {
    for count in [8, 512] {
        assert_eq!(sheet_contract(count, SheetSeed::None), Ok(()));
    }
}

#[test]
fn seeded_sheet_rewrites_are_refused() {
    for count in [8, 512] {
        let result = sheet_contract(count, SheetSeed::Rewrite).unwrap_err();
        eprintln!("sheet seed: {result}");
        assert!(result.contains(&format!("covered_reads: {count}, covered_writes: {count}")));
        let result = sheet_contract(count, SheetSeed::CopyIndex).unwrap_err();
        eprintln!("covered index seed: {result}");
        assert!(result.contains(&format!("covered_copies: {count}")));
    }
}

fn move_contract(buttons: Key, seed: Seed, stop_at_first: bool) -> Result<(), String> {
    let tree = flat(buttons);
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    let mut offers = Vec::new();
    let started = Instant::now();
    let mut native = |target| {
        offers.push(key(target));
        target == mounted(5)
    };
    let actual = if stop_at_first {
        find(&reader, Query::Next(2), |_| true).map(|key| key.filter(|&key| native(key)))
    } else {
        find(&reader, Query::Next(2), native)
    };
    let measured = counts.get();
    eprintln!("move among {buttons}: {measured:?}, offers {offers:?}, {:?}", started.elapsed());
    if (actual, offers.as_slice()) != (Ok(Some(mounted(5))), &[3, 4, 5]) {
        return Err(format!("expected offers [3, 4, 5] landing on 5, got {offers:?}"));
    }
    let (depth, edges, ranks) = (1, 6, 0);
    let limit = 4 + depth + 3 * edges + (depth + 3) * ranks;
    if measured.reads > limit {
        return Err(format!("read bound {limit} exceeded by {}", measured.reads));
    }
    Ok(())
}

#[test]
fn two_refused_candidates_continue_to_the_third() {
    for count in [8, 512] {
        assert_eq!(move_contract(count, Seed::None, false), Ok(()));
    }
}

#[test]
fn seeded_early_stop_and_full_walk_are_refused() {
    let early = move_contract(8, Seed::None, true).unwrap_err();
    eprintln!("early-stop seed: {early}");
    assert_eq!(early, "expected offers [3, 4, 5] landing on 5, got [3]");
    let walk = move_contract(512, Seed::Walk, false).unwrap_err();
    eprintln!("full-walk seed: {walk}");
    assert!(walk.starts_with("read bound 23 exceeded"));
}

#[test]
fn missing_and_inactive_current_keys_are_refused() {
    let tree = gated_tree();
    let counts = Cell::default();
    let reader = Reader::new(&tree, &counts);
    for (key, reason) in [(8, ReadError::OutsideScope(8)), (99, ReadError::MissingNode(99))] {
        assert_eq!(find(&reader, Query::Next(key), |_| true), Err(reason));
    }
}

fn generated(seed: u64) -> Tree {
    let mut tree = Tree { active: (!seed.is_multiple_of(19)).then_some(1), ..Tree::default() };
    tree.add(1, None, if seed.is_multiple_of(7) { control() } else { Node::default() });
    let mut state = seed;
    let mut parents = vec![1];
    for ordinal in 0..19 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let bits = state >> 24;
        let key = 40 - ordinal;
        let parent = parents[((bits >> 20) as usize) % parents.len()];
        let node = Node {
            position: None,
            member_of: None,
            structural_children: false,
            children: 0,
            focusable: bits & 1 != 0,
            editable: bits & 2 != 0,
            disabled: bits & 12 == 12,
            aria_disabled: bits & 8 != 0,
            hidden: bits & 48 == 48,
            inert: bits & 448 == 448,
            boundary: bits & 3584 == 3584,
            tab_index: ((bits >> 14) % 5) as i64 - 1,
            nested_ranks: ((bits >> 28) & 7 == 6).then_some(0),
            composite: None,
        };
        tree.add(key, Some(parent), node);
        parents.push(key);
    }
    tree
}

fn expected(tree: &Tree, query: Query) -> Result<Vec<Key>, ReadError> {
    fn reading_order(
        tree: &Tree,
        key: Key,
        root: Key,
        path_inert: bool,
        out: &mut Vec<(Key, bool)>,
    ) {
        let item = &tree.items[&key];
        if item.node.boundary && key != root {
            return;
        }
        let inert = path_inert || item.node.inert;
        out.push((key, inert));
        for &child in &item.children {
            reading_order(tree, child, root, inert, out);
        }
    }

    // HTML first forms a tabindex-ordered list of areas and owners for each
    // scope. It then expands each owner in place with its own ordered list.
    fn ordered_scope(tree: &Tree, owner: Key, rows: &[(Key, bool)], out: &mut Vec<Key>) {
        let belongs = |mut key| {
            while let Some(position) = tree.items[&key].node.position {
                if position.parent == owner {
                    return true;
                }
                key = position.parent;
                if tree.items[&key].node.nested_ranks.is_some() {
                    return false;
                }
            }
            owner == key
        };
        let mut entries: Vec<_> = rows
            .iter()
            .filter_map(|&(key, inert)| {
                let node = tree.items[&key].node;
                let area = suitable(node) && (tree.active == Some(owner) || key != owner);
                let owns = node.nested_ranks.is_some() && key != owner;
                (!inert && node.tab_index >= 0 && (area || owns) && belongs(key)).then_some((
                    key,
                    node.tab_index,
                    area,
                    owns,
                ))
            })
            .collect();
        entries.sort_by_key(|&(_, index, ..)| if index > 0 { index as u64 } else { u64::MAX });
        for (key, _, area, owns) in entries {
            if area {
                out.push(key);
            }
            if owns {
                ordered_scope(tree, key, rows, out);
            }
        }
    }

    fn suitable(node: Node) -> bool {
        let Node {
            position: _,
            member_of: _,
            structural_children: _,
            children: _,
            focusable,
            editable: _,
            disabled,
            aria_disabled: _,
            hidden,
            inert: _,
            boundary: _,
            tab_index,
            nested_ranks: _,
            composite: _,
        } = node;
        focusable && !disabled && !hidden && tab_index >= 0
    }

    let Some(root) = tree.active else { return Ok(vec![]) };
    let mut reading = vec![];
    reading_order(tree, root, root, false, &mut reading);
    let mut tab = vec![];
    ordered_scope(tree, root, &reading, &mut tab);

    let reverse = matches!(query, Query::Last | Query::Previous(_));
    let current = match query {
        Query::First | Query::Last => None,
        Query::Next(key) | Query::NextField(key) | Query::Previous(key) => Some(key),
        Query::Arrow(..) | Query::Home(_) | Query::End(_) => unreachable!("sequential oracle"),
    };
    let mut candidates = match current {
        None => tab,
        Some(key) => match tab.iter().position(|&at| at == key) {
            Some(index) if reverse => tab[..index].to_vec(),
            Some(index) => tab[index + 1..].to_vec(),
            None => {
                let index = reading.iter().position(|&(at, _)| at == key).ok_or_else(|| {
                    if tree.items.contains_key(&key) {
                        ReadError::OutsideScope(key)
                    } else {
                        ReadError::MissingNode(key)
                    }
                })?;
                let part = if reverse { &reading[..index] } else { &reading[index + 1..] };
                part.iter()
                    .filter_map(|&(key, inert)| {
                        (!inert && suitable(tree.items[&key].node)).then_some(key)
                    })
                    .collect()
            }
        },
    };
    if matches!(query, Query::NextField(_)) {
        candidates.retain(|key| tree.items[key].node.editable);
    }
    if reverse {
        candidates.reverse();
    }
    Ok(candidates)
}

#[test]
fn generated_trees_agree_with_the_materialized_order() {
    let mut cases = 0;
    let mut landings = 0;
    let mut scoped_trees = 0;
    for seed in 0..192 {
        let tree = generated(seed);
        scoped_trees +=
            usize::from(tree.items.values().any(|item| item.node.nested_ranks.is_some()));
        let counts = Cell::default();
        let reader = Reader::new(&tree, &counts);
        let queries = [Query::First, Query::Last].into_iter().chain(
            tree.items
                .keys()
                .flat_map(|&key| [Query::Next(key), Query::Previous(key), Query::NextField(key)]),
        );
        for query in queries {
            for allow in [0, 1, 3, 4] {
                cases += 1;
                let mut actual_offers = Vec::new();
                let actual = find(&reader, query, |target| {
                    let key = key(target);
                    actual_offers.push(key);
                    (key + seed) % 4 < allow
                })
                .map(|answer| answer.map(key));
                match expected(&tree, query) {
                    Ok(candidates) => {
                        let accepted = candidates.iter().position(|key| (key + seed) % 4 < allow);
                        let expected_offers =
                            &candidates[..accepted.map_or(candidates.len(), |at| at + 1)];
                        landings += usize::from(accepted.is_some());
                        assert_eq!(
                            actual,
                            Ok(accepted.map(|at| candidates[at])),
                            "tree {seed}, {query:?}, allow {allow}"
                        );
                        if actual_offers != expected_offers {
                            for (key, item) in &tree.items {
                                eprintln!("{key}: {:?}", item.node);
                            }
                            eprintln!("full initial order: {:?}", expected(&tree, Query::First));
                        }
                        assert_eq!(
                            actual_offers, expected_offers,
                            "tree {seed}, {query:?}, allow {allow}"
                        );
                    }
                    Err(error) => assert_eq!(actual, Err(error), "tree {seed}, {query:?}"),
                }
            }
        }
    }
    eprintln!("generated order: {cases} cases, {landings} accepted landings, {scoped_trees} trees with nested scopes");
    assert!(scoped_trees >= 140);
    assert_eq!(cases, 47_616);
    assert!(landings >= 4_000, "only {landings} landed");
}

#[test]
fn each_query_stays_within_its_structural_and_rank_budget() {
    for buttons in [8, 512] {
        let last = buttons + 1;
        let mut ordinary = flat(buttons);
        ordinary.items.get_mut(&4).unwrap().node.editable = true;
        let mut ranked = ordinary.clone();
        ranked.items.get_mut(&2).unwrap().node.tab_index = 1;
        ranked.items.get_mut(&last).unwrap().node.tab_index = 3;

        // Edge counts come from the flat fixture's paths, including the
        // skipped ordinary button between the current and next field.
        for (tree, query, expected, edges, ranks) in [
            (&ordinary, Query::First, 2, 1, 0),
            (&ordinary, Query::Last, last, 1, 0),
            (&ordinary, Query::Previous(last), last - 1, 2, 0),
            (&ordinary, Query::NextField(2), 4, 4, 0),
            (&ranked, Query::First, 2, 0, 1),
            (&ranked, Query::Next(2), last, 0, 1),
            (&ranked, Query::Previous(last), 2, 0, 1),
        ] {
            let counts = Cell::default();
            let reader = Reader::new(tree, &counts);
            let started = Instant::now();
            let mut offers = 0;
            let answer = find(&reader, query, |_| {
                offers += 1;
                true
            });
            let depth = 1;
            let bound = 6 + 2 * depth + 3 * edges + 3 * ranks;
            let reads = counts.get().reads;
            eprintln!(
                "{buttons} retained, {query:?}: {reads}/{bound} reads, {offers} offers, {:?}",
                started.elapsed()
            );
            assert_eq!(answer, Ok(Some(mounted(expected))), "{query:?}");
            assert_eq!(offers, 1, "{query:?}");
            assert!(reads <= bound, "{query:?} read {reads}, bound {bound}");
        }
    }
}

fn retained_after(tree: &mut Tree, size: Key) {
    for key in 100..100 + size {
        tree.add(key, Some(1), control());
    }
}

fn measured_query(
    reader: &Reader<'_>,
    query: Query,
    ceiling: u32,
    land: impl FnMut(Target) -> bool,
) -> Result<Option<Target>, ReadError> {
    let before = reader.counts.get().reads;
    let started = Instant::now();
    let result = find(reader, query, land);
    let reads = reader.counts.get().reads - before;
    eprintln!("{query:?}: {reads}/{ceiling} logical reads, {:?}", started.elapsed());
    assert!(reads <= ceiling, "{query:?} read {reads}, cap {ceiling}");
    result
}

fn toolbar() -> Composite {
    Composite {
        len: 2,
        preferred: Some(0),
        container_entry: false,
        axis: Axis::Both,
        wrap: true,
        ends: true,
        aria_disabled_focusable: true,
    }
}

fn composite_contract(seed: Seed, nested: bool, size: Key) -> Result<(), Query> {
    let mut tree = flat(1);
    tree.add(3, Some(1), Node { composite: Some(toolbar()), ..Node::default() });
    tree.add(4, Some(3), control());
    if nested {
        tree.add(5, Some(3), Node { composite: Some(toolbar()), ..Node::default() });
        tree.add(7, Some(5), control());
        tree.add(8, Some(5), control());
        tree.set_members(5, vec![7, 8]);
    } else {
        tree.add(5, Some(3), control());
    }
    tree.set_members(3, vec![4, 5]);
    tree.add(6, Some(1), control());
    retained_after(&mut tree, size);
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    let inner = if nested { 7 } else { 5 };
    for (query, accept, result) in [
        (Query::Next(4), 6, 6),
        (Query::Next(inner), 6, 6),
        (Query::Previous(inner), 2, 2),
        (Query::Next(2), 4, 4),
        (Query::Next(2), inner, inner),
        (Query::Home(inner), if nested { 8 } else { 4 }, if nested { 8 } else { 4 }),
    ] {
        let mut offered = Vec::new();
        let depth = if nested { 3 } else { 2 };
        let ceiling = match query {
            Query::Home(_) => 5 + depth + 4 * 2,
            _ => 6 + 2 * depth + 3 * 2 + 2 + 4 * 3,
        };
        let answer = measured_query(&reader, query, ceiling, |target| {
            offered.push(key(target));
            key(target) == accept
                || matches!(query, Query::Next(4) | Query::Next(7) | Query::Previous(_))
        });
        if answer != Ok(Some(mounted(result))) || offered.last() != Some(&result) {
            return Err(query);
        }
    }
    Ok(())
}

fn removal_contract(seed: Seed, parents: bool, composite: bool, size: Key) -> Result<(), Query> {
    let mut tree = flat(1);
    let current = 7;
    let parent = if composite { 3 } else { 1 };
    if composite {
        tree.add(3, Some(1), Node { composite: Some(toolbar()), ..Node::default() });
        tree.add(8, Some(3), control());
    }
    let removal = if parents { 10 } else { current };
    if parents {
        tree.add(removal, Some(parent), Node::default());
    }
    tree.add(current, Some(if parents { removal } else { parent }), control());
    if composite {
        tree.add(9, Some(3), control());
        tree.set_members(3, vec![8, current, 9]);
        tree.items.get_mut(&3).unwrap().node.composite.as_mut().unwrap().len = 3;
    }
    tree.add(4, Some(1), control());

    retained_after(&mut tree, size);

    let former = tree.items[&removal].node.position.unwrap();
    let mut parent = tree.items.remove(&former.parent).unwrap();
    assert_eq!(parent.children.remove(former.slot as usize), removal);
    parent.node.children -= 1;
    for (slot, key) in parent.children.iter().copied().enumerate().skip(former.slot as usize) {
        tree.items.get_mut(&key).unwrap().node.position =
            Some(Position { slot: slot as u32, ..former });
    }
    tree.items.insert(former.parent, parent);
    for key in [Some(current), parents.then_some(removal)].into_iter().flatten() {
        assert!(tree.items.remove(&key).is_some());
        tree.removed.insert(key, former);
    }
    if composite {
        tree.set_members(3, vec![8, 9]);
        tree.items.get_mut(&3).unwrap().node.composite.as_mut().unwrap().len = 2;
    }
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    for (query, target) in [(Query::Next(current), 4), (Query::Previous(current), 2)] {
        if measured_query(&reader, query, 6 + 2 * 2 + 3 * 2, |_| true) != Ok(Some(mounted(target)))
        {
            return Err(query);
        }
    }
    Ok(())
}

fn virtual_contract(seed: Seed, retained: bool, preceding: bool, size: Key) -> Result<(), Query> {
    let mut tree = flat(1);
    tree.add(10, Some(1), Node::default());
    let address = Address(10, 24, 1, 5);
    if retained && preceding {
        tree.add(11, Some(10), Node::default());
    }
    tree.add(12, Some(10), Node { editable: true, ..control() });
    if retained && !preceding {
        tree.add(11, Some(10), Node::default());
    }
    if retained {
        tree.items.remove(&11);
        tree.unrealized.insert(11, Child::Unrealized { address, editable: true });
    }
    tree.add(13, Some(1), Node { editable: true, ..control() });
    retained_after(&mut tree, size);
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    let query = if preceding { Query::Previous(12) } else { Query::NextField(12) };
    let target =
        if retained { Target::Realize(address) } else { mounted(if preceding { 2 } else { 13 }) };
    if measured_query(&reader, query, 6 + 2 * 2 + 3 * 4, |_| true) != Ok(Some(target)) {
        return Err(query);
    }
    assert_eq!(
        find(&reader, query, |target| target != Target::Realize(address)),
        Ok(Some(mounted(if preceding { 2 } else { 13 })))
    );
    Ok(())
}

fn nested_contract(seed: Seed, size: Key) -> Result<(), Query> {
    let mut tree = flat(0);
    tree.add(2, Some(1), Node { tab_index: 2, ..control() });
    tree.add(3, Some(1), Node { nested_ranks: Some(0), ..control() });
    tree.add(4, Some(3), Node { tab_index: 1, ..control() });
    tree.add(5, Some(1), control());
    tree.add(30, Some(1), Node { boundary: true, ..Node::default() });
    for id in 100..100 + size {
        tree.add(id, Some(30), Node { tab_index: 1, ..control() });
    }
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    let order = [2, 3, 4, 5];
    for (query, expected) in [
        (Query::First, order.to_vec()),
        (Query::Last, order.into_iter().rev().collect()),
        (Query::Next(3), vec![4, 5]),
        (Query::Previous(3), vec![2]),
        (Query::Next(4), vec![5]),
        (Query::Previous(4), vec![3, 2]),
        (Query::Previous(5), vec![4, 3, 2]),
    ] {
        let mut actual = Vec::new();
        if measured_query(&reader, query, 6 + 2 * 2 + 3 * 14 + 3 * 2 + 4 * 2, |target| {
            actual.push(key(target));
            false
        }) != Ok(None)
            || actual != expected
        {
            return Err(query);
        }
    }
    Ok(())
}

fn inert_contract(seed: Seed) -> Result<(), Query> {
    let mut tree = flat(0);
    tree.add(2, Some(1), control());
    tree.add(3, Some(1), Node { inert: true, ..Node::default() });
    tree.add(4, Some(3), Node { tab_index: 1, ..control() });
    tree.add(5, Some(1), control());
    tree.add(6, Some(1), Node { tab_index: 2, ..control() });
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    for (query, expected) in [(Query::Next(4), 5), (Query::Previous(4), 2)] {
        if find(&reader, query, |_| true) != Ok(Some(mounted(expected))) {
            return Err(query);
        }
    }
    Ok(())
}

fn pruned_contract(seed: Seed) -> Result<(), &'static str> {
    for depth in [8, 64] {
        let mut tree = flat(0);
        tree.add(2, Some(1), Node { inert: true, ..Node::default() });
        for key in 3..depth + 3 {
            tree.add(key, Some(key - 1), Node { tab_index: 1, ..control() });
        }
        tree.add(100, Some(1), control());
        let counts = Cell::default();
        let started = Instant::now();
        let reader = Reader::with_seed(&tree, &counts, seed);
        let prepared = started.elapsed();
        let started = Instant::now();
        let result = find(&reader, Query::First, |_| true);
        let Counts { reads, prepared: visits, .. } = counts.get();
        eprintln!("{depth} inert levels: {visits}/3 preparation visits ({prepared:?}), {reads}/15 query reads ({:?})", started.elapsed());
        if visits > 3 {
            return Err("preparation walked the inert subtree");
        }
        if reads > 15 {
            return Err("query walked the inert subtree");
        }
        assert_eq!(result, Ok(Some(mounted(100))));
    }
    Ok(())
}

fn geometry_contract(seed: Seed) -> Result<(), Query> {
    let mut tree = flat(0);
    tree.add(2, Some(1), control());
    tree.zero_width.insert(2);
    tree.add(3, Some(1), control());
    let counts = Cell::default();
    let reader = Reader::with_seed(&tree, &counts, seed);
    if find(&reader, Query::First, |_| true) != Ok(Some(mounted(2))) {
        return Err(Query::First);
    }
    assert_eq!(
        find(&reader, Query::First, |target| !tree.zero_width.contains(&key(target))),
        Ok(Some(mounted(3)))
    );
    Ok(())
}

#[test]
fn seeded_sparse_query_regressions_are_refused() {
    for size in [8, 64] {
        eprintln!("sparse facts with {size} retained controls");
        for nested in [false, true] {
            assert_eq!(composite_contract(Seed::None, nested, size), Ok(()));
            assert_eq!(composite_contract(Seed::Composite, nested, size), Err(Query::Next(4)));
        }
        for (parents, composite) in [(false, false), (true, false), (false, true)] {
            assert_eq!(removal_contract(Seed::None, parents, composite, size), Ok(()));
            assert_eq!(
                removal_contract(Seed::ForgetRemoval, parents, composite, size),
                Err(Query::Next(7))
            );
        }
        for (retained, preceding) in [(true, false), (false, false), (true, true), (false, true)] {
            assert_eq!(virtual_contract(Seed::None, retained, preceding, size), Ok(()));
        }
        assert_eq!(
            virtual_contract(Seed::SkipVirtual, true, false, size),
            Err(Query::NextField(12))
        );
        assert_eq!(nested_contract(Seed::None, size), Ok(()));
        assert_eq!(nested_contract(Seed::GlobalRanks, size), Err(Query::First));
    }
    assert_eq!(inert_contract(Seed::None), Ok(()));
    assert_eq!(inert_contract(Seed::Inert), Err(Query::Next(4)));
    assert_eq!(pruned_contract(Seed::None), Ok(()));
    assert_eq!(pruned_contract(Seed::PreparePruned), Err("preparation walked the inert subtree"));
    assert_eq!(geometry_contract(Seed::None), Ok(()));
    assert_eq!(geometry_contract(Seed::Geometry), Err(Query::First));
}
