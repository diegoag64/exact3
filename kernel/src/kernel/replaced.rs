//! Row pairs beside the receipt ring (LLP 1078): which list row root a commit destroyed and
//! which it created in its place, with the same shape, so a host may move the first's views to
//! the second. A list producer records them ([`Kernel::replace`]) and the publisher a list
//! plan selects reads them ([`Kernel::replaced_since`]); a product with no list calls neither,
//! and its kernel holds an empty slot. The publisher of row pairs makes the ring when it asks
//! for pairs ([`Kernel::ask_pairs`]), and a list producer pairs once it has asked; a host that
//! publishes ordinary receipts makes none.
//!
//! An entry belongs to the commit that made it, named by its epoch: a commit that destroyed
//! and created advanced the epoch, and a later commit that changed nothing shares the epoch
//! and made no pair. The entry lives exactly as long as that commit's receipt: while the ring
//! holds the receipt its epoch is above the commit floor, and once the receipt leaves the
//! ring the floor reaches it. So the ring holds at most [`RECEIPT_RING`] entries, each no
//! longer than the rows its commit built.
use super::*;
use crate::id::IdSet;
use std::cell::Cell;

type Pair = (NodeKey, NodeKey);

/// Membership probes a recording made, and the seed that makes each lookup a scan.
#[cfg(test)]
type Tally = (Cell<usize>, bool);
#[cfg(not(test))]
type Tally = ();

/// Each recording commit's pairs, by its epoch, oldest first, and whether a publisher asked;
/// tests also count the membership probes a recording made.
#[derive(Default)]
struct Replaced(VecDeque<(u64, Vec<Pair>)>, Cell<bool>, Tally);

/// Whether `key` is among `keys`, by one probe of their index `set`.
#[cfg(not(test))]
#[inline(always)]
fn has(set: &IdSet<NodeKey>, _: impl Iterator<Item = NodeKey>, key: NodeKey, _: &Tally) -> bool {
    set.contains(&key)
}

/// Whether `key` is among `keys`: one probe of their index, counted, or under the scanning
/// seed a scan of `keys`, each comparison counted.
#[cfg(test)]
fn has(
    set: &IdSet<NodeKey>,
    keys: impl Iterator<Item = NodeKey>,
    key: NodeKey,
    tally: &Tally,
) -> bool {
    let (probes, scan) = tally;
    if !*scan {
        probes.set(probes.get() + 1);
        return set.contains(&key);
    }
    let mut found = false;
    for k in keys {
        probes.set(probes.get() + 1);
        if k == key {
            found = true;
            break;
        }
    }
    found
}

/// Count `n` probes of an index made or grown.
#[inline(always)]
fn indexed(_tally: &Tally, _n: usize) {
    #[cfg(test)]
    _tally.0.set(_tally.0.get() + _n);
}

impl Kernel {
    /// Record, beside the receipt of the commit just made, the list row roots a producer
    /// paired, `(from, to)`. A pair is kept only when that commit destroyed its `from` and
    /// created its `to`, and neither is in a pair already kept for it; the rest are dropped,
    /// since a pair only lets a host keep a view it would otherwise make. Returns the
    /// commit's pairs: none when the newest receipt is a commit that changed nothing. The
    /// commit's keys and the kept ends are indexed once, so a commit that moves N rows
    /// records in work linear in N and the rows it built.
    #[inline]
    pub fn replace(&mut self, pairs: &[Pair]) -> Vec<Pair> {
        let floor = self.publication.commit_floor;
        let mut newest = self.receipts.iter().rev().map(RetainedReceipt::epoch);
        let Some(epoch) = newest.next().filter(|_| !pairs.is_empty()) else {
            return Vec::new();
        };
        // Only the commit that made its epoch destroyed or created anything.
        if epoch <= floor || newest.next().is_some_and(|e| e == epoch) {
            return Vec::new();
        }
        let (destroyed_keys, created_keys) = self.receipts.back().expect("newest").made();
        self.replaced.get_or_init(|| Box::new(Replaced::default()));
        let slot = self
            .replaced
            .get_mut()
            .and_then(|s| s.downcast_mut::<Replaced>());
        let Some(Replaced(ring, _, tally)) = slot else {
            return Vec::new();
        };
        let tally = &*tally;
        ring.retain(|(e, _)| *e > floor);
        if ring.back().is_none_or(|(e, _)| *e != epoch) {
            ring.push_back((epoch, Vec::new()));
        }
        let kept = &mut ring.back_mut().expect("pushed").1;
        let destroyed: IdSet<NodeKey> = destroyed_keys.iter().copied().collect();
        let created: IdSet<NodeKey> = created_keys.iter().copied().collect();
        let mut froms: IdSet<NodeKey> = kept.iter().map(|p| p.0).collect();
        let mut tos: IdSet<NodeKey> = kept.iter().map(|p| p.1).collect();
        indexed(
            tally,
            destroyed.len() + created.len() + froms.len() + tos.len(),
        );
        for &(from, to) in pairs {
            if has(&destroyed, destroyed_keys.iter().copied(), from, tally)
                && has(&created, created_keys.iter().copied(), to, tally)
                && !has(&froms, kept.iter().map(|p| p.0), from, tally)
                && !has(&tos, kept.iter().map(|p| p.1), to, tally)
            {
                froms.insert(from);
                tos.insert(to);
                indexed(tally, 2);
                kept.push((from, to));
            }
        }
        let kept = kept.clone();
        if kept.is_empty() {
            ring.pop_back();
        }
        kept
    }

