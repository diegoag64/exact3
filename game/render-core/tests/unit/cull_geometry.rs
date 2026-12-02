use super::*;
use exact_game_core::math::{Lerp, Quat};

fn contains(b: Box3, p: Vec3) -> bool {
    p.x >= b.lo.x
        && p.x <= b.hi.x
        && p.y >= b.lo.y
        && p.y <= b.hi.y
        && p.z >= b.lo.z
        && p.z <= b.hi.z
}

#[test]
fn swept_box_contains_the_mesh_at_each_phase() {
    let mesh = Box3 {
        lo: Vec3::new(20., -0.1, -0.1),
        hi: Vec3::new(24., 0.1, 0.1),
    };
    let a = Pose::IDENTITY;
    for s in [Vec3::ONE, Vec3::new(-1., 3., 2.), Vec3::new(2., 0.5, 1.)] {
        let z = Pose {
            translation: Vec3::new(1., 2., -1.),
            rotation: Quat::from_axis_angle(Vec3::Z, 3.1),
            scale: s,
        };
        let test = |b, before: Pose, now: Pose| {
            for phase in [0., 0.25, 0.5, 0.75, 1.] {
                let mut p = before.lerp(now, phase);
                if s.x < 0.0 {
                    p.scale = now.scale;
                }
                for x in [mesh.lo.x, mesh.hi.x] {
                    for y in [mesh.lo.y, mesh.hi.y] {
                        for z in [mesh.lo.z, mesh.hi.z] {
                            if !contains(b, p.transform(Vec3::new(x, y, z))) {
                                return false;
                            }
                        }
                    }
                }
            }
            true
        };
        for width in [16., 128.] {
            for (before, now) in [(a, z), (z, a)] {
                let fit = crate::spatial::cell::Grid::new(width).place(mesh, (before, now));
                if s.x < 0. && fit.code == OVERFLOW {
                    assert!(fit.bounds.is_none());
                } else {
                    assert!(test(fit.bounds.unwrap(), before, now));
                }
            }
        }
        if s.x >= 0. {
            assert!(test(world(mesh, (a, z)).unwrap(), a, z));
        }
        #[cfg(debug_assertions)]
        {
            let mut endpoints = world(mesh, (a, a)).unwrap();
            endpoints.union(world(mesh, (z, z)).unwrap());
            assert!(!test(endpoints, a, z));
        }
    }
}

#[test]
fn spatial_codes_interleave_cells_and_isolate_overflow() {
    let origin = Vec3::new(-1024., -256., -1024.);
    for axis in [Vec3::X, Vec3::Z, Vec3::Y] {
        let (shift, bits) = if axis == Vec3::X {
            (0, 11)
        } else if axis == Vec3::Z {
            (1, 11)
        } else {
            (2, 9)
        };
        for i in 0..bits {
            let place = if i < 9 {
                3 * i + shift
            } else {
                27 + 2 * (i - 9) + shift
            };
            assert_eq!(morton(origin + axis * (1 << i) as f32, 0., 1.), 1 << place);
        }
    }
    for p in [origin - Vec3::X, -origin, Vec3::Y * 256., Vec3::X * 1024.] {
        assert_eq!(morton(p, 0., 1.), OVERFLOW);
    }
    assert_ne!(morton(Vec3::ZERO, 0.5, 1.), OVERFLOW);
    assert_eq!(morton(Vec3::ZERO, 0.51, 1.), OVERFLOW);
}

#[test]
fn clip_boundary_survives_plane_normalization() {
    let x = 1_000_000.;
    let scale = 0.96934766;
    let shift = -969_346.6;
    let m = [
        scale, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., shift, 0., 0., 1.,
    ];
    let p = Vec3::new(x, 0., 0.5);
    assert_eq!(scale * x + shift, 1.);
    let point = Box3 { lo: p, hi: p };
    let planes = Planes::new(&m);
    assert!(!planes.outside(point));
    #[cfg(debug_assertions)]
    {
        let [a, b, c, d] = planes.0[1].inward.map(|n| n as f32 / scale);
        assert!(a * p.x + b * p.y + c * p.z + d < 0.);
    }
}

#[test]
fn scale_can_outgrow_a_fit_without_leaving_the_cell() {
    let mesh = Box3 {
        lo: -Vec3::ONE,
        hi: Vec3::ONE,
    };
    let a = Pose {
        translation: Vec3::new(15.75, 1., 1.),
        ..Pose::IDENTITY
    };
    let z = Pose {
        scale: Vec3::splat(3.),
        ..a
    };
    let old = crate::spatial::cell::Grid::new(16.).place(mesh, (a, a));
    let current = crate::spatial::cell::Grid::new(16.).place(mesh, (a, z));
    assert_eq!(old.code, current.code);
    assert!(!old.cell.unwrap().contains(&z));
    let corner = z.transform(mesh.hi);
    assert!(contains(current.bounds.unwrap(), corner));
    #[cfg(debug_assertions)]
    assert!(!contains(old.bounds.unwrap(), corner));
}

#[test]
fn near_degenerate_clip_rows_keep_vertices_rounded_inside() {
    for exponent in -30..=-16 {
        let scale = 2f32.powi(exponent);
        for offset in [-0.5, -0.25, 0., 0.25, 0.5] {
            let z = -65536. + offset;
            let d = 1. + 65536. * scale;
            let depth = scale * z + d;
            if depth <= 1. {
                let mut m = [0.; 16];
                m[0] = 1.;
                m[5] = 1.;
                m[10] = scale;
                m[14] = d;
                m[15] = 1.;
                let p = Vec3::Z * z;
                assert!(
                    !Planes::new(&m).outside(Box3 { lo: p, hi: p }),
                    "scale={scale} z={z} depth={depth}"
                );
            }
        }
    }
}

#[test]
fn a_subnormal_clip_coefficient_keeps_the_cell() {
    let quad = Box3 {
        lo: Vec3::new(-0.5, -0.5, 0.),
        hi: Vec3::new(0.5, 0.5, 0.),
    };
    let pose = Pose {
        translation: Vec3::Z * -64.,
        ..Pose::IDENTITY
    };
    let cell = crate::spatial::cell::Grid::new(16.)
        .place(quad, (pose, pose))
        .bounds
        .unwrap();
    let mut m = [0.; 16];
    m[0] = 1.;
    m[5] = 1.;
    m[15] = 1.;
    m[10] = f32::from_bits(1 << 22);
    m[14] = f32::MIN_POSITIVE * 2.;
    assert!(
        !Planes::new(&m).outside(cell),
        "a shader can flush the depth coefficient to zero"
    );
    m[12] = 64.;
    assert!(
        Planes::new(&m).outside(cell),
        "the ordinary side plane still rejects"
    );
}
