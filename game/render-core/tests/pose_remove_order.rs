//! A record removed or switched off pose order in the tick its owner moves is not
//! asked for its pose order rule.
use exact_game_2d::{Atlas, Order, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Mode {
    /// 0: Y-ordered sprite at finite y; 1: sprite removed + NaN y; 2: Key(0) sprite + NaN y;
    /// 3: Y-ordered sprite kept + NaN y (still refused).
    phase: u32,
    instance: bool,
}

components! { saved: [Mode], }

fn at_y(y: f32) -> Pose {
    Pose {
        translation: Vec3::new(0.0, y, 0.0),
        ..Pose::IDENTITY
    }
}

struct Scene;

impl Game for Scene {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, instance: &bool) {
        w.spawn((
            Mode {
                phase: 0,
                instance: *instance,
            },
            Transform(at_y(0.0)),
        ));
    }
    fn tick(_: &mut World, _: &Input, _: &bool) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Mode>(w, |_, mode, out| {
            let sprite = match mode.phase {
                0 | 3 => Some(Sprite::cell(0, Vec2::ONE).order(Order::Y)),
                1 => None,
                _ => Some(Sprite::cell(0, Vec2::ONE).order(Order::Key(0))),
            };
            if mode.instance {
                let y = if mode.phase == 0 { 0.0 } else { f32::NAN };
                let inst = out.instance("target").look(Place(at_y(y)));
                if let Some(sprite) = sprite {
                    inst.look(sprite);
                }
            } else if let Some(sprite) = sprite {
                out.look(sprite);
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

fn check(instance: bool, phase: u32, _fault: Option<RenderFault>) -> Result<usize, String> {
    let result = std::panic::catch_unwind(|| {
        let mut sim = Sim::new::<Scene>(instance, 1, Identity::default()).unwrap();
        let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
        renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])));
        #[cfg(debug_assertions)]
        if let Some(fault) = _fault {
            renderer.inject(fault);
        }
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 32.0,
                height: 32.0,
            },
            1.0,
        );
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        assert_eq!(renderer.report(&sim, &view, 1.0).seen.len(), 1);
        sim.edit(|w| {
            let mut q = w.query::<(&mut Mode, &mut Transform)>();
            q.for_each(|(mut mode, mut transform)| {
                mode.phase = phase;
                if !mode.instance {
                    transform.0 = at_y(f32::NAN);
                }
            });
        });
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        renderer.report(&sim, &view, 1.0).seen.len()
    });
    result.map_err(|payload| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_else(|| "non-text panic".into())
    })
}

#[test]
fn removed_or_reordered_record_is_not_asked_for_pose_order_on_same_tick_move() {
    for instance in [true, false] {
        assert_eq!(
            check(instance, 1, None).unwrap(),
            0,
            "removed sprite instance={instance}"
        );
        assert_eq!(
            check(instance, 2, None).unwrap(),
            1,
            "key-ordered replacement instance={instance}"
        );
        let kept = check(instance, 3, None).unwrap_err();
        assert!(
            kept.contains("Order::Y received non-finite y"),
            "surviving Y-ordered sprite still refuses NaN (instance={instance}): {kept}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_eager_pose_notification_is_refused_on_remove_and_key_replacement() {
    for instance in [true, false] {
        for phase in [1, 2] {
            let err = check(instance, phase, Some(RenderFault::EvaluatePoseBeforeLook))
                .expect_err("seed notifying pose order before look updates must fail");
            assert!(
                err.contains("Order::Y received non-finite y"),
                "instance={instance} phase={phase}: {err}"
            );
        }
    }
}
