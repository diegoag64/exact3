use crate::platform::{current_cpu, thread_cpu_ns, InstrCounter};
use crate::stats::{round3, summarize_counts, summarize_ns_as_us, CountSummary, TimeSummaryUs};
use exact_kernel::{Kernel, NodeType, Offer, Op, PropId, StyleId, StyleProps, StyleValue};
use exact_scene::{each_side, Facts, Producer, Revision, Side, Sides, Snapshot, Tables, Visit};
use serde::Serialize;
use std::time::Instant;

/// Base ID for the synthetic retained sibling root; stays well clear of `Interim`'s
/// sequential node IDs even after thousands of list-scroll allocations.
const RETAINED_ID_BASE: u32 = 10_000_000;

/// One captured scroll delta revision from `apps/apple-list`, ready to replay into
/// `Snapshot::apply` at different retained-scene sizes.
pub struct CapturedDelta {
    pub revision: Revision,
    pub rows_created: usize,
    pub rows_destroyed: usize,
}

/// The initial settled `Tables` plus `warm + steps` real scroll-step delta revisions.
pub struct CapturedScroll {
    pub session: u64,
    pub generation: u32,
    pub capture_viewport: [f32; 2],
    pub initial_tables: Tables,
    pub warm_deltas: Vec<CapturedDelta>,
    pub timed_deltas: Vec<CapturedDelta>,
    pub rows_per_step: usize,
}

#[derive(Serialize)]
struct ApplyStepRow {
    kind: &'static str,
    retained_nodes: usize,
    retained_side_rows: usize,
    step: usize,
    apply_wall_ns: u64,
    apply_cpu_ns: u64,
    instructions: Option<u64>,
    captured_revision: u64,
    revision_bytes: usize,
    rows_created: usize,
    rows_destroyed: usize,
}

#[derive(Serialize)]
pub struct SideBreakdown {
    pub total: usize,
    pub texts: usize,
    pub fonts: usize,
    pub paints: usize,
    pub text_colours: usize,
}

#[derive(Serialize)]
pub struct ApplySummary {
    pub kind: &'static str,
    pub mode: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub pinned_cpu: Option<usize>,
    pub observed_cpu: Option<usize>,
    pub capture_viewport: [f32; 2],
    pub retained_target: usize,
    pub retained_nodes: usize,
    pub retained_sides: SideBreakdown,
    pub rows_per_step: usize,
    pub warm: usize,
    pub steps: usize,
    pub apply_wall_us: TimeSummaryUs,
    pub apply_cpu_us: TimeSummaryUs,
    pub instructions: Option<CountSummary>,
    pub revision_bytes_mean: f64,
}

fn count_side_rows(sides: &Sides) -> usize {
    struct Counter<'a>(&'a Sides, usize);
    impl Visit for Counter<'_> {
        fn side<R: Side>(&mut self) {
            self.1 += R::of(self.0).len();
        }
    }
    let mut c = Counter(sides, 0);
    each_side(&mut c);
    c.1
}

fn side_breakdown(sides: &Sides) -> SideBreakdown {
    SideBreakdown {
        total: count_side_rows(sides),
        texts: exact_scene::Text::of(sides).len(),
        fonts: exact_scene::Font::of(sides).len(),
        paints: exact_scene::Paint::of(sides).len(),
        text_colours: exact_scene::TextColour::of(sides).len(),
    }
}

fn merge_sides(dst: &mut Sides, src: &Sides) {
    struct Merge<'a>(&'a mut Sides, &'a Sides);
    impl Visit for Merge<'_> {
        fn side<R: Side>(&mut self) {
            for (k, v) in R::of(self.1) {
                R::of_mut(self.0).insert(*k, v.clone());
            }
        }
    }
    let mut m = Merge(dst, src);
    each_side(&mut m);
}

