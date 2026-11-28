use super::common::*;
use exact_game_data::Hasher;

pub fn sample(sim: &mut Sim, digest: &mut Hasher) {
    let swept = ShapeSource::Primitive(Shape::Sphere { radius: 0.125 });
    let from = Vec3::new(-2., 0.5, 0.);
    let to = Vec3::new(2., 2., 0.);
    sim.edit(|w| {
        for request in [
            Query::Ray {
                origin: Vec3::Y * 12.,
                direction: -Vec3::Y,
                max_distance: 20.,
            },
            Query::Sweep {
                shape: swept,
                pose: Pose {
                    translation: from,
                    ..Pose::IDENTITY
                },
                delta: Vec3::X * 8.,
            },
            Query::OverlapRegion {
                min: from - Vec3::Z,
                max: to + Vec3::Z,
            },
            Query::Nearest {
                point: to,
                max_distance: 6.,
            },
        ] {
            let hits = query(w, request, QueryFilter::ALL, 4).unwrap();
            digest.u64(hits.len() as u64);
            for hit in hits {
                digest.bytes(&exact_game_data::encode(&hit.collider));
                digest.bytes(&exact_game_data::encode(&hit.body));
                let floats = [
                    hit.distance,
                    hit.fraction,
                    hit.point.x,
                    hit.point.y,
                    hit.point.z,
                    hit.normal.x,
                    hit.normal.y,
                    hit.normal.z,
                ];
                for value in floats {
                    digest.u64(value.to_bits().into());
                }
            }
        }
    });
}
