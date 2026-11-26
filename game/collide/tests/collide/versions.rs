//! A heightfield's version: a trigger update knows a field by its grid and its
//! version and reads none of its heights to do so, at any size; a development
//! build reads one window of them an update, in order and round again, and
//! refuses heights that changed under one version, read as values.

use super::heightfield::met;
#[cfg(debug_assertions)]
use super::refused;
use super::Check;
use exact_game_collide::{Changes, Heightfield, Seed};
use exact_game_core::math::Vec3;
use exact_game_core::Entity;
use std::any::Any;
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// What an update keeps of a field it was shown.
type Seen = Option<Rc<dyn Any>>;

/// The owner of every field here.
const OWNER: Entity = Entity {
    index: 7,
    generation: 3,
};

/// The version of every field here.
const VERSION: u64 = 5;

/// The most samples a development update reads of a field it knows.
const WINDOW: u64 = 4096;

/// A field of the cells from `min` to before `max`, at [`VERSION`].
fn field<H: Fn([i32; 2]) -> f32>(
    min: [i32; 2],
    max: [i32; 2],
    height: H,
    seeds: &[Seed],
) -> Heightfield<H> {
    let field = Heightfield::new(OWNER, 1, Vec3::ZERO, 1.0, min, max, height);
    field.versioned(VERSION).seeded(seeds)
}

/// Shows `field` to an update that keeps `seen`: whether it knew the field, or
/// the text of what refused it.
fn show<H: Fn([i32; 2]) -> f32>(field: &Heightfield<H>, seen: &mut Seen) -> Result<bool, String> {
    let shown = catch_unwind(AssertUnwindSafe(|| field.changes(seen, &mut |_, _, _| {})));
    shown.map_err(|why| {
        let text = why.downcast_ref::<&str>().map(|s| s.to_string());
        text.or_else(|| why.downcast_ref::<String>().cloned())
            .unwrap_or_default()
    })
}

/// The samples of a field of `n` by `n` cells, and the windows they make.
fn samples(n: u64) -> (u64, u64) {
    let samples = (n + 1) * (n + 1);
    (samples, samples.div_ceil(WINDOW))
}

/// A field of 64 by 64 cells and one of 512 by 512, each shown again for a
/// round of its windows: the first show reads no sample; each after it reads
/// none in a release build and at most a window in a development one, and the
/// round reads each sample once. Three queries at a point read a few cells.
fn reads(seeds: &[Seed]) -> Check {
    for n in [64, 512] {
        let calls = Cell::new(0u64);
        let counted = |_: [i32; 2]| {
            calls.set(calls.get() + 1);
            0.0
        };
        let mut field = field([0, 0], [n, n], counted, seeds);
        field.owner = Entity::default();
        let (samples, windows) = samples(n as u64);
        let mut seen = None;
        let first = show(&field, &mut seen)?;
        let looked = calls.replace(0);
        ensure!(
            !first && looked == 0,
            "a field of {n} by {n} cells, first shown, was known {first} and read {looked} samples"
        );
        let mut round = 0;
        for k in 0..windows {
            let known = show(&field, &mut seen)?;
            let read = calls.replace(0);
            round += read;
            let most = if cfg!(debug_assertions) { WINDOW } else { 0 };
            ensure!(
                known && read <= most,
                "a field of {n} by {n} cells, shown again at update {k}, was known {known} and \
                 read {read} samples, past {most}"
            );
        }
        let whole = if cfg!(debug_assertions) { samples } else { 0 };
        ensure!(
            round == whole,
            "a round of {windows} updates of a field of {n} by {n} cells read {round} samples, \
             not {whole}"
        );
        let found = met(&field, 0.5, 0.25)?;
        ensure!(
            calls.get() <= 48 && found == [true; 3],
            "three queries that met {found:?} read {} samples",
            calls.get()
        );
    }
    Ok(())
}

