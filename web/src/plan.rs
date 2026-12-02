//! A plan with the facts projection reads from all of it. Each expression
//! lowered reads them, so each is computed once per plan, not once per read.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
};

pub(crate) struct Plan<'p> {
    plan: &'p exact_plan::Plan,
    pub(crate) idref_sources: Option<&'p contract::SourceMap>,
    pub(crate) facts: Facts,
}

type Children = (Vec<usize>, Vec<usize>);
type ChildrenIndex = BTreeMap<(Option<u32>, Option<u32>), Children>;

#[derive(Default)]
pub(crate) struct Facts {
    pub(crate) early_input: OnceCell<std::rc::Rc<crate::control::admission::Admission>>,
    pub(crate) drawings: crate::drawing::Drawings,
    pub(crate) development: bool,
    pub(crate) id_declarations: OnceCell<crate::projection::props::idref::Declarations>,
    pub(crate) dialog_copies:
        OnceCell<std::rc::Rc<[crate::projection::props::idref::ComponentCopy]>>,
    pub(crate) dialog_row_ids: RefCell<BTreeMap<usize, String>>,
    pub(crate) dialog_row_handlers: RefCell<BTreeSet<u32>>,
    pub(crate) scoped_dialog: Cell<bool>,
    pub(crate) unscoped_dialog: Cell<bool>,
    pub(crate) authored_tab_keys: BTreeSet<u32>,
    pub(crate) viewport_bake: BTreeMap<u32, (exact_plan::Value, bool)>,
    pub(crate) derive_cache: Cell<bool>,
    pub(crate) shapes: OnceCell<crate::shapes::Shapes>,
    pub(crate) expr_helpers: Cell<crate::expr::Helpers>,
    pub(crate) expr_finite: Cell<bool>,
    pub(crate) list_maximum: Cell<bool>,
    pub(crate) flat_view: Cell<bool>,
    pub(crate) outer_item_reads: RefCell<BTreeSet<(exact_plan::RegionsId, exact_plan::RegionsId)>>,
    pub(crate) route_inputs: BTreeSet<usize>,
    pub(crate) visit_restored_slots: RefCell<Vec<u32>>,
    pub(crate) view_each: Cell<bool>,
    pub(crate) covered_regions: Cell<bool>,
    pub(crate) member_collection: Cell<bool>,
    pub(crate) member_version: Cell<bool>,
    pub(crate) visit_resource_inputs: Cell<bool>,
    pub(crate) leaf_slots: OnceCell<BTreeSet<u32>>,
    pub(crate) binding_graph: Cell<bool>,
    pub(crate) hatch_bindings: OnceCell<Vec<usize>>,
    pub(crate) derive_functions: RefCell<BTreeMap<u32, String>>,
    children: OnceCell<ChildrenIndex>,
    baked_arms: OnceCell<BTreeMap<exact_plan::RegionsId, usize>>,
    route_table: OnceCell<exact_route::Table>,
    /// Guard membership is invariant across route documents.
    pub(crate) name_guards: OnceCell<Vec<(usize, bool)>>,
    pub(crate) route_handlers: OnceCell<usize>,
    /// A route-name-only guard's selected arm; URL parameters stay live.
    pub(crate) route_arms: Option<std::collections::BTreeMap<u32, usize>>,
    /// A cold document needs URL reads, but has not activated the navigation session.
    pub(crate) cold_region: Option<ColdRegion>,
    pub(crate) route_href: Cell<bool>,
    pub(crate) fragment_href: Cell<bool>,
    pub(crate) route_encode: Cell<bool>,
    pub(crate) href_writes: OnceCell<BTreeMap<u32, Vec<exact_plan::Code>>>,
    /// Slots the page reads or writes, in id order (`resource::slots`).
    pub(crate) slots: OnceCell<Vec<u32>>,
    /// Slots a handler's action writes (`active::writable`).
    pub(crate) writable: OnceCell<BTreeSet<u32>>,
    pub(crate) length_writes: OnceCell<BTreeSet<u32>>,
    pub(crate) length_stops: OnceCell<crate::bindings::stops::Stops>,
    pub(crate) fixed_lengths: RefCell<BTreeMap<(u32, u32), Option<exact_plan::Value>>>,
    pub(crate) validation_writes: OnceCell<BTreeSet<u32>>,
    /// Whether any reachable code does arithmetic (`resource::guarded`).
    pub(crate) guarded: OnceCell<bool>,
    pub(crate) commands: OnceCell<crate::commands::Selection>,
    pub(crate) controlled: OnceCell<bool>,
    pub(crate) direct_form: OnceCell<bool>,
    pub(crate) derive_transaction: OnceCell<bool>,
    pub(crate) dynamic_setter: Cell<bool>,
    pub(crate) changing_mode: OnceCell<bool>,
    pub(crate) window_pins: OnceCell<bool>,
    pub(crate) list_windows: OnceCell<BTreeMap<usize, crate::list_window::Window>>,
    pub(crate) ink_boundaries: OnceCell<Result<Vec<crate::mode::Ink>, String>>,
    pub(crate) live_shadow: bool,
    pub(crate) live_length: bool,
    pub(crate) dead_length_arms: OnceCell<BTreeSet<exact_plan::ArmsId>>,
    pub(crate) height_drag: OnceCell<Option<crate::height_drag::Shape>>,
    pub(crate) transition_css: Cell<bool>,
    pub(crate) local_insets: Cell<bool>,
    pub(crate) transactional: OnceCell<bool>,
    pub(crate) joined: OnceCell<bool>,
    pub(crate) scroll_retention: OnceCell<bool>,
    pub(crate) indexed: OnceCell<bool>,
}

