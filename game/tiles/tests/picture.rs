#![forbid(unsafe_code)]
#![cfg(debug_assertions)]
use exact_game_2d::{Atlas, Order};
use exact_game_core::*;
use exact_game_render_core::Renderer;
use exact_game_tiles::*;
struct Picture;
impl Game for Picture {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_tiles::list())
            .paged::<Layer>()
    }
    fn setup(w: &mut World, n: &u32) {
        let mut layer = Layer::default();
        for i in 0..*n {
            layer.set(
                [i as i32 * CHUNK, 0],
                Cell {
                    tile: 1,
                    flags: SOLID,
                },
            );
        }
        w.insert_resource(layer);
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(8.0)));
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let layer = out.resource::<Layer>(w);
            let mut look = TileLayer::new(&layer);
            if layer.chunks() == 0 {
                look.order = Order::Key(7);
                look.layer = 2;
            }
            out.instance("tiles").look(look);
        });
    }
}
fn check(n: u32, seeded: bool) {
    let mut sim = Sim::new::<Picture>(n, 0, Identity::default()).unwrap();
    let mut tiles = Tiles::new(Atlas::flat(1, 2, &[[255; 4], [0, 255, 0, 255]]));
    if seeded {
        tiles.seed_rebuild_all();
    }
    let work = tiles.counter();
    let mut renderer = Renderer::new(Default::default(), 1, 0);
    renderer.add(tiles);
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    assert_eq!(work.get(), u64::from(n));
    work.set(0);
    sim.step(1);
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    assert_eq!(work.get(), 0, "an unchanged map rebuilds nothing");
    sim.edit(|w| {
        let saved = data::encode(&*w.resource::<Layer>());
        w.insert_resource(data::decode::<Layer>(&saved).unwrap());
    });
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    assert_eq!(work.get(), 0, "loaded equal cells rebuild no chunk");
    sim.edit(|w| {
        w.resource_mut::<Layer>().set(
            [0, 0],
            Cell {
                tile: 2,
                flags: SOLID,
            },
        )
    });
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    eprintln!("tiles chunks={n} rebuilt={}", work.get());
    assert_eq!(work.get(), 1, "one edited cell rebuilds one chunk");
    work.set(0);
    sim.edit(|w| {
        w.resource_mut::<Layer>().set(
            [n as i32 * CHUNK, 0],
            Cell {
                tile: 1,
                flags: SOLID,
            },
        )
    });
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    assert_eq!(
        work.get(),
        1,
        "growing the directory rebuilds only the new chunk"
    );
    work.set(0);
    sim.edit(|w| {
        let mut layer = w.resource_mut::<Layer>();
        for k in 1..=8 {
            layer.set(
                [k * CHUNK, 0],
                Cell {
                    tile: 2,
                    flags: SOLID,
                },
            );
        }
    });
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    assert_eq!(work.get(), 8, "eight changed chunks rebuild eight");
    eprintln!("tiles chunks={n} loaded=0 changed=8 rebuilt={}", work.get());
}
#[test]
fn only_the_changed_chunk_rebuilds_at_two_sizes() {
    for n in [64, 512] {
        check(n, false);
    }
}
#[test]
fn seeded_full_rebuild_is_refused() {
    assert!(std::panic::catch_unwind(|| check(64, true)).is_err());
}

fn replacement(seed: bool) {
    let mut sim = Sim::new::<Picture>(1, 0, Identity::default()).unwrap();
    let mut tiles = Tiles::new(Atlas::flat(1, 1, &[[255; 4]]));
    if seed {
        tiles.seed_forget_removed();
    }
    let index = tiles.report_index();
    let mut renderer = Renderer::new(Default::default(), 1, 0);
    renderer.add(tiles);
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    sim.present(&Settings::default());
    sim.view(&mut view, &Settings::default());
    renderer.sync(&sim, &[&view]);
    assert!(!chunk_report(&renderer.report(&sim, &view, 1.0).seen, &index).is_empty());
    sim.edit(|w| w.insert_resource(Layer::default()));
    sim.present(&Settings::default());
    sim.view(&mut view, &Settings::default());
    renderer.sync(&sim, &[&view]);
    assert!(renderer.report(&sim, &view, 1.0).seen.is_empty());
    assert!(chunk_report(&renderer.report(&sim, &view, 1.0).seen, &index).is_empty());
}

#[test]
fn replacing_and_reordering_removes_the_old_picture() {
    replacement(false);
}
#[test]
fn seeded_replacement_retaining_old_records_is_refused() {
    assert!(std::panic::catch_unwind(|| replacement(true)).is_err());
}