#[test]
fn a_known_heightfield_is_read_a_window_at_a_time_and_never_in_release() {
    reads(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_audit_that_reads_the_whole_field_is_refused() {
    refused(reads(&[Seed::Unwindowed]), "past 4096");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_audit_that_stays_on_one_window_is_refused() {
    refused(reads(&[Seed::WindowStill]), "not 4225");
}

/// A field of 64 by 64 cells and one of 512 by 512, known for a round of its
/// windows, then replaced by one that differs at its last sample under the
/// same version: a development build refuses the replacement within a round,
/// naming the owner, the version and the fix.
#[cfg(debug_assertions)]
fn audited(seeds: &[Seed]) -> Check {
    for n in [64, 512] {
        let (_, windows) = samples(n as u64);
        let flat = field([0, 0], [n, n], |_| 0.0, seeds);
        let raised = field([0, 0], [n, n], |c| f32::from(u8::from(c == [n, n])), seeds);
        let mut seen = None;
        for _ in 0..=windows {
            show(&flat, &mut seen)?;
        }
        let refusal = (1..=windows).find_map(|k| show(&raised, &mut seen).err().map(|e| (k, e)));
        let (k, why) = refusal.ok_or(format!(
            "a field of {n} by {n} cells replaced under its version was not refused within \
             {windows} updates"
        ))?;
        let want = "the heightfield of 7v3 has other heights under its version 5; change a \
                    heightfield's version whenever its heights change";
        ensure!(
            why == want,
            "a field of {n} by {n} cells replaced under its version was refused at update {k} \
             with {why}"
        );
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_heightfield_replaced_under_its_version_is_refused_in_development() {
    audited(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_heightfield_left_unaudited_is_refused() {
    refused(
        audited(&[Seed::Unaudited]),
        "was not refused within 2 updates",
    );
}

/// A field of 2049 by 2049 samples, and one of every cell of the `i32` plane,
/// shown three times: known after the first, and nothing panics.
fn large(seeds: &[Seed]) -> Check {
    let flat = |_: [i32; 2]| 0.0;
    let cases = [([0, 0], [2048, 2048]), ([i32::MIN; 2], [i32::MAX; 2])];
    for (min, max) in cases {
        let field = field(min, max, flat, seeds);
        let mut seen = None;
        let known = [(); 3].map(|_| show(&field, &mut seen));
        ensure!(
            known == [Ok(false), Ok(true), Ok(true)],
            "the cells from {min:?} to before {max:?}, shown three times: {known:?}"
        );
    }
    Ok(())
}

#[test]
fn a_heightfield_of_any_size_is_shown_to_a_trigger_update() {
    large(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_samples_counted_in_64_bits_are_refused() {
    refused(large(&[Seed::SamplesNarrowed]), "multiply with overflow");
}

/// Negative zero for zero, and one NaN for another, at one sample under one
/// version: a development build reads them as the same heights. `case` is 0 for
/// the zeros and 1 for the NaNs.
fn values(case: usize, seeds: &[Seed]) -> Check {
    let pairs = [
        [0.0f32.to_bits(), (-0.0f32).to_bits()],
        [0x7fc0_0000, 0xff80_0001],
    ];
    let bits = Cell::new(pairs[case][0]);
    let height = |c: [i32; 2]| match c == [1, 1] {
        true => f32::from_bits(bits.get()),
        false => 2.0,
    };
    let field = field([0, 0], [2, 2], height, seeds);
    let mut seen = None;
    let first = [show(&field, &mut seen), show(&field, &mut seen)];
    bits.set(pairs[case][1]);
    let then = show(&field, &mut seen);
    ensure!(
        first == [Ok(false), Ok(true)] && then == Ok(true),
        "a height of bits {:#x} read again as {:#x}: {first:?}, then {then:?}",
        pairs[case][0],
        pairs[case][1]
    );
    Ok(())
}

#[test]
fn a_height_is_read_as_its_value() {
    values(0, &[]).unwrap();
    values(1, &[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_zeros_read_by_their_bits_are_refused() {
    refused(values(0, &[Seed::BitsDigested]), "other heights");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_nans_read_by_their_bits_are_refused() {
    refused(values(1, &[Seed::BitsDigested]), "other heights");
}

/// A field with no cells along one axis, across the whole of the other, shown
/// three times: known after the first, and no sample read.
fn empty(seeds: &[Seed]) -> Check {
    let calls = Cell::new(0u64);
    let counted = |_: [i32; 2]| {
        calls.set(calls.get() + 1);
        0.0
    };
    for (min, max) in [
        ([0, i32::MIN], [0, i32::MAX]),
        ([i32::MIN, 0], [i32::MAX, 0]),
    ] {
        let field = field(min, max, &counted, seeds);
        let mut seen = None;
        let known = [(); 3].map(|_| show(&field, &mut seen));
        let read = calls.replace(0);
        ensure!(
            known == [Ok(false), Ok(true), Ok(true)] && read == 0,
            "the cells from {min:?} to before {max:?}, shown three times: {known:?}, reading \
             {read} samples"
        );
    }
    Ok(())
}

#[test]
fn a_heightfield_with_no_cells_reads_no_sample() {
    empty(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_samples_read_of_a_field_with_no_cells_are_refused() {
    refused(empty(&[Seed::EmptyRead]), "reading 8192 samples");
}

/// What a trigger update shown a heightfield it knows costs, by its cells: the
/// best of 40 runs of 1,000 shows each.
#[test]
#[ignore]
fn what_a_trigger_update_shown_a_known_heightfield_costs() {
    for n in [64, 512] {
        let field = field([0, 0], [n, n], |_| 0.0, &[]);
        let mut seen = None;
        let _ = field.changes(&mut seen, &mut |_, _, _| {});
        let mut best = f64::MAX;
        for _ in 0..40 {
            let at = std::time::Instant::now();
            for _ in 0..1000 {
                std::hint::black_box(field.changes(&mut seen, &mut |_, _, _| {}));
            }
            best = best.min(at.elapsed().as_secs_f64() / 1000.0);
        }
        println!(
            "{n} by {n} cells: {:.1} ns a show at best of 40",
            best * 1e9
        );
    }
}
