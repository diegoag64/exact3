//! The blocking subset of the sequence matrix (`tests/continuation.rs` runs
//! the whole of it hourly): the tier's `BLOCKING` sequence, saved and loaded
//! at every position and compared over two closing steps.
use crate::fallback_tests::common;
use crate::*;
#[path = "../../../2d/tests/shared/cursor.rs"]
mod cursor;
#[allow(dead_code)]
#[path = "../common/tier.rs"]
mod edit_tier;
#[allow(dead_code)]
#[path = "../../../2d/tests/shared/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "../../../2d/tests/shared/sequences.rs"]
mod sequences;

#[test]
fn the_blocking_sequence_continues_alike() {
    let found = sequences::blocking();
    assert!(found.is_empty(), "{} cases differ", found.len());
}

type NamedSeed = (&'static str, fn(&mut World));

fn arm(w: &mut World, seed: u8) {
    w.capability_mut::<Physics3D>().state.0.drop_seed = seed;
}

/// The sequences the seeds run, asleep and awake: an edit of a body and of a
/// joint, and the removal of a support, whose contact a step alone then ends.
fn seeded_cases() -> Vec<(fixture::Edit, fixture::Edit, bool)> {
    let mut cases = Vec::new();
    let pairs = [
        ("velocity", "joint_length"),
        ("body_mass", "remove_joint"),
        ("remove_body", "velocity"),
    ];
    for (a, b) in pairs {
        let (first, second, _) = sequences::named(a, b).unwrap();
        cases.extend([(first, second, true), (first, second, false)]);
    }
    cases
}

/// Seeds: a mark repair that drops one marked proxy, one marked incidence or
/// one marked joint is refused by the comparison, on the restore over an edit
/// ("restored") and, where the restore marks such a row, over a step alone
/// ("rewound"). A step alone marks no joint row, so the joint seed is read on
/// the restore over an edit.
#[test]
#[ignore = "the seeded matrix runs hourly"]
fn seeded_mark_repairs_are_refused() {
    let seeds: [NamedSeed; 3] = [
        ("proxy", |w| arm(w, 1)),
        ("incidence", |w| arm(w, 2)),
        ("joint", |w| arm(w, 3)),
    ];
    let cases = seeded_cases();
    let clean = sequences::run(&cases, sequences::Seed::None, 8);
    sequences::report(&clean);
    assert!(clean.is_empty(), "the unseeded cases differ");
    let mut refused = Vec::new();
    for (name, seed) in seeds {
        let found = sequences::run(&cases, sequences::Seed::Arm(seed), 8);
        let on = |path: &str| found.iter().filter(|d| d.path == path).count();
        let (changed, quiet) = (on("restored"), on("rewound"));
        let first = found.first().map(|d| d.what.clone()).unwrap_or_default();
        println!("{name}: changed restore {changed} cases, quiet restore {quiet}; first: {first}");
        if changed == 0 {
            refused.push(format!(
                "a repair that drops a marked {name} continues alike"
            ));
        }
        if quiet == 0 && name != "joint" {
            refused.push(format!(
                "a quiet repair that drops a marked {name} continues alike"
            ));
        }
        assert!(found
            .iter()
            .all(|d| d.path == "restored" || d.path == "rewound"));
    }
    assert!(refused.is_empty(), "{refused:?}");
}

/// Seeds: a cold walk that lists by the envelope the index retained (1), and
/// one that keeps its list after a listed proxy is removed (2), each refused
/// by the cursor comparison.
#[test]
#[ignore = "the seeded cursor comparison runs hourly"]
fn seeded_cold_walks_are_refused() {
    let seeds: [NamedSeed; 2] = [
        ("retained envelope", |w| {
            w.capability_mut::<Physics3D>().state.0.cold_seed = 1
        }),
        ("kept list", |w| {
            w.capability_mut::<Physics3D>().state.0.cold_seed = 2
        }),
    ];
    for (name, arm) in seeds {
        let found = cursor::check(Some(arm));
        println!("{name}: {} continuations differ", found.len());
        assert!(
            !found.is_empty(),
            "a cold walk with the {name} seed continues alike"
        );
    }
}
