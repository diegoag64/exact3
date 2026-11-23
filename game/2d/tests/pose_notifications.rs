//! Poses order records by the last observed value, independently in every scope.
#![cfg(not(target_arch = "wasm32"))]
mod common;
use common::{gpu::*, *};
use exact_game_2d::*;
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;
use exact_game_render_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Item {
    id: u32,
    y: f32,
    tint: u8,
    mode: u32,
}
components! { saved: [Item], }
struct Scene;
fn sprite(i: &Item) -> Sprite {
    Sprite::cell(0, Vec2::splat(12.))
        .order(Order::Y)
        .tint(if i.id == 0 {
            [i.tint, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        })
}
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, mode: &u32) {
        for id in 0..2 {
            let y = if id == 0 { 0. } else { 0.5 };
            w.spawn((
                Item {
                    id,
                    y,
                    tint: 255,
                    mode: *mode,
                },
                Transform(at(0., y, 0.)),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, i, out| {
            if i.mode == 0 {
                out.look(sprite(i));
            }
            if i.mode == 1 {
                out.instance(&i.id)
                    .look(sprite(i))
                    .look(Place(at(0., i.y, 0.)));
            }
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(32.)));
        w.query::<&Item>().for_each_entity(|e, i| {
            if i.mode == 2 {
                v.look(e, sprite(i));
            }
        });
    }
}
fn scene(mode: u32, fault: Option<RenderFault>) -> (Sim, Renderer, View) {
    let sim = Sim::new::<Scene>(mode, 1, Identity::default()).unwrap();
    #[allow(unused_mut)] // Fault injection is development-only.
    let mut r = new_renderer(Sprites::without_atlas(), 1);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        r.inject(f);
    }
    let _ = fault;
    (sim, r, view(32, 32, 1.))
}
fn edit(sim: &mut Sim, y: f32, tint: u8) {
    sim.edit(|w| {
        let e = w
            .query::<&Item>()
            .iter()
            .find(|(_, i)| i.id == 0)
            .unwrap()
            .0;
        if w.require::<Item>(e).y != y {
            w.require_mut::<Transform>(e).0.translation.y = y;
            w.require_mut::<Item>(e).y = y;
        }
        if w.require::<Item>(e).tint != tint {
            w.require_mut::<Item>(e).tint = tint;
        }
    });
}
fn entries(r: &Renderer, s: &Sim, v: &View) -> Vec<(Owner, u64)> {
    r.report(s, v, 1.)
        .seen
        .into_iter()
        .map(|s| (s.owner, s.record.sort))
        .collect()
}
fn movement(mode: u32, look_only: bool, fault: Option<RenderFault>, pixels: bool) -> Check {
    let (mut s, mut r, mut v) = scene(mode, fault);
    let mut device = pixels.then(|| open("pose notifications").expect("a GPU adapter"));
    if let Some(d) = &mut device {
        attach(d, 0, [32, 32])?;
    }
    r.advance(&mut s, &mut [&mut v], 0, &Settings::default());
    let initial = entries(&r, &s, &v);
    for (y, tint) in [
        (0., 255),
        (1., 255),
        (
            if look_only { 1. } else { 0. },
            if look_only { 200 } else { 255 },
        ),
    ] {
        edit(&mut s, y, tint);
        r.advance(&mut s, &mut [&mut v], 1, &Settings::default());
        if let Some(d) = &mut device {
            let p = draw(d, r.frame(&s, &v, 1., target(0, 1)), 0)?;
            let want = if y == 0. {
                [tint, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            ensure!(
                p[16 * 32 + 16] == want,
                "pose pixels mode={mode} y={y}: {:?} != {want:?}",
                p[528]
            );
        }
        let got = entries(&r, &s, &v);
        let want = if y == 0. {
            &initial[1].0
        } else {
            &initial[0].0
        };
        ensure!(&got[1].0 == want, "pose order mode={mode} y={y}");
    }
    Ok(())
}
#[test]
fn entity_and_instance_return_moves_and_look_only_changes_order() {
    for mode in [0, 1] {
        for look in [false, true] {
            movement(mode, look, None, false).unwrap();
        }
    }
}
#[test]
fn entity_and_instance_return_moves_and_look_only_changes_draw() {
    for mode in [0, 1] {
        for look in [false, true] {
            movement(mode, look, None, true).unwrap();
        }
    }
}
fn split_views(fault: Option<RenderFault>) -> Check {
    for calls in [0, 1, 2] {
        let (mut s, mut r, mut a) = scene(2, fault);
        let mut b = View::new(
            ViewId(1),
            Size {
                width: 32.,
                height: 32.,
            },
            1.,
        );
        r.advance(&mut s, &mut [&mut a, &mut b], 0, &Settings::default());
        let initial = entries(&r, &s, &a);
        edit(&mut s, 1., 255);
        s.advance(1, &Settings::default());
        s.view(&mut a, &Settings::default());
        s.view(&mut b, &Settings::default());
        match calls {
            0 => {
                r.sync(&s, &[&a]);
                r.sync(&s, &[&b]);
            }
            1 => {
                r.sync(&s, &[&b]);
                r.sync(&s, &[&a]);
            }
            _ => r.sync(&s, &[&a, &b]),
        }
        for v in [&a, &b] {
            let got = entries(&r, &s, v);
            ensure!(
                got[1].0 == initial[0].0,
                "split view order calls={calls} view={:?}",
                v.id()
            );
        }
        ensure!(
            entries(&r, &s, &a) == entries(&r, &s, &b),
            "same scope entries"
        );
    }
    Ok(())
}
#[test]
fn separate_view_syncs_in_either_order_match_one_call() {
    split_views(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_physical_pose_comparison_is_refused_by_order_and_pixels() {
    for mode in [0, 1] {
        for pixels in [false, true] {
            refused(
                movement(
                    mode,
                    false,
                    Some(RenderFault::PhysicalPoseComparison),
                    pixels,
                ),
                if pixels { "pose pixels" } else { "pose order" },
            );
        }
    }
    refused(
        movement(0, true, Some(RenderFault::PhysicalPoseComparison), false),
        "pose order",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_shared_move_list_is_refused() {
    refused(
        split_views(Some(RenderFault::SharedPoseList)),
        "split view order",
    );
}
