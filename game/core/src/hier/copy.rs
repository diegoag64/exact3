//! The copy of the pose step (LLP 1183 §8): an entity in no relation whose
//! transform changed has its world pose written from it a page at a time, and a
//! page whose every row is such an entity, each read as given, as one copy
//! marked by its floor (LLP 1183.005 P2).

use super::{Hier, HierFault, InHierarchy, Links, Scratch, WorldMatrix, ROOT};
use crate::math::{Pose, Vec3};
use crate::pose::{Transform, WorldPose};
use crate::world::World;
use exact_game_store::{Count, Fault, Pages, Revision, Store, Stored};

/// Writes the world pose of each entity in no relation whose transform was marked
/// after `since`, a page at a time: its transform composed with the world's, with
/// no search, no check of each row and one mark a row. Every other marked row
/// (in a relation, with a matrix, whose parent changed, or with no transform) is
/// left to the walk in `s.left`, in order; a copied entity not yet placed is
/// put in `s.joined`.
pub(super) fn copy(w: &mut World, since: Revision, s: &mut Scratch) {
    let (left, joined, moved) = (&mut s.left, &mut s.joined, &s.moved);
    left.clear();
    joined.clear();
    let (hier, mut next, mut copied) = (&w.hier, 0, 0);
    let walk_all = hier.fault(HierFault::SearchRoots);
    let place_all = hier.fault(HierFault::RewriteMembership);
    let pick = |store: &Store, page: usize, words: &mut [u64]| {
        let base = (page * words.len() * 64) as u32;
        let (links, posed) = (store.pages::<Links>(), store.pages::<Transform>());
        let (matrix, placed) = (store.pages::<WorldMatrix>(), store.pages::<InHierarchy>());
        for (i, word) in words.iter_mut().enumerate() {
            let start = base + i as u32 * 64;
            let mut reparented = 0u64;
            while let Some(m) = moved.get(next).filter(|m| **m < start + 64) {
                reparented |= m.checked_sub(start).map_or(0, |bit| 1 << bit);
                next += 1;
            }
            let held = present(&links, page, i) | present(&matrix, page, i);
            let held = held | reparented | !present(&posed, page, i);
            let walked = *word & (held | if walk_all { !0 } else { 0 });
            *word &= !walked;
            copied += word.count_ones() as u64;
            let new = *word & (!present(&placed, page, i) | if place_all { !0 } else { 0 });
            for (mut bits, to) in [(walked, &mut *left), (new, &mut *joined)] {
                while bits != 0 {
                    to.push(start + bits.trailing_zeros());
                    bits &= bits - 1;
                }
            }
        }
    };
    let pose = |t: &Transform| WorldPose(rooted(t.0, hier));
    let unchecked = w.store.work().fault(Fault::DerivePageUnchecked);
    let page = |from: &[Transform]| {
        let whole = unchecked || from.iter().fold(true, |all, t| all & as_given(&t.0));
        hier.count(|c| c.compositions += whole as u64 * from.len() as u64);
        whole
    };
    let copy = |t: &Transform| WorldPose(t.0);
    w.store.derive_pages(since, pick, pose, page, copy);
    w.store.work().add(Count::RowsPropagated, copied);
}

/// Whether [`rooted`] gives back `local` bit for bit: it keeps it, and no
/// component of its translation is a negative zero. A page of such rows is
/// copied as a page. Each test is made whatever the others found, so a page's
/// rows are tested with no branch.
#[inline]
fn as_given(local: &Pose) -> bool {
    let t = local.translation;
    let negative_zero = (t.x.to_bits() == 0x8000_0000)
        | (t.y.to_bits() == 0x8000_0000)
        | (t.z.to_bits() == 0x8000_0000);
    kept(local) & !negative_zero
}

/// Whether `Frame::child` of the world's gives back `local` with its
/// translation plus zero: a finite transform whose rotation `Quat::unit` keeps
/// and which has no negative-zero component. Multiplying by the identity keeps
/// a positive zero; a negative zero can change sign in its sums.
#[inline]
fn kept(local: &Pose) -> bool {
    let (t, r, s) = (local.translation, local.rotation, local.scale);
    let infinite = !t.x.is_finite()
        | !t.y.is_finite()
        | !t.z.is_finite()
        | !s.x.is_finite()
        | !s.y.is_finite()
        | !s.z.is_finite();
    let zero = (r.x.to_bits() == 0x8000_0000)
        | (r.y.to_bits() == 0x8000_0000)
        | (r.z.to_bits() == 0x8000_0000)
        | (r.w.to_bits() == 0x8000_0000);
    !(infinite | zero) & ((r.dot(r) - 1.0).abs() <= 1e-5)
}

