//! Fractional coverage, wrapped arcs, and additive colour, checked on the device.
#![cfg(not(target_arch = "wasm32"))]
mod common;
use common::gpu::*;
use common::*;
use exact_game_2d::*;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_gpu_wgpu::WgpuDevice;

#[derive(Clone, Copy, Default, Debug, PartialEq, Data)]
struct Spec {
    kind: u32,
    offset: f32,
}
components! { saved: [Spec], }
struct Pixels;
impl Game for Pixels {
    type Args = Spec;
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn setup(w: &mut World, args: &Spec) {
        let mut pose = at(0.5 - args.offset, -0.5 - args.offset, 0.);
        if matches!(args.kind, 1 | 2 | 13 | 15) {
            pose.scale = Vec3::new(2., 1., 1.);
        }
        w.spawn((*args, Transform(pose)));
        if args.kind == 0 || args.kind == 6 {
            w.spawn((
                Spec {
                    kind: if args.kind == 6 { 12 } else { 9 },
                    offset: 0.,
                },
                Transform(at(0., 0., -1.)),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Spec) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Spec>(w, |_, s, out| match s.kind {
            0 => {
                out.look(Shape::circle(20., [255, 0, 0, 255]));
            }
            1 | 2 => {
                out.look(Shape::circle(20., [255; 4]).blend(Blend::Alpha));
            }
            3 => {
                out.look(Shape::ring(20., 0.1, [255; 4]).blend(Blend::Alpha));
            }
            4 => {
                out.look(
                    Shape::arc(
                        20.,
                        4.,
                        3. * std::f32::consts::PI / 4.,
                        -3. * std::f32::consts::PI / 4.,
                        [255; 4],
                    )
                    .blend(Blend::Alpha),
                );
            }
            5 => {
                out.look(Shape::line(Vec2::ZERO, 10., [255; 4]).blend(Blend::Alpha));
            }
            6 => {
                out.look(
                    Sprite::cell(0, Vec2::splat(60.))
                        .tint([80, 40, 0, 128])
                        .blend(Blend::Add),
                );
            }
            7 => {
                out.look(Shape::arc(20., 4., 1., 1., [255; 4]).blend(Blend::Alpha));
            }
            8 => {
                out.look(Shape::arc(20., 4., 0., 7., [255; 4]).blend(Blend::Alpha));
            }
            10 => {
                out.look(Shape::line(Vec2::new(40., 0.), 0.1, [255; 4]).blend(Blend::Alpha));
            }
            13 => {
                out.look(
                    Shape::arc(20., 4., 0., std::f32::consts::FRAC_PI_2, [255; 4])
                        .blend(Blend::Alpha),
                );
            }
            15 => {
                out.look(Shape::capsule(Vec2::new(20., 0.), 5., [255; 4]).blend(Blend::Alpha));
            }
            14 => {
                out.look(Shape::capsule(Vec2::new(40., 0.), 0.05, [255; 4]).blend(Blend::Alpha));
            }
            12 => {
                out.look(
                    Sprite::cell(0, Vec2::splat(100.))
                        .tint([0, 0, 200, 128])
                        .blend(Blend::Alpha),
                );
            }
            _ => {
                out.look(
                    Sprite::cell(0, Vec2::splat(100.))
                        .tint([0, 0, 200, 255])
                        .order(Order::Key(1)),
                );
            }
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let perspective = w.query::<&Spec>().iter().any(|(_, s)| s.kind == 2);
        v.camera(if perspective {
            Camera::new(
                at(0., 0., 64.),
                Lens::perspective(std::f32::consts::FRAC_PI_2, 0.1),
            )
        } else {
            Camera::new(Pose::IDENTITY, Lens::orthographic(128.))
        });
    }
}
fn picture(
    _device: &mut WgpuDevice,
    kind: u32,
    offset: f32,
    fault: Option<Fault2d>,
) -> Result<Vec<[u8; 4]>, String> {
    let mut fresh = open("pixel fixture").ok_or("adapter unavailable")?;
    let device = &mut fresh;
    attach(device, 0, [128, 128])?;
    let mut sim = Sim::new::<Pixels>(Spec { kind, offset }, 1, Identity::default()).unwrap();
    let mut producer = Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).shapes();
    inject(&mut producer, fault);
    let mut r = new_renderer(producer, 1);
    #[cfg(debug_assertions)]
    if fault == Some(Fault2d::AddAsOpaque) {
        r.inject(exact_game_render_core::RenderFault::BlendIgnored);
    }
    #[cfg(debug_assertions)]
    if fault == Some(Fault2d::AddAlphaChanges) {
        r.inject(exact_game_render_core::RenderFault::AddAlphaChanges);
    }
    let mut v = view(128, 128, 1.);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let mut frame = r.frame(&sim, &v, 1., target(0, 1));
    if kind == 6 {
        for command in &mut frame.commands {
            if let exact_gpu_device::Command::BeginRenderPass(pass) = command {
                pass.colors[0].load =
                    exact_gpu_device::ColorLoad::Clear([exact_gpu_device::Scalar::new(0.); 4]);
            }
        }
    }
    draw(device, frame, 0)
}
fn pixel(p: &[[u8; 4]], x: usize, y: usize) -> [u8; 4] {
    p[y * 128 + x]
}
fn near(got: [u8; 4], want: [u8; 4], tol: i16) -> bool {
    (0..4).all(|i| (got[i] as i16 - want[i] as i16).abs() <= tol)
}
fn rim(fault: Option<Fault2d>) -> Check {
    let Some(mut d) = open("opaque_circle_rim") else {
        return Ok(());
    };
    let p = picture(&mut d, 0, 0.25, fault)?;
    let got = pixel(&p, 84, 64);
    ensure!(
        near(got, [64, 0, 150, 255], 5),
        "rim blends with later farther sprite: {got:?}"
    );
    Ok(())
}
#[test]
fn opaque_rim_does_not_occlude_later_farther_sprite() {
    rim(None).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_rim_writing_depth_is_refused() {
    refused(rim(Some(Fault2d::RimWritesDepth)), "rim blends");
}
fn edges(fault: Option<Fault2d>) -> Check {
    let Some(mut d) = open("fractional_scaled_edges") else {
        return Ok(());
    };
    for kind in [1, 2] {
        for offset in [-0.75f32, -0.25, 0.25, 0.75] {
            let p = picture(&mut d, kind, offset, fault)?;
            let c = ((0.5 - offset).clamp(0., 1.) * 255.).round() as u8;
            for (x, y) in [(104, 64), (64, 44)] {
                let got = pixel(&p, x, y);
                ensure!(
                    near(got, [c, c, c, 255], 5),
                    "one-pixel edge kind={kind} offset={offset}: {got:?}, expected {c}"
                );
            }
        }
    }
    Ok(())
}
#[test]
fn fractional_edges_are_one_pixel_under_anisotropy_and_perspective() {
    edges(None).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_tenth_width_edge_is_refused() {
    refused(edges(Some(Fault2d::NarrowEdge)), "one-pixel edge");
}
#[test]
fn a_tenth_pixel_ring_fades_to_a_tenth_coverage() {
    let Some(mut d) = open("thin_ring") else {
        return;
    };
    let p = picture(&mut d, 3, 0., None).unwrap();
    assert!(
        near(pixel(&p, 84, 64), [26, 26, 26, 255], 3),
        "thin ring {:?}",
        pixel(&p, 84, 64)
    );
}
fn arcs(fault: Option<Fault2d>) -> Check {
    let Some(mut d) = open("wrapped_arc") else {
        return Ok(());
    };
    let p = picture(&mut d, 4, 0., fault)?;
    for (x, y) in [(44, 60), (44, 68)] {
        ensure!(
            pixel(&p, x, y) == [255; 4],
            "wrapped arc on both sides of pi: {:?}",
            pixel(&p, x, y)
        );
    }
    ensure!(
        pixel(&p, 84, 64) == [0, 0, 0, 255],
        "short arc excludes positive x"
    );
    let p = picture(&mut d, 7, 0., fault)?;
    ensure!(
        pixel(&p, 84, 64) == [0, 0, 0, 255],
        "equal angles are empty"
    );
    let p = picture(&mut d, 8, 0., fault)?;
    ensure!(pixel(&p, 84, 64) == [255; 4], "full sweep is ring");
    Ok(())
}
#[test]
fn arcs_wrap_across_pi_and_distinguish_empty_and_full_turns() {
    arcs(None).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_unwrapped_arc_is_refused() {
    refused(arcs(Some(Fault2d::UnwrappedArc)), "wrapped arc");
}
fn zero_dot(fault: Option<Fault2d>) -> Check {
    let Some(mut d) = open("zero_line") else {
        return Ok(());
    };
    let p = picture(&mut d, 5, 0., fault)?;
    ensure!(
        pixel(&p, 64, 64) == [255; 4]
            && pixel(&p, 70, 64) == [0, 0, 0, 255]
            && pixel(&p, 68, 60) == [0, 0, 0, 255],
        "zero line is a circular dot"
    );
    Ok(())
}
fn additive(fault: Option<Fault2d>) -> Check {
    let Some(mut d) = open("additive") else {
        return Ok(());
    };
    let p = picture(&mut d, 6, 0., fault)?;
    ensure!(
        near(pixel(&p, 64, 64), [40, 20, 100, 128], 1),
        "additive {:?}",
        pixel(&p, 64, 64)
    );
    Ok(())
}
#[test]
fn additive_blend_scales_source_colour_and_keeps_destination_alpha() {
    additive(None).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_additive_replacement_is_refused() {
    refused(additive(Some(Fault2d::AddAsOpaque)), "additive");
}

#[test]
fn a_tenth_pixel_line_fades_to_a_tenth_coverage() {
    let Some(mut d) = open("thin line") else {
        return;
    };
    let p = picture(&mut d, 10, 0., None).unwrap();
    assert!(
        near(pixel(&p, 84, 64), [26, 26, 26, 255], 3),
        "thin line {:?}",
        pixel(&p, 84, 64)
    );
}

#[test]
fn zero_length_line_is_a_dot() {
    zero_dot(None).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_zero_line_box_is_refused() {
    refused(zero_dot(Some(Fault2d::CircleAsBox)), "circular dot");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_additive_alpha_change_is_refused() {
    refused(additive(Some(Fault2d::AddAlphaChanges)), "additive");
}

fn caps(fault: Option<Fault2d>, thin: bool) -> Check {
    let Some(mut d) = open("cap coverage") else {
        return Ok(());
    };
    if thin {
        let p = picture(&mut d, 14, 0., fault)?;
        for x in [64, 84, 104] {
            let got = pixel(&p, x, 64);
            ensure!(
                near(got, [26, 26, 26, 255], 3),
                "thin capsule cap x={x}: {got:?}"
            );
        }
    } else {
        for offset in [-0.75, -0.25, 0.25, 0.75] {
            let p = picture(&mut d, 13, offset, fault)?;
            let c = ((0.5 + offset).clamp(0., 1.) * 255.).round() as u8;
            for (x, y) in [(104, 64), (64, 44)] {
                let got = pixel(&p, x, y);
                ensure!(
                    near(got, [c, c, c, 255], 5),
                    "arc cap ({x},{y}) offset={offset}: {got:?}, expected {c}"
                );
            }
            let p = picture(&mut d, 15, offset, fault)?;
            let c = ((0.5 - offset).clamp(0., 1.) * 255.).round() as u8;
            let got = pixel(&p, 114, 64);
            ensure!(
                near(got, [c, c, c, 255], 5),
                "capsule cap offset={offset}: {got:?}, expected {c}"
            );
        }
    }
    Ok(())
}
#[test]
fn anisotropic_arc_caps_have_one_pixel_edges() {
    caps(None, false).unwrap();
}
#[test]
fn thin_capsule_ends_and_middle_have_tenth_coverage() {
    caps(None, true).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_radial_cap_metric_is_refused() {
    refused(caps(Some(Fault2d::RadialCaps), false), "arc cap");
    refused(caps(Some(Fault2d::RadialCaps), true), "thin capsule cap");
}
