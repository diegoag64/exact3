//! The retained producer is judged by the whole-walk definition after every kernel turn.
#[path = "../../engine/host/tests/support/receipt_reference.rs"]
mod reference;
#[path = "receipts/product.rs"]
mod product;
use exact_kernel::{Kernel, NodeType, Offer, Op, PropId, StyleId, StyleProps, StyleValue};
use exact_scene::*;

// Exhaustive fields make a changed kernel operation vocabulary reopen the product.
fn operation(op: &Op) -> usize {
    match op {
        Op::CreateView { id: _, node_type: _ } => 0,
        Op::DestroyView { id: _ } => 1,
        Op::SetProp { id: _, prop: _, value: _ } => 2,
        Op::ClearProp { id: _, prop: _ } => 3,
        Op::SetStyle { id: _, patch: _ } => 4,
        Op::ClearStyle { id: _, mask: _, written: _ } => 5,
        Op::SetChildren { id: _, children: _ } => 6,
        Op::AttachRoot { id: _ } => 7,
        Op::SetLooks { id: _, looks: _ } => 8,
    }
}
fn text(id: u32, value: &str) -> Op {
    Op::SetProp { id, prop: PropId::Text, value: value.into() }
}
fn style(id: u32, field: StyleId, value: StyleValue) -> Op {
    let mut patch = StyleProps::default();
    patch.set_dynamic(field, &value).unwrap();
    Op::SetStyle { id, patch: Box::new(patch) }
}
fn fixture() -> Kernel {
    let mut k = Kernel::with_monospace();
    let mut ops: Vec<_> = (1..=7)
        .map(|id| Op::CreateView {
            id,
            node_type: if id >= 4 { NodeType::Text } else { NodeType::View },
        })
        .collect();
    ops.extend([
        Op::SetChildren { id: 1, children: vec![2, 3] },
        Op::SetChildren { id: 2, children: vec![4, 5] },
        Op::SetChildren { id: 3, children: vec![6, 7] },
        text(4, "four"),
        text(5, "five"),
        text(6, "six"),
        text(7, "seven"),
        Op::AttachRoot { id: 1 },
    ]);
    for op in &ops {
        assert!(operation(op) < 9);
    }
    k.apply(0, 0, &ops).unwrap();
    k.compute_layout(1, Offer::definite(300., 500.)).unwrap();
    k
}
fn ack(r: &Revision) -> Acknowledgement {
    Acknowledgement::new(r.header.session, r.header.revision, r.header.generation)
}
fn bytes(r: &Option<Revision>) -> Vec<u8> {
    serde_json::to_vec(r).unwrap()
}
struct Differential {
    actual: Producer,
    reference: reference::Producer,
    turns: usize,
}
impl Differential {
    fn new() -> Self {
        Self {
            actual: Producer::new(1, 1).unwrap(),
            reference: reference::Producer::new(1, 1).unwrap(),
            turns: 0,
        }
    }
    fn turn(&mut self, k: &Kernel, take: bool) -> Option<Revision> {
        self.turn_against(k, k, take)
    }
    fn turn_against(&mut self, k: &Kernel, oracle: &Kernel, take: bool) -> Option<Revision> {
        let facts = Facts::default();
        let mut a = self.actual.publish(k, &facts).unwrap();
        let b = self.reference.publish(oracle, &facts).unwrap();
        if std::env::var_os("EXACT_SCENE_STUB_OMITS_MOVED").is_some() && self.turns > 0 {
            if let Some(r) = &mut a {
                r.nodes.pop();
            }
        }
        assert!(
            bytes(&a) == bytes(&b),
            "turn {}\nactual: {}\nreference: {}",
            self.turns,
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        self.turns += 1;
        if take {
            if let Some(r) = &a {
                self.actual.acknowledge(&ack(r)).unwrap();
                self.reference.acknowledge(&ack(r)).unwrap();
            }
        }
        a
    }
}
fn mutation(op: usize) -> Vec<Op> {
    match op {
                    0 => vec![text(4, "changed")],
                    1 => vec![Op::SetChildren { id: 2, children: vec![5, 4] }],
                    2 => vec![
                        Op::SetChildren { id: 2, children: vec![5] },
                        Op::SetChildren { id: 3, children: vec![6, 4, 7] },
                    ],
                    3 => vec![style(2, StyleId::Height, StyleValue::Number(95.))],
                    4 => vec![style(4, StyleId::BackgroundColor, StyleValue::Text("red".into()))],
                    5 => vec![Op::SetProp {
                        id: 4,
                        prop: PropId::AccessibilityLabel,
                        value: "named".into(),
                    }],
                    6 => vec![Op::ClearProp { id: 4, prop: PropId::AccessibilityLabel }],
                    7 => vec![Op::SetProp {
                        id: 4,
                        prop: PropId::TestId,
                        value: "unpublished".into(),
                    }],
                    8 => vec![
                        Op::CreateView { id: 8, node_type: NodeType::Text },
                        text(8, "new"),
                        Op::SetChildren { id: 3, children: vec![6, 7, 8] },
                    ],
                    9 => vec![Op::DestroyView { id: 3 }],
                    10 => vec![Op::SetChildren { id: 1, children: vec![3, 2] }],
                    12 => vec![Op::SetLooks { id: 4, looks: vec![] }],
                    13 => vec![Op::ClearStyle {
                        id: 2,
                        mask: exact_kernel::StyleMask::of(StyleId::Height),
                        written: false,
                    }],
                    14 => vec![style(4, StyleId::Opacity, StyleValue::Number(0.5))],
                    _ => vec![Op::SetChildren { id: 1, children: vec![1] }],
                }
}
#[test]
fn generated_kernel_product_equals_the_whole_walk() {
    let started = std::time::Instant::now();
    let mut turns = 0;
    for first in 0..15 {
        for second in 0..15 {
            let mut k = fixture();
            let mut oracle = fixture();
            let mut d = Differential::new();
            d.turn(&k, true);
            for op in [first, second] {
                let ops = mutation(op);
                for op in &ops {
                    assert!(operation(op) < 9);
                }
                let _ = k.apply(0, d.turns as u64, &ops);
                let _ = oracle.apply(0, d.turns as u64, &ops);
                let offer = Offer::definite(300., 500.);
                if k.needs_layout(1, offer).unwrap() { k.compute_layout(1, offer).unwrap(); }
                oracle.compute_layout(1, offer).unwrap();
                d.turn_against(&k, &oracle, true);
                d.turn_against(&k, &oracle, true);
            }
            turns += d.turns;
        }
    }
    println!("225 words, {turns} turns, {:.3} seconds", started.elapsed().as_secs_f64());
}
#[test]
fn late_acknowledgement_and_refusal_keep_receipts() {
    let mut k = fixture();
    let mut d = Differential::new();
    let first = d.turn(&k, false).unwrap();
    k.apply(0, 2, &[text(4, "late")]).unwrap();
    d.turn(&k, false);
    d.actual.acknowledge(&ack(&first)).unwrap();
    d.reference.acknowledge(&ack(&first)).unwrap();
    let second = d.turn(&k, false).unwrap();
    k.apply(0, 3, &[text(5, "refused")]).unwrap();
    d.actual.refused();
    d.reference.refused();
    let whole = d.turn(&k, true).unwrap();
    assert_eq!(whole.header.whole, 1);
    assert!(whole.header.revision > second.header.revision);
}

#[derive(Clone, Copy, Debug)]
enum Seed {
    Moved,
    FrameParent,
    Descendant,
    Unchanged,
    RefusedCoverage,
}
fn seeded(seed: Seed) -> Result<(), String> {
    let mut k = fixture();
    let mut actual = Producer::new(1, 1)?;
    let mut reference = reference::Producer::new(1, 1)?;
    let first = actual.publish(&k, &Facts::default()).expect("unmodified producer publishes").unwrap();
    reference.publish(&k, &Facts::default()).expect("unmodified reference publishes");
    actual.acknowledge(&ack(&first))?;
    reference.acknowledge(&ack(&first))?;
    let ops = match seed {
        Seed::Moved => vec![
            Op::SetChildren { id: 2, children: vec![5] },
            Op::SetChildren { id: 3, children: vec![6, 7, 4] },
        ],
        Seed::FrameParent => vec![style(2, StyleId::Height, StyleValue::Number(95.))],
        Seed::Descendant => vec![Op::DestroyView { id: 3 }],
        Seed::Unchanged => {
            vec![Op::SetProp { id: 4, prop: PropId::TestId, value: "not a row".into() }]
        }
        Seed::RefusedCoverage => vec![text(4, "refused revision")],
    };
    k.apply(0, 2, &ops).unwrap();
    k.compute_layout(1, Offer::definite(300., 500.)).unwrap();
    let a = actual.publish(&k, &Facts::default()).expect("unmodified producer publishes");
    let mut b = reference.publish(&k, &Facts::default()).expect("unmodified reference publishes");
    assert_eq!(bytes(&a), bytes(&b), "unmodified {seed:?}");
    let mut a = a.clone();
    match seed {
        Seed::Moved => a.as_mut().unwrap().nodes.retain(|n| n.node != 4),
        Seed::FrameParent => a.as_mut().unwrap().nodes.retain(|n| n.node != 2),
        Seed::Descendant => a
            .as_mut()
            .unwrap()
            .removals
            .retain(|r| r.table != Table::Node as u32 || r.key as u32 != 7),
        Seed::Unchanged => {
            let mut wrong = first.clone();
            wrong.header.revision += 1;
            wrong.header.base = first.header.revision;
            wrong.header.whole = 0;
            a = Some(wrong);
        }
        Seed::RefusedCoverage => {
            // Advancing acknowledged coverage on a refusal loses the whole resend.
            actual.acknowledge(&ack(a.as_ref().unwrap()))?;
            reference.refused();
            a = actual.publish(&k, &Facts::default())?;
            b = reference.publish(&k, &Facts::default())?;
        }
    }
    if bytes(&a) == bytes(&b) {
        Ok(())
    } else {
        Err(format!("{seed:?}: revision differs from the fresh walk"))
    }
}
#[test]
fn seeded_receipt_violations_are_refused_by_the_same_differential() {
    for seed in
        [Seed::Moved, Seed::FrameParent, Seed::Descendant, Seed::Unchanged, Seed::RefusedCoverage]
    {
        assert!(seeded(seed).is_err(), "{seed:?} escaped");
    }
}
#[test]
fn layout_only_multiple_roots_navigation_and_history_expiry_equal_the_walk() {
    let mut k = fixture();
    let mut d = Differential::new();
    d.turn(&k, true);
    for width in [200., 100., 400.] {
        k.compute_layout(1, Offer::definite(width, 500.)).unwrap();
        d.turn(&k, true);
    }
    k.apply(
        0,
        3,
        &[
            Op::CreateView { id: 9, node_type: NodeType::Text },
            text(9, "another root"),
            Op::AttachRoot { id: 9 },
            Op::SetProp { id: 2, prop: PropId::NavigationBack, value: "back".into() },
            Op::SetProp { id: 4, prop: PropId::NavigationKey, value: "7".into() },
        ],
    )
    .unwrap();
    let visits = [(7, "/detail".into()), (8, "/pending".into())];
    for v in [&visits[..], &visits[..1], &visits[..0]] {
        let facts = Facts { visits: v, ..Facts::default() };
        let a = d.actual.publish(&k, &facts).unwrap();
        let b = d.reference.publish(&k, &facts).unwrap();
        assert!(bytes(&a) == bytes(&b));
        if let Some(r) = a {
            d.actual.acknowledge(&ack(&r)).unwrap();
            d.reference.acknowledge(&ack(&r)).unwrap();
        }
    }
    for n in 0..70 {
        k.apply(0, n, &[text(4, &format!("expired {n}"))]).unwrap();
    }
    d.turn(&k, true);
    k.apply(0, 80, &[text(5, "evicted by empty commits")]).unwrap();
    for n in 0..70 {
        k.apply(0, n, &[]).unwrap();
    }
    d.turn(&k, true);
    for n in 0..70 {
        k.compute_layout(1, Offer::definite(100. + n as f32, 500.)).unwrap();
    }
    d.turn(&k, true);
}

#[test]
fn the_receipt_and_walk_publish_the_same_back_guard_bits() {
    let mut k = fixture();
    k.apply(
        0,
        2,
        &[
            Op::SetProp { id: 2, prop: PropId::NavigationBack, value: "back".into() },
            Op::SetProp { id: 4, prop: PropId::NavigationKey, value: "8".into() },
            Op::SetProp { id: 5, prop: PropId::NavigationKey, value: "7".into() },
        ],
    )
    .unwrap();
    let visits = [(8, "/guarded".into()), (7, "/other".into())];
    let guard = |node, outlet| node == 4 && outlet == 2;
    let unselected = Facts { visits: &visits, ..Facts::default() };
    let selected = Facts { back_guard: Some(&guard), ..unselected };
    let mut d = Differential::new();
    let a = d.actual.publish(&k, &selected).unwrap();
    let b = d.reference.publish(&k, &selected).unwrap();
    assert_eq!(bytes(&a), bytes(&b));
    let revision = a.unwrap();
    let guarded = revision.entries.iter().find(|e| e.visit == 8).unwrap();
    let other = revision.entries.iter().find(|e| e.visit == 7).unwrap();
    assert!(guarded.back_guarded(), "both writers omitted bit 31");
    assert_eq!((guarded.stack_order(), other.order), (0, 1));
    let mut snapshot = Snapshot::default();
    snapshot.apply(&revision).unwrap();
    assert_eq!(snapshot.entries()[0].0.visit, 8);
    assert!(snapshot.inert(guarded.node));
    assert!(!snapshot.inert(other.node));
    let seeded = Producer::new(1, 1).unwrap().publish(&k, &unselected).unwrap();
    assert_ne!(bytes(&seeded), bytes(&b), "comparison accepted discarded guard bits");
}

#[test]
fn a_refused_record_keeps_coverage_and_an_outlet_can_gain_existing_keys() {
    let mut k = fixture();
    let mut d = Differential::new();
    d.turn(&k, true);
    k.apply(
        0,
        2,
        &[Op::SetProp { id: 4, prop: PropId::AccessibilityRole, value: "unsupported-role".into() }],
    )
    .unwrap();
    assert!(d.actual.publish(&k, &Facts::default()).is_err());
    assert!(d.reference.publish(&k, &Facts::default()).is_err());
    k.apply(
        0,
        3,
        &[Op::ClearProp { id: 4, prop: PropId::AccessibilityRole }, text(5, "still covered")],
    )
    .unwrap();
    d.turn(&k, true);
    for (batch, op) in [
        Op::SetProp { id: 4, prop: PropId::NavigationKey, value: "7".into() },
        Op::SetProp { id: 2, prop: PropId::NavigationBack, value: "back".into() },
        Op::ClearProp { id: 2, prop: PropId::NavigationBack },
    ]
    .into_iter()
    .enumerate()
    {
        k.apply(0, batch as u64 + 4, &[op]).unwrap();
        let visits = [(7, "/detail".into())];
        let facts = Facts { visits: &visits, ..Facts::default() };
        let a = d.actual.publish(&k, &facts).unwrap();
        let b = d.reference.publish(&k, &facts).unwrap();
        assert_eq!(bytes(&a), bytes(&b));
        if let Some(r) = a {
            d.actual.acknowledge(&ack(&r)).unwrap();
            d.reference.acknowledge(&ack(&r)).unwrap();
        }
    }
}

#[test]
fn a_recreated_stacking_node_resends_its_side_rows() {
    let mut k = fixture();
    let mut d = Differential::new();
    d.turn(&k, true);
    k.apply(0, 2, &[style(4, StyleId::Opacity, StyleValue::Number(0.5))]).unwrap();
    d.turn(&k, true);
    k.apply(
        0,
        3,
        &[
            Op::DestroyView { id: 4 },
            Op::CreateView { id: 4, node_type: NodeType::Text },
            text(4, "four"),
            style(4, StyleId::Opacity, StyleValue::Number(0.5)),
            Op::SetChildren { id: 2, children: vec![4, 5] },
        ],
    )
    .unwrap();
    k.compute_layout(1, Offer::definite(300., 500.)).unwrap();
    d.turn(&k, true);
}
