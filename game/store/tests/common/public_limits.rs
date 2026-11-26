use exact_game_core::data::{Shared, Writer};
use exact_game_core::*;
use std::panic::Location;

mod blobs {
    use super::*;
    #[derive(Clone, Data)]
    pub struct Blob(pub Shared<String>);
    components! { saved: [Blob] }
}

#[derive(Clone, Copy, Default, Data)]
struct Args {
    entities: u32,
    bytes: u32,
}
struct Blobs<const ROWS: usize>;
impl<const ROWS: usize> Game for Blobs<ROWS> {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().page_rows(ROWS).list(blobs::list())
    }
    fn setup(w: &mut World, args: &Args) {
        let blob = Shared::new("x".repeat(args.bytes as usize));
        for _ in 0..args.entities {
            w.spawn(blobs::Blob(blob.clone()));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}

pub fn hash_large_shared_rows() {
    for (entities, bytes) in [(512, 8 * 1024 * 1024), (64, 64 * 1024 * 1024)] {
        hash_rows::<512>(entities, bytes);
        hash_rows::<64>(entities, bytes);
    }
}
fn hash_rows<const ROWS: usize>(entities: u32, bytes: u32) {
    let sim = Sim::new::<Blobs<ROWS>>(Args { entities, bytes }, 1, Identity::default()).unwrap();
    let cached = sim.hash();
    assert_eq!(sim.hash_uncached(), cached);
    assert_eq!(sim.hash(), cached);
}

struct Empty<const ROWS: usize>;
impl<const ROWS: usize> Game for Empty<ROWS> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().page_rows(ROWS)
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

pub fn exhausted_staging() {
    let mut sim = Sim::new::<Empty<64>>((), 1, Identity::default()).unwrap();
    sim.edit(|w| {
        w.spawn(());
    });
    let saved = sim.save();
    sim.edit(|w| assert!(w.staging(u32::MAX).is_none()));
    assert_eq!(sim.save(), saved);
    #[cfg(target_pointer_width = "32")]
    {
        let mut sim = Sim::new::<Empty<64>>((), 1, Identity::default()).unwrap();
        sim.edit(|w| assert!(w.staging(u32::MAX).is_none()));
    }
}

fn allocator(rows: usize, generation: u32) -> Vec<u8> {
    let store = super::limits::loaded(rows, &[generation]);
    let mut bytes = Writer::new();
    store.encode_allocator(&mut bytes, Location::caller());
    bytes.as_bytes().to_vec()
}

pub fn terminal_generation() {
    terminal_rows::<64>();
    terminal_rows::<512>();
}
fn terminal_rows<const ROWS: usize>() {
    let mut sim = Sim::new::<Empty<ROWS>>((), 1, Identity::default()).unwrap();
    let original = sim.edit(|w| w.spawn(()));
    let mut last = original;
    for _ in 0..7 {
        last = sim.edit(|w| {
            assert!(w.despawn(last));
            w.spawn(())
        });
    }
    let mut saved = sim.save();
    let before = allocator(ROWS, last.generation);
    let after = allocator(ROWS, u32::MAX);
    let positions: Vec<_> = saved
        .windows(before.len())
        .enumerate()
        .filter_map(|(i, bytes)| (bytes == before).then_some(i))
        .collect();
    assert_eq!(positions.len(), 1);
    assert_eq!(before.len(), after.len());
    saved[positions[0]..positions[0] + before.len()].copy_from_slice(&after);
    let terminal = Entity {
        generation: u32::MAX,
        ..original
    };
    for staged in [false, true] {
        let mut sim = Sim::load::<Empty<ROWS>>(&saved).unwrap();
        assert!(sim.world().alive(terminal));
        let replacement = sim.edit(|w| {
            assert!(w.despawn(terminal));
            let made = if staged {
                w.staging(1).unwrap().commit()[0]
            } else {
                w.spawn(())
            };
            assert!(!w.alive(original));
            assert!(!w.alive(terminal));
            assert!(!w.despawn(original));
            assert!(w.alive(made));
            assert_ne!(made.index, original.index);
            made
        });
        let loaded = Sim::load::<Empty<ROWS>>(&sim.save()).unwrap();
        assert!(loaded.world().alive(replacement));
        assert!(!loaded.world().alive(original));
    }
}
