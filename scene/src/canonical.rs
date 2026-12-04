//! Bit-exact canonical projection of [`Producer`] and [`crate::receipts::Receipts`] (LLP 1196 D1a).
//!
//! Linked only when called by the verifier; unused apps link none of it (LLP 1172 P9).
use crate::producer::Producer;
use crate::receipts::Receipts;

/// Bit-exact projection of the scene producer's protocol state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalProducer {
    pub bytes: Vec<u8>,
    pub opaque: Vec<&'static str>,
    pub boundary_violations: Vec<&'static str>,
    pub work_items: usize,
}

impl Producer {
    /// Destructure every field of [`Producer`] and [`Receipts`] without `..`.
    ///
    /// Monotonic counters (`revision`, `Receipts::sequence`, `acknowledged`) are projected as
    /// validity relations against `kernel_stamp` rather than raw sequence numbers.
    #[doc(hidden)]
    pub fn canonical(
        &self,
        kernel_stamp: (u64, u64, u64),
        omit_stamp_relation: bool,
    ) -> CanonicalProducer {
        let Producer {
            session,
            receipts,
            walked,
            generation,
            revision,
            acknowledged,
            out,
            pending,
        } = self;

        let mut bytes = Vec::new();
        let opaque = Vec::new();
        let mut boundary_violations = Vec::new();
        let mut work_items = 1usize;

        bytes.extend_from_slice(&session.to_le_bytes());
        bytes.extend_from_slice(&generation.to_le_bytes());

        // `WALK` publisher fields: idle at quiescent walk boundaries.
        let ack_matches_rev = acknowledged.as_ref().is_some_and(|(r, _)| *r == *revision);
        bytes.push(u8::from(*revision > 0));
        bytes.push(u8::from(ack_matches_rev));
        if out.is_some() {
            boundary_violations.push("Producer.out");
        }
        if pending.is_some() {
            boundary_violations.push("Producer.pending");
        }
        bytes.push(u8::from(out.is_some()));
        bytes.push(u8::from(pending.is_some()));
        bytes.push(u8::from(walked.header.revision > 0));

        // `RECEIPTS` publisher state (`Interim::compiled` selects `RECEIPTS`).
        match receipts {
            None => bytes.push(0),
            Some(r) => {
                bytes.push(1);
                project_receipts(
                    r,
                    kernel_stamp,
                    omit_stamp_relation,
                    &mut bytes,
                    &mut boundary_violations,
                    &mut work_items,
                );
            }
        }

        CanonicalProducer { bytes, opaque, boundary_violations, work_items }
    }
}

fn project_receipts(
    r: &Receipts,
    kernel_stamp: (u64, u64, u64),
    omit_stamp_relation: bool,
    bytes: &mut Vec<u8>,
    boundary_violations: &mut Vec<&'static str>,
    work_items: &mut usize,
) {
    let Receipts {
        snapshot,
        stamp,
        session,
        generation,
        sequence,
        acknowledged,
        flight,
        whole,
        slots,
        #[cfg(test)]
            probe: _,
        navigation,
        composing,
        sites,
        #[cfg(exact_native)]
        chrome_pushed,
        #[cfg(exact_native)]
        snap_aligned,
        #[cfg(exact_native)]
        dialog_popovers,
        #[cfg(exact_typography)]
        decorations,
        #[cfg(debug_assertions)]
            pair_probes: _,
    } = r;

    *work_items += 1 + slots.len() + composing.len() + navigation.len();

    if *flight {
        boundary_violations.push("Receipts.flight");
    }

    bytes.extend_from_slice(&session.to_le_bytes());
    bytes.extend_from_slice(&generation.to_le_bytes());
    bytes.push(u8::from(*flight));
    bytes.push(u8::from(*whole));
    bytes.push(u8::from(*sites));
    // Project monotonic sequence/acknowledgement as validity relations.
    bytes.push(u8::from(*sequence > 0));
    bytes.push(u8::from(*acknowledged == *sequence));
    bytes.push(u8::from(snapshot.header.revision > 0));
    if !omit_stamp_relation {
        bytes.push(u8::from(stamp.is_some()));
        bytes.push(u8::from(*stamp == Some(kernel_stamp)));
    }
    // Retained rows are derived from `snapshot` + `stamp`; record cardinalities and composing.
    let _ = navigation;
    bytes.extend_from_slice(&(slots.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(composing.len() as u64).to_le_bytes());
    for (a, b, s) in composing.values() {
        bytes.extend_from_slice(&a.to_le_bytes());
        bytes.extend_from_slice(&b.to_le_bytes());
        bytes.extend_from_slice(&(s.len() as u64).to_le_bytes());
        bytes.extend_from_slice(s.as_bytes());
    }
    #[cfg(exact_native)]
    {
        bytes.extend_from_slice(&(chrome_pushed.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&(snap_aligned.len() as u64).to_le_bytes());
        bytes.push(u8::from(*dialog_popovers));
    }
    #[cfg(exact_typography)]
    {
        bytes.extend_from_slice(&(decorations.len() as u64).to_le_bytes());
    }
}
