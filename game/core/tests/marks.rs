//! A present reads the marks of the rows that changed, not every mark of each
//! page they are on (LLP 1183 §8, LLP 1177.010 W10). Changes spread one in a
//! hundred mark every page; a page keeps a bit for each row marked since about
//! the last present, so the reader probes those rows' marks alone.
//!
//! The law, stated before the run, at 8,000 and 64,000 entities, one in a hundred
//! of them changed each tick and a different hundredth each tick: a present
//! probes at most `4 k` row marks for `k` rows changed (each changed row of this
//! tick and of the last, in the members' column and in the column the scopes
//! read), and its look rows are the `k` changed.

use exact_game_core::*;

/// An entity's number.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Id(pub u32);

/// A tint the tick changes.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Tone(pub u32);

/// What a scope over `Tone` draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade(pub u32);

components! {
    saved: [Id, Tone],
    looks: [Shade],
}

/// `n` entities; each tick retints those whose `Id` is the tick modulo 100.
struct Spread;

impl Game for Spread {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for i in 0..*n {
            w.spawn((Id(i), Tone(0)));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &u32) {
        let at = (w.tick().0 % 100) as u32;
        w.query::<(&Id, &mut Tone)>().for_each(|(id, mut tone)| {
            if id.0 % 100 == at {
                tone.0 += 1;
            }
        });
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Tone>(w, |_, tone, out| {
            out.look(Shade(tone.0));
        });
    }
}

/// The row marks one tick's present probed, and the look rows it changed.
#[cfg(debug_assertions)]
fn probed(n: u32, fault: Option<Fault>) -> (u64, u64) {
    let mut sim = Sim::new::<Spread>(n, 1, Identity::default()).unwrap();
    fault.into_iter().for_each(|f| sim.inject(f));
    sim.advance(3, &Settings::default());
    sim.step(1);
    sim.reset_counters();
    let report = sim.present(&Settings::default());
    (sim.present_work().row_probes, report.changed)
}

#[cfg(debug_assertions)]
fn law(fault: Option<Fault>) -> Result<(), String> {
    if !Counters::COUNTED {
        return Ok(());
    }
    for n in [8_000u32, 64_000] {
        let k = u64::from(n / 100);
        let (probes, changed) = probed(n, fault);
        if changed != k || probes > 4 * k {
            return Err(format!(
                "{n} entities, {k} changed: {probes} row marks probed and {changed} rows \
                 changed; the law is at most {} and {k}",
                4 * k
            ));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_present_probes_the_marks_of_the_rows_that_changed() {
    law(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_reader_that_probes_every_mark_of_a_page_is_refused() {
    let found = law(Some(Fault::ProbeEveryMark)).expect_err("the law passed the seed");
    assert!(
        found.contains("8000 entities, 80 changed: 8192 row marks probed"),
        "refused, but not by the whole pages' marks: {found}"
    );
}

/// One tick's present at each size, in microseconds, the median of 15: a
/// measurement, not a check. Run in release:
/// `cargo test --release -p exact-game-core --test suite marks:: -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn measure() {
    for n in [8_000u32, 64_000, 512_000] {
        let mut sim = Sim::new::<Spread>(n, 1, Identity::default()).unwrap();
        sim.advance(3, &Settings::default());
        let mut took: Vec<f64> = (0..15)
            .map(|_| {
                sim.step(1);
                let t = std::time::Instant::now();
                sim.present(&Settings::default());
                t.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        took.sort_by(f64::total_cmp);
        println!(
            "{n} entities, one in 100 changed: present {:.1} µs",
            took[7]
        );
    }
}
