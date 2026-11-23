//! Allocator marks include deaths, reuse and replaced restore pages.
use exact_game_store::*;

fn lifecycle(seed: bool) -> Result<(), &'static str> {
    for rows in [64, 512] {
        let mut s = Store::new(rows, vec![]);
        #[cfg(debug_assertions)]
        if seed {
            s.work().inject(Fault::SkipEntityDeaths);
        }
        let _ = seed;
        let start = s.revision();
        let a = s.spawn(());
        if s.marked_entities(start).collect::<Vec<_>>() != [(a.index, Some(a))] {
            return Err("spawn identity missing");
        }
        let saved = s.capture();
        let before = s.revision();
        s.despawn(a);
        if s.marked_entities(before).collect::<Vec<_>>() != [(a.index, None)] {
            return Err("death missing");
        }
        let dead = s.revision();
        let b = s.spawn(());
        assert_eq!(a.index, b.index);
        assert_ne!(a, b);
        for since in [before, dead] {
            if s.marked_entities(since).collect::<Vec<_>>() != [(b.index, Some(b))] {
                return Err("reuse identity missing");
            }
        }
        assert_eq!(s.marked_entities(s.revision()).count(), 0);
        let since = s.revision();
        s.restore(&saved);
        let marked: Vec<_> = s.marked_entities(since).collect();
        if marked.len() != rows
            || marked[0] != (a.index, Some(a))
            || marked[1..].iter().any(|(_, e)| e.is_some())
        {
            return Err("restore page marks differ");
        }
    }
    Ok(())
}

#[test]
fn allocator_marks_include_spawn_death_reuse_and_restore() {
    lifecycle(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_missing_entity_death_is_refused() {
    assert_eq!(lifecycle(true), Err("death missing"));
}
