//! `drive_exports!` runs a portable drive behind exports a game writes no
//! `unsafe` for: the pins it gives are the drive's own, and a drive it cannot run
//! is refused with its reason. Natively here; `game/scenario/tests/wasm_drive.mjs`
//! runs the same exports as wasm, many drives in one instance and a length the
//! instance cannot hold, and `game/scripts/architectures` reads them.
#![forbid(unsafe_code)]

use exact_game_core::*;
use exact_game_scenario::*;

/// A count each tick adds to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Count(pub u64);

components! { resources: [Count], }

struct Counter;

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
        .unwrap()
        .encode()
}

/// The pins the exports give for `bytes`, or the refusal's text; the buffer is
/// released either way.
fn exported(bytes: &[u8]) -> Result<Vec<u64>, String> {
    let mut buffer = exact_scenario_drive_buffer(bytes.len() as u32);
    assert_eq!(
        exact_scenario_drive_input(&mut buffer),
        buffer.input.as_mut_ptr()
    );
    buffer.input.copy_from_slice(bytes);
    let result = match exact_scenario_drive_run(&mut buffer) {
        u32::MAX => {
            let len = exact_scenario_drive_refusal_len(&mut buffer) as usize;
            assert_eq!(
                exact_scenario_drive_refusal(&mut buffer),
                buffer.refusal.as_ptr()
            );
            Err(String::from_utf8(buffer.refusal[..len].to_vec()).unwrap())
        }
        n => {
            assert_eq!(exact_scenario_drive_pins(&mut buffer), buffer.pins.as_ptr());
            Ok(buffer.pins[..3 * n as usize].to_vec())
        }
    };
    exact_scenario_drive_release(buffer);
    result
}

#[test]
fn the_exports_give_the_drives_own_pins() {
    let bytes = encoded();
    let pins: Vec<u64> = drive::<Counter>(&bytes)
        .unwrap()
        .iter()
        .flat_map(|h| [h.tick.0, h.world, h.emitted])
        .collect();
    assert_eq!(pins.len(), 6);
    assert_eq!(exported(&bytes), Ok(pins));
}

#[test]
fn seeded_a_drive_cut_short_is_refused_with_its_reason() {
    let bytes = encoded();
    let refused = exported(&bytes[..bytes.len() - 1]).unwrap_err();
    assert!(!refused.is_empty());
}
