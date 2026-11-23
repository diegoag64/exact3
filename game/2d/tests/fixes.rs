//! Full precision order, scoped poses, and optional emitters.
mod common;
use common::*;
use exact_game_2d::*;
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::Place;
#[cfg(debug_assertions)]
use exact_game_render_core::RenderFault;
use exact_gpu_device::Command;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Item {
    which: u32,
    value: i64,
}
components! { saved: [Item], }
struct Scene;
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, which: &u32) {
        for i in 0..if *which <= 1 { 2 } else { 1 } {
            w.spawn((
                Item {
                    which: *which,
                    value: if *which == 1 {
                        16_777_216 - i as i64
                    } else {
                        i as i64
                    },
                },
                Transform(at(0., 65536. + i as f32 * 0.5, 0.)),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, item, out| match item.which {
            0 | 1 => {
                out.look(Sprite::cell(0, Vec2::ONE).order(if item.which == 0 {
                    Order::Y
                } else {
                    Order::Key(item.value as i32)
                }));
            }
            2 => {
                out.look(Number::new(item.value, 1., [255; 4]).digits(4));
            }
            3 => {
                if item.value >= 0 {
                    out.look(Shape::circle(1., [255; 4]).blend(Blend::Alpha));
                }
                if item.value > 0 {
                    out.look(Sprite::cell(0, Vec2::ONE).blend(Blend::Alpha));
                }
            }
            4 => {
                out.look(
                    Number::new(item.value, 1., [255; 4])
                        .decimals(2)
                        .percent(true),
                );
            }
            5 => {
                out.look(
                    Number::new(item.value, 1., [255; 4])
                        .decimals(1)
                        .minutes_seconds(true),
                );
            }
            6 => {
                out.look(Sprite::cell(0, Vec2::ONE).tint([255, 0, 0, 128]));
            }
            7 => {
                out.look(Shape::circle(1., [255, 0, 0, 128]));
            }
            8 => {
                out.look(Shape::rounded_box(Vec2::ONE, 2., [255; 4]));
            }
            _ => {}
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.)));
    }
}
fn scene(which: u32) -> (Sim, exact_game_render_core::Renderer, View) {
    let sim = Sim::new::<Scene>(which, 1, Identity::default()).unwrap();
    let r = new_renderer(
        Sprites::new(Atlas::flat(1, 1, &[[255; 4]]))
            .shapes()
            .numbers(),
        1,
    );
    (sim, r, view(128, 128, 1.))
}
fn value(sim: &mut Sim, n: i64) {
    sim.edit(|w| w.query::<&mut Item>().for_each(|mut i| i.value = n));
}
fn order_bits(fault: bool) {
    for which in [0, 1] {
        let (mut sim, _, mut v) = scene(which);
        let mut p = Sprites::new(Atlas::flat(1, 1, &[[255; 4]]));
        inject(&mut p, fault.then_some(Fault2d::TruncatedOrder));
        let _ = fault;
        let mut r = new_renderer(p, 1);
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let seen = r.report(&sim, &v, 1.).seen;
        assert!(
            matches!(&seen[0].owner, Owner::Entity(e) if e.index == 1),
            "full precision order {which}"
        );
        if which == 1 {
            assert_eq!(describe(&seen[1]).unwrap().order, Order::Key(16_777_216));
        }
    }
}
fn restored_parts(fault: bool) {
    let (mut sim, mut r, mut v) = scene(3);
    #[cfg(debug_assertions)]
    if fault {
        r.inject(RenderFault::TieBySlot);
    }
    let _ = fault;
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    value(&mut sim, 1);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let kinds = |r: &exact_game_render_core::Renderer, sim: &Sim, v: &View| {
        r.report(sim, v, 1.)
            .seen
            .iter()
            .map(|s| describe(s).unwrap().kind)
            .collect::<Vec<_>>()
    };
    let live = kinds(&r, &sim, &v);
    assert_eq!(
        live,
        vec![DrawnKind::Sprite, DrawnKind::Circle],
        "sprite precedes shape"
    );
    let cp = sim.checkpoint();
    value(&mut sim, -1);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    sim.restore(&cp).unwrap();
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert_eq!(live, kinds(&r, &sim, &v));
}
#[test]
fn shape_created_before_sprite_keeps_order_after_restore() {
    restored_parts(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_parts_tied_by_slot_are_refused() {
    assert!(std::panic::catch_unwind(|| restored_parts(true)).is_err());
}

#[cfg(debug_assertions)]
fn growing_number(fault: bool) {
    let mut sprites = Sprites::without_atlas().numbers();
    if fault {
        sprites.inject(Fault2d::GlyphsFromLeft);
    }
    let (mut sim, _, mut v) = scene(2);
    let mut r = new_renderer(sprites, 1);
    value(&mut sim, 5);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let five = r.report(&sim, &v, 1.).seen[0].clone();
    let before = r.counters();
    value(&mut sim, 15);
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert_eq!(
        r.counters().records_written - before.records_written,
        1,
        "one new column"
    );
    let now = r
        .report(&sim, &v, 1.)
        .seen
        .into_iter()
        .find(|s| describe(s).unwrap().kind == DrawnKind::Glyph('5'))
        .unwrap();
    assert_eq!(now.record, five.record);
    assert_eq!(now.placed, five.placed, "rightmost glyph stays");
}
#[cfg(debug_assertions)]
#[test]
fn a_number_grows_on_the_left_and_keeps_the_right_column() {
    growing_number(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_left_keyed_glyphs_are_refused() {
    assert!(std::panic::catch_unwind(|| growing_number(true)).is_err());
}

struct Overlays;
impl Game for Overlays {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.)));
        let y = v.anchor("changed").or_else(|| v.anchor("y")).unwrap().y;
        for (key, y) in [(237u32, y), (306, 0.)] {
            v.instance(&key)
                .look(Sprite::cell(0, Vec2::ONE).order(Order::Y))
                .look(Place(at(0., y, 0.)));
        }
    }
}
fn anchor(v: View, y: f32) -> View {
    v.with_anchor(
        "y",
        Rect {
            x: 0.,
            y,
            width: 1.,
            height: 1.,
        },
    )
}
#[test]
fn moving_instance_places_order_independently_in_two_views() {
    let mut sim = Sim::new::<Overlays>((), 1, Identity::default()).unwrap();
    let mut r = new_renderer(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])), 1);
    let mut a = anchor(view(128, 128, 1.), 1.);
    let mut b = anchor(
        View::new(
            ViewId(1),
            Size {
                width: 128.,
                height: 128.,
            },
            1.,
        ),
        -1.,
    );
    r.advance(&mut sim, &mut [&mut a, &mut b], 0, &Settings::default());
    let owners = |r: &exact_game_render_core::Renderer, sim: &Sim, v: &View| {
        r.report(sim, v, 1.)
            .seen
            .into_iter()
            .map(|s| s.owner)
            .collect::<Vec<_>>()
    };
    assert_ne!(owners(&r, &sim, &a), owners(&r, &sim, &b));
    a = a.with_anchor(
        "changed",
        Rect {
            x: 0.,
            y: -1.,
            width: 1.,
            height: 1.,
        },
    );
    sim.view(&mut a, &Settings::default());
    r.sync(&sim, &[&a]);
    assert_eq!(
        owners(&r, &sim, &a),
        owners(&r, &sim, &b),
        "same y after scoped change"
    );
    b = b.with_anchor(
        "changed",
        Rect {
            x: 0.,
            y: 1.,
            width: 1.,
            height: 1.,
        },
    );
    sim.view(&mut b, &Settings::default());
    r.sync(&sim, &[&b]);
    assert_ne!(owners(&r, &sim, &a), owners(&r, &sim, &b));
}
fn optional_kinds(fault: bool) {
    let (mut sim, _, mut v) = scene(1);
    let mut p = Sprites::new(Atlas::flat(1, 1, &[[255; 4]]));
    inject(&mut p, fault.then_some(Fault2d::AlwaysKinds));
    let _ = fault;
    let mut r = new_renderer(p, 1);
    let text = &r.shaders()[0].text;
    assert!(
        !text.contains("sdf_") && !text.contains("dpdx") && !text.contains("digit_atlas"),
        "unused shader parts"
    );
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let frame = r.frame(&sim, &v, 1., target(0, 1));
    assert_eq!(
        frame
            .commands
            .iter()
            .filter(|c| matches!(c, Command::CreateTexture(_, desc) if desc.usage == exact_gpu_device::TextureUsage::TEXTURE_BINDING | exact_gpu_device::TextureUsage::COPY_DST))
            .count(),
        1,
        "one producer texture"
    );
}

