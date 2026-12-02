//! What a spawn of the running example costs (LLP 1183.004 §7): a scene of
//! 1,000 and of 8,000 Lantern Field lanterns, spawned whole, timed in a release
//! build with its allocations counted, the median of nine. Ignored: it reads
//! the clock and asserts nothing of it.
//! `cargo test --release -p exact-game-scene --test spawn_measure -- --ignored --nocapture`

#![cfg(not(target_arch = "wasm32"))]

use exact_game_core::authoring::describe;
use exact_game_core::data::encode;
use exact_game_core::{Component, Content, Game, Identity, Input, Registration, Sim, World};
use exact_game_lantern_field::authored::Authored;
use exact_game_lantern_field::{Args, LanternField};
use exact_game_scene::{of, resolve, SceneId, SceneWorld, Scenes};
use exact_game_scene_text::{bake, check, Desc};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

struct Counting;
static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is passed to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        System.realloc(ptr, layout, size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

struct Lf;
impl Game for Lf {
    type Args = Args;
    fn registration() -> Registration {
        exact_game_scene::register(LanternField::registration())
            .supplied::<Scenes>(resolve::<Authored>)
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}

fn source(n: usize) -> (Content, u64) {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content"
    );
    let mut text = std::fs::read_to_string(format!("{dir}/field.scene")).unwrap();
    text += "\nscene big\n";
    for i in 0..n {
        text += &format!("  use lantern lantern.{i} {{ at: ({i}, 0, 0) }}\n");
    }
    let description = describe::<Lf, Authored>().unwrap();
    let desc = Desc::read(&description.export()).unwrap();
    let verdict = check(&desc, &[("big.scene".into(), text)]);
    let source = Content::default();
    let digest = source.add(encode(&bake(&desc, &verdict).unwrap()));
    (source, digest)
}

#[test]
#[ignore]
fn a_spawn_of_the_running_example_at_two_sizes() {
    for n in [1_000, 8_000] {
        let (source, digest) = source(n);
        let mut runs = Vec::new();
        for _ in 0..9 {
            let starts = [(Scenes::ID, digest)];
            let mut sim =
                Sim::new_with::<Lf>(Args::default(), 1, Identity::default(), &source, &starts)
                    .unwrap();
            sim.edit(|w| {
                of(w);
                let allocations = ALLOCATIONS.load(Ordering::Relaxed);
                let start = Instant::now();
                w.spawn_scene(SceneId::named("big")).unwrap();
                let took = start.elapsed();
                runs.push((took, ALLOCATIONS.load(Ordering::Relaxed) - allocations));
            });
        }
        runs.sort();
        let (took, allocations) = runs[runs.len() / 2];
        let each = took.as_nanos() as f64 / n as f64;
        println!(
            "{n} lanterns ({} rows): {took:?} median, {each:.0} ns an entity, {allocations} allocations",
            3 * n
        );
    }
}