/// The world pose of an entity in no relation: `Frame::child` of the world's, bit
/// for bit. Where that composition gives back what it is given ([`kept`]) it is
/// read so, the translation plus zero, as the composition takes a negative zero
/// to zero. Any other transform is composed.
#[inline]
pub(super) fn rooted(local: Pose, hier: &Hier) -> Pose {
    if hier.fault(HierFault::CopyAsGiven) {
        return local;
    }
    hier.count(|c| c.compositions += 1);
    let mut pose = local;
    if !kept(&local) {
        if !hier.fault(HierFault::RotationAsGiven) {
            pose.rotation = pose.rotation.unit();
        }
        return ROOT.pose.compose(pose);
    }
    pose.translation = local.translation + Vec3::ZERO;
    pose
}

/// The presence word `i` of a page of a column held by pages.
fn present<C: Stored>(pages: &Pages<'_, C>, page: usize, i: usize) -> u64 {
    pages.page(page).map_or(0, |p| p.word(i))
}

/// The sorted union of two sorted lists, without repeats, into `out`. Returns the
/// comparisons it made: at most the two lengths.
pub(crate) fn union(a: &[u32], b: &[u32], out: &mut Vec<u32>) -> u64 {
    let (mut i, mut j, mut compared) = (0, 0, 0);
    out.clear();
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        compared += 1;
        out.push(*x.min(y));
        (i, j) = (i + (x <= y) as usize, j + (y <= x) as usize);
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    compared
}

impl World {
    /// The world pose the step would give an entity for its chain's transforms as
    /// they are now, composed from the root down by the step's own arithmetic
    /// (`frame_now`); `None` for one with no transform, which the step gives none.
    /// What a system reads of where an entity is before the step has run. Its work
    /// is the entity's ancestors.
    #[inline]
    pub fn pose_now(&self, e: exact_game_store::Entity) -> Option<Pose> {
        super::local(self, e)?;
        Some(super::frame_now(self, e, &mut Vec::new()).pose)
    }
}

impl<'w> crate::read::Read<'w> {
    /// Each row whose world pose the step wrote or took off after `since`, in
    /// entity order: the entity alive at its index now, if one is, and whether
    /// it holds a world pose. The rows of [`Read::marked`](crate::read::Read::marked),
    /// named. Nothing is allocated.
    #[inline]
    pub fn poses_marked(
        &self,
        since: Revision,
    ) -> impl Iterator<Item = (Option<exact_game_store::Entity>, bool)> + 'w {
        self.column::<WorldPose>();
        self.record(crate::read::Dependency::Lives);
        let store = &self.world.store;
        let marked = store.marked_presence::<WorldPose>(since);
        marked.map(move |(index, present)| (store.at(index), present))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Quat;

    #[test]
    fn accepted_roots_equal_composition_for_signed_zero_and_planar_rotations() {
        let hier = Hier::default();
        let values = [0.0, -0.0, 0.5, -0.5, 1.0, -1.0, 1e-40, -1e-40];
        for x in values {
            for y in values {
                for z in values {
                    for w in values {
                        let local = Pose {
                            translation: Vec3::new(x, y, z),
                            rotation: Quat { x, y, z, w }.unit(),
                            scale: Vec3::new(z, w, x),
                        };
                        let expected = ROOT.child(Some(local), &hier).pose;
                        let bytes = crate::data::encode(&expected);
                        assert_eq!(crate::data::encode(&rooted(local, &hier)), bytes);
                        if as_given(&local) {
                            assert_eq!(crate::data::encode(&local), bytes);
                        }
                    }
                }
            }
        }
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            for step in 0..256 {
                let local = Pose {
                    rotation: Quat::from_axis_angle(axis, step as f32 * 0.04),
                    ..Pose::IDENTITY
                };
                let expected = ROOT.child(Some(local), &hier).pose;
                assert_eq!(
                    crate::data::encode(&rooted(local, &hier)),
                    crate::data::encode(&expected)
                );
                if as_given(&local) {
                    assert_eq!(crate::data::encode(&local), crate::data::encode(&expected));
                }
            }
        }
    }
}
