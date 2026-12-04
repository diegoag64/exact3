//! Self-contained typed carry payloads and checkpoint scrub window for
//! replayable selective-carry rewind (LLP 1183.016 V2; LLP 1183.008.021 L5).
//!
//! Never skips store pages (a page holds 64–512 entities and captures are
//! atomic). Instead, games encode explicitly self-contained values as
//! [`CarryPayload`], open an ancestor [`Checkpoint`] from [`ScrubWindow`], and
//! send the carry payload as a normal recorded input message at the landing tick.

use exact_game_core::{Checkpoint, Data, Sim, Tick};
use exact_game_data::{decode, encode};

/// Canonical self-contained bytes carrying one game-owned value across a rewind
/// or branch transition.
#[derive(Clone, Debug, PartialEq, Eq, Data)]
pub struct CarryEnvelope {
    pub schema_tag: u64,
    #[data(owned)]
    pub bytes: Vec<u8>,
}

impl CarryEnvelope {
    /// Encodes a self-contained `Data` value under `schema_tag`.
    pub fn pack<T: Data>(schema_tag: u64, value: &T) -> Self {
        Self {
            schema_tag,
            bytes: encode(value),
        }
    }

    /// Decodes a carried `Data` value, refusing schema tag mismatches.
    pub fn unpack<T: Data>(&self, expected_tag: u64) -> Result<T, String> {
        if self.schema_tag != expected_tag {
            return Err(format!(
                "carry schema mismatch: expected {expected_tag:#x}, found {:#x}",
                self.schema_tag
            ));
        }
        decode(&self.bytes).map_err(|e| format!("carry decode failed: {e}"))
    }
}

/// Fixed-capacity ring of recent `(Tick, Checkpoint)` snapshots for scrubbing
/// back and landing with a replayable [`CarryEnvelope`].
pub struct ScrubWindow {
    capacity: usize,
    entries: Vec<(Tick, Checkpoint)>,
}

impl ScrubWindow {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: Vec::new(),
        }
    }

    /// Records the current simulation checkpoint into the ring.
    pub fn capture(&mut self, sim: &mut Sim) {
        let tick = sim.tick();
        let ckpt = sim.checkpoint();
        if self.entries.len() >= self.capacity {
            self.entries.remove(0);
        }
        self.entries.push((tick, ckpt));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Finds the newest retained checkpoint at or before `target_tick`.
    pub fn at_or_before(&self, target_tick: Tick) -> Option<(Tick, &Checkpoint)> {
        self.entries
            .iter()
            .rev()
            .find(|(t, _)| *t <= target_tick)
            .map(|(t, c)| (*t, c))
    }

    /// Opens the ancestor checkpoint at or before `target_tick` as a new [`Sim`]
    /// history and queues `carry` on `topic` so the game's `tick` spawns or
    /// applies the carried entity at the landing tick cleanly.
    pub fn land_with_carry(
        &self,
        target_tick: Tick,
        topic: &str,
        carry: CarryEnvelope,
    ) -> Result<(Tick, Sim), String> {
        let Some((landed_tick, ckpt)) = self.at_or_before(target_tick) else {
            return Err(format!(
                "no checkpoint retained at or before tick {}",
                target_tick.0
            ));
        };
        let mut landed = ckpt.open();
        landed
            .send(topic, carry)
            .map_err(|e| format!("carry send refused: {e}"))?;
        Ok((landed_tick, landed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::{components, Game, Identity, Input, Registration, World};

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Vase {
        id: u32,
        cracked: bool,
        x: f32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Lamp {
        lit: bool,
    }

    components! {
        saved: [Vase, Lamp],
    }

    const CARRY_TOPIC: &str = "carry.vase";
    const VASE_TAG: u64 = 0x7661_7365;

    struct RoomGame;
    impl Game for RoomGame {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Vase {
                id: 1,
                cracked: false,
                x: 1.0,
            });
            w.spawn(Lamp { lit: true });
        }
        fn tick(w: &mut World, input: &Input, _: &()) {
            for msg in input.messages() {
                if msg.topic == CARRY_TOPIC {
                    if let Ok(env) = msg.value::<CarryEnvelope>() {
                        if let Ok(carried) = env.unpack::<Vase>(VASE_TAG) {
                            let existing = w
                                .query::<&Vase>()
                                .iter()
                                .find(|(_, v)| v.id == carried.id)
                                .map(|(e, _)| e);
                            if let Some(e) = existing {
                                w.insert(e, carried);
                            } else {
                                w.spawn(carried);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scrub_window_rewinds_neighbor_while_carrying_broken_vase_replayably() {
        let mut sim = Sim::new::<RoomGame>((), 1, Identity::default()).unwrap();
        let mut window = ScrubWindow::new(8);
        window.capture(&mut sim); // tick 0: intact vase + lit lamp

        sim.step(5);
        // Break the vase AND extinguish the lamp at tick 5.
        sim.edit(|w| {
            let v_ent = w.query::<&Vase>().iter().next().unwrap().0;
            w.insert(
                v_ent,
                Vase {
                    id: 1,
                    cracked: true,
                    x: 4.5,
                },
            );
            let l_ent = w.query::<&Lamp>().iter().next().unwrap().0;
            w.insert(l_ent, Lamp { lit: false });
        });

        let broken_vase = *sim.world().query::<&Vase>().iter().next().unwrap().1;
        let carry = CarryEnvelope::pack(VASE_TAG, &broken_vase);

        // Scrub back to tick 0 carrying the broken vase; the lamp must restore to lit=true!
        let (landed_tick, mut rewound) = window
            .land_with_carry(Tick(0), CARRY_TOPIC, carry.clone())
            .unwrap();
        assert_eq!(landed_tick, Tick(0));
        rewound.step(1);

        let rewound_vase = *rewound.world().query::<&Vase>().iter().next().unwrap().1;
        let rewound_lamp = *rewound.world().query::<&Lamp>().iter().next().unwrap().1;
        assert_eq!(rewound_vase, broken_vase);
        assert!(rewound_lamp.lit, "neighbor lamp must restore cleanly");

        // Replaying the same carry message from the same checkpoint reproduces exact hash.
        let (_, mut replayed) = window.land_with_carry(Tick(0), CARRY_TOPIC, carry).unwrap();
        replayed.step(1);
        assert_eq!(rewound.hash(), replayed.hash());
    }
}
