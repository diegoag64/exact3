//! Bit-exact canonical projection of [`Host`] and [`Admission`] (LLP 1196 D1a).
//!
//! Linked only when called by the verifier; unused apps link none of it (LLP 1172 P9).
use super::*;

/// Bit-exact projection of the host presentation and admission seam.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalHost {
    pub bytes: Vec<u8>,
    pub opaque: Vec<&'static str>,
    pub boundary_violations: Vec<&'static str>,
    pub work_items: usize,
}

impl Host {
    /// Exhaustively destructure [`Host`] and [`Admission`] without `..`.
    ///
    /// Stored stamps (`Admission.stamp`, `published_epoch`, `Receipts.stamp`) are projected
    /// as their validity relation to `kernel`, preserving `stale` detection without leaking raw
    /// monotonic epochs.
    #[doc(hidden)]
    pub fn canonical(&self, kernel: Option<&Kernel>, omit_stamp_relation: bool) -> CanonicalHost {
        let Host {
            session,
            scene,
            publish,
            flight,
            composing,
            input,
            scroll_projection,
            walk_coverage,
            #[cfg(exact_native)]
            dialog_popovers,
            #[cfg(debug_assertions)]
            stamp_checks,
            #[cfg(all(exact_native, debug_assertions))]
            input_work,
        } = self;

        #[cfg(debug_assertions)]
        let _ = stamp_checks;
        #[cfg(all(exact_native, debug_assertions))]
        let _ = input_work;

        let mut bytes = Vec::new();
        let mut opaque = Vec::new();
        let mut boundary_violations = Vec::new();
        let mut work_items = 1usize;

        bytes.extend_from_slice(&session.to_le_bytes());
        bytes.push(u8::from(std::ptr::fn_addr_eq(*publish, RECEIPTS)));
        if *flight {
            boundary_violations.push("Host.flight");
        }
        bytes.push(u8::from(*flight));
        if !composing.is_empty() {
            boundary_violations.push("Host.composing");
        }
        bytes.extend_from_slice(&(composing.len() as u64).to_le_bytes());
        for (a, b, s) in composing.values() {
            work_items += 1;
            bytes.extend_from_slice(&a.to_le_bytes());
            bytes.extend_from_slice(&b.to_le_bytes());
            bytes.extend_from_slice(&(s.len() as u64).to_le_bytes());
            bytes.extend_from_slice(s.as_bytes());
        }
        bytes.push(u8::from(scroll_projection.is_some()));
        bytes.push(u8::from(*walk_coverage));
        #[cfg(exact_native)]
        bytes.push(u8::from(dialog_popovers.is_some()));

        let kernel_stamp = kernel.map_or((0, 0, 0), Kernel::canonical_stamp);
        let producer = scene.canonical(kernel_stamp, omit_stamp_relation);
        work_items += producer.work_items;
        opaque.extend(producer.opaque);
        boundary_violations.extend(producer.boundary_violations);
        bytes.extend_from_slice(&(producer.bytes.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&producer.bytes);

        let admission = input.borrow();
        let Admission {
            stamp,
            published_epoch,
            publishable,
            authored_inert,
            mounted_only,
            native_scroll_headers,
            #[cfg(all(exact_native, debug_assertions))]
            authored_reads,
            bindings,
        } = &*admission;
        #[cfg(all(exact_native, debug_assertions))]
        let _ = authored_reads;

        if !omit_stamp_relation {
            let (stamp_present, stamp_current, published_current) = match kernel {
                Some(k) => {
                    let current_epoch = k.epoch();
                    let matched = admission.kernel_epoch(k);
                    (
                        stamp.is_some(),
                        matched == Some(current_epoch),
                        *published_epoch == Some(current_epoch) && matched.is_some(),
                    )
                }
                None => (stamp.is_some(), false, published_epoch.is_some()),
            };
            bytes.push(u8::from(stamp_present));
            bytes.push(u8::from(stamp_current));
            bytes.push(u8::from(published_current));
        }

        bytes.push(u8::from(*publishable));
        bytes.push(u8::from(*authored_inert));
        bytes.push(u8::from(*mounted_only));
        bytes.push(u8::from(*native_scroll_headers));

        // `Admission.bindings: Option<Box<dyn LiveCoverage>>` uses its existing `Debug` supertrait
        // (zero new `dyn` trait methods) to project derived coverage state.
        match bindings {
            None => bytes.push(0),
            Some(b) => {
                bytes.push(1);
                let text = format!("{b:?}");
                bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
                bytes.extend_from_slice(text.as_bytes());
            }
        }

        CanonicalHost {
            bytes,
            opaque,
            boundary_violations,
            work_items,
        }
    }
}
