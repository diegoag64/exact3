use exact_game_core::math::{Pose, Vec2};
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Invalid {
    field: u8,
    value: f32,
    rig: bool,
}
components! { resources: [Invalid], }
fn invalid(field: u8, value: f32) -> Lens {
    let mut lens = if field < 3 {
        Lens::orthographic(10.)
    } else {
        Lens::perspective(1., 0.1)
    };
    #[allow(unreachable_patterns)]
    match &mut lens {
        Lens::Orthographic { height, shift, .. } => match field {
            0 => *height = value,
            1 => shift.x = value,
            _ => shift.y = value,
        },
        Lens::Perspective {
            fov_y, near, shift, ..
        } => match field {
            3 => *fov_y = value,
            4 => *near = value,
            5 => shift.x = value,
            _ => shift.y = value,
        },
        _ => unreachable!(),
    }
    lens
}
#[derive(Clone)]
struct InvalidRig(Camera);
impl Rig for InvalidRig {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        Shot::new(self.0, false, false)
    }
    fn cut(&mut self) {}
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
struct Scene;
impl Game for Scene {
    type Args = Invalid;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, a: &Invalid) {
        w.insert_resource(*a);
    }
    fn tick(_: &mut World, _: &Input, _: &Invalid) {}
    fn view(w: &Read, v: &mut ViewTick) {
        let a = w.resource::<Invalid>();
        let mut camera = Camera::new(Pose::IDENTITY, Lens::orthographic(10.));
        camera.lens = invalid(a.field, a.value);
        if a.rig {
            v.rig(|| InvalidRig(camera));
        } else {
            v.camera(camera);
        }
    }
}
fn check(configure: impl Fn(&mut View), path: u8) {
    for (field, name) in [
        "height", "shift.x", "shift.y", "fov_y", "near", "shift.x", "shift.y",
    ]
    .into_iter()
    .enumerate()
    {
        for value in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            0.,
            -1.,
            core::f32::consts::PI,
        ] {
            if value.is_finite() && (matches!(field, 1 | 2 | 5 | 6) || (value > 0. && field != 3)) {
                continue;
            }
            let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match path {
                0 => {
                    Camera::new(Pose::IDENTITY, invalid(field as u8, value));
                }
                1 => {
                    invalid(field as u8, value).with_shift(Vec2::new(f32::NAN, 0.));
                }
                _ => {
                    let s = Sim::new::<Scene>(
                        Invalid {
                            field: field as u8,
                            value,
                            rig: path == 3,
                        },
                        1,
                        Identity::default(),
                    )
                    .unwrap();
                    let mut v = View::new(
                        ViewId(0),
                        Size {
                            width: 100.,
                            height: 100.,
                        },
                        1.,
                    );
                    configure(&mut v);
                    s.view(&mut v, &Settings::default());
                }
            }))
            .expect_err("invalid lens accepted");
            let text = refused
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| refused.downcast_ref::<&str>().copied())
                .unwrap();
            if path != 1 {
                assert!(
                    text.contains(name) && text.contains(&value.to_string()),
                    "{text}"
                );
            }
            assert!(text.contains("use") && text.contains("finite"), "{text}");
        }
    }
}
#[test]
fn every_lens_field_is_checked_at_construction_and_publication() {
    for path in 0..4 {
        check(|_| {}, path);
    }
}
