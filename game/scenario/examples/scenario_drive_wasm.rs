//! A hostless game's drive exports as a wasm32 module, for
//! `game/scenario/tests/wasm_drive.mjs`: `drive_exports!` over a counter, and
//! the bytes of one drive of it, a byte an export.

use exact_game_core::*;
use exact_game_scenario::*;

/// A count each tick adds to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Count(pub u64);

components! { resources: [Count], }

/// A game that counts its ticks.
pub struct Counter;

impl Game for Counter {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Count(0));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.resource_mut::<Count>().0 += 1;
    }
}

exact_game_scenario::drive_exports!(Counter);

fn encoded() -> Vec<u8> {
    Scenario::new("count", Start::new(&(), 5, Identity::default()))
        .step(Step::advance(3))
        .expect(Expect::pin(Pin::default()))
        .step(Step::advance(4))
        .expect(Expect::pin(Pin::default()))
        .drive()
        .expect("the counter's drive encodes")
        .encode()
}

/// The encoded drive's length.
#[no_mangle]
pub extern "C" fn scenario_drive_len() -> u32 {
    encoded().len() as u32
}

/// The encoded drive's byte at `at`.
#[no_mangle]
pub extern "C" fn scenario_drive_byte(at: u32) -> u32 {
    u32::from(encoded()[at as usize])
}