/// Build `extra` realistic retained nodes through `exact_kernel::Kernel` and
/// `exact_scene::walk`: one sibling root container holding alternating styled
/// card containers (`Paint`) and text labels (`Text`, `Font`, `TextColour`).
fn build_retained_subtree(extra: usize) -> Result<Tables, String> {
    if extra == 0 {
        return Ok(Tables::default());
    }
    let mut kernel = Kernel::with_monospace();
    let root = RETAINED_ID_BASE;
    let mut ops = Vec::with_capacity(extra * 3 + 2);
    ops.push(Op::CreateView {
        id: root,
        node_type: NodeType::View,
    });

    let mut card_style = StyleProps::default();
    card_style
        .set_dynamic(
            StyleId::BackgroundColor,
            &StyleValue::Text("#f8f8f8".into()),
        )
        .map_err(|e| e.to_string())?;
    card_style.written.set(StyleId::BackgroundColor);

    let mut text_style = StyleProps::default();
    text_style
        .set_dynamic(StyleId::TextColor, &StyleValue::Text("#111111".into()))
        .map_err(|e| e.to_string())?;
    text_style.written.set(StyleId::TextColor);
    text_style
        .set_dynamic(StyleId::FontSize, &StyleValue::Text("15px".into()))
        .map_err(|e| e.to_string())?;
    text_style.written.set(StyleId::FontSize);

    let mut root_children = Vec::new();
    let mut next_id = RETAINED_ID_BASE + 1;
    let mut remaining = extra - 1;
    let mut idx = 0usize;
    while remaining >= 2 {
        let card = next_id;
        let label = next_id + 1;
        next_id += 2;
        remaining -= 2;
        ops.push(Op::CreateView {
            id: card,
            node_type: NodeType::View,
        });
        ops.push(Op::SetStyle {
            id: card,
            patch: Box::new(card_style.clone()),
        });
        ops.push(Op::CreateView {
            id: label,
            node_type: NodeType::Text,
        });
        ops.push(Op::SetStyle {
            id: label,
            patch: Box::new(text_style.clone()),
        });
        ops.push(Op::SetProp {
            id: label,
            prop: PropId::Text,
            value: format!("Retained item {idx}").into(),
        });
        ops.push(Op::SetChildren {
            id: card,
            children: vec![label],
        });
        root_children.push(card);
        idx += 1;
    }
    if remaining == 1 {
        let label = next_id;
        ops.push(Op::CreateView {
            id: label,
            node_type: NodeType::Text,
        });
        ops.push(Op::SetStyle {
            id: label,
            patch: Box::new(text_style),
        });
        ops.push(Op::SetProp {
            id: label,
            prop: PropId::Text,
            value: format!("Retained item {idx}").into(),
        });
        root_children.push(label);
    }
    ops.push(Op::SetChildren {
        id: root,
        children: root_children,
    });
    ops.push(Op::AttachRoot { id: root });
    kernel.apply(0, 0, &ops).map_err(|e| e.to_string())?;
    kernel
        .compute_layout(root, Offer::definite(390.0, 844.0))
        .map_err(|e| e.to_string())?;
    exact_scene::walk(&kernel, &Facts::default())
}

/// Adjust a captured delta revision so its sequence matches `base -> revision` and
/// its root list keeps the untouched sibling retained root alongside the app root.
fn adapt_delta(delta: &Revision, base: u64, revision: u64, extra_root: Option<u32>) -> Revision {
    let mut out = delta.clone();
    out.header.base = base;
    out.header.revision = revision;
    if let Some(root_id) = extra_root {
        let roots = out.header.roots as usize;
        out.children.insert(roots, root_id);
        out.header.roots += 1;
        for node in &mut out.nodes {
            node.children_offset += 1;
        }
    }
    out
}

pub fn run_apply_reading(
    captured: &CapturedScroll,
    retained_target: usize,
    pinned_cpu: Option<usize>,
    instr: &InstrCounter,
    emit_stdout: bool,
) -> Result<ApplySummary, String> {
    let base_nodes = captured.initial_tables.items.len();
    let extra = retained_target.saturating_sub(base_nodes);
    let mut tables = captured.initial_tables.clone();
    let extra_root = if extra > 0 {
        let subtree = build_retained_subtree(extra)?;
        if subtree.items.len() != extra {
            return Err(format!(
                "retained subtree built {} nodes, expected {extra}",
                subtree.items.len()
            ));
        }
        let root_id = subtree.roots[0];
        tables.roots.push(root_id);
        tables.items.extend(subtree.items);
        merge_sides(&mut tables.sides, &subtree.sides);
        Some(root_id)
    } else {
        None
    };

    let mut producer = Producer::new(captured.session, captured.generation)?;
    let whole = producer
        .walked(tables)?
        .ok_or("initial whole snapshot was not produced")?;
    let mut snap = Snapshot::default();
    snap.apply(&whole)?;
    let mut seq = whole.header.revision;

    // Warm-up applies (also advances the snapshot into steady state).
    for d in &captured.warm_deltas {
        let next = seq + 1;
        let rev = adapt_delta(&d.revision, seq, next, extra_root);
        snap.apply(&rev)?;
        seq = next;
    }

    // Prepare and verify the whole workload before any apply timing or output.
    let mut prepared = Vec::with_capacity(captured.timed_deltas.len());
    for d in &captured.timed_deltas {
        prepared.push(adapt_delta(&d.revision, seq, seq + 1, extra_root));
        seq += 1;
    }
    let (retained_sides, side_rows) = verify_retained_workload(&snap, &prepared, retained_target)?;

    let mut wall_ns_all = Vec::with_capacity(prepared.len());
    let mut cpu_ns_all = Vec::with_capacity(prepared.len());
    let mut instr_all = Vec::with_capacity(prepared.len());
    let mut rev_bytes_sum = 0usize;

    for (step, (rev, captured_delta)) in prepared.iter().zip(&captured.timed_deltas).enumerate() {
        let rev_bytes = rev.size();
        let i0 = instr.read();
        let c0 = thread_cpu_ns();
        let t0 = Instant::now();
        snap.apply(rev)?;
        let wall_ns = t0.elapsed().as_nanos() as u64;
        let cpu_ns = thread_cpu_ns().saturating_sub(c0);
        let instructions = instr.instructions_since(i0);

        wall_ns_all.push(wall_ns);
        cpu_ns_all.push(cpu_ns);
        if let Some(i) = instructions {
            instr_all.push(i);
        }
        rev_bytes_sum += rev_bytes;

        if emit_stdout {
            let row = ApplyStepRow {
                kind: "apply_step",
                retained_nodes: retained_target,
                retained_side_rows: side_rows[step],
                step,
                apply_wall_ns: wall_ns,
                apply_cpu_ns: cpu_ns,
                instructions,
                captured_revision: captured_delta.revision.header.revision,
                revision_bytes: rev_bytes,
                rows_created: captured_delta.rows_created,
                rows_destroyed: captured_delta.rows_destroyed,
            };
            println!("{}", serde_json::to_string(&row).unwrap());
        }
    }

    let summary = ApplySummary {
        kind: "apply_summary",
        mode: "apply",
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        pinned_cpu,
        observed_cpu: current_cpu(),
        capture_viewport: captured.capture_viewport,
        retained_target,
        retained_nodes: retained_target,
        retained_sides,
        rows_per_step: captured.rows_per_step,
        warm: captured.warm_deltas.len(),
        steps: captured.timed_deltas.len(),
        apply_wall_us: summarize_ns_as_us(&wall_ns_all),
        apply_cpu_us: summarize_ns_as_us(&cpu_ns_all),
        instructions: summarize_counts(&instr_all),
        revision_bytes_mean: round3(rev_bytes_sum as f64 / prepared.len() as f64),
    };
    if emit_stdout {
        println!("{}", serde_json::to_string(&summary).unwrap());
    }
    Ok(summary)
}

