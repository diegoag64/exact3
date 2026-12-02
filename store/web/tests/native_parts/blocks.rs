use super::*;

fn fill(limit: usize, cache_limit: usize) -> Result<isize, String> {
    let (_, allocated, _) = crate::measure::measured(0, || {
        let mut cache = Blocks {
            limit: cache_limit,
            ..Blocks::default()
        };
        for at in 0..(limit as u64 / 32) {
            cache.insert((1, at), &[0]);
        }
    });
    assert_eq!(allocated.bytes, 0, "the measured cache leaked");
    let peak = allocated.peak;
    if peak as usize > limit {
        return Err(format!(
            "memory held {peak} B exceeds the {limit} B cache bound"
        ));
    }
    Ok(peak)
}

#[test]
fn tiny_blocks_hold_at_most_the_cache_budget_in_allocations() {
    for limit in [BLOCK_CACHE / 8, BLOCK_CACHE] {
        let kept = fill(limit, limit).unwrap();
        let refusal = fill(limit, usize::MAX).unwrap_err();
        assert!(refusal.contains("exceeds the"), "{refusal}");
        println!("{limit} B budget: measured peak {kept} B; unbounded seed: {refusal}");
    }
}

#[test]
fn an_inline_block_keeps_the_space_for_its_age_and_bytes() {
    assert_eq!(size_of::<Held>(), size_of::<(u64, Box<[u8]>)>());
}

#[test]
fn pointer_entries_fit_the_cache_budget_in_live_allocations() {
    let mut filter = Default::default();
    let (bytes, entry) = crate::run::pointer_hits::block(&mut filter);
    for limit in [BLOCK_CACHE / 8, BLOCK_CACHE] {
        for bounded in [true, false] {
            let ((), allocated, _) = crate::measure::measured(0, || {
                let mut cache = Blocks {
                    limit: if bounded { limit } else { usize::MAX },
                    ..Blocks::default()
                };
                for at in 0..(limit / 64) as u64 {
                    cache.insert((1, at), &bytes);
                    cache.checked((1, at), &entry);
                    if at == 0 {
                        assert!(matches!(cache.held[&(1, at)].data, Data::Pointers(_)));
                    }
                }
                assert_eq!(
                    cache.charged,
                    cache.held.values().map(|e| e.data.charge()).sum::<usize>()
                );
            });
            assert_eq!(allocated.bytes, 0);
            assert_eq!((allocated.peak as usize) <= limit, bounded);
            println!(
                "budget {limit} B, bounded {bounded}, actual peak {} B",
                allocated.peak
            );
        }
    }
}

#[test]
fn a_pointer_hit_requires_the_named_place_length_and_a_live_file() {
    let mut filter = Default::default();
    let (bytes, entry) = crate::run::pointer_hits::block(&mut filter);
    let mut cache = Blocks::default();
    let end = entry.offset + bytes.len() as u64;
    let part = (1, 42, end);
    let place = (1, 42 + entry.offset);
    cache.insert(place, &bytes);
    let raw = cache.charged;
    let shorter = crate::run::pointer_hits::shorter(&entry);
    cache.checked(place, &shorter);
    assert_eq!(cache.charged, raw);
    cache.checked(place, &entry);
    assert_eq!(cache.charged - raw, allocated(size_of::<Checked>()));
    let run = crate::run::pointer_hits::run();
    let stale = crate::run::pointer_hits::wrong_sum(&entry);
    for (p, leaf, next, found) in [
        (part, &entry, None, true),
        ((2, 42, end), &entry, None, false),
        ((1, 43, end), &entry, None, false),
        (part, &shorter, None, false),
        (part, &stale, None, false),
        (part, &entry, Some(b"b".as_slice()), false),
    ] {
        let mut delivered = false;
        assert_eq!(
            cache.with_pointers(p, &run, leaf, next, || Ok(()), |_, _| delivered = true),
            Ok(found)
        );
        assert_eq!(delivered, found);
    }
    assert_eq!(
        cache.with_pointers(
            (1, 42, end - 1),
            &run,
            &entry,
            None,
            || Ok(()),
            |_, _| panic!("the block extends past the part")
        ),
        Err(Refusal::ShortRead)
    );
    assert!(cache
        .with_pointers(
            part,
            &run,
            &entry,
            None,
            || Err(Refusal::ShortRead),
            |_, _| panic!("the file was refused")
        )
        .is_err());
}

#[test]
fn checked_positions_never_displace_a_block_that_fits_in_raw_form() {
    let mut filter = Default::default();
    let (bytes, entry) = crate::run::pointer_hits::block(&mut filter);
    const ROWS: u64 = 25;
    let limit = ROOTS + ROWS as usize * (allocated(bytes.len()) + ENTRY);
    let mut raw = Blocks {
        limit,
        ..Blocks::default()
    };
    let mut checked = Blocks {
        limit,
        ..Blocks::default()
    };
    let mut out = vec![0; bytes.len()];
    for at in 0..2 * ROWS {
        let place = (1, at);
        raw.insert(place, &bytes);
        checked.insert(place, &bytes);
        checked.checked(place, &entry);
        for offset in (0..=at).rev() {
            let other = (1, offset);
            let held = raw.get(other, &mut out, || Ok(())).unwrap();
            assert_eq!(
                checked.get(other, &mut out, || Ok(())).unwrap(),
                held,
                "position {offset} after {at}"
            );
        }
    }
}

#[test]
fn remembering_positions_leaves_space_for_a_full_block() {
    let mut filter = Default::default();
    let (bytes, entry) = crate::run::pointer_hits::block(&mut filter);
    let cost = ROOTS + allocated(bytes.len()) + ENTRY + CHECKED + allocated(LONGEST) + ENTRY;
    for limit in [cost - 1, cost] {
        let mut cache = Blocks {
            limit,
            ..Blocks::default()
        };
        cache.insert((1, 42), &bytes);
        cache.checked((1, 42), &entry);
        assert_eq!(cache.layouts, usize::from(limit == cost));
    }
}
