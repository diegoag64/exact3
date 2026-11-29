//! What a page is told: the clock once a second, and a window of the backpack in
//! harvest order, ordered with work in proportion to the fruit carried however
//! many were harvested and sold before.

mod support;

use exact_game_core::{data, Game, Input, Present, Read, Registration, Settings};
use exact_game_core::{Publish, Sim, ViewTick, World};
use exact_game_plant_life::published::{self, Backpack, Time, WINDOW};
use exact_game_plant_life::*;
use support::*;

fn of<G: Game<Args = Args>>(seed: u64) -> Garden {
    Garden::of(Sim::new::<G>(Args::default(), seed, IDENTITY).expect("a garden"))
}

/// The drawn garden with one of its publications stated otherwise: every scope
/// but the one `seeded` replaces, in the drawn garden's order.
macro_rules! seeded {
    ($name:ident, $scope:expr) => {
        struct $name;
        impl Game for $name {
            type Args = Args;
            fn registration() -> Registration {
                Drawn::registration()
            }
            fn setup(w: &mut World, args: &Args) {
                Drawn::setup(w, args);
            }
            fn tick(w: &mut World, input: &Input, args: &Args) {
                Drawn::tick(w, input, args);
            }
            fn present(read: &Read, out: &mut Present, _: &Settings) {
                exact_game_plant_life::present::garden(read, out);
                picture::present(read, out);
                published::status(read, out);
                let replaced: fn(&Read, &mut Present) = $scope;
                replaced(read, out);
            }
            fn view(read: &Read, view: &mut ViewTick) {
                Drawn::view(read, view);
            }
        }
    };
}

fn bytes(g: &mut Garden, name: &str) -> Vec<u8> {
    g.sim.present(&Settings::default());
    let told = g.sim.looks().publication(name).expect("published");
    told.bytes().to_vec()
}

/// The ticks, of 150 presented one at a time, at which the clock's bytes changed.
fn clock_changes<G: Game<Args = Args>>() -> Vec<u64> {
    let mut g = of::<G>(3);
    g.step(7);
    let mut last = bytes(&mut g, "clock");
    let mut changed = Vec::new();
    for _ in 0..150 {
        g.step(1);
        let now = bytes(&mut g, "clock");
        if now != last {
            changed.push(g.sim.tick().0);
        }
        last = now;
    }
    changed
}

#[test]
fn the_clock_is_told_once_a_second() {
    let changed = clock_changes::<Drawn>();
    let hz = u64::from(balance::HZ);
    assert_eq!(changed.len(), 5, "changes at ticks {changed:?}");
    assert!(changed.iter().all(|t| t % hz == 0), "{changed:?}");
    let time: Time = data::decode(&bytes(&mut of::<Drawn>(3), "clock")).unwrap();
    assert_eq!((time.seconds, time.day), (0, 83));
}

seeded!(DayOwnCadence, |read, out| {
    out.global(|out| {
        let now = read.tick().0 + out.resource::<GardenClock>(read).away;
        let day = balance::seconds(balance::DAY_S);
        let time = Time {
            seconds: now / u64::from(balance::HZ),
            day: (((now % day + day / 12) % day) * 1000 / day) as u16,
        };
        out.look(Publish::new(published::CLOCK, &time));
    });
    published::backpack(read, out);
});

#[test]
fn seeded_clock_on_the_days_own_cadence_is_refused() {
    assert_ne!(clock_changes::<DayOwnCadence>().len(), 5);
}

fn backpack(g: &mut Garden) -> Backpack {
    data::decode(&bytes(g, "backpack")).expect("a backpack")
}

/// The backpack's window at sizes eightfold apart: at most [`WINDOW`] rows in
/// harvest order from the first row chosen, the total, and the bytes told.
fn windows<G: Game<Args = Args>>() -> Vec<(u32, usize, Vec<u32>)> {
    [800u32, 6_400]
        .into_iter()
        .map(|n| {
            let mut g = of::<G>(5);
            let items: Vec<_> = (0..n)
                .map(|i| ((i % 14) as u8, 0.25 + i as f32 * 1e-3, 0, false))
                .collect();
            stash(&mut g, &items);
            // Some sold from the front, so entity order is not harvest order.
            let first: Vec<_> = g.bag().into_iter().take(3).map(|(e, _)| e).collect();
            for e in first {
                g.send(Command::Sell(e));
            }
            stash(&mut g, &[(1, 0.3, 0, false)]);
            let window = backpack(&mut g);
            let bytes = data::encode(&window).len();
            g.sim.send(PAGE, 2 * WINDOW).unwrap();
            g.step(1);
            let later = backpack(&mut g);
            assert_eq!(later.first, 2 * WINDOW);
            let serials = window.rows.iter().chain(&later.rows).map(|r| r.serial);
            (window.total, bytes, serials.collect())
        })
        .collect()
}

