#![forbid(unsafe_code)]
#![cfg(not(target_arch = "wasm32"))]
#[path = "../../2d/tests/common/mod.rs"]
mod host;

use exact_game_2d::{Atlas, Number, Shape, Sprites, Text};
use exact_game_core::{math::Vec2, *};
use exact_game_render_core::{Place, Renderer};
use exact_game_tiles::{Cell, Layer, TileLayer, Tiles};
use exact_gpu_device::Device;

#[derive(Clone, Copy, Data)]
struct Case(u8);
components! { resources: [Case], }

struct Drawing;
impl Game for Drawing {
    type Args = u8;
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_tiles::list())
            .list(exact_game_render_core::list())
            .paged::<Layer>()
            .list(list())
    }
    fn setup(w: &mut World, case: &u8) {
        w.insert_resource(Case(*case));
        let mut cells = Layer::default();
        cells.set([0, 0], Cell { tile: 1, flags: 0 });
        w.insert_resource(cells);
    }
    fn tick(_: &mut World, _: &Input, _: &u8) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let case = out.resource::<Case>(w).0;
            if case == 2 {
                out.instance("label")
                    .look(Text::new("BELLS", 0.44, [255; 4]))
                    .look(Place(host::at(-1.6, 0.0, 0.0)));
                out.instance("number")
                    .look(Number::new(0, 0.44, [255; 4]))
                    .look(Place(host::at(1.6, 0.0, 0.0)));
            } else {
                let layer = TileLayer::new(&out.resource::<Layer>(w));
                out.instance("tiles")
                    .look(layer)
                    .look(Place(host::at(-0.5, -0.5, 0.0)));
                for (key, x, colour) in [
                    ("left", -0.25, [255, 0, 0, 255]),
                    ("right", 0.25, [0, 255, 0, 255]),
                ] {
                    out.instance(key)
                        .look(Shape::rounded_box(Vec2::new(0.25, 0.5), 0.0, colour).layer(-10))
                        .look(Place(host::at(x, 0.0, 0.0)));
                }
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(2.0)));
    }
}

fn picture(case: u8, tiles_first: bool, _seed: bool) -> Vec<[u8; 4]> {
    let mut device = host::gpu::open("2D drawing rules").expect("drawing needs an adapter");
    let mut sim = Sim::new::<Drawing>(case, 0, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Default::default(), device.generation(), 1);
    let atlas = Atlas::flat(1, 1, &[[0, 0, 255, 255]]);
    let tiles = Tiles::new(atlas);
    let sprites = Sprites::without_atlas().shapes().text().numbers();
    #[cfg(debug_assertions)]
    let (tiles, sprites) = {
        let mut sprites = sprites;
        if _seed {
            sprites.seed_number_metrics();
        }
        (tiles, sprites)
    };
    if tiles_first {
        renderer.add(tiles);
        renderer.add(sprites);
    } else {
        renderer.add(sprites);
        renderer.add(tiles);
    }
    let size = [if case == 2 { 400 } else { 200 }, 200];
    let mut view = host::view(size[0], size[1], 1.0);
    sim.present(&Settings::default());
    sim.view(&mut view, &Settings::default());
    renderer.sync(&sim, &[&view]);
    host::gpu::attach(&mut device, 0, size).unwrap();
    let frame = renderer.frame(&sim, &view, 1.0, host::target(0, device.generation()));
    host::gpu::draw(&mut device, frame, 0).unwrap()
}

fn ordering() -> Result<(), String> {
    let a = picture(0, true, false);
    let b = picture(0, false, false);
    let changed = a.iter().zip(&b).filter(|(a, b)| a != b).count();
    if changed != 0 || a[100 * 200 + 100] != [0, 0, 255, 255] {
        return Err(format!(
            "registration changes {changed} pixels; centre {:?} / {:?}",
            a[20100], b[20100]
        ));
    }
    Ok(())
}

fn baseline(seed: bool) -> Result<(), String> {
    let pixels = picture(2, false, seed);
    let rows = |start: usize, end: usize| {
        (0..200)
            .filter(|&y| (start..end).any(|x| pixels[y * 400 + x] == [255; 4]))
            .collect::<Vec<_>>()
    };
    let text = rows(0, 220);
    let number = rows(300, 400);
    if text.is_empty() || text.first() != number.first() || text.last() != number.last() {
        return Err(format!(
            "text cap/baseline {:?}/{:?}; number {:?}/{:?}",
            text.first(),
            text.last(),
            number.first(),
            number.last()
        ));
    }
    Ok(())
}

// Each entry must fail until its implementation lands (LLP 1177.010 W1).
const PENDING: &[&str] = &["ordering"];

#[test]
fn drawing_rules() {
    for (name, check) in [
        ("ordering", ordering as fn() -> _),
        ("baseline", || baseline(false)),
    ] {
        let result: Result<(), String> = check();
        eprintln!("{name}: {result:?}");
        assert_eq!(
            result.is_err(),
            PENDING.contains(&name),
            "{name}: {result:?}"
        );
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_number_offsets_are_refused() {
    host::refused(baseline(true), "text cap/baseline");
}
