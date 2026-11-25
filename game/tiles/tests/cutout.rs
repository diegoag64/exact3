#![cfg(not(target_arch = "wasm32"))]
#[path = "../../2d/tests/common/mod.rs"]
mod host;
use exact_game_2d::{Atlas, Blend, PixelArt, Shape, Sprite, Sprites};
use exact_game_core::{math::Vec2, *};
use exact_game_render_core::{
    Changes, Pass, Place, Producer, Records, Registrar, Renderer, Reported, Role, ViewMath,
};
use exact_game_tiles::{Cell, Layer, TileLayer, Tiles};
use exact_gpu_device::Device;

#[derive(Clone, PartialEq)]
struct Background;
struct Backdrop(Sprites);
impl Producer for Backdrop {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.0.register_for::<Background>(r, "backdrop");
    }
    fn sync(&mut self, c: &Changes<'_>, r: &mut Records<'_>) {
        self.0.sync(c, r);
    }
    fn report(&self, v: &ViewMath, r: &mut Reported<'_>) {
        self.0.report(v, r);
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.0.draw(role, pass);
    }
}

#[derive(Clone, Copy, Data)]
struct Mode(u8);
components! { resources: [Mode], looks: [Background], }
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_tiles::list())
            .list(exact_game_render_core::list())
            .paged::<Layer>()
    }
    fn setup(w: &mut World, _: &()) {
        let mut cells = Layer::default();
        cells.set([0, 0], Cell { tile: 1, flags: 0 });
        w.insert_resource(cells);
        w.insert_resource(Mode(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let mut layer = TileLayer::new(&out.resource::<Layer>(w));
            layer.blend = match out.resource::<Mode>(w).0 {
                0 => Blend::Opaque,
                1 => Blend::Alpha,
                _ => Blend::Add,
            };
            out.instance("tiles")
                .look(layer)
                .look(Place(host::at(-0.5, -0.5, 0.0)));
            out.instance("background")
                .look(Shape::rounded_box(Vec2::splat(0.5), 0.0, [64, 0, 0, 255]))
                .look(Place(host::at(0.0, 0.0, -2.0)));
            for (name, cell, y, z, height) in [
                ("behind", 1, 0.0, -1.0, 0.2),
                ("front", 2, -1.0 / 3.0, 1.0, 0.2),
            ] {
                out.instance(name)
                    .look(Sprite::cell(cell, Vec2::new(1.0, height)))
                    .look(Place(host::at(0.0, y, z)));
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(2.0)));
    }
}

// RGBA8 stores the nearest representable alpha to 0.49 and 0.5.
const ALPHAS: [u8; 3] = [125, 128, 255];
fn check(_seed: u8, pixel: bool) -> Result<(), String> {
    let mut device = host::gpu::open("tile cutout and blend").expect("an adapter");
    let mut sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let mut renderer = Renderer::new(Default::default(), device.generation(), 1);
    let tiles = Tiles::new(Atlas::from_rgba(
        [3, 1],
        ALPHAS.into_iter().flat_map(|a| [0, 0, 255, a]).collect(),
    ));
    #[cfg(debug_assertions)]
    let tiles = {
        let mut tiles = tiles;
        if _seed == 3 {
            tiles.seed_ignore_blend();
        }
        if _seed == 4 {
            tiles.seed_ignore_alpha();
        }
        tiles
    };
    renderer.add(Backdrop(Sprites::without_atlas().shapes()));
    renderer.add(tiles);
    renderer.add(
        Sprites::new(Atlas::flat(
            1,
            3,
            &[[64, 0, 0, 255], [0, 255, 0, 255], [0, 255, 255, 255]],
        ))
        .pixel_art(PixelArt::new([120, 120])),
    );
    let mut view = host::view(240, 240, 1.0);
    if pixel {
        PixelArt::new([120, 120])
            .integer_scale([0, 0, 0, 255])
            .snapping()
            .attach(&mut renderer, view.id());
    }
    host::gpu::attach(&mut device, 0, [240, 240])?;
    for mode in [0, 1, 2, 0] {
        sim.edit(|w| w.resource_mut::<Mode>().0 = mode);
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        let frame = renderer.frame(&sim, &view, 1.0, host::target(0, device.generation()));
        #[cfg(debug_assertions)]
        let mut frame = frame;
        #[cfg(debug_assertions)]
        for command in &mut frame.commands {
            if let exact_gpu_device::Command::CreateShaderModule(_, source, _) = command {
                let old = std::str::from_utf8(
                    &frame.bytes[source.offset as usize..(source.offset + source.length) as usize],
                )
                .unwrap();
                let needle = "if (blend == 0u && s.a < 0.5) { discard; }";
                let patch = match _seed {
                    1 => "if (blend == 0u) { discard; }",
                    2 => "if (blend == 0u && s.a < 0.5) { return vec4f(0.0); }",
                    _ => needle,
                };
                if old.contains(needle) {
                    let new = old.replace(needle, patch);
                    source.offset = frame.bytes.len() as u32;
                    source.length = new.len() as u32;
                    frame.bytes.extend(new.as_bytes());
                }
            }
        }
        let pixels = host::gpu::draw(&mut device, frame, 0)?;
        for (i, x) in [80, 120, 160].into_iter().enumerate() {
            let a = ALPHAS[i] as f32 / 255.0;
            let top = match mode {
                0 if i == 0 => [64, 0, 0, 255],
                0 => [0, 0, 255, 255],
                1 => [(64.0 * (1.0 - a)).round() as u8, 0, ALPHAS[i], 255],
                _ => [64, 0, ALPHAS[i], 255],
            };
            let behind = if mode == 0 && i != 0 {
                [0, 0, 255, 255]
            } else {
                [0, 255, 0, 255]
            };
            for (y, want, why) in [
                (80, top, "colour"),
                (120, behind, "depth"),
                (160, [0, 255, 255, 255], "front"),
            ] {
                let got = pixels[y * 240 + x];
                if got != want {
                    return Err(format!(
                        "{why}: mode {mode}, texel {i}, pixel {pixel}: {got:?}, wanted {want:?}"
                    ));
                }
            }
        }
    }
    Ok(())
}
#[test]
fn cutout_threshold_depth_blends_and_live_change() {
    for pixel in [false, true] {
        check(0, pixel).unwrap();
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_cutout_failures_are_refused() {
    for (seed, why) in [(1, "colour"), (2, "depth"), (3, "colour"), (4, "colour")] {
        let result = check(seed, false);
        eprintln!("seed {seed}: {result:?}");
        host::refused(result, why);
    }
}
