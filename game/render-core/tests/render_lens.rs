//! Breaks and rebuilt buffers are checked through submitted pixels.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;
use common::{device::*, *};
use exact_game_core::{math::Vec3, *};
use exact_game_render_core::RenderFault;

#[test]
fn same_tick_break_settles_the_previous_move() {
    break_check(None);
}
fn break_check(fault: Option<RenderFault>) {
    let mut gpu = open("same tick break").expect("a device for the pixel check");
    attach(&mut gpu, 0, [256, 256]).unwrap();
    for n in [1, 16] {
        let (mut sim, mut r, mut v) = (stage(n), renderer(fault), view(256, 256));
        direct(&mut sim, 0, |a| {
            a.step = Vec3::new(10.0, 0.0, 0.0);
            a.until = 1;
        });
        let root = actor(&sim, 0);
        let children: Vec<_> = (1..n).map(|i| actor(&sim, i)).collect();
        sim.edit(|w| {
            for child in children {
                w.insert(child, Transform(exact_game_core::math::Pose::IDENTITY));
                w.set_parent(child, Some(root)).unwrap();
            }
        });
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        advance(&mut r, &mut sim, &mut [&mut v], 1);
        let e = actor(&sim, 0);
        sim.edit(|w| w.teleport(e));
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let pixels = draw(&mut gpu, r.frame(&sim, &v, 0.5, target(0, 1)), 0).unwrap();
        assert_eq!(pixels[128 * 256 + 168], GREY, "the break draws x=10");
        assert_eq!(pixels[128 * 256 + 148], BLACK, "no abandoned x=5");
        // Each renderer owns its handles, so the next case uses a fresh device.
        gpu = open("same tick break").unwrap();
        attach(&mut gpu, 0, [256, 256]).unwrap();
    }
}

#[test]
fn restored_overlays_settle_in_every_view_and_new_simulation() {
    restore_check(None);
}
fn restore_check(fault: Option<RenderFault>) {
    restore_drawing_check(fault, false);
}
fn restore_drawing_check(fault: Option<RenderFault>, omit: bool) {
    for reopen in [false, true] {
        let mut sim = Sim::new::<RestoreScene>(1, 1, Identity::default()).unwrap();
        direct(&mut sim, 0, |a| {
            a.step = Vec3::new(10.0, 0.0, 0.0);
            a.until = 1;
        });
        sim.hold_confirmation();
        let mut r = renderer(fault);
        let mut a = view(256, 256).with_anchor(
            "crowd",
            Rect {
                x: 1.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
        );
        let mut b = view_of(1, 256, 256).with_anchor(
            "crowd",
            Rect {
                x: 1.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            },
        );
        if omit {
            a = a.with_anchor(
                "omit",
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                },
            );
            b = b.with_anchor(
                "omit",
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                },
            );
        }
        advance(&mut r, &mut sim, &mut [&mut a, &mut b], 0);
        let checkpoint = sim.checkpoint();
        advance(&mut r, &mut sim, &mut [&mut a, &mut b], 1);
        if reopen {
            sim = checkpoint.open();
        } else {
            sim.restore(&checkpoint).unwrap();
        }
        advance(&mut r, &mut sim, &mut [&mut a, &mut b], 0);
        let mut gpu = open("restored overlays").expect("a device for the pixel check");
        attach(&mut gpu, 0, [256, 256]).unwrap();
        for v in [&a, &b] {
            let pixels = draw(&mut gpu, r.frame(&sim, v, 0.5, target(0, 1)), 0).unwrap();
            assert!(
                (124..132).all(|y| (144..152).all(|x| pixels[y * 256 + x] == BLACK)),
                "overlay retains abandoned x=5"
            );
            assert_eq!(pixels[128 * 256 + 128], [255, 0, 0, 255]);
            assert_eq!(
                pixels.iter().filter(|p| **p == [255, 0, 0, 255]).count(),
                16
            );
            let report = r.report(&sim, v, 0.5);
            assert_eq!(report.seen.iter().filter(|s| s.overlay).count(), 1);
            for seen in report.seen.iter().filter(|s| s.overlay) {
                assert_eq!((seen.placed.rect[0] + seen.placed.rect[2]) * 0.5, 128.0);
            }
        }
    }
}

