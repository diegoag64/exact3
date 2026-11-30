//! The pose step as it was before entities in no relation were copied: kept,
//! compiled for tests alone, as the reference the step is compared with.

use super::*;

/// The step after a tick, and after anything else that may have written a
/// transform or a parent: recomputes, once each, the world poses of the
/// subtrees under the roots of change.
///
/// A root of change is an entity whose transform was marked after `since` or
/// whose parent changed, with no such ancestor. Each root's subtree is composed
/// from the world pose the step left on the nearest entity above it, so the work
/// is one composition for each row written, and the ancestors read to find the
/// roots ([`roots`]). Nothing is read when nothing changed.
pub(super) fn propagate(w: &mut World, since: Revision) {
    let every = w.store.work().fault(Fault::PropagateEveryPose);
    let since = if every { Revision(0) } else { since };
    let mut s = std::mem::take(&mut w.hier.scratch);
    s.set.clear();
    s.set.extend(marks(w, &w.key).marked::<Transform>(since));
    s.set.extend(w.hier.reparented.drain(..).map(|e| e.index));
    s.set.sort_unstable();
    s.set.dedup();
    roots(w, &s.set, true, &mut s.found);
    for &(root, above) in &s.found.roots {
        let above = match w.hier.fault(HierFault::RecomposeChain) {
            true => links(w, root)
                .parent
                .map_or(ROOT, |p| frame_now(w, p, &mut s.chain)),
            false => Frame::stored(w, above),
        };
        walk(w, root, above, &mut s.path, &mut s.written);
    }
    let rows = s.written.len() as u64;
    w.store.work().add(Count::RowsPropagated, rows);
    for (e, frame, _) in s.written.drain(..) {
        old_write(w, e, frame);
    }
    place(w, &s.set, &s.found.roots);
    w.hier.scratch = s;
}

/// Pre-P2 write: writes every entity's world pose and matrix, parented or not.
fn old_write(w: &mut World, e: Entity, frame: Option<Frame>) {
    let Some(frame) = frame else {
        if w.hier.fault(HierFault::PoseOutlivesTransform) {
            return;
        }
        w.store.remove::<WorldPose>(e);
        w.store.remove::<WorldMatrix>(e);
        return;
    };
    w.store.insert(e, WorldPose(frame.pose));
    match frame.matrix {
        Some(m) => w.store.insert(e, WorldMatrix(m.columns())),
        None => drop(w.store.remove::<WorldMatrix>(e)),
    }
}

/// Marks each root of change, and each changed entity that comes into the
/// hierarchy or leaves it, on [`InHierarchy`].
fn place(w: &mut World, set: &[u32], roots: &[(Entity, Option<Entity>)]) {
    for &index in set {
        let Some(e) = w.store.at(index) else {
            continue;
        };
        let placed = w.store.has::<Transform>(e) || links(w, e).parent.is_some();
        w.hier.count(|c| c.searches += 1);
        let root = roots.binary_search_by_key(&index, |(r, _)| r.index).is_ok();
        let moved = placed != w.store.has::<InHierarchy>(e);
        if root || moved && !w.hier.fault(HierFault::PlaceRootsOnly) {
            w.hier.count(|c| c.placed += 1);
            match placed {
                true => w.store.insert(e, InHierarchy),
                false => drop(w.store.remove::<InHierarchy>(e)),
            }
        }
    }
}

/// The step and the one before it, over the same randomly edited worlds: every
/// row of `WorldPose`, `WorldMatrix` and `InHierarchy`, compared bit for bit after
/// every edit, and the rows each propagated.
mod same {
    use super::{HierFault, InHierarchy, WorldMatrix};
    use crate::math::{Pose, Quat, Vec3};
    use crate::{Entity, Game, Identity, Input, Registration, Sim, Transform, World, WorldPose};

    struct Bare;

