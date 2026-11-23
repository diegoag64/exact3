//! Check 8: two runs of the fixed script hash alike at every tick; a run
//! restored from a checkpoint at tick 300, and one loaded from a save there,
//! continue to the same hashes; and the script's digest is pinned, and agrees
//! natively and as wasm32 (`scripts/three-architectures` reads the pin here).

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, text, Check};
use exact_game_core::*;
use exact_game_physics_kinematic::Seed;

#[path = "../common/script.rs"]
mod script;

const PINNED_DIGEST: u64 = 0xfb51_2221_ce22_3712;

fn hashes(sim: &mut Sim, ticks: u64) -> Vec<u64> {
    (0..ticks)
        .map(|_| {
            sim.step(1);
            sim.hash()
        })
        .collect()
}

fn runs(seeds: &[Seed]) -> Check {
    let mut a = Sim::new::<script::Crowd>((), 7, Identity::default()).map_err(text)?;
    let first = hashes(&mut a, script::TICKS);
    let mut b = Sim::new::<script::Crowd>((), 7, Identity::default()).map_err(text)?;
    inject(&mut b, seeds, &[]);
    b.hold_confirmation();
    let second = hashes(&mut b, 300);
    ensure!(
        second == first[..300],
        "a second run's hashes differ before tick 300"
    );
    let checkpoint = b.checkpoint();
    let mut loaded = Sim::load::<script::Crowd>(&b.save()).map_err(text)?;
    inject(&mut loaded, seeds, &[]);
    let _ = hashes(&mut b, 50);
    b.restore(&checkpoint).map_err(text)?;
    for (sim, what) in [(&mut b, "restored"), (&mut loaded, "loaded")] {
        let rest = hashes(sim, script::TICKS - 300);
        let at = rest.iter().zip(&first[300..]).position(|(x, y)| x != y);
        ensure!(
            at.is_none(),
            "a run {what} at tick 300 first differs at tick {}",
            300 + at.unwrap_or(0) + 1
        );
    }
    Ok(())
}

#[test]
fn two_runs_and_a_restored_one_hash_alike_at_every_tick() {
    runs(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_what_touched_kept_outside_saved_state_is_refused() {
    refused(runs(&[Seed::TouchingOutsideSaved]), "first differs");
}

#[test]
fn the_scripts_digest_is_pinned() {
    let digest = script::digest();
    assert_eq!(
        digest, PINNED_DIGEST,
        "the script's digest is {digest:#018x}"
    );
}

/// The script does what it is for: its characters stand and walk, none ends
/// inside a collider, and its sensors report contacts.
#[test]
fn the_script_walks_and_triggers() {
    use exact_game_collide::{self as collide, Cast, Filter, Shape};
    use exact_game_core::math::{Pose, Vec3};
    use exact_game_physics_kinematic::{Character, Touching};
    let mut sim = Sim::new::<script::Crowd>((), 7, Identity::default()).unwrap();
    let mut touching = 0;
    let start: Vec<Vec3> = sim.edit(|w| {
        w.query::<(&Character, &Transform)>()
            .iter()
            .map(|(_, (_, t))| t.0.translation)
            .collect()
    });
    for _ in 0..script::TICKS {
        sim.step(1);
        touching += sim.edit(|w| w.resource::<Touching>().pairs().len());
    }
    sim.edit(|w| {
        let walkers: Vec<(Entity, Vec3)> = w
            .query::<(&Character, &Transform)>()
            .iter()
            .map(|(e, (_, t))| (e, t.0.translation))
            .collect();
        let view = collide::of(w);
        let mut far = 0;
        for (i, (e, at)) in walkers.iter().enumerate() {
            assert!(at.y > 0.85, "{e} fell to {at:?}");
            far += usize::from((*at - start[i]).length() > 2.0);
            let cast = Cast {
                shape: Shape::Capsule {
                    radius: 0.4,
                    half_height: 0.5,
                },
                pose: Pose {
                    translation: *at,
                    ..Pose::IDENTITY
                },
                motion: Vec3::ZERO,
                filter: Filter::layers(3).except(*e),
            };
            let inside = view.sweep_all(&cast);
            assert!(
                inside.iter().all(|h| h.depth < 0.01),
                "{e} at {at:?} is inside {inside:?}"
            );
        }
        eprintln!("{far} of 50 walked away; {touching} rows of touching over the run");
        assert!(
            far > 40 && touching > 600,
            "the script exercised too little"
        );
    });
}
