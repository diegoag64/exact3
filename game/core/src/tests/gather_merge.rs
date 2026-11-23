//! Union work includes visits, copies and comparisons, including empty columns.
#![cfg(debug_assertions)]
use super::*;

fn cell(size: u32, empty: bool, fault: Option<PresentFault>) -> Result<(), String> {
    let columns: Vec<Vec<u32>> = if empty {
        std::iter::once((0..size).collect())
            .chain((1..size * 8).map(|_| vec![]))
            .collect()
    } else {
        (0..size).map(|i| vec![i]).collect()
    };
    let members: Vec<u32> = (0..size).collect();
    let scopes = Scopes::default();
    fault.into_iter().for_each(|f| scopes.inject(f));
    let mut scratch = Scratch {
        members: members.clone(),
        ..Default::default()
    };
    gather_marks(
        columns.iter().map(|c| c.iter().copied()),
        &mut scratch,
        &scopes,
    );
    let got = scratch.dirty;
    if got != members {
        return Err("union lost an index or its order".into());
    }
    let w = scopes.work();
    let bound = 6 * (2 * size as u64 + columns.len() as u64);
    println!(
        "columns={}, marks={size}, empty={empty}: {w:?}; bound={bound}",
        columns.len()
    );
    accepted(w, size as u64, bound)
}

fn law(fault: Option<PresentFault>) -> Result<(), String> {
    for size in [32, 256] {
        for empty in [false, true] {
            cell(size, empty, fault)?;
        }
    }
    Ok(())
}

#[test]
fn disjoint_marks_and_empty_columns_have_linear_union_work() {
    law(None).unwrap();
}

#[test]
fn seeded_pairwise_union_is_refused() {
    for size in [32, 256] {
        for empty in [false, true] {
            let found = cell(size, empty, Some(PresentFault::PairwiseUnion)).unwrap_err();
            assert!(found.contains("union work"), "{found}");
            println!("{found}");
        }
    }
}

fn accepted(w: PresentWork, marks: u64, bound: u64) -> Result<(), String> {
    if w.copied < 2 * marks {
        return Err(format!("union tail copies missing: {w:?}"));
    }
    let total = w.visited + w.copied + w.comparisons;
    if total > bound {
        return Err(format!("union work {total} exceeds {bound}"));
    }
    Ok(())
}

#[test]
fn seeded_tail_copy_undercount_is_refused() {
    for size in [32, 256] {
        for fault in [None, Some(PresentFault::SkipTailCount)] {
            let scopes = Scopes::default();
            fault.into_iter().for_each(|f| scopes.inject(f));
            let members: Vec<u32> = (0..size).collect();
            let mut scratch = Scratch {
                members: members.clone(),
                ..Default::default()
            };
            gather_marks([members.iter().copied()].into_iter(), &mut scratch, &scopes);
            let got = scratch.dirty;
            assert_eq!(got, members);
            let found = accepted(scopes.work(), size as u64, 6 * (2 * size as u64 + 1));
            if fault.is_none() {
                found.unwrap();
            } else {
                let why = found.unwrap_err();
                assert!(why.contains("tail copies missing"), "{why}");
                println!("{why}");
            }
        }
    }
}

#[test]
fn scratch_capacity_follows_held_members_not_entity_indexes() {
    for size in [32, 256] {
        let mut scratch = Scratch::default();
        let scopes = Scopes::default();
        for pass in 0..4 {
            let count = if pass % 2 == 0 { size } else { size / 2 };
            scratch.members.clear();
            scratch.members.extend((0..count).map(|i| 64_000 + i * 64));
            let marks = scratch.members.clone();
            let before = scratch.capacity();
            gather_marks([marks.iter().copied()].into_iter(), &mut scratch, &scopes);
            assert_eq!(scratch.dirty, marks);
            assert!(scratch.capacity() <= 6 * size as usize + 64);
            if pass > 0 {
                assert_eq!(scratch.capacity(), before);
            }
        }
    }
}
