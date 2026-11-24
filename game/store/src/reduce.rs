//! Keyed reductions with lower-index ties (LLP 1183.003 T6).
use crate::component::Entity;
use crate::query::{Fetch, Query};
use crate::work::Fault;
use std::{cmp::Ordering, fmt, panic::Location};

/// A float rounded toward zero to sixteen binary digits, ordered numerically.
/// Signed zeros are equal; NaN is refused. Debug shows the rounded order bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rounded(i32);
impl Rounded {
    /// Refuses NaN; use a finite key or infinity.
    #[track_caller]
    pub fn new(value: f32) -> Rounded {
        assert!(!value.is_nan(), "NaN key: supply a number");
        let bits = (value.to_bits() & !0xff) as i32;
        Rounded(if bits < 0 { i32::MIN - bits } else { bits })
    }
}
impl<Q: Fetch> Query<'_, Q> {
    /// Least key, then lowest index; `None` for an empty query.
    #[track_caller]
    pub fn min_by_key<K: Ord + fmt::Debug>(
        &mut self,
        key: impl Fn(&Q::Item<'_>) -> K,
    ) -> Option<(Entity, Q::Item<'_>)> {
        self.best(Ordering::Less, key)
    }

    /// Greatest key, then lowest index; `None` for an empty query.
    #[track_caller]
    pub fn max_by_key<K: Ord + fmt::Debug>(
        &mut self,
        key: impl Fn(&Q::Item<'_>) -> K,
    ) -> Option<(Entity, Q::Item<'_>)> {
        self.best(Ordering::Greater, key)
    }

    /// Nearest squared distance as a [`Rounded`], summed axis by axis.
    /// Refuses non-finite coordinates in the point or a position.
    #[track_caller]
    pub fn nearest<const N: usize, P: Into<[f32; N]>>(
        &mut self,
        point: impl Into<[f32; N]>,
        position: impl Fn(&Q::Item<'_>) -> P,
    ) -> Option<(Entity, Q::Item<'_>)> {
        let unchecked = self.store().work().fault(Fault::NearestUnchecked);
        let finite = |v: [f32; N], name| {
            assert!(
                unchecked || v.iter().all(|x| x.is_finite()),
                "nearest {name} must be finite: supply finite coordinates"
            );
            v
        };
        let point = finite(point.into(), "point");
        self.best(Ordering::Less, |item| {
            let at = finite(position(item).into(), "position");
            let gap = at
                .iter()
                .zip(point)
                .fold(0.0, |sum, (a, b)| sum + (a - b) * (a - b));
            Rounded::new(gap)
        })
    }

    #[track_caller]
    fn best<'q, K: Ord + fmt::Debug>(
        &'q mut self,
        wins: Ordering,
        key: impl Fn(&Q::Item<'_>) -> K,
    ) -> Option<(Entity, Q::Item<'q>)> {
        let (work, at) = (self.store().work(), Location::caller());
        let by_walk = work.fault(Fault::TieByOrder);
        let mut rows = self.iter();
        let (mut winner, mut item) = rows.next()?;
        let mut best = key(&item);
        let mut tied: Option<Entity> = None;
        for (entity, value) in rows {
            let found = key(&value);
            match found.cmp(&best) {
                Ordering::Equal => {
                    let other = entity.max(winner);
                    tied = Some(tied.map_or(other, |e| e.min(other)));
                    if by_walk || winner < entity {
                        continue;
                    }
                }
                order if order == wins => tied = None,
                _ => continue,
            }
            (best, winner, item) = (found, entity, value);
        }
        #[cfg(debug_assertions)]
        if let Some(other) = tied {
            work.note_tie((at, winner, other, format!("{best:?}")));
        }
        #[cfg(not(debug_assertions))]
        let _ = (best, tied, at);
        Some((winner, item))
    }
}
