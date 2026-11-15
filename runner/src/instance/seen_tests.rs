//! The input checkpoint's work, including work omitted by node-visit counters.
use super::*;
use crate::instance::{Ids, SiteIndex, Tree, Update};
use exact_kernel::{NodeType, PropId};
use exact_plan::{asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow, TypeKind};

#[test]
fn unchanged_tree_updates_replace_every_seen_slot() {
    for count in [10, 1_000, 10_000] {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let ty = b.primitive(TypeKind::String);
        let init = b.constant(&Value::str("unchanged"));
        for i in 0..count {
            let slot = b.slot(&format!("row{i}"), ty, init);
            let mut read = Asm::new();
            read.load_slot(slot);
            let expr = b.code(read);
            b.node(
                NodeType::Text as u8,
                None,
                None,
                i as u32,
                &[BindingsRow {
                    kind: BindingKind::Prop,
                    id: PropId::Text as u16,
                    expr,
                    written: true,
                }],
                &[],
                None,
            );
        }
        let plan = b.finish().unwrap();
        let sites = SiteIndex::new(&plan);
        let strings = vm::intern(&plan);
        let slots = vec![Value::str("unchanged"); count];
        let env = Env {
            demand: None,
            plan: &plan,
            strings: &strings,
            router: None,
            lists: None,
            format: None,
            geometry: None,
            slots: &slots,
            derives: &[],
            resources: (&[]).into(),
            params: &[],
            frames: &[],
            now_ms: 0.0,
            pending_resources: (&[]).into(),
            current_resources: (&[]).into(),
            failed_resources: (&[]).into(),
            failed_why: (&[]).into(),
            pending_mutations: &[],
            failed_mutations: &[],
            store_dependent_derives: &[],
            store_dependent_resources: (&[]).into(),
        };
        let mut ids = Ids::default();
        let mut create = Update::new(env, &sites, &mut ids);
        let mut tree = Tree::create(&mut create).unwrap();
        drop(create);
        let before = tree.seen.slots.as_ptr();
        let mut update = Update::new(env, &sites, &mut ids);
        tree.update(&mut update).unwrap();
        assert_eq!(update.work.nodes_visited, 0);
        assert_eq!(update.work.bindings_evaluated, 0);
        assert!(update.ops.is_empty());
        assert_eq!(tree.seen.slots, slots);
        // Allocation happens before the old checkpoint is dropped. A different
        // live buffer proves the slot checkpoint was replaced despite no writes.
        assert_ne!(before, tree.seen.slots.as_ptr());
        let copied = tree.seen.slots.len();
        println!("rows={count} nodes_visited=0 bindings_evaluated=0 ops=0 seen_slots_replaced={copied} seen_slot_bytes={}", copied * std::mem::size_of::<Value>());
        assert_eq!(copied, count);
    }
}
