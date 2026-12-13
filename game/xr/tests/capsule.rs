use exact_game_core::*;
use exact_game_replay::{Capsule, Recorder, Replay};
use exact_game_xr::{XrButton, XrFrame, XrHand, XrInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Data, Default)]
struct Grab {
    held: bool,
    grabs: u32,
    drops: u32,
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
            (item.held, item.grabs, item.drops),
            (i == 1, u32::from(i >= 1), u32::from(i >= 2))
        );
    }
    replay.seek(Tick(2)).unwrap();
    assert_eq!(replay.sim().hash(), hashes[1]);

    for order in [[0, 1, 1, 3], [0, 2, 1, 3]] {
        let mut wrong = Sim::new::<PickUp>((), 0, Identity::default()).unwrap();
        let mismatched = order.iter().zip(&hashes).any(|(&index, expected)| {
            step(&mut wrong, sequence()[index]);
            wrong.hash() != *expected
        });
        assert!(mismatched, "missed dropped or reordered sample");
    }
}