fn verify_retained_workload(
    initial: &Snapshot,
    prepared: &[Revision],
    target: usize,
) -> Result<(SideBreakdown, Vec<usize>), String> {
    let mut replay = initial.clone();
    let mut first_sides = None;
    let mut side_rows = Vec::with_capacity(prepared.len());
    for (step, rev) in prepared.iter().enumerate() {
        let tables = replay.tables();
        let nodes = tables.items.len();
        if nodes != target {
            return Err(format!(
                "apply step {step} holds {nodes} nodes, expected --retained {target}"
            ));
        }
        let sides = side_breakdown(&tables.sides);
        side_rows.push(sides.total);
        if step == 0 {
            first_sides = Some(sides);
        }
        replay.apply(rev)?;
    }
    Ok((
        first_sides.ok_or("apply workload has no timed steps")?,
        side_rows,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_fill, Args, Mode};

    #[test]
    fn seeded_stale_revision_is_refused_by_snapshot_apply() {
        let args = Args {
            steps: 2,
            warm: 0,
            mode: Mode::Apply,
            ..Args::default()
        };
        let instr = InstrCounter::new();
        let (_, captured) = run_fill(&args, &instr, false).unwrap();
        let captured = captured.unwrap();
        let mut producer = Producer::new(captured.session, captured.generation).unwrap();
        let whole = producer
            .walked(captured.initial_tables.clone())
            .unwrap()
            .unwrap();
        let mut snap = Snapshot::default();
        snap.apply(&whole).unwrap();
        let held = snap.header;
        let delta = &captured.timed_deltas[0].revision;
        let mut prepared = adapt_delta(delta, held.revision, held.revision + 1, None);
        snap.clone().apply(&prepared).unwrap();
        prepared.header.base = held.revision - 1;
        let err = snap
            .apply(&prepared)
            .expect_err("stale base must be refused");
        assert!(err.contains("does not follow the held"), "{err}");
        assert_eq!(snap.header, held);
        assert_eq!(snap.tables(), captured.initial_tables);
    }

    #[test]
    fn seeded_retained_count_drift_is_refused_before_measurement() {
        let args = Args {
            steps: 2,
            warm: 0,
            mode: Mode::Apply,
            ..Args::default()
        };
        let instr = InstrCounter::new();
        let (_, captured) = run_fill(&args, &instr, false).unwrap();
        let mut captured = captured.unwrap();
        let leaf_id = RETAINED_ID_BASE + 10_000;
        let mut leaf = build_retained_subtree(1).unwrap().items[0].node;
        leaf.node = leaf_id;
        for delta in &mut captured.timed_deltas {
            let h = delta.revision.header;
            delta.revision = adapt_delta(&delta.revision, h.base, h.revision, Some(leaf_id));
        }
        let first = &mut captured.timed_deltas[0].revision;
        leaf.children_offset = first.children.len() as u32;
        first.nodes.push(leaf);
        let err = run_apply_reading(&captured, 100, None, &instr, false)
            .err()
            .expect("surviving extra leaf must change the next pre-apply count");
        assert_eq!(err, "apply step 1 holds 101 nodes, expected --retained 100");
    }
}
