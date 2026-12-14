use exact_game_core::*;
use exact_game_replay::{Capsule, Recorder, Replay};
use exact_game_xr::{XrButton, XrFrame, XrHand, XrInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data, Default)]
struct Grab {
    held: bool,
    grabs: u32,
    drops: u32,
    right_presses: u32,
    right_releases: u32,
}

components! { resources: [Grab] }

struct PickUp;

impl Game for PickUp {
    type Args = ();

    fn registration() -> Registration {
        Registration::new().list(exact_game_xr::list()).list(list())
    }

    fn setup(world: &mut World, _: &()) {
        world.insert_resource(XrInput::default());
        world.insert_resource(Grab::default());
    }

    fn tick(world: &mut World, input: &Input, _: &()) {
        let frame = XrFrame::read(world, input);
        let mut item = world.resource_mut::<Grab>();
        item.right_presses += u32::from(frame.xr_pressed(XrHand::Right, XrButton::Squeeze));
        item.right_releases += u32::from(frame.xr_released(XrHand::Right, XrButton::Squeeze));
        if frame.xr_pressed(XrHand::Left, XrButton::Trigger) {
            item.held = true;
            item.grabs += 1;
        }
        if frame.xr_released(XrHand::Left, XrButton::Trigger) {
            item.held = false;
            item.drops += 1;
        }
    }
}

fn sequence() -> [XrInput; 4] {
    let mut idle = XrInput::default();
    idle.head_tracked = true;
    idle.head.position.y = 1.6;
    for (hand, x) in idle.hands.iter_mut().zip([-0.2, 0.2]) {
        hand.tracked = true;
        hand.active = true;
        hand.grip.position.x = x;
    }
    let mut grab = idle;
    grab.hands[0].buttons = XrButton::Trigger.bit();
    let mut lost = grab;
    lost.hands[0] = Default::default();
    lost.hands[1].buttons = XrButton::Squeeze.bit();
    lost.hands[1].grip.position.y = 1.25;
    [idle, grab, lost, idle]
}

fn step(sim: &mut Sim, sample: XrInput) {
    sample.queue(sim).unwrap();
    sim.step(1);
}

#[test]
fn seeded_capsule_replays_both_edges_and_a_save_while_held() {
    let mut live = Sim::new::<PickUp>((), 0, Identity::default()).unwrap();
    let mut recorder = Recorder::start(&live, 1).unwrap();
    let mut hashes = Vec::new();
    let mut resumed = None;
    for (i, sample) in sequence().into_iter().enumerate() {
        step(&mut live, sample);
        recorder.observe(&live).unwrap();
        if let Some(sim) = &mut resumed {
            step(sim, sample);
            assert_eq!(live.hash(), sim.hash());
        }
        if i == 1 {
            resumed = Some(Sim::load::<PickUp>(&live.save()).unwrap());
        }
        hashes.push(live.hash());
    }
    let bytes = recorder.finish().unwrap().encode();
    let capsule = Capsule::decode(&bytes).unwrap();
    let mut replay = Replay::open::<PickUp>(&capsule, Identity::default()).unwrap();
    for (i, hash) in hashes.iter().enumerate() {
        replay.step_to(Tick(i as u64 + 1)).unwrap();
        assert_eq!(&replay.sim().hash(), hash);
        let item = replay.sim().world().resource::<Grab>();
        assert_eq!(
            (item.right_presses, item.right_releases),
            (u32::from(i >= 2), u32::from(i >= 3))
        );
        assert_eq!(*replay.sim().world().resource::<XrInput>(), sequence()[i]);
        assert_eq!(
            (item.held, item.grabs, item.drops),
            (i == 1, u32::from(i >= 1), u32::from(i >= 2))
        );
    }
    replay.seek(Tick(2)).unwrap();
    assert_eq!(replay.sim().hash(), hashes[1]);
}

#[test]
fn capsule_rejects_dropped_and_reordered_controller_messages() {
    let mut live = Sim::new::<PickUp>((), 0, Identity::default()).unwrap();
    let mut recorder = Recorder::start(&live, 1).unwrap();
    for sample in sequence() {
        step(&mut live, sample);
        recorder.observe(&live).unwrap();
    }
    let capsule = recorder.finish().unwrap();
    let bytes = capsule.encode();
    assert_eq!(edit_messages(&bytes, [Some(1), Some(2)]), bytes);
    for order in [[Some(1), None], [Some(2), Some(1)]] {
        let damaged = edit_messages(&bytes, order);
        let err = Capsule::decode(&damaged).unwrap_err();
        assert_eq!(err.code(), "E0923", "{order:?}: {err:?}");
    }
}

// The capsule v4 envelope covers even the boundary chains. Recompute its
// digest so the negative controls reach the replay chain check. Keep the
// destination tick and ordinal when swapping the two controller payloads.
fn edit_messages(bytes: &[u8], order: [Option<usize>; 2]) -> Vec<u8> {
    use exact_game_data::{encode, Hasher, Reader, Writer};
    let mut r = Reader::new(bytes);
    let mut w = Writer::new();
    let magic = r.take(8).unwrap();
    assert_eq!(magic, b"EX3CAP04");
    w.raw(magic);
    let mut index = 0;
    while !r.is_empty() {
        let tag = r.u16().unwrap();
        let required = r.bool().unwrap();
        let mut body = r.bytes().unwrap().to_vec();
        if tag == 22 {
            let i = index;
            index += 1;
            if i == 1 || i == 2 {
                let Some(source) = order[i - 1] else { continue };
                let original = encode(&sequence()[i]);
                let replacement = encode(&sequence()[source]);
                let mut offsets = body
                    .windows(original.len())
                    .enumerate()
                    .filter_map(|(n, b)| (b == original).then_some(n));
                let offset = offsets.next().unwrap();
                assert!(offsets.next().is_none());
                body[offset..offset + original.len()].copy_from_slice(&replacement);
            }
        } else if tag == 255 {
            let mut h = Hasher::new();
            h.bytes(w.as_bytes());
            body = encode(&h.finish());
        }
        w.u16(tag);
        w.bool(required);
        w.bytes(&body);
    }
    assert_eq!(index, sequence().len());
    w.into_bytes()
}
