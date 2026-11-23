//! Acceptance checks for integer scale, draw-time snapping and layer parallax.

mod common;
use common::*;
use exact_game_2d::{describe, Atlas, DrawnKind, Fault2d, PixelArt, Sprite, Sprites};
use exact_game_core::math::Vec2;
use exact_game_core::*;
use exact_game_render_core::{
    Changes, Pass, Producer, Records, Registrar, RenderFault, Reported, Role, ScheduledPass,
    ViewMath,
};
use exact_gpu_device::{ColorLoad, Command};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Tile {
    layer: i16,
    x: f32,
}
components! { saved: [Tile], }

struct Pixels;
impl Game for Pixels {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Tile { layer: 0, x: 0.5 }, Transform(at(0.5, 0.0, 0.0))));
        w.spawn((Tile { layer: 1, x: 0.5 }, Transform(at(0.5, 2.0, 0.0))));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Tile>(w, |_, tile, out| {
            out.look(Sprite::cell(0, Vec2::new(2.0, 1.0)).layer(tile.layer));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        let shift = v.anchor("lens-shift").map_or(0.0, |rect| rect.x);
        let turn = v.anchor("camera-turn").map_or(0.0, |rect| rect.x);
        let tilt = v.anchor("camera-tilt").map_or(0.0, |rect| rect.x);
        let mut pose = at(2.6, 0.0, 10.0);
        pose.rotation =
            exact_game_core::math::Quat::from_axis_angle(exact_game_core::math::Vec3::Z, turn)
                * exact_game_core::math::Quat::from_axis_angle(
                    exact_game_core::math::Vec3::X,
                    tilt,
                );
        v.camera(Camera::new(
            pose,
            Lens::orthographic(8.0).with_shift(Vec2::new(shift, 0.0)),
        ));
    }
}

fn producer(fault: Option<Fault2d>) -> Sprites {
    let mut p = Sprites::new(Atlas::new(
        [2, 1],
        [1, 1],
        vec![255, 0, 0, 255, 0, 0, 255, 255],
    ))
    .pixel_art(pixel_options());
    inject(&mut p, fault);
    p
}

fn pixel_options() -> PixelArt {
    PixelArt::new([16, 8])
        .integer_scale([9, 19, 29, 255])
        .snapping()
        .parallax(1, 0.0)
}

fn run(size: [u32; 2], fault: Option<Fault2d>) -> (exact_game_render_core::Renderer, Sim, View) {
    let mut sim = Sim::new::<Pixels>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(producer(fault), 1);
    let mut v = view(size[0], size[1], 1.0);
    let options = match fault {
        Some(Fault2d::FractionalScale) => PixelArt::new([16, 8]).snapping().parallax(1, 0.0),
        Some(Fault2d::BilinearPlacement) => PixelArt::new([16, 8])
            .integer_scale([9, 19, 29, 255])
            .parallax(1, 0.0),
        _ => pixel_options(),
    };
    options.attach(&mut renderer, v.id());
    renderer.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    (renderer, sim, v)
}

fn check_integer(fault: Option<Fault2d>) -> Check {
    for (size, viewport) in [([32, 16], [0, 0, 32, 16]), ([40, 30], [4, 7, 32, 16])] {
        let (mut renderer, sim, view) = run(size, fault);
        let report = renderer.report(&sim, &view, 1.0);
        let sprite = report.seen.iter().find_map(describe).unwrap();
        let virtual_rect = report.virtual_rect(sprite.rect);
        ensure!(
            virtual_rect.iter().all(|v| v.is_finite()),
            "virtual rectangle absent"
        );
        let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
        let got = frame.commands.iter().find_map(|command| match command {
            Command::SetViewport(v) => Some([
                v.x.value() as u32,
                v.y.value() as u32,
                v.width.value() as u32,
                v.height.value() as u32,
            ]),
            _ => None,
        });
        ensure!(
            got == Some(viewport),
            "surface {size:?} used viewport {got:?}, expected {viewport:?}"
        );
        let bars = frame.commands.iter().find_map(|command| match command {
            Command::BeginRenderPass(pass) => pass.colors.first().and_then(|c| match c.load {
                ColorLoad::Clear(v) => Some(v.map(|x| (x.value() * 255.0).round() as u8)),
                _ => None,
            }),
            _ => None,
        });
        ensure!(bars == Some([9, 19, 29, 255]), "bars were {bars:?}");
    }
    Ok(())
}

