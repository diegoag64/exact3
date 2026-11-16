//! The declared rows' runs write programs the compiler accepts, so a
//! language change that refuses what the generator writes fails here
//! instead of leaving a random half that compares almost nothing.

use super::{case, Size};

/// Of each run, how many programs the compiler may refuse: none, the floor
/// the shell census records for its seed (`engine/shell/census.toml`).
const MAY_REFUSE: usize = 0;

/// Programs taken from each run; the hourly suite compiles 2,000 seeds.
const COUNT: u64 = 100;

/// The runs the declared rows make: `shell check`'s random half (seed 7),
/// the default seed of `random`, `lowering` and `types` (1), and
/// `expansion`'s size, without scheduling (seed 1).
fn runs() -> Vec<(&'static str, u64, Size)> {
    let expansion = Size {
        schedule: false,
        ..Size::default()
    };
    vec![
        ("shell random --seed 7", 7, Size::default()),
        ("random, lowering, types --seed 1", 1, Size::default()),
        ("expansion --seed 1", 1, expansion),
    ]
}

/// The seeds of `COUNT` programs from `seed` the compiler refuses, with the
/// refusal.
fn refused(seed: u64, size: &Size) -> Vec<(u64, String)> {
    (seed..seed + COUNT)
        .filter_map(|s| {
            let c = case(s, size);
            contract::compile(&c.source)
                .err()
                .map(|e| (s, e.to_string()))
        })
        .collect()
}

/// Every one of `runs` over its bound, with its first refusal, in one
/// message.
fn over(runs: Vec<(&str, u64, Size)>, fault: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (name, seed, mut size) in runs {
        size.stale_reads = fault;
        let refused = refused(seed, &size);
        println!("{name}: {} of {COUNT} refused", refused.len());
        if refused.len() > MAY_REFUSE {
            let (s, e) = &refused[0];
            out.push(format!(
                "{name}: {} of {COUNT} programs refused by the compiler, bound {MAY_REFUSE}; first, gen-{s}: {e}",
                refused.len()
            ));
        }
    }
    out
}

#[test]
fn the_declared_runs_write_programs_the_compiler_accepts() {
    let over = over(runs(), false);
    assert!(over.is_empty(), "{}", over.join("\n"));
}

/// The seed: the generator writing reads after writes, as before the rule,
/// is refused, naming the rule.
#[test]
fn a_generator_that_reads_after_writing_is_refused() {
    let over = over(runs().into_iter().take(1).collect(), true);
    assert_eq!(over.len(), 1, "{}", over.join("\n"));
    assert!(over[0].contains("analyze-read-after-assign"), "{}", over[0]);
}
