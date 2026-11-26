use crate::{Expect, Line, Origin, Scenario, Step};
use exact_game_core::{data, Game, Identity, Inbound, InputEvent, InputKind, Player, Sim, Tick};
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct DriveInput {
    pub enqueue: Tick,
    pub event: InputEvent,
}
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct Drive {
    #[data(owned)]
    pub arguments: Vec<u8>,
    pub seed: u64,
    pub identity: Identity,
    #[data(owned)]
    pub inputs: Vec<DriveInput>,
    #[data(owned)]
    pub pins: Vec<DrivePin>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, exact_game_core::Data)]
pub struct DrivePin {
    pub tick: Tick,
    pub input_cursor: u64,
}
impl Drive {
    pub fn encode(&self) -> Vec<u8> {
        data::encode(self)
    }
    fn push(&mut self, enqueue: Tick, player: Player, kind: InputKind) {
        let event = InputEvent {
            at: enqueue,
            player,
            kind,
        };
        self.inputs.push(DriveInput { enqueue, event });
    }
}
impl Scenario {
    pub fn drive(&self) -> Result<Drive, String> {
        let start = self
            .start
            .as_ref()
            .ok_or("scenario has no start; construct it with `Scenario::new`")?;
        let Origin::New {
            arguments,
            seed,
            identity,
        } = &start.origin
        else {
            return Err("portable drive needs a new-world start; use arguments and seed".into());
        };
        let mut drive = Drive {
            arguments: arguments.clone(),
            seed: *seed,
            identity: *identity,
            inputs: Vec::new(),
            pins: Vec::new(),
        };
        let mut tick = Tick(0);
        for line in &self.lines {
            match line {
                Line::Step(Step::Press { player, action }) => {
                    drive.push(tick, *player, InputKind::Pressed(action.clone()));
                    drive.push(tick, *player, InputKind::Released(action.clone()));
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Release { player, action }) => {
                    drive.push(tick, *player, InputKind::Released(action.clone()));
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Hold {
                    player,
                    action,
                    ticks,
                }) => {
                    drive.push(tick, *player, InputKind::Pressed(action.clone()));
                    tick.0 = tick.0.wrapping_add(*ticks);
                    drive.push(tick, *player, InputKind::Released(action.clone()));
                }
                Line::Step(Step::Message {
                    player,
                    topic,
                    payload,
                }) => {
                    drive.push(
                        tick,
                        *player,
                        InputKind::Message(Inbound {
                            topic: topic.clone(),
                            payload: payload.clone(),
                        }),
                    );
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Axis {
                    player,
                    name,
                    value,
                }) => {
                    drive.push(tick, *player, InputKind::Axis(name.clone(), *value));
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Advance(ticks) | Step::CheckpointRestore { ticks }) => {
                    tick.0 = tick.0.wrapping_add(*ticks);
                }
                Line::Step(Step::Rollback { ticks, inputs }) => {
                    for input in inputs {
                        drive.push(
                            Tick(tick.0.wrapping_add(input.after)),
                            input.player,
                            input.kind.clone(),
                        );
                    }
                    tick.0 = tick.0.wrapping_add(*ticks);
                }
                Line::Step(Step::SaveLoad | Step::RecordReplay) => {}
                Line::Step(Step::Pointer {
                    player,
                    view,
                    phase,
                    point,
                }) => {
                    let spec = start
                        .views
                        .iter()
                        .find(|known| known.id == *view)
                        .ok_or_else(|| format!("view {view} is absent"))?;
                    drive.push(
                        tick,
                        *player,
                        InputKind::Pointer(spec.pointer(*phase, *point)),
                    );
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Wait { .. }) => {
                    return Err("portable drive cannot wait; use a fixed tick count".into());
                }
                Line::Expect(Expect::Pin(_)) => drive.pins.push(DrivePin {
                    tick,
                    input_cursor: drive.inputs.len() as u64,
                }),
                Line::Expect(_) => {}
            }
        }
        Ok(drive)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, exact_game_core::Data)]
pub struct DriveHash {
    pub tick: Tick,
    pub world: u64,
    pub emitted: u64,
}
pub fn drive<G: Game>(bytes: &[u8]) -> Result<Vec<DriveHash>, String> {
    let drive: Drive = data::decode(bytes).map_err(|error| error.to_string())?;
    let args = data::decode::<G::Args>(&drive.arguments).map_err(|error| error.to_string())?;
    let sim = Sim::new::<G>(args, drive.seed, drive.identity).map_err(|e| e.to_string())?;
    continue_drive(sim, drive)
}
/// Drives a kept save with its content source. Input ticks and pins are absolute.
/// Refuses inputs before the saved tick and any malformed drive, as `drive` does.
pub fn drive_from_save<G: Game>(
    save: &[u8],
    bytes: &[u8],
    source: &exact_game_core::Content,
) -> Result<Vec<DriveHash>, String> {
    let drive = data::decode::<Drive>(bytes).map_err(|e| e.to_string())?;
    let sim = Sim::load_with::<G>(save, source).map_err(|e| e.to_string())?;
    continue_drive(sim, drive)
}
fn continue_drive(mut sim: Sim, drive: Drive) -> Result<Vec<DriveHash>, String> {
    if drive.pins.is_empty()
        || drive.pins.windows(2).any(|p| p[0].tick >= p[1].tick)
        || drive.pins.first().is_some_and(|p| p.tick < sim.tick())
    {
        return Err("drive pins must be nonempty and increasing; add ordered ticks".into());
    }
    if drive.inputs.windows(2).any(|p| p[0].enqueue > p[1].enqueue) {
        return Err("drive inputs must be ordered by enqueue tick; order the script".into());
    }
    let mut next = 0;
    let mut hashes = Vec::with_capacity(drive.pins.len());
    for pin in drive.pins {
        let cursor = usize::try_from(pin.input_cursor)
            .ok()
            .filter(|cursor| *cursor >= next && *cursor <= drive.inputs.len())
            .ok_or("drive pin input cursor is invalid; encode the scenario again")?;
        while sim.tick() < pin.tick {
            enqueue(&mut sim, &drive.inputs[..cursor], &mut next)?;
            sim.step(1);
            if sim.tick() <= pin.tick && sim.is_paused() {
                return Err(format!("drive paused at tick {}; resume it", sim.tick().0));
            }
        }
        enqueue(&mut sim, &drive.inputs[..cursor], &mut next)?;
        if next != cursor {
            return Err("drive pin precedes one of its inputs; encode the scenario again".into());
        }
        hashes.push(DriveHash {
            tick: pin.tick,
            world: sim.hash(),
            emitted: sim.emitted_digest(),
        });
    }
    Ok(hashes)
}
fn enqueue(sim: &mut Sim, inputs: &[DriveInput], next: &mut usize) -> Result<(), String> {
    while *next < inputs.len() && inputs[*next].enqueue == sim.tick() {
        sim.input(inputs[*next].event.clone())
            .map_err(|error| error.to_string())?;
        *next += 1;
    }
    if *next < inputs.len() && inputs[*next].enqueue < sim.tick() {
        return Err(format!(
            "drive skipped input at tick {}",
            inputs[*next].enqueue.0
        ));
    }
    Ok(())
}