    /// The pairs the commit that made `epoch` recorded, while the ring holds its receipt.
    #[inline]
    pub(super) fn replaced_at(&self, epoch: u64) -> Option<&[Pair]> {
        let Replaced(ring, ..) = self.replaced.get()?.downcast_ref::<Replaced>()?;
        let floor = self.publication.commit_floor;
        let found = ring.iter().find(|(e, _)| *e == epoch && *e > floor);
        found.map(|(_, pairs)| pairs.as_slice())
    }

    /// The pairs each commit after `epoch` recorded whose receipt the ring still holds,
    /// oldest first, by the commit's epoch.
    #[inline]
    pub fn replaced_since(&self, epoch: u64) -> impl Iterator<Item = (u64, &[Pair])> + '_ {
        let floor = self.publication.commit_floor;
        let ring = self
            .replaced
            .get()
            .and_then(|s| s.downcast_ref::<Replaced>());
        ring.into_iter()
            .flat_map(|Replaced(ring, ..)| ring.iter())
            .filter(move |(e, _)| *e > epoch && *e > floor)
            .map(|(e, pairs)| (*e, pairs.as_slice()))
    }

    /// Make the ring, where there is none, and ask it for pairs: what the publisher of row
    /// pairs does; returns this kernel to publish from. A list producer pairs once asked.
    #[inline]
    pub fn ask_pairs(&self) -> &Self {
        let ring = self.replaced.get_or_init(|| Box::new(Replaced::default()));
        if let Some(Replaced(_, asked, _)) = ring.downcast_ref::<Replaced>() {
            asked.set(true);
        }
        self
    }

    /// Whether a publisher asked the ring for pairs.
    #[inline]
    pub fn pairs_asked(&self) -> bool {
        let ring = self.replaced.get();
        ring.and_then(|s| s.downcast_ref::<Replaced>())
            .is_some_and(|Replaced(_, asked, _)| asked.get())
    }

    /// Whether this kernel holds a ring of pairs at all; development builds read it.
    #[cfg(any(test, debug_assertions))]
    pub fn holds_pairs(&self) -> bool {
        self.replaced.get().is_some()
    }
}

#[cfg(test)]
mod tests {
    use crate::{Kernel, NodeType, Op};

