//! Check 5: the index is never in a save or a hash.

use super::history::{drift_setup, drift_tick, moving, Asking, Drifting};
use super::*;

/// [`Asking`]'s world, never asked.
struct Silent;

impl Game for Silent {
    type Args = Drifting;
    fn registration() -> Registration {
        Asking::registration()
    }
    fn setup(w: &mut World, d: &Drifting) {
        drift_setup(w, d);
    }
    fn tick(w: &mut World, _: &Input, d: &Drifting) {
        drift_tick(w, d);
    }
}

/// [`Silent`]'s world, without the index registered.
struct Bare;

impl Game for Bare {
    type Args = Drifting;
    fn registration() -> Registration {
        Registration::new().list(moving::list())
    }
    fn setup(w: &mut World, d: &Drifting) {
        drift_setup(w, d);
    }
    fn tick(w: &mut World, _: &Input, d: &Drifting) {
        drift_tick(w, d);
    }
}

/// Runs two simulations side by side, asking the first between ticks too, and
/// compares their hashes and save bytes after setup and after every tick.
fn alike(a: &mut Sim, b: &mut Sim, d: &Drifting, ask: bool, what: &str) -> Check {
    for t in 0..12 {
        if ask {
            a.edit(|w| drop(super::history::survey(w, d)));
        }
        ensure!(a.hash() == b.hash(), "the hashes {what} differ at tick {t}");
        ensure!(a.save() == b.save(), "the saves {what} differ at tick {t}");
        a.step(1);
        b.step(1);
    }
    Ok(())
}

/// A world asked in its ticks and between them, and the same world never asked,
/// hash and save alike at every tick.
fn asked_or_not(seeds: &[Seed]) -> Check {
    let d = Drifting::new(1_000, true, true);
    let mut asked = Sim::new::<Asking>(d, 4, Identity::default()).map_err(text)?;
    inject(&mut asked, seeds);
    let mut silent = Sim::new::<Silent>(d, 4, Identity::default()).map_err(text)?;
    alike(
        &mut asked,
        &mut silent,
        &d,
        true,
        "of a world asked and one never asked",
    )
}

#[test]
fn asking_changes_no_hash_and_no_save() {
    asked_or_not(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_index_in_the_save_is_refused() {
    refused(
        asked_or_not(&[Seed::SavesIndex]),
        "of a world asked and one never asked differ",
    );
}

/// [`Bare`]'s world with the index's components registered, and not the index.
struct Listed;

impl Game for Listed {
    type Args = Drifting;
    fn registration() -> Registration {
        Registration::new()
            .list(moving::list())
            .list(spatial::list())
    }
    fn setup(w: &mut World, d: &Drifting) {
        drift_setup(w, d);
    }
    fn tick(w: &mut World, _: &Input, d: &Drifting) {
        drift_tick(w, d);
    }
}

/// A world with no extent, with the index registered and asked, hashes as the
/// same world without the index, and saves as the same world with the index's
/// components and without the index: the index adds nothing to either. A save
/// lists the components a game registers, whether or not a row holds one, so
/// the save of a world without them lists two fewer.
fn registered_or_not(seeds: &[Seed]) -> Check {
    let d = Drifting::new(1_000, true, false);
    let mut asked = Sim::new::<Asking>(d, 4, Identity::default()).map_err(text)?;
    inject(&mut asked, seeds);
    let mut bare = Sim::new::<Bare>(d, 4, Identity::default()).map_err(text)?;
    let mut listed = Sim::new::<Listed>(d, 4, Identity::default()).map_err(text)?;
    for t in 0..12 {
        asked.edit(|w| drop(super::history::survey(w, &d)));
        ensure!(
            asked.hash() == bare.hash(),
            "the hashes of a world with the index and one without differ at tick {t}"
        );
        ensure!(
            asked.save() == listed.save(),
            "the saves of a world with the index and one with its components alone differ at tick {t}"
        );
        for sim in [&mut asked, &mut bare, &mut listed] {
            sim.step(1);
        }
    }
    Ok(())
}

#[test]
fn registering_the_index_changes_no_hash_and_no_save() {
    registered_or_not(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_index_in_the_save_of_a_world_without_one_is_refused() {
    refused(
        registered_or_not(&[Seed::SavesIndex]),
        "the hashes of a world with the index and one without differ",
    );
}