    impl Game for Bare {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &u32) {}
        fn tick(_: &mut World, _: &Input, _: &u32) {}
    }

    /// The same game in pages of 64 rows, so edits cross pages and words.
    struct Narrow;

    impl Game for Narrow {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new().page_rows(64)
        }
        fn setup(_: &mut World, _: &u32) {}
        fn tick(_: &mut World, _: &Input, _: &u32) {}
    }

    struct Roll(u64);

    impl Roll {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n.max(1) as u64) as usize
        }
        /// A pose with a signed zero, a rotation off length one, or a scale that
        /// is uneven or negative, each now and then.
        fn pose(&mut self) -> Pose {
            let f = |r: &mut Roll| [0.0, -0.0, 1.5, -2.25, 1e-3][r.below(5)];
            let axis = [Vec3::Y, Vec3::new(0.48, 0.6, 0.64)][self.below(2)];
            let mut rotation = Quat::from_axis_angle(axis, self.below(360) as f32 * 0.0175);
            if self.below(3) == 0 {
                rotation.x += 0.25;
            }
            let scale = match self.below(4) {
                0 => Vec3::new(2.0, 1.0, 0.5),
                1 => Vec3::new(-1.0, 1.0, 1.0),
                _ => Vec3::ONE * (1.0 + self.below(3) as f32),
            };
            Pose {
                translation: Vec3::new(f(self), f(self), f(self)),
                rotation,
                scale,
            }
        }
    }

    /// One edit, as both worlds take it: a few operations, or every entity with
    /// no parent moved.
    fn edit(w: &mut World, roll: &mut Roll) {
        for _ in 0..1 + roll.below(6) {
            let all: Vec<Entity> = (0..700).filter_map(|i| w.store.at(i)).collect();
            let pick = |roll: &mut Roll| all.get(roll.below(all.len())).copied();
            let (e, other) = (pick(roll), pick(roll));
            match (roll.below(12), e) {
                (0 | 1, _) | (_, None) if all.len() < 600 => {
                    let p = roll.pose();
                    match roll.below(4) {
                        0 => w.spawn(()),
                        _ => w.spawn(Transform(p)),
                    };
                }
                (_, None) => {}
                (2, Some(e)) => drop(w.despawn(e)),
                (3, Some(e)) => drop(w.remove::<Transform>(e)),
                (4 | 5, Some(e)) => w.insert(e, Transform(roll.pose())),
                (6, Some(e)) => w.teleport(e),
                (7, Some(e)) => drop(w.set_parent(e, None)),
                (8, Some(e)) => drop(w.set_parent_keep_world(e, other)),
                (9, _) => {
                    let p = roll.pose();
                    w.query::<&mut Transform>()
                        .for_each(|mut t| t.0.translation += p.translation);
                }
                (_, Some(e)) => drop(w.set_parent(e, other.filter(|o| o.index % 4 != 0))),
            }
        }
    }

    fn bits(p: Option<Pose>) -> Option<[u32; 10]> {
        let p = p?;
        let (t, r, s) = (p.translation, p.rotation, p.scale);
        let v = [t.x, t.y, t.z, r.x, r.y, r.z, r.w, s.x, s.y, s.z];
        Some(v.map(f32::to_bits))
    }

    /// Every row the two steps derive, compared; the number compared.
    /// Parented entities match `old_step` bit-for-bit on `WorldPose` and
    /// `WorldMatrix`; parentless entities read `Transform` directly with no
    /// own `WorldPose` row, and `InHierarchy` tracks parented entities.
    fn compare(new: &Sim, old: &Sim, edit: usize) -> Result<u64, String> {
        let (a, b) = (&new.world, &old.world);
        let mut rows = 0;
        let live = |w: &World| {
            (0..=u32::MAX)
                .filter_map(|i| w.store.at(i))
                .take(w.store.len())
                .map(|e| e.index)
                .collect::<std::collections::BTreeSet<_>>()
        };
        let (a_live, b_live) = (live(a), live(b));
        for &index in a_live.union(&b_live) {
            let (e, f) = (a.store.at(index), b.store.at(index));
            let Some(e) = e.filter(|_| e == f) else {
                return match e == f {
                    true => continue,
                    false => Err(format!("edit {edit}: index {index} is {e:?} and {f:?}")),
                };
            };
            let pose = |w: &World| bits(w.store.get::<WorldPose>(e).map(|p| p.0));
            let matrix = |w: &World| {
                w.store
                    .get::<WorldMatrix>(e)
                    .map(|m| m.0.map(|c| c.map(f32::to_bits)))
            };
            let parented = a.parent(e).is_some();
            let want_pose = if parented {
                pose(b)
            } else {
                bits(a.store.get::<Transform>(e).map(|t| t.0))
            };
            let want_matrix = if parented { matrix(b) } else { None };
            let own_ok = if parented {
                a.store.own_has::<WorldPose>(e) == a.store.has::<Transform>(e)
            } else {
                !a.store.own_has::<WorldPose>(e)
            };
            let placed_ok = a.store.has::<InHierarchy>(e) == parented;
            if pose(a) != want_pose || matrix(a) != want_matrix || !own_ok || !placed_ok {
                return Err(format!(
                    "edit {edit}: entity {e} (parented={parented}) differs: {:?} {:?} own={own_ok} \
                     placed={placed_ok} against {:?} {:?}",
                    pose(a),
                    matrix(a),
                    want_pose,
                    want_matrix,
                ));
            }
            rows += 3;
        }
        Ok(rows)
    }

    /// What the worlds held, summed over the edits: entities with a parent, with
    /// children, and in no relation with a transform.
    type Census = [u64; 3];

    fn sparse<G: Game<Args = u32>>() -> (Sim, Sim) {
        let make = || Sim::new::<G>(0, 1, Identity::default()).unwrap();
        let (mut new, mut old) = (make(), make());
        old.world.hier.old = true;
        for sim in [&mut new, &mut old] {
            sim.edit(|w| {
                let entities: Vec<_> = (0..600)
                    .map(|_| w.spawn(Transform(Pose::IDENTITY)))
                    .collect();
                for e in &entities[..500] {
                    w.despawn(*e);
                }
            });
        }
        (new, old)
    }

    #[test]
    fn sparse_survivors_are_all_compared() {
        for (new, old) in [sparse::<Bare>(), sparse::<Narrow>()] {
            assert_eq!(compare(&new, &old, 0).unwrap(), 300);
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_a_mismatch_at_the_highest_live_index_is_refused() {
        let (mut new, old) = sparse::<Narrow>();
        let e = new.world.store.at(599).unwrap();
        new.world.store.insert(
            e,
            WorldPose(Pose {
                translation: Vec3::new(1.0, 0.0, 0.0),
                ..Pose::IDENTITY
            }),
        );
        let found = compare(&new, &old, 0).unwrap_err();
        assert!(found.contains("599v0"), "{found}");
        println!("{found}");
    }

    fn census(w: &World, sum: &mut Census) {
        for e in (0..700).filter_map(|i| w.store.at(i)) {
            let alone = w.parent(e).is_none() && w.children(e).next().is_none();
            sum[0] += w.parent(e).is_some() as u64;
            sum[1] += w.children(e).next().is_some() as u64;
            sum[2] += (alone && w.store.has::<Transform>(e)) as u64;
        }
    }

    fn same<G: Game<Args = u32>>(
        edits: usize,
        fault: Option<HierFault>,
        seen: &mut Census,
    ) -> Result<(u64, u64, u64), String> {
        let make = || Sim::new::<G>(0, 1, Identity::default()).unwrap();
        let (mut new, mut old) = (make(), make());
        old.world.hier.old = true;
        #[cfg(debug_assertions)]
        fault.into_iter().for_each(|f| new.inject_hier(f));
        #[cfg(not(debug_assertions))]
        let _ = fault;
        let (mut rows, mut a, mut b) = (0, Roll(0x005e_ed0f_ca11), Roll(0x005e_ed0f_ca11));
        let (mut new_prop, mut old_prop) = (0u64, 0u64);
        for at in 0..edits {
            new.reset_counters();
            old.reset_counters();
            new.edit(|w| edit(w, &mut a));
            old.edit(|w| edit(w, &mut b));
            rows += compare(&new, &old, at)?;
            census(&new.world, seen);
            new_prop += new.counters().rows_propagated();
            old_prop += old.counters().rows_propagated();
            if new.counters().rows_propagated() > old.counters().rows_propagated() {
                return Err(format!(
                    "edit {at}: {} rows propagated exceeded {}",
                    new.counters().rows_propagated(),
                    old.counters().rows_propagated()
                ));
            }
        }
        Ok((rows, new_prop, old_prop))
    }

    #[test]
    fn the_step_derives_what_the_step_before_it_derived() {
        let (mut a, mut b) = ([0; 3], [0; 3]);
        let (wide, new_w, old_w) = same::<Bare>(5_000, None, &mut a).unwrap();
        let (narrow, new_n, old_n) = same::<Narrow>(5_000, None, &mut b).unwrap();
        println!(
            "rows compared: {wide} in pages of 512 (propagated {new_w} vs {old_w}), \
             {narrow} in pages of 64 (propagated {new_n} vs {old_n}); entities with a \
             parent, with children, alone and posed, summed over the edits: {a:?}, {b:?}"
        );
        assert!(wide > 1_000_000 && narrow > 1_000_000, "{wide} {narrow}");
        assert!(a.iter().chain(&b).all(|n| *n > 100_000), "{a:?} {b:?}");
        if exact_game_store::Counters::COUNTED {
            assert!(
                new_w < old_w && new_n < old_n,
                "P2 should propagate fewer rows"
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn seeded_a_step_that_leaves_pose_after_transform_removal_is_refused() {
        let found = same::<Narrow>(3_000, Some(HierFault::PoseOutlivesTransform), &mut [0; 3]);
        let found = found.unwrap_err();
        assert!(found.contains("differs"), "{found}");
    }
}