fn formats(fault: bool) {
    for (which, value_now, want) in [(4, -1204, "-12.04%"), (5, 1256, "2:05.6")] {
        let (mut sim, _, mut v) = scene(which);
        value(&mut sim, value_now);
        let mut p = Sprites::without_atlas().numbers();
        inject(&mut p, fault.then_some(Fault2d::IgnoreFormats));
        let _ = fault;
        let mut r = new_renderer(p, 1);
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let text: String = r
            .report(&sim, &v, 1.)
            .seen
            .iter()
            .rev()
            .map(|s| match describe(s).unwrap().kind {
                DrawnKind::Glyph(c) => c,
                _ => panic!("not a glyph"),
            })
            .collect();
        assert_eq!(text, want, "number formatting");
    }
}
#[test]
fn decimal_percent_and_minutes_seconds_emit_punctuation() {
    formats(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_ignored_number_formats_are_refused() {
    assert!(std::panic::catch_unwind(|| formats(true)).is_err());
}
#[test]
#[should_panic(
    expected = "Sprite tint has alpha below 255 with Blend::Opaque: choose Blend::Alpha"
)]
fn opaque_sprite_tint_alpha_is_refused_with_its_fix() {
    let (mut s, mut r, mut v) = scene(6);
    r.advance(&mut s, &mut [&mut v], 0, &Settings::default());
}
#[test]
#[should_panic(expected = "Shape fill has alpha below 255 with Blend::Opaque: choose Blend::Alpha")]
fn opaque_shape_alpha_is_refused_with_its_fix() {
    let (mut s, mut r, mut v) = scene(7);
    r.advance(&mut s, &mut [&mut v], 0, &Settings::default());
}
#[test]
#[should_panic(expected = "Shape::Box corner exceeds its half extent")]
fn oversized_box_corner_is_refused_by_name() {
    let (mut s, mut r, mut v) = scene(8);
    r.advance(&mut s, &mut [&mut v], 0, &Settings::default());
}

