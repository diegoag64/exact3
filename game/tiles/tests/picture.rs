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

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Style {
    layer: i16,
}
components! {
    resources: [Style],
}

struct StyledTiles;
impl Game for StyledTiles {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_tiles::list())
            .paged::<Layer>()
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Layer::default());
        w.insert_resource(Style::default());
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(64.0)));
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let layer = out.resource::<Layer>(w);
            let style = *out.resource::<Style>(w);
            let mut look = TileLayer::new(&layer);
            look.layer = style.layer;
            out.instance("tiles").look(look);
        });
    }
}

struct OverlayTiles;
impl Game for OverlayTiles {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_tiles::list())
            .paged::<Layer>()
    }
    fn setup(w: &mut World, _: &()) {
        let mut layer = Layer::default();
        layer.set([0, 0], Cell { tile: 1, flags: 0 });
        layer.set([CHUNK, 0], Cell { tile: 1, flags: 0 });
        w.insert_resource(layer);
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(64.0)));
        let layer = w.resource::<Layer>();
        v.instance("map").look(TileLayer::new(&layer));
    }
}

#[test]
fn two_views_sharing_an_owner_keep_distinct_caches_and_teardown() {
    let mut sim = Sim::new::<OverlayTiles>((), 0, Identity::default()).unwrap();
    let tiles = Tiles::new(Atlas::flat(1, 1, &[[255; 4]]));
    let index = tiles.report_index();
    let mut renderer = Renderer::new(Default::default(), 1, 0);
    renderer.add(tiles);
    let size = Size {
        width: 128.0,
        height: 128.0,
    };
    let mut v0 = View::new(ViewId(0), size, 1.0);
    let mut v1 = View::new(ViewId(1), size, 1.0);
    renderer.advance(&mut sim, &mut [&mut v0, &mut v1], 1, &Settings::default());
    assert_eq!(renderer.report(&sim, &v0, 1.0).seen.len(), 2);
    assert_eq!(
        renderer.report(&sim, &v1, 1.0).seen.len(),
        2,
        "second view sharing an Owner name dropped tiles"
    );

    renderer.forget(ViewId(1));
    sim.edit(|w| {
        let mut layer = Layer::default();
        layer.set([0, 0], Cell { tile: 1, flags: 0 });
        w.insert_resource(layer);
    });
    renderer.advance(&mut sim, &mut [&mut v0], 0, &Settings::default());
    let report = renderer.report(&sim, &v0, 1.0);
    assert_eq!(
        report.seen.len(),
        1,
        "forgetting view 1 orphaned a chunk in view 0"
    );
    let chunks = chunk_report(&report.seen, &index);
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].chunk, [0, 0]);
}

#[test]
fn cycling_over_1024_chunks_reclaims_slots_and_bounds_style_rebuilds() {
    let mut sim = Sim::new::<StyledTiles>((), 0, Identity::default()).unwrap();
    let tiles = Tiles::new(Atlas::flat(1, 1, &[[255; 4]]));
    let work = tiles.counter();
    let mut renderer = Renderer::new(Default::default(), 1, 0);
    renderer.add(tiles);
    for k in 0..=1030i32 {
        sim.edit(|w| {
            let mut layer = Layer::default();
            layer.set([k * CHUNK, 0], Cell { tile: 1, flags: 0 });
            w.insert_resource(layer);
        });
        sim.present(&Settings::default());
        renderer.sync(&sim, &[]);
    }
    work.set(0);
    sim.edit(|w| w.resource_mut::<Style>().layer = 3);
    sim.present(&Settings::default());
    renderer.sync(&sim, &[]);
    assert_eq!(
        work.get(),
        1,
        "style rebuild re-walked retired historical chunks"
    );
}

#[test]
fn more_than_1024_live_chunks_refuses_with_e0406_before_mutating() {
    let mut sim = Sim::new::<StyledTiles>((), 0, Identity::default()).unwrap();
    let tiles = Tiles::new(Atlas::flat(1, 1, &[[255; 4]]));
    let mut renderer = Renderer::new(Default::default(), 1, 0);
    renderer.add(tiles);
    sim.edit(|w| {
        let mut layer = Layer::default();
        for k in 0..1025i32 {
            layer.set([k * CHUNK, 0], Cell { tile: 1, flags: 0 });
        }
        w.insert_resource(layer);
    });
    sim.present(&Settings::default());
    let before = renderer.counters();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        renderer.sync(&sim, &[]);
    }))
    .expect_err("expected E0406 refusal");
    let text = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    assert!(text.contains("E0406"), "expected E0406, got: {text}");
    assert_eq!(
        renderer.counters().records_written,
        before.records_written,
        "E0406 mutated records before refusing"
    );
}