#[test]
fn a_host_is_told_a_window_of_the_backpack_however_large() {
    let readings = windows::<Drawn>();
    let (small, large) = (&readings[0], &readings[1]);
    assert_eq!((small.0, large.0), (798, 6_398), "the totals");
    assert_eq!(small.1, large.1, "the bytes told grow with the backpack");
    for (_, _, serials) in &readings {
        let (front, later) = serials.split_at(WINDOW as usize);
        assert_eq!(
            front,
            (3..3 + WINDOW).collect::<Vec<_>>(),
            "the first window"
        );
        let from = 3 + 2 * WINDOW;
        let chosen = (from..from + WINDOW).collect::<Vec<_>>();
        assert_eq!(later, chosen, "the chosen window");
    }
}

seeded!(WholeBackpack, |read, out| {
    published::clock(read, out);
    out.global(|out| {
        let chosen = drawn::shown(read);
        let mut whole = published::window(read, chosen.first);
        let mut first = chosen.first + WINDOW;
        while first < whole.total {
            whole.rows.extend(published::window(read, first).rows);
            first += WINDOW;
        }
        out.look(Publish::new(published::SHOWING, &chosen));
        out.look(Publish::new(published::BACKPACK, &whole));
    });
});

#[test]
fn seeded_whole_backpack_told_is_refused() {
    let readings = windows::<WholeBackpack>();
    assert_ne!(readings[0].1, readings[1].1);
}

/// The work of the backpack's publication, counted where it is published: the
/// engine counts the rows its query visits, and its scratch is the test's.
#[cfg(debug_assertions)]
mod counted {
    use super::*;
    use exact_game_plant_life::published::Scratch;

    /// The drawn garden presenting the backpack's scope alone, as `$scope` states
    /// it, in the test's scratch.
    macro_rules! backpack_only {
        ($name:ident, $scope:expr) => {
            struct $name;
            impl Game for $name {
                type Args = Args;
                fn registration() -> Registration {
                    Drawn::registration()
                }
                fn setup(w: &mut World, args: &Args) {
                    Drawn::setup(w, args);
                }
                fn tick(w: &mut World, input: &Input, args: &Args) {
                    Drawn::tick(w, input, args);
                }
                fn present(read: &Read, out: &mut Present, _: &Settings) {
                    let scope: fn(&Read, &mut Present, &mut Scratch) = $scope;
                    SCRATCH.with(|s| scope(read, out, &mut s.borrow_mut()));
                }
                fn view(read: &Read, view: &mut ViewTick) {
                    Drawn::view(read, view);
                }
            }
        };
    }

    thread_local! {
        /// The scratch the backpack's scope ordered its window in, which the check reads.
        static SCRATCH: std::cell::RefCell<Scratch> = Default::default();
    }

    backpack_only!(Published, published::backpack_in);

    /// The rows of the world the backpack's scope visited and the scratch it made,
    /// with `n` carried after `8 n` were harvested and sold, at 800 and 6,400; and
    /// that it ordered them.
    fn work<G: Game<Args = Args>>() -> Vec<(u64, u64, u64)> {
        [800u32, 6_400]
            .into_iter()
            .map(|n| {
                let mut g = of::<G>(5);
                let item = |i: u32| ((i % 14) as u8, 0.25, 0, false);
                stash(&mut g, &(0..8 * n).map(item).collect::<Vec<_>>());
                g.send(Command::SellAll);
                stash(&mut g, &(0..n).map(item).collect::<Vec<_>>());
                g.step(1);
                SCRATCH.with(|s| *s.borrow_mut() = Scratch::default());
                g.sim.reset_counters();
                g.sim.present(&Settings::default());
                let rows = g.sim.counters().rows_inspected();
                let (made, serials) = SCRATCH.with(|s| {
                    let s = s.borrow();
                    let serials: Vec<u32> = s.carried.iter().map(|(_, b)| b.serial).collect();
                    (s.made(), serials)
                });
                assert_eq!(serials, (8 * n..9 * n).collect::<Vec<_>>(), "harvest order");
                (u64::from(n), rows, made)
            })
            .collect()
    }

    /// The most the backpack's scope may visit and make for `n` carried, stated
    /// before the run: each fruit's row once; a list of the fruit grown by doubling
    /// and one placed by a pass, and four passes' 257 counts.
    fn bound(n: u64) -> (u64, u64) {
        (n, 3 * n + 4 * 257 + 8)
    }

    #[test]
    fn the_published_backpack_costs_what_it_carries() {
        let readings = work::<Published>();
        println!("carried, rows visited, scratch made: {readings:?}");
        for (n, rows, made) in readings {
            let (most_rows, most_made) = bound(n);
            assert!(rows <= most_rows, "{rows} rows visited for {n}");
            assert!(made <= most_made, "{made} of scratch made for {n}");
        }
    }

    // The backpack's scope with a walk of a slot for every serial ever harvested.
    backpack_only!(EverySerial, |read, out, scratch| {
        published::backpack_in(read, out, scratch);
        let serials = scratch.carried.iter().map(|(_, b)| b.serial + 1).max();
        let first = scratch.carried[0];
        scratch.placed.clear();
        scratch.placed.resize(serials.unwrap_or(0) as usize, first);
    });

    #[test]
    fn seeded_walk_over_every_serial_is_refused() {
        let readings = work::<EverySerial>();
        println!("seeded: carried, rows visited, scratch made: {readings:?}");
        assert!(
            readings.iter().any(|&(n, _, made)| made > bound(n).1),
            "{readings:?}"
        );
    }
}