fn view_digest(renderer: &exact_game_render_core::Renderer, sim: &Sim, view: &View) -> Vec<u32> {
    let report = renderer.report(sim, view, 1.0);
    report
        .seen
        .iter()
        .filter_map(describe)
        .flat_map(|seen| report.virtual_rect(seen.rect).map(f32::to_bits))
        .collect()
}

fn two_view_options(fault: Option<RenderFault>) -> Check {
    #[cfg(not(debug_assertions))]
    let _ = fault;
    let mut sim = Sim::new::<Pixels>((), 1, Identity::default()).unwrap();
    let options = pixel_options();
    let mut renderer = new_renderer(producer(None), 1);
    #[cfg(debug_assertions)]
    if let Some(fault) = fault {
        renderer.inject(fault);
    }
    let mut pixel = View::new(
        ViewId(1),
        Size {
            width: 40.0,
            height: 30.0,
        },
        1.0,
    );
    let mut plain = View::new(
        ViewId(2),
        Size {
            width: 40.0,
            height: 30.0,
        },
        1.0,
    );
    options.attach(&mut renderer, pixel.id());
    renderer.advance(
        &mut sim,
        &mut [&mut pixel, &mut plain],
        1,
        &Settings::default(),
    );
    drop(renderer.frame(&sim, &pixel, 1.0, target(0, 1)));
    drop(renderer.frame(&sim, &plain, 1.0, target(1, 1)));
    ensure!(
        !renderer.wants_frame(&sim, &pixel),
        "settled pixel view woke"
    );
    ensure!(
        !renderer.wants_frame(&sim, &plain),
        "settled plain view woke"
    );
    options.attach(&mut renderer, pixel.id());
    ensure!(
        !renderer.wants_frame(&sim, &pixel),
        "identical options woke view"
    );
    ensure!(
        !renderer.wants_frame(&sim, &plain),
        "identical options woke peer"
    );
    let pixel_before = view_digest(&renderer, &sim, &pixel);
    let plain_before = view_digest(&renderer, &sim, &plain);
    PixelArt::new([20, 15])
        .snapping()
        .attach(&mut renderer, plain.id());
    ensure!(
        !renderer.wants_frame(&sim, &pixel),
        "peer options woke pixel view"
    );
    ensure!(
        renderer.wants_frame(&sim, &plain),
        "changed plain view slept"
    );
    drop(renderer.frame(&sim, &plain, 1.0, target(1, 1)));
    ensure!(
        view_digest(&renderer, &sim, &pixel) == pixel_before,
        "peer picture changed"
    );
    let plain_changed = view_digest(&renderer, &sim, &plain);
    ensure!(
        plain_changed != plain_before,
        "plain picture stayed unchanged"
    );
    PixelArt::new([8, 4])
        .snapping()
        .attach(&mut renderer, pixel.id());
    ensure!(
        renderer.wants_frame(&sim, &pixel),
        "changed pixel view slept"
    );
    ensure!(
        !renderer.wants_frame(&sim, &plain),
        "pixel options woke peer"
    );
    ensure!(
        view_digest(&renderer, &sim, &plain) == plain_changed,
        "peer picture changed twice"
    );
    Ok(())
}