    /// A pair names a root the commit destroyed and one it created, each once; anything else
    /// is dropped, the ring carries what was kept, and an entry goes with its receipt.
    #[test]
    fn a_pair_is_kept_only_for_what_its_commit_destroyed_and_created() {
        let create = |id| Op::CreateView {
            id,
            node_type: NodeType::View,
        };
        let mut kernel = Kernel::with_monospace();
        kernel.apply(0, 1, &[create(1), create(2)]).unwrap();
        let old = kernel.node(1).unwrap().key;
        let stays = kernel.node(2).unwrap().key;
        let before = kernel.epoch();
        kernel
            .apply(0, 2, &[create(3), Op::DestroyView { id: 1 }])
            .unwrap();
        let new = kernel.node(3).unwrap().key;
        let made = kernel.epoch();
        let kept = kernel.replace(&[
            (stays, new),
            (old, stays),
            (old, new),
            (old, new),
            (new, old),
        ]);
        assert_eq!(kept, vec![(old, new)]);
        let read: Vec<_> = kernel.replaced_since(before).collect();
        assert_eq!(read, vec![(made, &[(old, new)][..])]);
        assert_eq!(
            kernel.replaced_since(made).count(),
            0,
            "only after the cursor"
        );
        kernel.apply(0, 3, &[create(4)]).unwrap();
        assert!(
            kernel.replace(&[(old, new)]).is_empty(),
            "only the newest commit"
        );
        assert_eq!(kernel.replaced_since(before).count(), 1);
        for batch in 4..4 + super::RECEIPT_RING as u64 {
            kernel.apply(0, batch, &[create(batch as u32 + 1)]).unwrap();
        }
        assert_eq!(
            kernel.replaced_since(before).count(),
            0,
            "gone with its receipt"
        );
        kernel.reset();
        assert_eq!(kernel.replaced_since(0).count(), 0);
    }

    /// A fresh kernel's empty first commit keeps a receipt at epoch zero; reading the
    /// retained state then looks its pairs up without arithmetic on the epoch.
    #[test]
    fn an_empty_first_commit_reads_its_pairs_at_epoch_zero() {
        let mut kernel = Kernel::with_monospace();
        kernel.apply(0, 1, &[]).unwrap();
        assert_eq!(kernel.epoch(), 0, "an empty commit keeps epoch zero");
        kernel.ask_pairs();
        let _ = kernel.retained_fingerprint();
    }

    /// A receipt carries the pairs of its own commit, and an unpaired receipt none, even
    /// when a later commit paired rows.
    #[test]
    fn retained_state_names_each_commits_pairs_once_by_its_epoch() {
        let create = |id| Op::CreateView {
            id,
            node_type: NodeType::View,
        };
        let mut kernel = Kernel::with_monospace();
        kernel.apply(0, 1, &[create(1)]).unwrap();
        let old = kernel.node(1).unwrap().key;
        kernel.apply(0, 2, &[create(9)]).unwrap();
        kernel
            .apply(0, 3, &[create(2), Op::DestroyView { id: 1 }])
            .unwrap();
        let new = kernel.node(2).unwrap().key;
        assert_eq!(kernel.replace(&[(old, new)]), vec![(old, new)]);
        let pairs = format!("{:?}", &[(old, new)][..]);
        let fingerprint = kernel.retained_fingerprint();
        assert_eq!(
            fingerprint.matches(&pairs).count(),
            1,
            "only the pairing commit's receipt names the pair: {fingerprint}"
        );
    }

    /// A commit that moves `n` rows and pairs them, then one that changes nothing and so
    /// shares its epoch; the kernel, the move's epoch and its pairs.
    fn moved_then_empty() -> (Kernel, u64, Vec<(crate::NodeKey, crate::NodeKey)>) {
        let (mut kernel, pairs) = moved(3);
        assert_eq!(kernel.replace(&pairs), pairs);
        let made = kernel.epoch();
        kernel.apply(0, 3, &[]).unwrap();
        assert_eq!(
            kernel.epoch(),
            made,
            "an empty commit keeps the move's epoch"
        );
        (kernel, made, pairs)
    }

    /// An empty commit after a paired move shares the move's epoch and made no pair: the
    /// retained history names the pairs beside the move's receipt only, recording against
    /// the empty commit returns none, and the move's pairs are read once.
    #[test]
    fn an_empty_commit_after_a_move_carries_none_of_its_pairs() {
        let (mut kernel, made, pairs) = moved_then_empty();
        let named = format!("{:?}", &pairs[..]);
        let fingerprint = kernel.retained_fingerprint();
        assert_eq!(
            fingerprint.matches(&named).count(),
            1,
            "only the move's receipt names its pairs: {fingerprint}"
        );
        assert!(
            kernel.replace(&pairs).is_empty(),
            "the empty commit returned the move's pairs"
        );
        let read: Vec<_> = kernel.replaced_since(made - 1).collect();
        assert_eq!(read, vec![(made, &pairs[..])]);
    }

