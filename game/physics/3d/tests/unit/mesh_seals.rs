//! Previously accepted vertex and winding tables, including saved and shipment fixtures.
use super::{TriMesh3D, V};
use crate::fallback_tests::common;
use crate::geometry_corpus::meshes::{quad_table, region_quads};
use exact_game_data::fnv1a;
use std::collections::BTreeSet;

#[allow(dead_code)]
#[path = "../slide/cases.rs"]
mod slide;

#[test]
#[ignore = "the complete generated mesh table corpus runs hourly"]
fn geometry_corpus_accepted_tables_still_seal_and_their_normals_stay_bounded() {
    let mut tables = BTreeSet::new();
    let mut triangles = 0;
    let mut changed = 0;
    let mut max_delta = 0.0_f32;
    let mut max_ulps = 0;
    let mut check = |mesh: TriMesh3D| {
        let mut bytes = Vec::new();
        for n in [mesh.vertices.len(), mesh.triangles.len()] {
            bytes.extend_from_slice(&(n as u32).to_le_bytes());
        }
        for v in &mesh.vertices {
            for x in [v.x, v.y, v.z] {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        for t in &mesh.triangles {
            for i in t {
                bytes.extend_from_slice(&i.to_le_bytes());
            }
        }
        assert!(tables.insert(fnv1a(&bytes)), "duplicate mesh table");
        for (&tri, &normal) in mesh.triangles.iter().zip(&mesh.normals) {
            let [a, b, c] = tri.map(|i| mesh.vertices[i as usize]);
            let old = (b - a).cross(c - a).normalize_or_zero();
            assert_ne!(old, V::ZERO);
            triangles += 1;
            changed += usize::from(old != normal);
            for (x, y) in [(old.x, normal.x), (old.y, normal.y), (old.z, normal.z)] {
                max_delta = max_delta.max((x - y).abs());
                if x != y {
                    assert_eq!(x.is_sign_negative(), y.is_sign_negative());
                    max_ulps = max_ulps.max(x.to_bits().abs_diff(y.to_bits()));
                }
            }
        }
    };

    // Each table gives two lengths, the exact vertex bits, then triangle indices.
    let mut words = include_str!("mesh_tables.hex")
        .split_whitespace()
        .map(|word| u32::from_str_radix(word, 16).unwrap());
    while let Some(vertices) = words.next() {
        let triangles = words.next().unwrap();
        let v = (0..vertices)
            .map(|_| {
                let [x, y, z] = std::array::from_fn(|_| f32::from_bits(words.next().unwrap()));
                V::new(x, y, z)
            })
            .collect();
        let t = (0..triangles)
            .map(|_| std::array::from_fn(|_| words.next().unwrap()))
            .collect();
        check(TriMesh3D::seal(v, t).unwrap());
    }
    let (v, t) = quad_table(&region_quads(64));
    check(TriMesh3D::seal(v, t).unwrap());
    for seed in 0..4 {
        check(slide::Valley::new(seed).mesh());
    }
    let seeds: BTreeSet<_> = slide::generate(slide::FLAT_CASES, 0x5eed)
        .into_iter()
        .map(|case| if case.seed % 2 == 0 { 0 } else { case.seed })
        .collect();
    for seed in seeds {
        check(slide::flat_mesh(seed, false));
    }
    let ids: Vec<_> = tables.iter().flat_map(|id| id.to_le_bytes()).collect();
    let reading = (
        tables.len(),
        fnv1a(&ids),
        triangles,
        changed,
        max_delta.to_bits(),
        max_ulps,
    );
    assert_eq!(
        reading,
        (
            248,
            0xef89_675e_152d_2128,
            2_671_501,
            6_509,
            (f32::EPSILON / 2.).to_bits(),
            1
        )
    );
}

#[test]
fn exactly_collinear_tables_with_a_rounded_cross_are_refused() {
    let a = V::new(-16_777_216., -50_331_648., 0.);
    let b = V::new(1., 3., 0.);
    let c = V::new(3., 9., 0.);
    assert_ne!((b - a).cross(c - a), V::ZERO);
    for winding in [[0, 1, 2], [2, 0, 1], [0, 2, 1]] {
        assert!(matches!(
            TriMesh3D::seal(vec![a, b, c], vec![winding]),
            Err(crate::StepError::Invalid("triangle area"))
        ));
    }
}