#[test]
fn two_views_keep_independent_pixel_art_options() {
    two_view_options(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_pixel_options_that_leave_a_view_asleep_are_refused() {
    refused(
        two_view_options(Some(RenderFault::PixelOptionsAsleep)),
        "changed plain view slept",
    );
}

#[test]
fn integer_scale_clears_bars_once_and_later_passes_load() {
    let (mut renderer, sim, view) = run([40, 30], None);
    let passes = [
        ScheduledPass::color().clear(Some([0.2, 0.3, 0.4, 1.0]), true),
        ScheduledPass::color().clear(None, false),
    ];
    let frame = renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes);
    let loads = frame
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::BeginRenderPass(pass) => pass.colors.first().map(|color| color.load.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        matches!(loads.as_slice(), [ColorLoad::Clear(_), ColorLoad::Load]),
        "{loads:?}"
    );
}

struct FirstPass(Sprites);

impl Producer for FirstPass {
    fn register(&mut self, registrar: &mut Registrar<'_>) {
        self.0.register(registrar);
        registrar.passes(&["first"]);
    }
    fn sync(&mut self, changes: &Changes<'_>, records: &mut Records<'_>) {
        self.0.sync(changes, records);
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.0.draw(role, pass);
    }
    fn report(&self, view: &ViewMath, reported: &mut Reported<'_>) {
        self.0.report(view, reported);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pass_pixels(two: bool, seeded_clear: bool) -> Result<Vec<[u8; 4]>, String> {
    use common::gpu::{attach, draw, open};
    let Some(mut device) = open("two-pass pixel replay") else {
        return Ok(Vec::new());
    };
    attach(&mut device, 0, [40, 30])?;
    let mut sim = Sim::new::<Pixels>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(FirstPass(producer(None)), 1);
    let mut view = view(40, 30, 1.0);
    pixel_options().attach(&mut renderer, view.id());
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let first = ScheduledPass::color()
        .named("first")
        .clear(Some([0.2, 0.3, 0.4, 1.0]), true);
    let later = ScheduledPass::color()
        .named("later")
        .clear(seeded_clear.then_some([0.8, 0.1, 0.2, 1.0]), false);
    let passes = if two { vec![first, later] } else { vec![first] };
    draw(
        &mut device,
        renderer.frame_scheduled(&sim, &view, 1.0, target(0, 1), &passes),
        0,
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn two_pass_pixels(seed: bool) -> Check {
    let first = pass_pixels(false, false)?;
    if first.is_empty() {
        return Ok(());
    }
    let replay = pass_pixels(true, seed)?;
    ensure!(first == replay, "later pass changed the first pass pixels");
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn two_pass_replay_preserves_the_first_pass_pixels() {
    two_pass_pixels(false).unwrap();
}

#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
#[test]
fn seeded_later_clear_is_refused_by_two_pass_pixels() {
    refused(two_pass_pixels(true), "later pass changed");
}

#[test]
fn integer_scale_uses_the_largest_whole_multiple_and_reports_both_spaces() {
    check_integer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_fractional_integer_scale_is_refused() {
    refused(
        check_integer(Some(Fault2d::FractionalScale)),
        "used viewport",
    );
}

fn check_snap_and_parallax(fault: Option<Fault2d>) -> Check {
    let (renderer, sim, view) = run([40, 30], fault);
    let report = renderer.report(&sim, &view, 1.0);
    let sprites = report
        .seen
        .iter()
        .filter_map(describe)
        .filter(|s| s.kind == DrawnKind::Sprite)
        .collect::<Vec<_>>();
    ensure!(sprites.len() == 2, "reported {} sprites", sprites.len());
    for sprite in &sprites {
        let virtual_rect = report.virtual_rect(sprite.rect);
        let center = [
            (virtual_rect[0] + virtual_rect[2]) * 0.5,
            (virtual_rect[1] + virtual_rect[3]) * 0.5,
        ];
        ensure!(
            center.iter().all(|v| (v - v.round()).abs() < 0.0001),
            "snapped rectangle is {:?}",
            virtual_rect
        );
    }
    let fixed = report.virtual_rect(sprites[1].rect);
    ensure!(
        ((fixed[0] + fixed[2]) * 0.5 - 9.0).abs() < 0.001,
        "fixed layer moved with camera: {fixed:?}"
    );
    Ok(())
}

#[test]
fn positions_and_camera_snap_and_zero_parallax_fixes_a_layer_to_the_view() {
    check_snap_and_parallax(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unsnapped_placement_is_refused() {
    refused(
        check_snap_and_parallax(Some(Fault2d::BilinearPlacement)),
        "snapped rectangle",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_parallax_one_on_every_layer_is_refused() {
    refused(
        check_snap_and_parallax(Some(Fault2d::NoParallax)),
        "fixed layer moved",
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn checker_pixels(fault: Option<Fault2d>) -> Check {
    use common::gpu::{attach, draw, open};
    for scale in [1usize, 2, 3] {
        let size = [16 * scale as u32, 8 * scale as u32];
        let Some(mut device) = open("checker_pixels") else {
            return Ok(());
        };
        attach(&mut device, 0, size)?;
        let (mut renderer, sim, view) = run(size, fault);
        let report = renderer.report(&sim, &view, 1.0);
        let fixed = report
            .seen
            .iter()
            .filter_map(describe)
            .find(|seen| seen.layer == 1)
            .expect("fixed checker");
        let virtual_rect = report.virtual_rect(fixed.rect);
        let virtual_x = (virtual_rect[0] + virtual_rect[2]) * 0.5;
        let surface_x = (fixed.rect[0] + fixed.rect[2]) * 0.5;
        ensure!(
            (virtual_x - 9.0).abs() < 0.001,
            "scale {scale} virtual tie was {virtual_x}"
        );
        ensure!(
            (surface_x - 9.0 * scale as f32).abs() < 0.001,
            "scale {scale} surface tie was {surface_x}"
        );
        let pixels = draw(
            &mut device,
            renderer.frame(&sim, &view, 1.0, target(0, 1)),
            0,
        )?;
        let mut drawn = 0;
        for pixel in &pixels {
            if *pixel == [9, 19, 29, 255] || *pixel == [0, 0, 0, 255] {
                continue;
            }
            drawn += 1;
            ensure!(
                *pixel == [255, 0, 0, 255] || *pixel == [0, 0, 255, 255],
                "checker at scale {scale} made {pixel:?}"
            );
        }
        let first_y = 3 * scale / 2;
        for y in first_y..first_y + scale {
            for x in 8 * scale..9 * scale {
                ensure!(
                    pixels[y * size[0] as usize + x] == [255, 0, 0, 255],
                    "scale {scale} red checker moved at {x},{y}: {:?}",
                    pixels[y * size[0] as usize + x]
                );
            }
            for x in 9 * scale..10 * scale {
                ensure!(
                    pixels[y * size[0] as usize + x] == [0, 0, 255, 255],
                    "scale {scale} blue checker moved at {x},{y}: {:?}",
                    pixels[y * size[0] as usize + x]
                );
            }
        }
        ensure!(drawn > 0, "checker at scale {scale} drew no texel");
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn shifted_or_rotated_pixels(anchor: &str, value: f32, fault: Option<Fault2d>) -> Check {
    use common::gpu::{attach, draw, open};
    let Some(mut device) = open("parallax camera") else {
        return Ok(());
    };
    let size = [48, 24];
    attach(&mut device, 0, size)?;
    let mut sim = Sim::new::<Pixels>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(producer(fault), 1);
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 48.0,
            height: 24.0,
        },
        1.0,
    )
    .with_anchor(
        anchor,
        Rect {
            x: value,
            ..Rect::default()
        },
    );
    pixel_options().attach(&mut renderer, view.id());
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let reports = renderer
        .report(&sim, &view, 1.0)
        .seen
        .iter()
        .filter_map(describe)
        .collect::<Vec<_>>();
    let pixels = draw(
        &mut device,
        renderer.frame(&sim, &view, 1.0, target(0, 1)),
        0,
    )?;
    for report in reports {
        let [x0, y0, x1, y1] = report.rect;
        let found = pixels.iter().enumerate().any(|(at, pixel)| {
            if *pixel != [255, 0, 0, 255] && *pixel != [0, 0, 255, 255] {
                return false;
            }
            let x = (at % size[0] as usize) as f32 + 0.5;
            let y = (at / size[0] as usize) as f32 + 0.5;
            x >= x0 && x <= x1 && y >= y0 && y <= y1
        });
        ensure!(
            found,
            "{anchor}={value} report {:?} contains no drawn pixel",
            report.rect
        );
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn parallax_preserves_lens_shift_and_rotated_camera_translation_on_gpu() {
    shifted_or_rotated_pixels("lens-shift", 0.25, None).unwrap();
    shifted_or_rotated_pixels("camera-turn", 0.2, None).unwrap();
    shifted_or_rotated_pixels("camera-tilt", 0.2, None).unwrap();
}

#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
#[test]
fn seeded_camera_z_parallax_is_refused_by_checker_colours() {
    refused(
        shifted_or_rotated_pixels("camera-tilt", 0.2, Some(Fault2d::ParallaxZ)),
        "contains no drawn pixel",
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn checker_texels_stay_exact_at_two_scales_and_view_sizes() {
    checker_pixels(None).unwrap();
}

#[cfg(all(not(target_arch = "wasm32"), debug_assertions))]
#[test]
fn seeded_bilinear_checker_is_refused_by_pixels() {
    refused(
        checker_pixels(Some(Fault2d::BilinearPlacement)),
        "virtual tie",
    );
}
