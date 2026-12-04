//! Bit-exact structural canonical projection of [`Kernel`] (LLP 1196 D1a).
//!
//! Linked only when called by the verifier; unused apps link none of it (LLP 1172 P9).
use super::*;
use crate::wire::codec::Writer;
use std::collections::BTreeMap;

/// Options for [`Kernel::canonical`].
#[derive(Clone, Copy, Debug, Default)]
pub struct CanonicalKernelOptions<'a> {
    /// W1 seed mutation: include raw monotonic `Kernel.epoch` so unequal-length cycles fail to merge.
    pub include_raw_epoch: bool,
    /// W1 seed mutation: simulate a quadratic rescan of live nodes to verify the W10 work law.
    pub quadratic_rescan_seed: bool,
    /// Optional order-preserving visit-id renaming applied to `PropId::NavigationKey`.
    pub visit_map: Option<&'a BTreeMap<u64, u64>>,
}

/// Bit-exact structural projection of [`Kernel`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalKernel {
    /// Canonical byte payload (structural tree order, no raw ViewIds or NodeKeys).
    pub bytes: Vec<u8>,
    /// Unprojected dynamic or foreign surfaces reached by this kernel.
    pub opaque: Vec<&'static str>,
    /// Merge-boundary invariants violated by this kernel (non-quiescent state).
    pub boundary_violations: Vec<&'static str>,
    /// Counted state items visited (for W10 work laws).
    pub work_items: usize,
    /// Counted payload bytes written (for W10 work laws).
    pub work_bytes: usize,
}

impl Kernel {
    /// Exact kernel stamp tuple `(incarnation, epoch, layout_pass)` for stamp-relation checks.
    #[doc(hidden)]
    pub fn canonical_stamp(&self) -> (u64, u64, u64) {
        self.layout_stamp()
    }

    /// Structural canonical projection of the kernel, destructuring every field without `..`.
    #[doc(hidden)]
    pub fn canonical(&self, options: CanonicalKernelOptions<'_>) -> CanonicalKernel {
        let Kernel {
            arena,
            layout,
            measurer,
            selectors,
            epoch,
            incarnation,
            provisional_layouts,
            receipts,
            publication,
            document_commit,
            region,
            region_leases,
            on_demand,
            detached,
            awaiting,
            symbol_revision,
            wide,
            replaced,
        } = self;

        let mut w = Writer::new();
        let mut opaque = Vec::new();
        let mut boundary_violations = Vec::new();
        let mut work_items = 0usize;

        // Excluded / derived fields checked explicitly:
        // - `measurer`: stateless hostless measurer; recorded measurement inputs live in tree frames.
        // - `selectors`: derived index over `arena`.
        // - `provisional_layouts`: diagnostic counter.
        // - `incarnation`, `receipts`, `publication`: monotonic session counters whose stored
        //   stamp relations are projected by `Host` and `Scene`; `replaced` rides with
        //   `receipts`.
        let _ = (
            measurer,
            selectors,
            provisional_layouts,
            incarnation,
            receipts,
            publication,
            replaced,
        );

        if options.include_raw_epoch {
            w.u8(0xE0);
            w.u64(*epoch);
        }

        // Boundary invariant: no open document commit at a quiescent merge boundary.
        if document_commit.is_some() {
            boundary_violations.push("Kernel.document_commit");
        }
        w.u8(document_commit.is_some() as u8);

        // Flags and symbol revision.
        w.u8(*on_demand as u8);
        w.u8(*detached as u8);
        match symbol_revision {
            Some(rev) => {
                w.u8(1);
                w.u64(*rev);
            }
            None => w.u8(0),
        }

        // Concrete-accessor projection of `layout: Option<Box<dyn LayoutMirror>>` (zero new dyn methods).
        match layout {
            None => w.u8(0),
            Some(mirror) => match mirror.tree_ref() {
                Some(tree) => {
                    w.u8(1);
                    w.u64(tree.node_count() as u64);
                }
                None => {
                    w.u8(2);
                    opaque.push("Kernel.layout");
                }
            },
        }

        // Region state: closed when absent, opaque when active.
        if region.is_some() {
            opaque.push("Kernel.region");
        }
        w.u8(region.is_some() as u8);
        let _ = region_leases;

        // Wide-color holder + interner occupancy/refusal boundary (`kernel/src/style/wide/reclaim.rs`).
        let _ = wide;
        let wide_used = crate::style::wide::used();
        let wide_refusals = crate::style::wide::refusals();
        w.u64(wide_used as u64);
        w.u64(wide_refusals);

        // Arena environment and root font size (exact bit patterns).
        let env_text = format!("{:?}", arena.env());
        w.u32(arena.root_font_size().to_bits());
        w.string(&env_text);

        // Structural preorder walk of all live roots without raw ViewIds or NodeKeys.
        let roots = arena.roots();
        w.u32(roots.len() as u32);
        let mut live_slots = Vec::new();
        for &root in roots {
            write_subtree(
                arena,
                root,
                awaiting,
                options.visit_map,
                &mut w,
                &mut work_items,
                &mut live_slots,
            );
        }

        if options.quadratic_rescan_seed {
            for &a in &live_slots {
                for &b in &live_slots {
                    work_items += usize::from(a == b || a != b);
                }
            }
        }

        let bytes = w.as_slice().to_vec();
        let work_bytes = bytes.len();
        CanonicalKernel {
            bytes,
            opaque,
            boundary_violations,
            work_items,
            work_bytes,
        }
    }
}

