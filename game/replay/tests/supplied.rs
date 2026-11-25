use super::*;
use exact_game_core::{data, *};
#[derive(Clone, Copy, Data)]
struct Blob(u32);
components! { resources: [Blob] }
struct Supplied;
impl Game for Supplied {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .supplied::<Blob>(|b, _| Ok(b))
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn capsule(source: &Content) -> Capsule {
    let digest = source.add(data::encode(&Blob(17)));
    let mut sim =
        Sim::new_with::<Supplied>((), 1, Identity::default(), source, &[(Blob::ID, digest)])
            .unwrap();
    let mut recorder = Recorder::start(&sim, 1).unwrap();
    recorder.checkpoints_every(2);
    for _ in 0..8 {
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    recorder.finish().unwrap()
}
fn acceptance(seed: bool) {
    let source = Content::default();
    let capsule = capsule(&source);
    let mut replay =
        Replay::open_with::<Supplied>(&capsule, Identity::default(), &source, &[]).unwrap();
    drop(source);
    if seed {
        replay.source = None;
    }
    replay.step_to(Tick(8)).unwrap();
    replay.seek(Tick(4)).unwrap();
    assert_eq!(Some(replay.sim().hash()), capsule.records[3].hash);
    replay.step_to(Tick(8)).unwrap();
    assert_eq!(Some(replay.sim().hash()), capsule.records[7].hash);
}

#[test]
fn supplied_checkpoint_seek_retains_the_source() {
    acceptance(false);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "needs a source")]
fn seeded_seek_without_a_source_is_refused() {
    acceptance(true);
}
