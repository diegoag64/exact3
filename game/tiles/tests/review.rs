#![forbid(unsafe_code)]
use exact_game_core::math::{Vec2, Vec3};
use exact_game_tiles::*;
fn layer(flags: u8) -> Layer {
    let mut layer = Layer::default();
    layer.set([0, 0], Cell { tile: 1, flags });
    layer
}
#[test]
fn ray_inside_is_origin_without_penetration() {
    let hit = layer(SOLID).ray(Vec2::splat(0.5), Vec2::X, 3.0).unwrap();
    assert_eq!(hit.touch.depth, 0.0);
    assert_eq!(hit.touch.normal, Vec3::ZERO);
    assert_eq!(hit.touch.point, Vec3::new(0.5, 0.5, 0.0));
}
#[test]
fn rays_accept_every_finite_nonzero_direction() {
    for d in [f32::from_bits(1), f32::MAX] {
        assert!(layer(SOLID)
            .ray(Vec2::new(-1.0, 0.5), Vec2::new(d, 0.0), 3.0)
            .is_some());
    }
}
#[test]
fn nonfinite_motion_is_refused_before_bounds() {
    for motion in [Vec2::new(f32::NAN, 0.0), Vec2::new(0.0, f32::NAN)] {
        assert!(std::panic::catch_unwind(|| Layer::default().sweep_box(
            Vec2::ZERO,
            Vec2::ZERO,
            motion
        ))
        .is_err());
    }
}
#[test]
fn one_way_is_not_solid_or_an_overlap_from_below() {
    let layer = layer(ONE_WAY);
    assert!(!layer.solid_at([0, 0]));
    assert!(!layer.overlap(Vec2::splat(0.5), Vec2::splat(0.2)));
    assert!(layer.overlap(Vec2::new(0.5, 1.25), Vec2::splat(0.25)));
}

#[test]
#[cfg(debug_assertions)]
fn diagonal_work_is_linear_and_bounded() {
    for n in [128, 1024] {
        let (cells, chunks) =
            Layer::default().sweep_work(Vec2::ZERO, Vec2::ZERO, Vec2::splat(n as f32), false);
        eprintln!(
            "tile diagonal length={n} cells={cells} chunks={chunks} bound={}",
            8 * n + 16
        );
        assert!(cells <= 8 * n + 16);
        assert!(chunks <= n / 2 + 8);
    }
    assert!(std::panic::catch_unwind(|| Layer::default().sweep_box(
        Vec2::ZERO,
        Vec2::ZERO,
        Vec2::splat(1_000_000.0)
    ))
    .is_err());
}

#[test]
fn equal_distance_hits_order_by_entity_then_cell() {
    use exact_game_collide::Hit;
    use exact_game_core::Entity;
    let e = Entity {
        index: 3,
        generation: 0,
    };
    let collider = Hit::new(e, 1.0, Vec3::ZERO, Vec3::Y, 0.0);
    let mut a = collider;
    a.part = Some(exact_game_collide::Part::cell([0, 1]));
    let mut b = collider;
    b.part = Some(exact_game_collide::Part::cell([1, 0]));
    let mut hits = [b, a, collider];
    hits.sort_by(Hit::order);
    assert_eq!(
        hits.map(|h| h.part.map(exact_game_collide::Part::as_cell)),
        [None, Some([0, 1]), Some([1, 0])]
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_bounding_rectangle_scan_is_refused() {
    let (cells, _) = Layer::default().sweep_work(Vec2::ZERO, Vec2::ZERO, Vec2::splat(128.0), true);
    assert!(std::panic::catch_unwind(|| assert!(cells <= 8 * 128 + 16)).is_err());
}
#[test]
#[cfg(debug_assertions)]
fn seeded_ray_using_sweep_semantics_is_refused() {
    let check = |sweep| {
        let l = layer(SOLID);
        let hit = if sweep {
            l.sweep_box(Vec2::splat(0.5), Vec2::ZERO, Vec2::X)
        } else {
            l.ray(Vec2::splat(0.5), Vec2::X, 1.0)
        }
        .unwrap();
        assert_eq!(hit.touch.depth, 0.0);
        assert_eq!(hit.touch.normal, Vec3::ZERO);
    };
    check(false);
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}
#[test]
#[cfg(debug_assertions)]
fn seeded_distance_entity_order_omitting_cell_is_refused() {
    use exact_game_collide::Hit;
    use exact_game_core::Entity;
    let mut a = Hit::new(
        Entity {
            index: 0,
            generation: 0,
        },
        1.0,
        Vec3::ZERO,
        Vec3::Y,
        0.0,
    );
    let mut b = a;
    a.part = Some(exact_game_collide::Part::cell([1, 0]));
    b.part = Some(exact_game_collide::Part::cell([0, 1]));
    let mut hits = [a, b];
    hits.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then(a.entity.cmp(&b.entity))
    });
    assert!(std::panic::catch_unwind(|| assert_eq!(
        hits[0].part,
        Some(exact_game_collide::Part::cell([0, 1]))
    ))
    .is_err());
}

