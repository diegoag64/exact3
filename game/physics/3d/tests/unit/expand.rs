//! Expanding an owed record over a compound body is linear: a record naming a
//! root and each of its `n` children grows the list it expands by at most a
//! fixed multiple of its own length, at 8 and 64 children alike.
use crate::fallback_tests::common::*;
use crate::{Derived, Physics3D};

/// The entries `expand` holds at most for a root with `n` child colliders and
/// a record naming the root and every child, read as the list's capacity from
/// an exact start.
fn held(n: usize, expand: fn(&Derived, &World, &[u32], &mut Vec<u32>)) -> usize {
    let mut sim = scene();
    sim.edit(|w| {
        let root = body(w, 0., 0., 2, circle(0.5));
        let mut named = vec![root.index];
        for i in 0..n {
            let at = Pose {
                translation: Vec3::new(1. + i as f32, 0., 0.),
                ..Pose::IDENTITY
            };
            let child = w.spawn((Transform(at), Collider::new(block(0.25, 0.25))));
            w.set_parent(child, Some(root)).unwrap();
            named.push(child.index);
        }
        let key = w.capability::<Physics3D>().key;
        let mut derived = Derived::default();
        derived.refresh(w, &key, &mut Vec::new(), false).unwrap();
        assert_eq!(derived.children(root.index).len(), n);
        let mut old = Vec::with_capacity(named.len());
        old.extend_from_slice(&named);
        expand(&derived, w, &named, &mut old);
        assert_eq!(old.len(), n + 1);
        old.capacity()
    })
}

fn expanded(d: &Derived, w: &World, _: &[u32], old: &mut Vec<u32>) {
    let key = w.capability::<Physics3D>().key;
    d.expand(w, &key, old).unwrap();
}

/// Whether each size holds at most six entries per named one.
fn linear(expand: fn(&Derived, &World, &[u32], &mut Vec<u32>)) -> Result<(), String> {
    for n in [8, 64] {
        let held = held(n, expand);
        println!("{n} children: {held} entries held");
        if held > 6 * (n + 1) {
            return Err(format!("{n} children: {held} entries held"));
        }
    }
    Ok(())
}

#[test]
fn expanding_a_compound_record_is_linear() {
    linear(expanded).unwrap();
}

/// Seed: each child names its root, and each named root appends its children,
/// before any duplicate is removed.
fn quadratic(d: &Derived, _: &World, named: &[u32], old: &mut Vec<u32>) {
    for &id in named {
        if !d.children(id).is_empty() {
            continue;
        }
        let root = named[0];
        old.push(root);
    }
    let roots = old.len();
    for i in 0..roots {
        let children = d.children(old[i]).to_vec();
        old.extend(children);
    }
    sort_unique(old);
}

#[test]
fn seeded_expansion_per_duplicate_root_is_refused() {
    let refused = linear(quadratic).unwrap_err();
    assert!(refused.starts_with("8 children: 144"), "{refused}");
}