fn write_subtree(
    arena: &NodeArena,
    slot: u32,
    awaiting: &crate::id::IdSet<crate::id::NodeKey>,
    visit_map: Option<&BTreeMap<u64, u64>>,
    w: &mut Writer,
    work_items: &mut usize,
    live_slots: &mut Vec<u32>,
) {
    *work_items += 1;
    live_slots.push(slot);
    w.u8(arena.node_type(slot) as u8);
    w.u32(arena.flags(slot).0);
    w.u8(awaiting.contains(&arena.key(slot)) as u8);

    // Layout geometry in exact IEEE 754 bit representation.
    let frame = arena.frame(slot);
    w.u32(frame.x.to_bits());
    w.u32(frame.y.to_bits());
    w.u32(frame.width.to_bits());
    w.u32(frame.height.to_bits());
    let content = arena.content(slot);
    w.u32(content.0.to_bits());
    w.u32(content.1.to_bits());
    w.u32(arena.fit_scale(slot).to_bits());

    // Style rows (encodes wide/platform/profiled colors by content text, never raw handle IDs).
    arena.style(slot).encode_patch(w);
    let looks = arena.looks(slot);
    w.u16(looks.len() as u16);
    for (state, patch) in looks {
        w.u8(*state);
        patch.encode_patch(w);
    }

    // Sorted props with exact binary64 bit patterns.
    let props = arena.props(slot);
    w.u16(props.len() as u16);
    for (id, value) in props.iter() {
        *work_items += 1;
        w.u16(id as u16);
        match value {
            crate::PropValue::Str(s) => {
                w.u8(0);
                if id == PropId::NavigationKey {
                    if let Some(mapped) =
                        visit_map.and_then(|m| s.parse::<u64>().ok().and_then(|v| m.get(&v)))
                    {
                        w.string(&mapped.to_string());
                    } else {
                        w.string(s);
                    }
                } else {
                    w.string(s);
                }
            }
            crate::PropValue::Bool(b) => {
                w.u8(1);
                w.u8(*b as u8);
            }
            crate::PropValue::Int(i) => {
                w.u8(2);
                w.i64(*i);
            }
            crate::PropValue::Float(f) => {
                w.u8(3);
                w.u64(f.to_bits());
            }
        }
    }

    // Children in structural order.
    let children = arena.children(slot);
    w.u32(children.len() as u32);
    for &child in children {
        write_subtree(arena, child, awaiting, visit_map, w, work_items, live_slots);
    }
}