#[test]
fn all_order_bits_survive_without_a_game_pose_publication() {
    order_bits(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_truncated_order_is_refused() {
    assert!(std::panic::catch_unwind(|| order_bits(true)).is_err());
}

#[test]
fn sprite_only_registration_has_one_texture_and_no_distance_code() {
    optional_kinds(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_unused_kinds_are_refused() {
    assert!(std::panic::catch_unwind(|| optional_kinds(true)).is_err());
}

#[cfg(debug_assertions)]
fn named_refusals(fault: Option<u32>) -> Check {
    for (which, name) in [(6, "Sprite tint"), (7, "Shape fill"), (8, "Shape::Box")] {
        let (mut sim, _, mut v) = scene(which);
        let mut p = Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).shapes();
        if fault == Some(which) {
            p.inject(Fault2d::SkipRefusals);
        }
        let mut r = new_renderer(p, 1);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            r.advance(&mut sim, &mut [&mut v], 0, &Settings::default())
        }));
        let Err(error) = result else {
            return Err(format!("missing refusal for {name}"));
        };
        let message = error
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| error.downcast_ref::<&str>().copied())
            .unwrap_or("");
        ensure!(
            message.contains(name),
            "refusal must name {name}: {message}"
        );
    }
    Ok(())
}
#[cfg(debug_assertions)]
#[test]
fn named_refusals_hold() {
    named_refusals(None).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_silent_alpha_and_corner_acceptance_is_refused() {
    for which in [6, 7, 8] {
        refused(named_refusals(Some(which)), "missing refusal");
    }
}