    /// A move's pairs leave with its receipt, though the empty commits after it that remain
    /// share its epoch.
    #[test]
    fn a_moves_pairs_leave_with_its_receipt() {
        let (mut kernel, made, pairs) = moved_then_empty();
        for batch in 4..4 + super::RECEIPT_RING as u64 {
            kernel.apply(0, batch, &[]).unwrap();
        }
        assert_eq!(kernel.epoch(), made, "every later commit was empty");
        assert_eq!(
            kernel.replaced_since(made - 1).count(),
            0,
            "the pairs outlived the move's receipt"
        );
        let named = format!("{:?}", &pairs[..]);
        assert!(!kernel.retained_fingerprint().contains(&named));
    }

    /// The bound on recording a move of `n` rows: each key the commit destroyed or created
    /// indexed once, four lookups a candidate pair and two insertions a kept one.
    fn within_linear_bound(probes: usize, n: usize) -> bool {
        probes <= 2 * n + 6 * n
    }

    /// A commit that replaces `n` rows, each paired; returns the kernel and its pairs.
    fn moved(n: u32) -> (Kernel, Vec<(crate::NodeKey, crate::NodeKey)>) {
        let create = |id| Op::CreateView {
            id,
            node_type: NodeType::View,
        };
        let mut kernel = Kernel::with_monospace();
        kernel
            .apply(0, 1, &(1..=n).map(create).collect::<Vec<_>>())
            .unwrap();
        let old: Vec<_> = (1..=n).map(|id| kernel.node(id).unwrap().key).collect();
        let ops: Vec<_> = (1..=n)
            .flat_map(|id| [Op::DestroyView { id }, create(n + id)])
            .collect();
        kernel.apply(0, 2, &ops).unwrap();
        let new = (1..=n).map(|id| kernel.node(n + id).unwrap().key);
        let pairs = old.into_iter().zip(new).collect();
        (kernel, pairs)
    }

    /// The probes [`Kernel::replace`] made recording a move of `n` rows, each of its lookups
    /// a scan under the seed `scan`.
    fn probes_recording(n: u32, scan: bool) -> usize {
        let (mut kernel, pairs) = moved(n);
        let ring = super::Replaced(
            Default::default(),
            Default::default(),
            (Default::default(), scan),
        );
        assert!(kernel.replaced.set(Box::new(ring)).is_ok());
        let started = std::time::Instant::now();
        assert_eq!(
            kernel.replace(&pairs),
            pairs,
            "the seed records as the index does"
        );
        let ring = kernel.replaced.get().unwrap();
        let probes = ring.downcast_ref::<super::Replaced>().unwrap().2 .0.get();
        eprintln!(
            "{n} rows, scan {scan}: {probes} probes in {:?}",
            started.elapsed()
        );
        probes
    }

    /// Recording a move is linear in the rows moved: the probes it makes are within the
    /// bound at sizes eightfold apart, and the same recording with each lookup a scan is
    /// refused.
    #[test]
    fn recording_a_multi_row_move_is_linear_in_the_rows_moved() {
        for n in [8, 64, 512] {
            let probes = probes_recording(n, false);
            assert!(within_linear_bound(probes, n as usize), "{n}: {probes}");
            if n >= 64 {
                let scanned = probes_recording(n, true);
                assert!(
                    !within_linear_bound(scanned, n as usize),
                    "{n}: the scanning seed made {scanned} probes and escaped the bound"
                );
            }
        }
    }

    /// The publisher's ask makes the ring; a kernel nothing asked holds none, and a list
    /// producer that pairs makes one unasked.
    #[test]
    fn the_publishers_ask_makes_the_ring() {
        let kernel = Kernel::with_monospace();
        assert!(!kernel.holds_pairs() && !kernel.pairs_asked());
        assert!(kernel.ask_pairs().pairs_asked() && kernel.holds_pairs());
        assert!(
            kernel.ask_pairs().pairs_asked(),
            "a second ask keeps the ring"
        );
        let (mut kernel, pairs) = moved(2);
        assert!(!kernel.holds_pairs());
        assert_eq!(kernel.replace(&pairs), pairs);
        assert!(kernel.holds_pairs() && !kernel.pairs_asked());
    }
}
