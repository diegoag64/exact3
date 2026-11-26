//! A roll at a stated tick (LLP 1183.003 T1) is the roll that tick's own roll
//! made, whatever tick it is made in: an event processed late draws what it would
//! have drawn at its own tick, so bringing a world forward equals playing through.

use exact_game_core::*;

/// What each tick drew, by the tick it drew for.
#[derive(Clone, Debug, Default, PartialEq, Data)]
pub struct Drawn {
    #[data(owned)]
    pub draws: Vec<[u64; 3]>,
}

components! { resources: [Drawn], }

/// Each tick draws twice for itself, at its own tick, when `late` is zero; or
/// once every `late` ticks, for each tick since, as a world brought forward does.
struct Garden;

impl Game for Garden {
    type Args = u64;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &u64) {
        w.insert_resource(Drawn::default());
    }
    fn tick(w: &mut World, _: &Input, late: &u64) {
        let now = w.tick().0;
        let due: Vec<u64> = match *late {
            0 => vec![now],
            n if (now + 1).is_multiple_of(n) => (now + 1 - n..=now).collect(),
            _ => Vec::new(),
        };
        for at in due {
            let draw = match *late {
                0 => (w.roll(at, "growth"), w.roll_n(at, "growth", 1)),
                _ => (
                    w.roll_at(Tick(at), at, "growth"),
                    w.roll_n_at(Tick(at), at, "growth", 1),
                ),
            };
            w.resource_mut::<Drawn>().draws.push([at, draw.0, draw.1]);
        }
    }
}

fn drawn(late: u64, fault: Option<Fault>) -> Drawn {
    let mut sim = Sim::new::<Garden>(late, 1, Identity::default()).unwrap();
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|f| sim.inject(f));
    #[cfg(not(debug_assertions))]
    let _ = fault;
    sim.step(60);
    let drawn = sim.world().resource::<Drawn>().clone();
    drawn
}

#[test]
fn a_roll_at_a_tick_is_the_roll_that_tick_made() {
    let played = drawn(0, None);
    assert_eq!(played.draws.len(), 60);
    assert!(played.draws.windows(2).all(|w| w[0][1] != w[1][1]));
    assert_eq!(drawn(20, None), played);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_roll_at_a_tick_made_at_the_worlds_tick_is_refused() {
    assert_ne!(drawn(20, Some(Fault::RollAtWorldTick)), drawn(0, None));
}
