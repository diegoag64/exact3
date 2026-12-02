//! Full batches use chunk endpoints; partial batches still select exact entries.
use super::*;

fn check(size: u32, seed: bool) -> Result<(), String> {
    let owner = |i| {
        Owner::Entity(exact_game_core::Entity {
            index: i,
            generation: 0,
        })
    };
    let chunks = (0..size / CHUNK)
        .map(|c| Chunk {
            id: c,
            entries: (c * CHUNK..(c + 1) * CHUNK)
                .map(|i| Entry((i as u64 / 2, owner(i), 0), i))
                .collect(),
        })
        .collect();
    let list = List {
        chunks,
        len: size,
        #[cfg(debug_assertions)]
        directory_moves: 0,
        search_full_chunks: seed,
        #[cfg(debug_assertions)]
        span_searches: Default::default(),
        #[cfg(debug_assertions)]
        planning_steps: Default::default(),
    };
    let spans = list.spans(&(0..u64::MAX));
    if spans.iter().map(|(a, b)| b - a).sum::<u32>() != size {
        return Err("full batch lost entries".into());
    }
    #[cfg(debug_assertions)]
    if list.span_searches.get() != 0 {
        return Err(format!(
            "full chunk searched {} entries",
            list.span_searches.get()
        ));
    }
    for keys in [
        0..1,
        1..1,
        255..257,
        257..size as u64,
        size as u64..u64::MAX,
    ] {
        let got: Vec<_> = list
            .spans(&keys)
            .into_iter()
            .flat_map(|(a, b)| a..b)
            .collect();
        let expected: Vec<_> = (0..size)
            .filter(|i| keys.contains(&(*i as u64 / 2)))
            .collect();
        if got != expected {
            return Err("partial batch changed its entries".into());
        }
    }
    Ok(())
}
#[test]
fn complete_and_partial_chunks_preserve_the_exact_order() {
    for n in [1024, 8192] {
        check(n, false).unwrap();
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_full_chunk_search_is_refused() {
    for n in [1024, 8192] {
        let error = check(n, true).unwrap_err();
        assert!(error.contains("full chunk searched"));
        eprintln!("refused N={n}: {error}");
    }
}