impl Facts {
    pub(crate) fn local_style_turn(&self) -> bool {
        self.live_shadow || self.live_length
    }
}

#[derive(Clone)]
pub(crate) struct ColdRegion {
    pub(crate) prelude: String,
    pub(crate) has_url: bool,
    pub(crate) slots: Vec<u32>,
}

impl<'p> Plan<'p> {
    pub(crate) fn new(plan: &'p exact_plan::Plan) -> Self {
        Plan {
            plan,
            idref_sources: None,
            facts: Facts::default(),
        }
    }
    pub(crate) fn route_table(&self) -> &exact_route::Table {
        self.facts.route_table.get_or_init(|| exact_route::Table {
            routes: self
                .routes
                .iter()
                .map(|r| exact_route::Route {
                    name: self.str(r.name).into(),
                    pattern: self.str(r.pattern).into(),
                    parent: r.parent.map(|p| p.0 as usize),
                    tab: r.tab,
                    notfound: r.notfound,
                })
                .collect(),
        })
    }

    pub(crate) fn baked_arms(&self) -> &BTreeMap<exact_plan::RegionsId, usize> {
        self.facts.baked_arms.get_or_init(|| {
            self.regions
                .iter()
                .enumerate()
                .filter(|(_, region)| region.kind == exact_plan::RegionKind::When)
                .filter_map(|(id, region)| {
                    crate::baked_arms::branch(self, region.subject)
                        .map(|branch| (exact_plan::RegionsId(id as u32), branch))
                })
                .collect()
        })
    }

    pub(crate) fn baked_arm(&self, arm: exact_plan::ArmsId) -> bool {
        let region = self.arm(arm).region;
        self.baked_arms()
            .get(&region)
            .is_none_or(|&index| self.region(region).arms.iter().nth(index) == Some(arm))
    }

    pub(crate) fn baked_site(&self, node: &exact_plan::NodesRow) -> bool {
        self.baked_path(node.parent, node.arm)
    }

    pub(crate) fn baked_path(
        &self,
        mut parent: Option<exact_plan::NodesId>,
        mut arm: Option<exact_plan::ArmsId>,
    ) -> bool {
        if self.baked_arms().is_empty() {
            return true;
        }
        loop {
            if let Some(id) = parent {
                let node = self.node(id);
                (parent, arm) = (node.parent, node.arm);
            } else if let Some(id) = arm {
                if !self.baked_arm(id) {
                    return false;
                }
                let region = self.region(self.arm(id).region);
                (parent, arm) = (region.parent, region.arm);
            } else {
                return true;
            }
        }
    }

    pub(crate) fn view_nodes(&self) -> impl Iterator<Item = (usize, exact_plan::NodesRow)> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter(move |(_, node)| self.baked_site(node))
    }

    pub(crate) fn view_bindings(&self) -> impl Iterator<Item = exact_plan::BindingsRow> + '_ {
        self.view_nodes()
            .flat_map(move |(_, node)| node.bindings.iter().map(move |id| self.binding(id)))
    }

    pub(crate) fn view_handlers(&self) -> impl Iterator<Item = &exact_plan::HandlersRow> + '_ {
        self.view_nodes()
            .flat_map(move |(_, node)| node.handlers.iter().map(move |id| self.handler(id)))
    }
    pub(crate) fn children(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> (&[usize], &[usize]) {
        if arm.is_some_and(|id| !self.baked_arm(id)) {
            return (&[], &[]);
        }
        self.facts
            .children
            .get_or_init(|| {
                let mut index = ChildrenIndex::new();
                for (i, n) in self.nodes.iter().enumerate() {
                    index
                        .entry((n.parent.map(|p| p.0), n.arm.map(|a| a.0)))
                        .or_default()
                        .0
                        .push(i);
                }
                for (i, r) in self.regions.iter().enumerate() {
                    index
                        .entry((r.parent.map(|p| p.0), r.arm.map(|a| a.0)))
                        .or_default()
                        .1
                        .push(i);
                }
                index
            })
            .get(&(parent.map(|p| p.0), arm.map(|a| a.0)))
            .map_or((&[][..], &[][..]), |(nodes, regions)| {
                (nodes.as_slice(), regions.as_slice())
            })
    }
    pub(crate) fn nodes_at(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> impl Iterator<Item = (usize, exact_plan::NodesRow)> + '_ {
        self.children(parent, arm)
            .0
            .iter()
            .map(|i| (*i, self.node(exact_plan::NodesId(*i as u32))))
    }
    pub(crate) fn regions_at(
        &self,
        parent: Option<exact_plan::NodesId>,
        arm: Option<exact_plan::ArmsId>,
    ) -> impl Iterator<Item = (usize, &exact_plan::RegionsRow)> {
        self.children(parent, arm)
            .1
            .iter()
            .map(|i| (*i, &self.regions[*i]))
    }
}

impl Deref for Plan<'_> {
    type Target = exact_plan::Plan;
    fn deref(&self) -> &exact_plan::Plan {
        self.plan
    }
}
