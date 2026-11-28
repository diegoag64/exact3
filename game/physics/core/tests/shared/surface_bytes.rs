use super::common::*;
use exact_game_data::Hasher;

/// Select the game-facing authoring and motion paths in a shipping module.
#[no_mangle]
pub extern "C" fn run_surface(ticks: u32) -> u64 {
    let mut sim = scene();
    let mut digest = Hasher::new();
    sim.edit(|w| {
        let mut definition = BodyDef::new(Motion::Kinematic, Pose::IDENTITY);
        definition.swept = true;
        let platform = spawn_body(w, definition, &[BodyShape::new(block(2., 0.25))]).unwrap();
        let y = Vec3::Y * 0.75;
        let ball = spawn_body(
            w,
            BodyDef::new(
                Motion::Dynamic,
                Pose {
                    translation: y,
                    ..Pose::IDENTITY
                },
            ),
            &[BodyShape::new(circle(0.5))],
        )
        .unwrap();
        for i in 0..ticks {
            let position = Vec3::X * (i + 1) as f32 * 0.0125;
            move_kinematic(
                w,
                platform,
                KinematicMotion::Pose(Pose {
                    translation: position,
                    ..Pose::IDENTITY
                }),
            )
            .unwrap();
            let (_, pushes) = step_with_pushes(w, &[platform]).unwrap();
            assert!(pushes.iter().any(|entry| entry.body.to_entity() == ball));
            digest.u64(pushes.len() as u64);
        }
        #[cfg(physics_query_fixture)]
        exercise_queries(w, &mut digest);
    });
    digest.u64(sim.hash());
    digest.finish()
}

#[cfg(physics_query_fixture)]
fn exercise_queries(w: &mut World, digest: &mut Hasher) {
    let shape = ShapeSource::Primitive(circle(0.25));
    let p = Vec3::Y * 0.625;
    let pose = Pose {
        translation: p,
        ..Pose::IDENTITY
    };
    let min = Vec3::new(-0.5, 0., -0.5);
    let max = Vec3::new(0.5, 1., 0.5);
    for request in [
        Query::Ray {
            origin: Vec3::Y * 2.,
            direction: -Vec3::Y,
            max_distance: 4.,
        },
        Query::Sweep {
            shape,
            pose,
            delta: -Vec3::Y,
        },
        Query::OverlapPoint(p),
        Query::OverlapShape { shape, pose },
        Query::OverlapRegion { min, max },
        Query::Nearest {
            point: p,
            max_distance: 1.,
        },
    ] {
        let hits = query(w, request, QueryFilter::ALL, 8).unwrap();
        assert!(!hits.is_empty());
        digest.u64(hits.len() as u64);
        for hit in hits {
            digest.bytes(&exact_game_data::encode(&hit.collider));
            digest.u64(hit.distance.to_bits().into());
        }
    }
}