#[test]
fn rebuilding_after_removal_uploads_only_live_records_and_order() {
    rebuild_check(None);
}
fn rebuild_check(fault: Option<RenderFault>) {
    for n in [1, 1024] {
        let (mut sim, mut r, mut v) = (stage(n), renderer(fault), view(256, 256));
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let mut gpu = open("rebuild shrink").expect("a device for the pixel check");
        attach(&mut gpu, 0, [256, 256]).unwrap();
        draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
        let entities: Vec<_> = sim
            .world()
            .query::<&Actor>()
            .iter()
            .map(|(e, _)| e)
            .collect();
        sim.edit(|w| {
            for e in entities {
                w.despawn(e);
            }
        });
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
        r.rebuild(1);
        gpu = open("rebuilt empty renderer").unwrap();
        attach(&mut gpu, 0, [256, 256]).unwrap();
        let pixels = draw(&mut gpu, r.frame(&sim, &v, 1.0, target(0, 1)), 0).unwrap();
        assert!(pixels.iter().all(|p| *p == BLACK));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_breaks_overlays_and_retained_upload_tails_are_refused() {
    for (check, fault) in [
        (
            break_check as fn(Option<RenderFault>),
            RenderFault::BreakMarksOnly,
        ),
        (restore_check, RenderFault::OverlayKeepsHistory),
        (rebuild_check, RenderFault::RetainedMirrorTails),
    ] {
        assert!(std::panic::catch_unwind(|| check(Some(fault))).is_err());
    }
}

#[cfg(debug_assertions)]
fn break_work(fault: Option<RenderFault>) {
    for n in [128, 1024] {
        let (mut sim, mut r, mut v) = (stage(n), renderer(fault), view(256, 256));
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let e = actor(&sim, n - 1);
        sim.edit(|w| w.teleport(e));
        let before = r.counters();
        advance(&mut r, &mut sim, &mut [&mut v], 0);
        let after = r.counters();
        assert_eq!(after.poses_written - before.poses_written, 1);
        assert_eq!(after.pose_rows_visited - before.pose_rows_visited, 1);
        eprintln!("unmarked break N={n}: visited=1 written=1");
    }
}
#[cfg(debug_assertions)]
#[test]
fn one_unmarked_break_visits_one_row_at_two_sizes() {
    break_work(None);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_whole_world_break_work_is_refused() {
    assert!(std::panic::catch_unwind(|| break_work(Some(RenderFault::UploadWhole))).is_err());
}

#[cfg(debug_assertions)]
fn mixed_break_work(fault: Option<RenderFault>) {
    // Relative to one changed pose alone, a break adds no page-directory or row-
    // mark probes, one pose visit and one write, independent of the retained world.
    for n in [1024, 8192] {
        let mut reads = Vec::new();
        for broken in [false, true] {
            let (mut sim, mut r, mut v) = (stage(n), renderer(fault), view(256, 256));
            advance(&mut r, &mut sim, &mut [&mut v], 0);
            let first = actor(&sim, 0);
            let last = actor(&sim, n - 1);
            sim.edit(|w| {
                w.require_mut::<Transform>(first).0.translation.x += 1.0;
                if broken {
                    w.teleport(last);
                }
            });
            sim.present(&Settings::default());
            sim.view(&mut v, &Settings::default());
            sim.reset_counters();
            let before = r.counters();
            r.sync(&sim, &[&v]);
            let after = r.counters();
            reads.push((
                sim.counters().mark_pages_probed(),
                sim.counters().row_marks_probed(),
                after.pose_rows_visited - before.pose_rows_visited,
                after.poses_written - before.poses_written,
            ));
        }
        let (plain, broken) = (reads[0], reads[1]);
        assert_eq!((plain.0, plain.1), (u64::from(n / 512), 1));
        eprintln!("mixed break N={n}: one pose={plain:?}, one pose plus break={broken:?}");
        assert_eq!(
            (broken.0 - plain.0, broken.1 - plain.1),
            (0, 0),
            "a break repeats no page or mark probes"
        );
        assert_eq!((plain.2, plain.3, broken.2, broken.3), (1, 1, 2, 2));
    }
}
#[cfg(debug_assertions)]
#[test]
fn a_break_adds_only_its_pose_when_another_pose_changed() {
    mixed_break_work(None);
}

struct RestoreScene;
impl Game for RestoreScene {
    type Args = u32;
    fn registration() -> Registration {
        Stage::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        Stage::setup(w, n);
    }
    fn tick(w: &mut World, input: &Input, n: &u32) {
        Stage::tick(w, input, n);
    }
    fn present(w: &Read, p: &mut Present, settings: &Settings) {
        Stage::present(w, p, settings);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(64.0)));
        if v.anchor("omit").is_none() {
            for (entity, transform) in w.query::<&Transform>().iter() {
                v.instance(&entity.index)
                    .look(
                        exact_game_2d::Sprite::cell(4, math::Vec2::splat(1.0))
                            .tint([255, 0, 0, 255])
                            .layer(2),
                    )
                    .look(exact_game_render_core::Place(transform.0));
            }
        }
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_missing_restored_overlay_is_refused() {
    assert!(std::panic::catch_unwind(|| restore_drawing_check(None, true)).is_err());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_second_break_traversal_is_refused() {
    assert!(
        std::panic::catch_unwind(|| mixed_break_work(Some(RenderFault::BreakSecondTraversal)))
            .is_err()
    );
}
