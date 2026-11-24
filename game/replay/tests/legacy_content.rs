use crate::{Capsule, Recorder, Replay};
use exact_game_core::{data, *};

#[derive(Clone, Copy, Data)]
#[data(name = "legacy-input.Seen")]
struct Seen(u64);
components! { resources: [Seen] }
pub(super) struct Legacy;
impl Game for Legacy {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &u32) {
        w.insert_resource(Seen(0));
    }
    fn tick(w: &mut World, input: &Input, args: &u32) {
        let player = input.player(Player(0));
        let mut bytes = data::Writer::new();
        args.encode(&mut bytes);
        player.held("move").encode(&mut bytes);
        player.released("move").encode(&mut bytes);
        player.axis("aim").encode(&mut bytes);
        for pointer in player.pointers() {
            pointer.encode(&mut bytes);
        }
        for message in input.messages() {
            message.encode(&mut bytes);
        }
        let mut hash = data::Hasher::new();
        hash.bytes(bytes.as_bytes());
        let old = w.resource::<Seen>().0;
        w.resource_mut::<Seen>().0 = old.wrapping_add(hash.finish());
    }
}
fn recorded() -> Capsule {
    let mut sim = Sim::new::<Legacy>(11, 7, Identity::default()).unwrap();
    let mut recorder = Recorder::start(&sim, 1);
    for (tick, kinds) in [
        vec![
            InputKind::Pressed("move".into()),
            InputKind::Axis("aim".into(), [0.25, -0.5]),
            InputKind::Pointer(Pointer {
                position: [13, 19],
                view_size: [640, 480],
                view: 3,
                phase: PointerPhase::Down,
                ray: Some(Ray {
                    origin: [101, 202, 303],
                    direction: [-404, 505, -606],
                }),
            }),
        ],
        vec![
            InputKind::Released("move".into()),
            InputKind::Arguments(data::encode(&23u32)),
            InputKind::Message(Inbound {
                topic: "turn".into(),
                payload: vec![17, 29],
            }),
        ],
        vec![],
    ]
    .into_iter()
    .enumerate()
    {
        for kind in kinds {
            sim.input(InputEvent {
                at: Tick(tick as u64),
                player: Player(0),
                kind,
            })
            .unwrap();
        }
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    recorder.finish()
}
/// `legacy-input.capsule.hex` holds, as hexadecimal text, a capsule recorded with input and replay sources from
/// commit fad6f4a71d091170ec6814e3205d5129f569dacb, before the content input.
/// An example calling `recorded().encode()` wrote the fixture with
/// `cargo run --manifest-path game/Cargo.toml -p exact-game-replay --example legacy_content`.
/// The fixture retains tags 0 through 5 and unequal ray coordinates.
#[test]
fn serialized_legacy_inputs_decode_open_and_play_to_every_recorded_hash() {
    let bytes = unhex(include_str!("fixtures/legacy-input.capsule.hex"));
    let capsule = Capsule::decode(&bytes).unwrap();
    assert_eq!(capsule.encode(), bytes);
    let expected = recorded();
    assert_eq!(capsule.records, expected.records);
    let mut replay = Replay::open::<Legacy>(&capsule, Identity::default()).unwrap();
    for tick in 1..=3 {
        replay.step_to(Tick(tick)).unwrap();
        assert_eq!(
            Some(replay.sim().hash()),
            capsule.records[tick as usize - 1].hash
        );
    }
}

/// A fixture's bytes. It is kept as hexadecimal text: the tree holds no file with a NUL.
fn unhex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    digits.chunks(2).map(byte).collect()
}
