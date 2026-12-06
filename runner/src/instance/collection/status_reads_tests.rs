//! A refusal on the shared re-key path and on a row's rebind keeps the status reads of the
//! code that refused, as the full re-key and a fresh row's build keep them: a reply that
//! changes one of them retries the refused publication.
use super::*;
use crate::instance::collection::pair::RowPolicy;
use crate::instance::collection::rekey::FULL_REKEY;
use crate::runner::ProjectionReads;

/// The one resource each plan below declares stays pending throughout.
const PENDING: &[bool] = &[true];

/// An environment over `slots` where resource 0 holds a value and is pending.
fn pending_env<'a>(plan: &'a Plan, slots: &'a [Value], strings: &'a crate::vm::Strings) -> Env<'a> {
    let held = Some(crate::held::Held::new(Value::Number(0.0)));
    let resources: &'static [Option<crate::held::Held>] = Box::leak(Box::new([held]));
    Env {
        resources: resources.into(),
        pending_resources: PENDING.into(),
        ..env_with(plan, slots, strings)
    }
}

/// The status read each refusal below must keep.
const READ: crate::vm::Read = (Opcode::PendingResource, 0);

/// An item's `alt` while resource 0 is pending, else its `id`.
fn pick(a: &mut Asm, label: exact_plan::ResourcesId) {
    let id = a.label();
    let end = a.label();
    a.pending_resource(label)
        .jump_if_false(id)
        .load_item(0)
        .field(1)
        .jump(end)
        .place(id)
        .load_item(0)
        .field(0)
        .place(end);
}

/// A virtualized list of `{id, alt}` records over `items`. Without `owned`, a row's key is
/// [`pick`]ed; with it, the key is `id` and each row owns a number that starts [`pick`]ed.
fn status_plan(owned: bool) -> Plan {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let item = b.record("Item", &[("id", num), ("alt", num)]);
    let list = b.list(item);
    let initial = b.constant(&Value::list(Vec::new()));
    let data = b.slot("items", list, initial);
    let label = b.resource("label", "label", &[], num, None);
    let enabled = b.constant(&Value::Bool(true));
    let height = b.constant(&Value::Number(320.0));
    let bindings = [
        binding(BindingKind::Prop, PropId::Virtualized as u16, enabled),
        binding(
            BindingKind::Style,
            exact_kernel::StyleId::Height as u16,
            height,
        ),
    ];
    let root = b.node(NodeType::List as u8, None, None, 0, &bindings, &[], None);
    let subject = code(&mut b, |a| {
        a.load_slot(data);
    });
    let key = code(&mut b, |a| {
        if owned {
            a.load_item(0).field(0);
        } else {
            pick(a, label);
        }
    });
    let (_, arms) = b.region(RegionKind::Each, Some(root), None, 0, subject, key, 1);
    let text = if owned {
        let init = code(&mut b, |a| pick(a, label));
        let started = b.slot("started", num, init);
        b.set_slot_owner(started, arms[0]);
        code(&mut b, |a| {
            a.load_slot(started).call(exact_plan::Stdlib::ToString);
        })
    } else {
        code(&mut b, |a| {
            a.load_item(0).field(0).call(exact_plan::Stdlib::ToString);
        })
    };
    let text = binding(BindingKind::Prop, PropId::Text as u16, text);
    b.node(
        NodeType::Text as u8,
        None,
        Some(arms[0]),
        0,
        &[text],
        &[],
        None,
    );
    b.finish().unwrap()
}

fn item(id: f64, alt: f64) -> Value {
    Value::record(vec![Value::Number(id), Value::Number(alt)])
}

/// A list built from `items` (each `alt` its `id`) with resource 0 pending.
struct Pending {
    plan: Plan,
    slots: Vec<Value>,
    strings: &'static crate::vm::Strings,
    sites: crate::instance::SiteIndex,
    ids: Ids,
    tree: Tree,
}

impl Pending {
    fn new(owned: bool, count: usize) -> Self {
        let plan = status_plan(owned);
        let items = (0..count).map(|i| item(i as f64, i as f64)).collect();
        let slots = vec![Value::list(items), Value::Unit];
        let strings: &'static crate::vm::Strings = Box::leak(Box::new(crate::vm::intern(&plan)));
        let sites = crate::instance::SiteIndex::new(&plan);
        let mut ids = Ids::default();
        let env = pending_env(&plan, &slots, strings);
        let tree = Tree::create(&mut Update::new(env, &sites, &mut ids)).unwrap();
        Self {
            plan,
            slots,
            strings,
            sites,
            ids,
            tree,
        }
    }

    /// The items, the same objects.
    fn items(&self) -> Vec<Value> {
        let Value::List(items) = &self.slots[0] else {
            unreachable!()
        };
        items.to_vec()
    }

    /// Update to `items`, rebinding retiring rows when `rebind`, with `reads` recording: the
    /// update's result and how many rows it rebound.
    fn update(
        &mut self,
        items: Vec<Value>,
        rebind: bool,
        reads: &ProjectionReads,
    ) -> (Result<(), InstanceError>, usize) {
        self.slots[0] = Value::list(items);
        let env = pending_env(&self.plan, &self.slots, self.strings);
        let mut u = Update::new(env, &self.sites, &mut self.ids);
        u.projection_reads = Some(reads);
        u.reuse = RowPolicy::NONE.rebinding(rebind);
        let result = self.tree.update(&mut u);
        (result, u.work.rows_rebound)
    }
}

/// Items that are the same objects with one new item after them take the shared re-key; the
/// new item's key is no key, and the refusal keeps the key's status read. The full path
/// keeps it too.
#[test]
fn a_new_items_refused_key_on_the_shared_path_keeps_its_status_reads() {
    for full in [false, true] {
        let mut list = Pending::new(false, 4);
        let mut items = list.items();
        items.push(item(4.0, f64::NAN));
        let reads = ProjectionReads::traced();
        FULL_REKEY.with(|f| f.set(full));
        let (refused, _) = list.update(items, false, &reads);
        FULL_REKEY.with(|f| f.set(false));
        assert!(
            matches!(refused, Err(InstanceError::KeyKind { .. })),
            "full {full}: {refused:?}"
        );
        assert!(reads.holds(READ), "full {full}");
    }
}

/// A new item inserted inside the window pushes the window's last row out of it: with
/// rebinding on, that row is rebound to the new item, as the control with a finite `alt`
/// shows. When the new item's owned number starts non-finite, the refusal keeps the
/// initializer's status read, as a fresh row's build does with rebinding off.
#[test]
fn a_rebound_rows_refused_state_keeps_its_status_reads() {
    let inserted = |alt| {
        let list = Pending::new(true, 40);
        let mut items = list.items();
        items.insert(2, item(1000.0, alt));
        (list, items)
    };
    let (mut list, items) = inserted(1000.0);
    let (control, rebound) = list.update(items, true, &ProjectionReads::traced());
    assert!(control.is_ok(), "{control:?}");
    assert_eq!(rebound, 1, "the control rebinds the row the window lets go");
    for rebind in [false, true] {
        let (mut list, items) = inserted(f64::NAN);
        let reads = ProjectionReads::traced();
        let (refused, _) = list.update(items, rebind, &reads);
        assert!(
            matches!(refused, Err(InstanceError::NonFiniteValue { .. })),
            "rebind {rebind}: {refused:?}"
        );
        assert!(reads.holds(READ), "rebind {rebind}");
    }
}
