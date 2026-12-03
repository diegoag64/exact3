//! The literal camera and post expressions, compared with the real view reader.
use super::Garden;
use exact_game_core::{
    data,
    math::{atan2, Pose, Quat, Vec3},
    Camera, Lens, Read, Settings, Size, Transform, View, ViewId,
};
use exact_game_plant_life::{
    drawn::{shown, Shown},
    garden::TILE,
    Gardener, Plots,
};
use exact_game_post::{Grade, ToneCurve, ToneMap};

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

fn camera(read: &Read) -> (Pose, Vec3) {
    let Shown { overview, .. } = shown(read);
    let mut target = None;
    read.query::<(&Gardener, &Transform)>()
        .for_each(|(_, t)| target = Some(t.0.translation));
    let feet = target.unwrap_or(Vec3::ZERO);
    let size = f32::from(read.resource::<Plots>().size);
    let (eye, aim) = if overview {
        let middle = v((size - 1.0) * TILE / 2.0, 0.0, -(size - 1.0) * TILE / 2.0);
        let reach = size * TILE + 4.0;
        (middle + v(0.0, reach * 0.95, reach * 0.75), middle)
    } else {
        (feet + v(0.0, 6.0, 7.5), feet + v(0.0, 0.8, 0.0))
    };
    let to = aim - eye;
    let pitch = atan2(to.y, Vec3::new(to.x, 0.0, to.z).length());
    let pose = Pose {
        translation: eye,
        rotation: Quat::from_axis_angle(Vec3::X, pitch),
        ..Pose::IDENTITY
    };
    (pose, feet)
}

pub fn compare(g: &mut Garden) -> Result<(), String> {
    let expected = Camera::new(camera(&g.r()).0, Lens::perspective(0.9, 0.1));
    let grade = Grade {
        exposure: 0.1,
        contrast: 1.04,
        saturation: 1.08,
        ..Grade::default()
    };
    let tone = ToneMap {
        curve: ToneCurve::Filmic,
    };
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 1280.0,
            height: 720.0,
        },
        1.0,
    )
    .lit();
    g.sim.view(&mut view, &Settings::default());
    let actual = view.camera().expect("the view's camera").0;
    let lens = |lens: Lens| match lens {
        Lens::Perspective {
            fov_y, near, shift, ..
        } => data::encode(&[fov_y, near, shift.x, shift.y]),
        _ => panic!("the garden has a perspective lens"),
    };
    for (name, actual, expected) in [
        (
            "camera.pose",
            data::encode(&actual.pose),
            data::encode(&expected.pose),
        ),
        ("camera.lens", lens(actual.lens), lens(expected.lens)),
        (
            "bloom",
            data::encode(
                view.looks()
                    .instances::<exact_game_post::Bloom>()
                    .next()
                    .expect("the bloom")
                    .1,
            ),
            data::encode(&exact_game_post::Bloom {
                threshold: 0.9,
                intensity: 0.22,
                radius: 1.8,
            }),
        ),
        (
            "grade",
            data::encode(
                view.looks()
                    .instances::<Grade>()
                    .next()
                    .expect("the grade")
                    .1,
            ),
            data::encode(&grade),
        ),
        (
            "tone",
            data::encode(
                view.looks()
                    .instances::<ToneMap>()
                    .next()
                    .expect("the tone curve")
                    .1,
            ),
            data::encode(&tone),
        ),
    ] {
        if actual != expected {
            return Err(format!("{name} differs in its canonical bits"));
        }
    }
    Ok(())
}
