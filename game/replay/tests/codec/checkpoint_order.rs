use super::*;
use exact_game_core::{Game, Input, Registration, World};
struct Quiet;
impl Game for Quiet {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn bytes(n: u64, duplicate: bool) -> Vec<u8> {
    let mut sim = Sim::new::<Quiet>((), 0, Identity::default()).unwrap();
    let mut recorder = crate::Recorder::start(&sim, 8).unwrap();
    let mut saves = vec![];
    for _ in 0..n {
        sim.step(1);
        recorder.observe(&sim).unwrap();
        saves.push(sim.save());
    }
    let capsule = recorder.finish().unwrap();
    let mut parts = capsule.parts();
    if duplicate {
        saves.push(saves[0].clone());
    }
    parts.extend(saves.into_iter().rev().map(|bytes| Part {
        tag: 30,
        required: false,
        bytes,
    }));
    let mut w = Writer::new();
    w.raw(MAGIC);
    for part in parts {
        part.write(&mut w);
    }
    Part {
        tag: 255,
        required: true,
        bytes: data::encode(&digest(w.as_bytes())),
    }
    .write(&mut w);
    w.into_bytes()
}
// Count comparisons and appended entries: at most 4 n (log2(n) + 1).
fn accepts(n: u64, insertion: bool) -> bool {
    let work = Rc::new(Cell::new(0));
    let result = Capsule::decode_with(
        &bytes(n, false),
        CodecOptions {
            checkpoint_work: Some(work.clone()),
            checkpoint_insertion: insertion,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.checkpoints.len() as u64, n);
    assert!(result.checkpoints.windows(2).all(|p| p[0].0 < p[1].0));
    eprintln!("checkpoints {n}: {} comparisons/entries", work.get());
    work.get() <= 4 * n * (n.ilog2() as u64 + 1)
}
#[test]
fn descending_checkpoints_have_bounded_work() {
    for n in [256, 2048] {
        assert!(accepts(n, false));
    }
}
#[test]
fn seeded_sorted_insertion_exceeds_the_bound() {
    for n in [256, 2048] {
        assert!(!accepts(n, true));
    }
}
#[test]
fn duplicate_checkpoint_ticks_are_refused() {
    assert!(Capsule::decode(&bytes(8, true)).is_err());
}
