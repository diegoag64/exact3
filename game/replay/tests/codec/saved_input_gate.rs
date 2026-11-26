use crate::{Capsule, Recorder, Replay};
use exact_game_core::{
    data::{self, Hasher, Reader, Shape, Writer},
    *,
};
struct Quiet;
impl Game for Quiet {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn pending(save: &[u8], events: &[InputEvent]) -> Vec<u8> {
    let r = &mut Reader::new(save);
    r.take(40).unwrap();
    Shape::decode(r).unwrap();
    let mut entries = 0;
    for _ in 0..2 {
        let count = r.count().unwrap();
        entries += count;
        for _ in 0..count {
            r.u64().unwrap();
            assert_eq!(r.u8().unwrap(), 0);
            Shape::decode(r).unwrap();
        }
    }
    r.take(16).unwrap();
    for _ in 0..entries + 2 {
        r.bytes().unwrap();
    }
    let start = r.position();
    r.bytes().unwrap();
    let end = r.position();
    let mut value = Writer::new();
    value.u32(0);
    value.len(events.len());
    for event in events {
        event.encode(&mut value);
    }
    value.u32(0);
    value.u32(0);
    let mut out = Writer::new();
    out.raw(&save[..start]);
    out.bytes(value.as_bytes());
    out.raw(&save[end..]);
    out.into_bytes()
}
fn capsule_with_save(bytes: &[u8], save: &[u8], checkpoint: bool) -> Vec<u8> {
    let mut r = Reader::new(bytes);
    let mut w = Writer::new();
    w.raw(r.take(8).unwrap());
    while !r.is_empty() {
        let tag = r.u16().unwrap();
        let required = r.bool().unwrap();
        let value = r.bytes().unwrap();
        if tag == 255 {
            break;
        }
        w.u16(tag);
        w.bool(required);
        w.bytes(if tag == 12 && !checkpoint {
            save
        } else {
            value
        });
    }
    if checkpoint {
        w.u16(30);
        w.bool(false);
        w.bytes(save);
    }
    let mut h = Hasher::new();
    h.bytes(w.as_bytes());
    w.u16(255);
    w.bool(true);
    w.bytes(&data::encode(&h.finish()));
    w.into_bytes()
}
#[test]
fn starting_saves_and_checkpoints_refuse_pending_events_that_the_door_refuses() {
    let mut sim = Sim::new::<Quiet>((), 0, Identity::default()).unwrap();
    sim.step(1);
    let capsule = Recorder::start(&sim, 8).unwrap().finish().unwrap().encode();
    let press = |at, name| InputEvent {
        at: Tick(at),
        player: Player(0),
        kind: InputKind::Pressed(name),
    };
    for events in [
        vec![press(0, "tap".into())],
        vec![press(2, "tap".into()), press(1, "tap".into())],
        (0..257).map(|n| press(1, n.to_string())).collect(),
    ] {
        let save = pending(&sim.save(), &events);
        for checkpoint in [false, true] {
            let bytes = capsule_with_save(&capsule, &save, checkpoint);
            let error = match Capsule::decode(&bytes) {
                Err(error) => error,
                Ok(capsule) => Replay::open::<Quiet>(&capsule, Identity::default())
                    .err()
                    .expect("invalid pending input was installed"),
            };
            assert!(
                error.to_string().contains("pending") || error.to_string().contains("queued"),
                "{error}"
            );
        }
    }
}

#[test]
fn starting_saves_and_checkpoints_refuse_invalid_held_moves() {
    let mut sim = Sim::new::<Quiet>((), 0, Identity::default()).unwrap();
    sim.step(1);
    let capsule = Recorder::start(&sim, 8).unwrap().finish().unwrap().encode();
    for (tick, phase) in [(0, PointerPhase::Move), (1, PointerPhase::Down)] {
        *sim.held_moves() = vec![InputEvent {
            at: Tick(tick),
            player: Player(0),
            kind: InputKind::Pointer(Pointer {
                position: [0, 0],
                view_size: [64, 64],
                view: 0,
                phase,
                ray: None,
            }),
        }];
        for checkpoint in [false, true] {
            let bytes = capsule_with_save(&capsule, &sim.save(), checkpoint);
            let error = match Capsule::decode(&bytes) {
                Err(error) => error,
                Ok(capsule) => Replay::open::<Quiet>(&capsule, Identity::default())
                    .err()
                    .expect("invalid held move was installed"),
            };
            assert!(error.to_string().contains("held pointer"), "{error}");
        }
    }
}
