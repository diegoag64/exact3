//! View provenance preserves a shown state and cuts an abandoned one.
#[macro_use]
mod common;
use common::same_camera_bits;
use exact_game_camera::{Blend, Follow, Orbit};
use exact_game_core::math::Pose;
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Mode(u8);
#[derive(Clone, Copy, Default, Data)]
struct Aim(f32);
components! { saved: [Aim], resources: [Mode], }
struct Scene;
impl Game for Scene {
    type Args = Mode;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, a: &Mode) {
        w.insert_resource(*a);
        w.spawn((Transform(Pose::IDENTITY), Aim(0.)));
    }
    fn tick(w: &mut World, _: &Input, _: &Mode) {
        for (_, (mut t, mut a)) in w.query::<(&mut Transform, &mut Aim)>().iter() {
            t.0.translation.x += 1.;
            a.0 += 0.01;
        }
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let e = w.query::<&WorldPose>().iter().next().unwrap().0;
        match w.resource::<Mode>().0 {
            0 => {
                v.rig(|| Follow::new(e, Lens::orthographic(20.)).half_life(8.));
            }
            1 => {
                v.rig(|| {
                    Orbit::new::<Aim>(e, Lens::perspective(1., 0.1), |a| (a.0, 0.))
                        .aim_half_life(8.)
                });
            }
            2 => {
                v.rig(|| {
                    Blend::between(
                        Follow::new(e, Lens::orthographic(10.)).half_life(8.),
                        Follow::new(e, Lens::orthographic(30.)).half_life(16.),
                        200,
                        Curve::Linear,
                    )
                });
            }
            _ => {
                let mut pose = Pose::IDENTITY;
                pose.translation.x = w.tick().0 as f32;
                v.camera(Camera::new(pose, Lens::orthographic(20.)));
            }
        }
    }
}
fn scene(mode: u8) -> (Sim, View) {
    let mut s = Sim::new::<Scene>(Mode(mode), 1, Identity::default()).unwrap();
    s.hold_confirmation();
    (
        s,
        View::new(
            ViewId(0),
            Size {
                width: 800.,
                height: 600.,
            },
            1.,
        ),
    )
}
fn advance(s: &mut Sim, v: &mut View, n: u64) {
    s.advance_views(&mut [v], n, &Settings::default(), &mut |s, vs| {
        for v in vs {
            s.view(v, &Settings::default());
        }
    });
}
fn pair(a: &View, b: &View) {
    let (a, ap) = a.camera().unwrap();
    let (b, bp) = b.camera().unwrap();
    assert!(same_camera_bits(*a, *b), "camera bits differ");
    match (ap, bp) {
        (Some(a), Some(b)) => assert!(same_camera_bits(*a, *b), "predecessor bits differ"),
        (None, None) => {}
        _ => panic!("predecessor presence differs"),
    }
}
#[test]
fn immediate_restore_preserves_follow_orbit_blend_and_hand_camera() {
    for mode in 0..4 {
        let (mut a, mut av) = scene(mode);
        let (mut b, mut bv) = scene(mode);
        advance(&mut a, &mut av, 100);
        advance(&mut b, &mut bv, 100);
        assert!(av.camera().unwrap().1.is_some());
        if mode < 3 {
            assert!(av.rig_moving());
        }
        let checkpoint = a.checkpoint();
        for _ in 0..2 {
            a.restore(&checkpoint).unwrap();
            a.view(&mut av, &Settings::default());
            pair(&av, &bv);
            assert_eq!(av.rig_moving(), bv.rig_moving());
        }
        for _ in 0..8 {
            advance(&mut a, &mut av, 1);
            advance(&mut b, &mut bv, 1);
            pair(&av, &bv);
            assert_eq!(av.rig_moving(), bv.rig_moving());
            assert_eq!(a.hash(), b.hash());
            assert_eq!(a.save(), b.save());
        }
    }
}
#[test]
fn simulation_only_advance_and_other_histories_cut() {
    for mode in 0..4 {
        for history in 0..6 {
            let (mut s, mut v) = scene(mode);
            let start = s.checkpoint();
            advance(&mut s, &mut v, 100);
            let at100 = s.checkpoint();
            match history {
                0 => {
                    s.step(8);
                    s.restore(&at100).unwrap();
                }
                1 => {
                    s = s
                        .fork(ForkBudget {
                            ticks: 8,
                            bytes: 1000000,
                        })
                        .unwrap();
                }
                2 => {
                    s = Sim::load::<Scene>(&s.save()).unwrap();
                }
                3 => {
                    s.restore(&start).unwrap();
                    s.step(100);
                    s.view(&mut v, &Settings::default());
                    s.restore(&at100).unwrap();
                }
                4 => {
                    s = at100.open();
                }
                _ => {
                    s.edit(|w| {
                        for (_, mut t) in w.query::<&mut Transform>().iter() {
                            t.0.translation.x += 5.;
                        }
                    });
                    s.restore(&at100).unwrap();
                }
            }
            s.view(&mut v, &Settings::default());
            assert!(
                v.camera().unwrap().1.is_none(),
                "history {history}, mode {mode} must cut"
            );
        }
    }
}

#[test]
fn a_repeated_restore_after_a_rewind_keeps_the_shown_state() {
    let (mut s, mut v) = scene(0);
    advance(&mut s, &mut v, 100);
    let checkpoint = s.checkpoint();
    let kept = v.keep();
    advance(&mut s, &mut v, 8);
    s.restore(&checkpoint).unwrap();
    v.put_back(&s, kept).unwrap();
    s.view(&mut v, &Settings::default());
    let before = v.keep();
    let mut reference = View::new(
        v.id(),
        Size {
            width: 800.,
            height: 600.,
        },
        1.,
    );
    reference.put_back(&s, before).unwrap();
    s.restore(&checkpoint).unwrap();
    s.view(&mut v, &Settings::default());
    pair(&v, &reference);
    assert_eq!(v.rig_moving(), reference.rig_moving());
}
