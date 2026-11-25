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

/// Which seed a picture draws with: none, the old number metrics, or the backdrop's
/// producer leaving `layer` out of its depth.
#[derive(Clone, Copy, PartialEq)]
enum Seed {
    None,
    NumberMetrics,
    #[cfg(debug_assertions)]
    LayerOmitted,
}

fn picture(case: u8, tiles_first: bool, _seed: Seed) -> Vec<[u8; 4]> {
    let mut device = host::gpu::open("2D drawing rules").expect("drawing needs an adapter");
    let mut sim = Sim::new::<Drawing>(case, 0, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Default::default(), device.generation(), 1);
    // A cutout tile whose top right texel is a hole.
    let blue = [0, 0, 255, 255];
    let atlas = Atlas::from_rgba([2, 2], [blue, [0; 4], blue, blue].concat());
    let tiles = Tiles::new(atlas);
    let sprites = Sprites::without_atlas().shapes().text().numbers();
    #[cfg(debug_assertions)]
    let (tiles, sprites) = {
        let mut sprites = sprites;
        if _seed == Seed::NumberMetrics {
            sprites.seed_number_metrics();
        }
        if _seed == Seed::LayerOmitted {
            sprites.seed_layer_depth(exact_game_2d::LayerDepthSeed::Omitted);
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

/// The backdrop on layer -10 is behind the tile on layer 0 at one z, whichever
/// producer was added first, and shows through the tile's hole.
fn ordering(seed: Seed) -> Result<(), String> {
    let a = picture(0, true, seed);
    let b = picture(0, false, seed);
    let changed = a.iter().zip(&b).filter(|(a, b)| a != b).count();
    // The tile covers pixels 50 to 150 each way; its top right quarter is a hole
    // over the green backdrop.
    let (solid, hole) = (b[125 * 200 + 75], b[75 * 200 + 125]);
    if changed != 0 || solid != [0, 0, 255, 255] || hole != [0, 255, 0, 255] {
        return Err(format!(
            "registration changes {changed} pixels; solid {solid:?}, hole {hole:?}"
        ));
    }
    Ok(())
}

fn baseline(seed: bool) -> Result<(), String> {
    let seed = if seed {
        Seed::NumberMetrics
    } else {
        Seed::None
    };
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

#[test]
fn a_backdrop_on_a_lower_layer_is_behind_the_tiles_at_their_z() {
    ordering(Seed::None).unwrap();
}

#[test]
fn text_and_numbers_share_a_baseline() {
    baseline(false).unwrap();
}

#[test]
#[cfg(debug_assertions)]
fn seeded_number_offsets_are_refused() {
    host::refused(baseline(true), "text cap/baseline");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_layer_left_out_of_the_backdrops_depth_is_refused() {
    host::refused(ordering(Seed::LayerOmitted), "registration changes");
}