#[test]
#[cfg(debug_assertions)]
fn seeded_normalization_and_nan_masking_are_refused() {
    let ray_check = |seed| {
        let d = Vec2::new(f32::from_bits(1), 0.0);
        let d = if seed { d.normalize_or_zero() } else { d };
        assert!(layer(SOLID).ray(Vec2::new(-1.0, 0.5), d, 3.0).is_some());
    };
    ray_check(false);
    assert!(std::panic::catch_unwind(|| ray_check(true)).is_err());
    let motion_check = |seed| {
        let x = f32::NAN;
        let x = if seed { x.min(0.0) } else { x };
        assert!(std::panic::catch_unwind(|| Layer::default().sweep_box(
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::new(x, 0.0)
        ))
        .is_err());
    };
    motion_check(false);
    assert!(std::panic::catch_unwind(|| motion_check(true)).is_err());
}
#[test]
#[cfg(debug_assertions)]
fn seeded_one_way_from_every_side_is_refused() {
    let check = |seed| {
        let layer = layer(ONE_WAY);
        let solid = if seed {
            layer.get([0, 0]).flags & (SOLID | ONE_WAY) != 0
        } else {
            layer.solid_at([0, 0])
        };
        assert!(!solid);
        assert!(!layer.overlap(Vec2::splat(0.5), Vec2::splat(0.25)));
    };
    check(false);
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}

#[test]
fn collision_queries_accept_both_coordinate_edges() {
    for edge in [-4_194_303.0, 4_194_303.0] {
        for center in [Vec2::new(edge, 0.0), Vec2::new(0.0, edge)] {
            assert!(!Layer::default().overlap(center, Vec2::ZERO));
            assert!(Layer::default()
                .sweep_box(center, Vec2::ZERO, Vec2::ZERO)
                .is_none());
            assert!(Layer::default().ray(center, -center, 1.0).is_none());
        }
    }
}

#[test]
#[cfg(debug_assertions)]
fn rectangles_resolve_each_chunk_once_and_refuse_repeated_resolution() {
    for n in [8, 64] {
        let rect = Rect {
            min: [0, 0],
            max: [n, n],
        };
        let (_, count) = Layer::default().rectangle_work(rect, false);
        assert_eq!(count, (n as u64 / 8).pow(2));
        eprintln!("aligned rectangle {n}x{n}: chunks={count}");
    }
    let check = |n, repeat| {
        let mut layer = layer(SOLID);
        layer.set([-1, -1], Cell { tile: 2, flags: 0 });
        let rect = Rect {
            min: [-1, -1],
            max: [n - 1, 15],
        };
        let expected: Vec<_> = rect.cells().map(|at| (at, layer.get(at))).collect();
        let (cells, resolutions) = layer.rectangle_work(rect, repeat);
        assert_eq!(cells, expected);
        assert_eq!(layer.rectangle(rect).collect::<Vec<_>>(), expected);
        let bound = (n as u64 / 8 + 1) * 3;
        eprintln!("rectangle width={n} resolutions={resolutions} bound={bound}");
        assert_eq!(resolutions, bound);
    };
    for n in [8, 64] {
        check(n, false);
    }
    assert!(std::panic::catch_unwind(|| check(8, true)).is_err());
}

#[test]
#[cfg(debug_assertions)]
fn seeded_fringe_validation_is_refused_at_both_edges() {
    for edge in [-4_194_303.0, 4_194_303.0] {
        assert!(std::panic::catch_unwind(
            || Layer::default().seed_overlap_fringe(Vec2::new(edge, 0.0), Vec2::ZERO)
        )
        .is_err());
    }
    for edge in [-4_194_304.0, 4_194_304.0] {
        let why =
            std::panic::catch_unwind(|| Layer::default().overlap(Vec2::new(edge, 0.0), Vec2::ZERO))
                .unwrap_err();
        let why = why
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| why.downcast_ref::<&str>().copied())
            .unwrap();
        assert!(why.contains("keep swept bounds within"));
    }
}
