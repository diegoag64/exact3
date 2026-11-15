//! Contains [TaffyTree](crate::tree::TaffyTree): the default implementation of [LayoutTree](crate::tree::LayoutTree), and the error type for Taffy.
#[cfg(not(feature = "std"))]
use slotmap::SecondaryMap;
#[cfg(feature = "std")]
use slotmap::SparseSecondaryMap as SecondaryMap;
use slotmap::{DefaultKey, SlotMap};

use std::rc::Rc;

#[cfg(feature = "block_layout")]
use crate::block::BlockContext;
use crate::geometry::{Point, Size};
use crate::style::{AvailableSpace, Display, Style};
use crate::sys::DefaultCheapStr;
use crate::tree::{
    ClearState, Layout, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId, PrintTree, RequestedAxis, RoundTree,
    RunMode,
    TraversePartialTree, TraverseTree, StaticPosition,
};
use crate::util::debug::{debug_log, debug_log_node};
use crate::util::sys::{new_vec_with_capacity, ChildrenVec, Vec};

use super::size_counts::{SizeCacheCounts, SizeCounts};
use super::SizeCachePolicy;
use super::memo::{Event, Kid, Memo, Recorder, NONE};
use crate::compute::{
    compute_cached_layout, compute_hidden_layout, compute_leaf_layout, compute_root_layout, round_layout,
};
use crate::CacheTree;

#[cfg(feature = "block_layout")]
use crate::{compute::compute_block_layout, LayoutBlockContainer};
#[cfg(feature = "flexbox")]
use crate::{compute::compute_flexbox_layout, LayoutFlexboxContainer};
#[cfg(feature = "grid")]
use crate::{compute::compute_grid_layout, LayoutGridContainer};

#[cfg(all(feature = "detailed_layout_info", feature = "grid"))]
use crate::compute::grid::DetailedGridInfo;
#[cfg(feature = "detailed_layout_info")]
use crate::tree::layout::DetailedLayoutInfo;

/// The error Taffy generates on invalid operations
pub type TaffyResult<T> = Result<T, TaffyError>;

/// An error that occurs while trying to access or modify a node's children by index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaffyError {
    /// The parent node does not have a child at `child_index`. It only has `child_count` children
    ChildIndexOutOfBounds {
        /// The parent node whose child was being looked up
        parent: NodeId,
        /// The index that was looked up
        child_index: usize,
        /// The total number of children the parent has
        child_count: usize,
    },
    /// The parent node was not found in the [`TaffyTree`](crate::TaffyTree) instance.
    InvalidParentNode(NodeId),
    /// The child node was not found in the [`TaffyTree`](crate::TaffyTree) instance.
    InvalidChildNode(NodeId),
    /// The supplied node was not found in the [`TaffyTree`](crate::TaffyTree) instance.
    InvalidInputNode(NodeId),
}

impl core::fmt::Display for TaffyError {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            TaffyError::ChildIndexOutOfBounds { parent, child_index, child_count } => {
                write!(f, "Index (is {child_index}) should be < child_count ({child_count}) for parent node {parent:?}")
            }
            TaffyError::InvalidParentNode(parent) => {
                write!(f, "Parent Node {parent:?} is not in the TaffyTree instance")
            }
            TaffyError::InvalidChildNode(child) => write!(f, "Child Node {child:?} is not in the TaffyTree instance"),
            TaffyError::InvalidInputNode(node) => write!(f, "Supplied Node {node:?} is not in the TaffyTree instance"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for TaffyError {}

/// Global configuration values for a TaffyTree instance
#[derive(Debug, Clone, Copy)]
pub(crate) struct TaffyConfig {
    /// Whether to round layout values
    pub(crate) use_rounding: bool,
}

impl Default for TaffyConfig {
    fn default() -> Self {
        Self { use_rounding: true }
    }
}

/// Layout information for a given [`Node`](crate::node::Node)
///
/// Stored in a [`TaffyTree`].
#[derive(Debug, Clone, PartialEq)]
struct NodeData {
    /// The layout strategy used by this node
    ///
    /// EXACT PATCH 15: shared, so equal styles can be one allocation.
    pub(crate) style: Rc<Style>,

    /// The always unrounded results of the layout computation. We must store this separately from the rounded
    /// layout to avoid errors from rounding already-rounded values.
    pub(crate) unrounded_layout: Layout,

    /// The final results of the layout computation.
    /// These may be rounded or unrounded depending on what the `use_rounding` config setting is set to.
    ///
    /// EXACT PATCH 35: written only by rounding, so allocated on its first
    /// write; `None` reads as `Layout::new()`.
    pub(crate) final_layout: Option<Box<Layout>>,

    /// Whether the node has context data associated with it or not
    pub(crate) has_context: bool,

    /// EXACT PATCH 9: whether `layout_inputs` holds a record for this node,
    /// so the layout and invalidation paths skip the map for every other.
    pub(crate) replay_tracked: bool,

    /// EXACT PATCH 29: whether this box's layout is remembered by what its
    /// subtree's algorithms read (`tree/memo.rs`).
    pub(crate) memo_root: bool,

    /// EXACT PATCH 31: cached layout results, allocated on their first store.
    pub(crate) cache: super::cache::LazyCache,

    /// The computation result from layout algorithm
    #[cfg(feature = "detailed_layout_info")]
    pub(crate) detailed_layout_info: DetailedLayoutInfo,
}

impl NodeData {
    /// Create the data for a new node
    #[must_use]
    pub fn new(style: Rc<Style>) -> Self {
        Self {
            style,
            cache: super::cache::LazyCache::new(),
            unrounded_layout: Layout::new(),
            final_layout: None,
            has_context: false,
            replay_tracked: false,
            memo_root: false,
            #[cfg(feature = "detailed_layout_info")]
            detailed_layout_info: DetailedLayoutInfo::None,
        }
    }

    /// EXACT PATCH 35: the final layout, `Layout::new()` before rounding wrote one.
    #[inline]
    fn final_layout(&self) -> &Layout {
        static UNWRITTEN: Layout = Layout::new();
        self.final_layout.as_deref().unwrap_or(&UNWRITTEN)
    }

    /// Marks a node and all of its ancestors as requiring relayout
    ///
    /// This clears any cached data and signals that the data must be recomputed.
    /// If the node was already marked as dirty, returns true
    #[inline]
    pub fn mark_dirty(&mut self) -> ClearState {
        self.cache.clear()
    }
}

/// An entire tree of UI nodes. The entry point to Taffy's high-level API.
///
/// Allows you to build a tree of UI nodes, run Taffy's layout algorithms over that tree, and then access the resultant layout.]
#[derive(Debug, Clone)]
pub struct TaffyTree<NodeContext = ()> {
    /// The [`NodeData`] for each node stored in this tree
    nodes: SlotMap<DefaultKey, NodeData>,

    /// Functions/closures that compute the intrinsic size of leaf nodes
    node_context_data: SecondaryMap<DefaultKey, NodeContext>,

    /// The children of each node
    ///
    /// The indexes in the outer vector correspond to the position of the parent [`NodeData`]
    children: SlotMap<DefaultKey, ChildrenVec<NodeId>>,

    /// The parents of each node
    ///
    /// The indexes in the outer vector correspond to the position of the child [`NodeData`]
    parents: SlotMap<DefaultKey, Option<NodeId>>,

    // EXACT PATCH 9: sparse publication and opt-in replay at proven boundaries.
    changed_layouts: Vec<NodeId>,
    changed_layout_indices: SecondaryMap<DefaultKey, usize>,
    layout_inputs: SecondaryMap<DefaultKey, Replay>,

    // EXACT PATCH 13: `calc()` handles resolve through a caller-supplied function.
    calc_resolver: fn(*const (), f32) -> f32,

    // EXACT PATCH 20: the absolutely positioned boxes each containing block holds that are
    // not its children (the caller's record), and the static position each one's parent kept.
    hoisted_absolutes: SecondaryMap<DefaultKey, Vec<NodeId>>,
    static_positions: SecondaryMap<DefaultKey, StaticPosition>,
    // EXACT PATCH 30: each multi-column container's height bounds, as its final layout resolved them.
    multicol_bounds: SecondaryMap<DefaultKey, (Option<f32>, Option<f32>)>,
    // EXACT PATCH 69: where each grid item's box was last placed from (`grid_origin`).
    grid_origins: SecondaryMap<DefaultKey, Point<f32>>,

    // EXACT PATCH 29: the layouts of marked roots, by what they read.
    memo: Memo,

    /// Layout mode configuration
    config: TaffyConfig,
    // EXACT PATCH 72: one count per engine entry, independent of the caller's passes.
    layout_pass: u16,
    size_cache_policy: SizeCachePolicy,
    size_counts: SizeCounts,
}

/// EXACT PATCH 9: a containment candidate's record since its ancestors were
/// last invalidated through it. `probed` notes an answer its ancestors could
/// have consumed that depended on its content and is not the saved final one.
#[derive(Debug, Clone, Copy, Default)]
struct Replay {
    saved: Option<(LayoutInput, LayoutOutput)>,
    probed: bool,
}

impl Replay {
    fn record(&mut self, input: &LayoutInput, output: LayoutOutput) {
        match input.run_mode {
            RunMode::PerformLayout => {
                // An earlier final layout under other inputs was an answer too.
                self.probed |= self.saved.is_some_and(|(saved, _)| saved != *input);
                self.saved = Some((*input, output));
            }
            // A size fixed by the query itself answers without the content
            // (every algorithm's ComputeSize short-circuit).
            RunMode::ComputeSize => {
                let known = input.known_dimensions;
                self.probed |= !(known.width.is_some()
                    && (known.height.is_some() || input.axis == RequestedAxis::Horizontal));
            }
            RunMode::PerformHiddenLayout => {}
        }
    }
}

impl Default for TaffyTree {
    fn default() -> TaffyTree<()> {
        TaffyTree::new()
    }
}

/// Iterator that wraps a slice of nodes, lazily converting them to u64
pub struct TaffyTreeChildIter<'a>(core::slice::Iter<'a, NodeId>);
impl Iterator for TaffyTreeChildIter<'_> {
    type Item = NodeId;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().copied()
    }
}

// TraversePartialTree impl for TaffyTree
impl<NodeContext> TraversePartialTree for TaffyTree<NodeContext> {
    type ChildIter<'a>
        = TaffyTreeChildIter<'a>
    where
        Self: 'a;

    #[inline(always)]
    fn child_ids(&self, parent_node_id: NodeId) -> Self::ChildIter<'_> {
        TaffyTreeChildIter(self.children[parent_node_id.into()].iter())
    }

    #[inline(always)]
    fn child_count(&self, parent_node_id: NodeId) -> usize {
        self.children[parent_node_id.into()].len()
    }

    #[inline(always)]
    fn get_child_id(&self, parent_node_id: NodeId, id: usize) -> NodeId {
        self.children[parent_node_id.into()][id]
    }
}

// TraverseTree impl for TaffyTree
impl<NodeContext> TraverseTree for TaffyTree<NodeContext> {}

// CacheTree impl for TaffyTree
impl<NodeContext> CacheTree for TaffyTree<NodeContext> {
    fn cache_get(&mut self, node_id: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        if self.size_cache_policy == SizeCachePolicy::Off && input.run_mode == RunMode::ComputeSize {
            return None;
        }
        let node = &mut self.nodes[node_id.into()];
        let output = node.cache.get(input, self.layout_pass, node.style.aspect_ratio.is_some());
        if let Some(output) = output {
            if self.size_counts.enabled {
                self.size_counts.stored(node_id, input, &output, node.cache.size_answers());
            }
        }
        output
    }

    fn cache_store(&mut self, node_id: NodeId, input: &LayoutInput, layout_output: LayoutOutput) {
        if self.nodes[node_id.into()].replay_tracked {
            if let Some(replay) = self.layout_inputs.get_mut(node_id.into()) {
                replay.record(input, layout_output);
            }
        }
        if self.size_cache_policy != SizeCachePolicy::Off || input.run_mode != RunMode::ComputeSize {
            self.nodes[node_id.into()].cache.store(input, layout_output, self.layout_pass, self.size_cache_policy);
        }
        if self.size_counts.enabled {
            self.size_counts.stored(node_id, input, &layout_output, self.nodes[node_id.into()].cache.size_answers());
        }
    }

    fn cache_clear(&mut self, node_id: NodeId) {
        // A hidden subtree's saved inputs describe a layout it no longer has.
        if self.nodes[node_id.into()].replay_tracked {
            if let Some(replay) = self.layout_inputs.get_mut(node_id.into()) {
                replay.saved = None;
            }
        }
        self.nodes[node_id.into()].cache.clear();
        self.size_counts.clear(node_id);
    }
}

// PrintTree impl for TaffyTree
impl<NodeContext> PrintTree for TaffyTree<NodeContext> {
    #[inline(always)]
    fn get_debug_label(&self, node_id: NodeId) -> &'static str {
        let node = &self.nodes[node_id.into()];
        let display = node.style.display;
        let num_children = self.child_count(node_id);

        match (num_children, display) {
            (_, Display::None) => "NONE",
            (0, _) => "LEAF",
            #[cfg(feature = "block_layout")]
            (_, Display::Block) => "BLOCK",
            #[cfg(feature = "block_layout")]
            (_, Display::FlowRoot) => "FLOW-ROOT",
            #[cfg(feature = "flexbox")]
            (_, Display::Flex) => {
                use crate::FlexDirection;
                match node.style.flex_direction {
                    FlexDirection::Row | FlexDirection::RowReverse => "FLEX ROW",
                    FlexDirection::Column | FlexDirection::ColumnReverse => "FLEX COL",
                }
            }
            #[cfg(feature = "grid")]
            (_, Display::Grid) => "GRID",
        }
    }

    #[inline(always)]
    fn get_final_layout(&self, node_id: NodeId) -> Layout {
        if self.config.use_rounding {
            *self.nodes[node_id.into()].final_layout()
        } else {
            self.nodes[node_id.into()].unrounded_layout
        }
    }
}

mod view;
use view::TaffyView;

#[allow(clippy::iter_cloned_collect)] // due to no-std support, we need to use `iter_cloned` instead of `collect`
impl<NodeContext> TaffyTree<NodeContext> {
    /// EXACT PATCH 72: select the size policy; clear existing answers when it changes.
    pub fn set_size_cache_policy(&mut self, policy: SizeCachePolicy) {
        if self.size_cache_policy != policy {
            for node in self.nodes.values_mut() { node.cache.clear(); }
            self.size_cache_policy = policy;
        }
    }

    /// Enable work counts for tests. Disabled layouts do not collect questions or counts.
    pub fn track_size_computations(&mut self, enabled: bool) {
        self.size_counts.enabled = enabled;
    }

    /// Computations and retained answers since the last reset.
    pub fn size_cache_counts(&self) -> SizeCacheCounts {
        self.size_counts.counts
    }

    /// Start a caller's layout, which may call the engine several times.
    pub fn reset_size_cache_counts(&mut self) {
        if !self.size_counts.enabled { return; }
        self.size_counts.counts = SizeCacheCounts::default();
        self.size_counts.peaks.clear();
        for (id, node) in &self.nodes {
            let held = node.cache.size_answers();
            if held > 0 { self.size_counts.peaks.insert(id.into(), held); }
            self.size_counts.counts.max_answers = self.size_counts.counts.max_answers.max(held);
        }
    }

    /// Per-node peaks since the last count reset, including answers held at that reset.
    pub fn size_cache_peaks(&self) -> impl Iterator<Item = (NodeId, usize)> + '_ {
        self.size_counts.peaks.iter().map(|(&node, &peak)| (node, peak))
    }

    /// Current size-answer count of each live node.
    pub fn size_cache_occupancy(&self) -> impl Iterator<Item = (NodeId, usize)> + '_ {
        self.nodes.iter().map(|(id, node)| (id.into(), node.cache.size_answers()))
    }

    /// Lifetime peak and distinct nodes which held more than nine answers.
    pub fn size_cache_history(&self) -> (usize, usize) {
        (self.size_counts.most_held, self.size_counts.over_nine.len())
    }

    /// Cache allocations retained by the live tree, including spare slots.
    pub fn size_cache_bytes(&self) -> usize {
        self.nodes.values().map(|node| node.cache.allocated_bytes()).sum()
    }

    fn invalidate_final_layout_ancestors(&mut self, node: NodeId) {
        let mut current = Some(node);
        while let Some(id) = current {
            self.nodes[id.into()].cache.invalidate_final_layout();
            current = self.parent(id);
        }
    }

    fn begin_layout_pass(&mut self) {
        self.layout_pass = self.layout_pass.wrapping_add(1);
        if self.layout_pass == 0 {
            for node in self.nodes.values_mut() { node.cache.reset_pass_stamps(); }
            self.layout_pass = 1;
        }
        self.size_counts.begin();
    }

    /// Creates a new [`TaffyTree`]
    ///
    /// The default capacity of a [`TaffyTree`] is 16 nodes.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(16)
    }

    /// Creates a new [`TaffyTree`] that can store `capacity` nodes before reallocation
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        TaffyTree {
            // TODO: make this method const upstream,
            // so constructors here can be const
            nodes: SlotMap::with_capacity(capacity),
            children: SlotMap::with_capacity(capacity),
            parents: SlotMap::with_capacity(capacity),
            node_context_data: SecondaryMap::with_capacity(capacity),
            config: TaffyConfig::default(),
            layout_pass: 0,
            size_cache_policy: SizeCachePolicy::default(),
            size_counts: SizeCounts::default(),
            changed_layouts: Vec::new(),
            changed_layout_indices: SecondaryMap::new(),
            layout_inputs: SecondaryMap::new(),
            calc_resolver: |_, _| 0.0,
            hoisted_absolutes: SecondaryMap::new(),
            static_positions: SecondaryMap::new(),
            multicol_bounds: SecondaryMap::new(),
            grid_origins: SecondaryMap::new(),
            memo: Memo::default(),
        }
    }

    /// EXACT PATCH 20 (LLP 1074 T1): say which absolutely positioned boxes each containing
    /// block holds that are not its children: every box from such a box's parent up to, not
    /// including, its owner is [`Position::Static`](crate::Position::Static). This replaces
    /// the whole record. The caller keeps it current before each layout and marks dirty what
    /// changed, as for any style or child change; a box missing from it is never laid out.
    pub fn set_hoisted_absolutes(&mut self, owners: impl IntoIterator<Item = (NodeId, Vec<NodeId>)>) {
        self.hoisted_absolutes.clear();
        for (owner, nodes) in owners {
            if self.nodes.contains_key(owner.into()) {
                self.hoisted_absolutes.insert(owner.into(), nodes);
            }
        }
    }

    /// EXACT PATCH 13: resolve every `calc()` handle (see [`crate::style::Dimension::calc`])
    /// with `resolver`, given the handle and the percentage basis. Unset, a calc is zero.
    pub fn set_calc_resolver(&mut self, resolver: fn(*const (), f32) -> f32) {
        self.calc_resolver = resolver;
    }

    /// Enable rounding of layout values. Rounding is enabled by default.
    pub fn enable_rounding(&mut self) {
        self.config.use_rounding = true;
    }

    /// Disable rounding of layout values. Rounding is enabled by default.
    pub fn disable_rounding(&mut self) {
        self.config.use_rounding = false;
    }

    /// Creates and adds a new unattached leaf node to the tree, and returns the node of the new node
    ///
    /// EXACT PATCH 15: the style may be one shared with other nodes.
    pub fn new_leaf(&mut self, layout: impl Into<Rc<Style>>) -> TaffyResult<NodeId> {
        let id = self.nodes.insert(NodeData::new(layout.into()));
        let _ = self.children.insert(new_vec_with_capacity(0));
        let _ = self.parents.insert(None);

        Ok(id.into())
    }

    /// Creates and adds a new unattached leaf node to the tree, and returns the [`NodeId`] of the new node
    ///
    /// Creates and adds a new leaf node with a supplied context
    pub fn new_leaf_with_context(
        &mut self,
        layout: impl Into<Rc<Style>>,
        context: NodeContext,
    ) -> TaffyResult<NodeId> {
        let mut data = NodeData::new(layout.into());
        data.has_context = true;

        let id = self.nodes.insert(data);
        self.node_context_data.insert(id, context);

        let _ = self.children.insert(new_vec_with_capacity(0));
        let _ = self.parents.insert(None);

        Ok(id.into())
    }

    /// Creates and adds a new node, which may have any number of `children`
    pub fn new_with_children(&mut self, layout: impl Into<Rc<Style>>, children: &[NodeId]) -> TaffyResult<NodeId> {
        let id = NodeId::from(self.nodes.insert(NodeData::new(layout.into())));

        for child in children {
            self.parents[(*child).into()] = Some(id);
        }

        let _ = self.children.insert(children.iter().copied().collect::<_>());
        let _ = self.parents.insert(None);

        Ok(id)
    }

    /// Drops all nodes in the tree
    pub fn clear(&mut self) {
        self.nodes.clear();
        // EXACT PATCH 32: a node's context goes with it.
        self.node_context_data.clear();
        self.children.clear();
        self.parents.clear();
        self.changed_layouts.clear();
        self.changed_layout_indices.clear();
        self.layout_inputs.clear();
        self.hoisted_absolutes.clear();
        self.static_positions.clear();
        self.multicol_bounds.clear();
        self.grid_origins.clear();
    }

    /// Remove a specific node from the tree and drop it
    ///
    /// Returns the id of the node removed.
    pub fn remove(&mut self, node: NodeId) -> TaffyResult<NodeId> {
        let key = node.into();
        if let Some(parent) = self.parents[key] {
            if let Some(children) = self.children.get_mut(parent.into()) {
                children.retain(|f| *f != node);
            }
            self.mark_dirty(parent)?;
        }

        // Remove "parent" references to a node when removing that node
        if let Some(children) = self.children.get(key) {
            for child in children.iter().copied() {
                self.parents[child.into()] = None;
            }
        }

        let _ = self.children.remove(key);
        let _ = self.parents.remove(key);
        let _ = self.nodes.remove(key);
        // EXACT PATCH 32: a node's context goes with it.
        self.node_context_data.remove(key);
        self.layout_inputs.remove(key);
        self.hoisted_absolutes.remove(key);
        self.static_positions.remove(key);
        self.multicol_bounds.remove(key);
        self.grid_origins.remove(key);
        if let Some(index) = self.changed_layout_indices.remove(key) {
            self.changed_layouts.swap_remove(index);
            if let Some(&moved) = self.changed_layouts.get(index) {
                self.changed_layout_indices.insert(moved.into(), index);
            }
        }

        Ok(node)
    }

    /// Sets the context data associated with the node
    #[inline]
    pub fn set_node_context(&mut self, node: NodeId, measure: Option<NodeContext>) -> TaffyResult<()> {
        let key = node.into();
        if let Some(measure) = measure {
            self.nodes[key].has_context = true;
            self.node_context_data.insert(key, measure);
        } else {
            self.nodes[key].has_context = false;
            self.node_context_data.remove(key);
        }

        self.mark_dirty(node)?;

        Ok(())
    }

    /// Gets a reference to the the context data associated with the node
    #[inline]
    pub fn get_node_context(&self, node: NodeId) -> Option<&NodeContext> {
        self.node_context_data.get(node.into())
    }

    /// Gets a mutable reference to the the context data associated with the node
    #[inline]
    pub fn get_node_context_mut(&mut self, node: NodeId) -> Option<&mut NodeContext> {
        self.node_context_data.get_mut(node.into())
    }

    /// Gets mutable references to the the context data associated with the nodes. All keys must be valid and disjoint, otherwise None is returned.
    pub fn get_disjoint_node_context_mut<const N: usize>(
        &mut self,
        keys: [NodeId; N],
    ) -> Option<[&mut NodeContext; N]> {
        self.node_context_data.get_disjoint_mut(keys.map(|k| k.into()))
    }

    /// Adds a `child` node under the supplied `parent`
    pub fn add_child(&mut self, parent: NodeId, child: NodeId) -> TaffyResult<()> {
        let parent_key = parent.into();
        let child_key = child.into();
        self.parents[child_key] = Some(parent);
        self.children[parent_key].push(child);
        self.mark_dirty(parent)?;

        Ok(())
    }

    /// Inserts a `child` node at the given `child_index` under the supplied `parent`, shifting all children after it to the right.
    pub fn insert_child_at_index(&mut self, parent: NodeId, child_index: usize, child: NodeId) -> TaffyResult<()> {
        let parent_key = parent.into();

        let child_count = self.children[parent_key].len();
        if child_index > child_count {
            return Err(TaffyError::ChildIndexOutOfBounds { parent, child_index, child_count });
        }

        self.parents[child.into()] = Some(parent);
        self.children[parent_key].insert(child_index, child);
        self.mark_dirty(parent)?;

        Ok(())
    }

    /// Directly sets the `children` of the supplied `parent`
    pub fn set_children(&mut self, parent: NodeId, children: &[NodeId]) -> TaffyResult<()> {
        let parent_key = parent.into();

        // Remove node as parent from all its current children.
        for child in &self.children[parent_key] {
            self.parents[(*child).into()] = None;
        }

        // Build up relation node <-> child
        for &child in children {
            // Remove child from previous parent
            if let Some(previous_parent) = self.parents[child.into()] {
                self.remove_child(previous_parent, child).unwrap();
            }
            self.parents[child.into()] = Some(parent);
        }

        let parent_children = &mut self.children[parent_key];
        parent_children.clear();
        children.iter().for_each(|child| parent_children.push(*child));

        self.mark_dirty(parent)?;

        Ok(())
    }

    /// Removes the `child` of the parent `node`
    ///
    /// The child is not removed from the tree entirely, it is simply no longer attached to its previous parent.
    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) -> TaffyResult<NodeId> {
        let index = self.children[parent.into()].iter().position(|n| *n == child).unwrap();
        self.remove_child_at_index(parent, index)
    }

    /// Removes the child at the given `index` from the `parent`
    ///
    /// The child is not removed from the tree entirely, it is simply no longer attached to its previous parent.
    pub fn remove_child_at_index(&mut self, parent: NodeId, child_index: usize) -> TaffyResult<NodeId> {
        let parent_key = parent.into();
        let child_count = self.children[parent_key].len();
        if child_index >= child_count {
            return Err(TaffyError::ChildIndexOutOfBounds { parent, child_index, child_count });
        }

        let child = self.children[parent_key].remove(child_index);
        self.parents[child.into()] = None;

        self.mark_dirty(parent)?;

        Ok(child)
    }

    /// Removes children at the given range from the `parent`
    ///
    /// Children are not removed from the tree entirely, they are simply no longer attached to their previous parent.
    ///
    /// Function will panic if given range is invalid. See [`core::slice::range`]
    pub fn remove_children_range<R>(&mut self, parent: NodeId, range: R) -> TaffyResult<()>
    where
        R: core::ops::RangeBounds<usize>,
    {
        let parent_key = parent.into();
        for child in self.children[parent_key].drain(range) {
            self.parents[child.into()] = None;
        }

        self.mark_dirty(parent)?;
        Ok(())
    }

    /// Replaces the child at the given `child_index` from the `parent` node with the new `child` node
    ///
    /// The child is not removed from the tree entirely, it is simply no longer attached to its previous parent.
    pub fn replace_child_at_index(
        &mut self,
        parent: NodeId,
        child_index: usize,
        new_child: NodeId,
    ) -> TaffyResult<NodeId> {
        let parent_key = parent.into();

        let child_count = self.children[parent_key].len();
        if child_index >= child_count {
            return Err(TaffyError::ChildIndexOutOfBounds { parent, child_index, child_count });
        }

        self.parents[new_child.into()] = Some(parent);
        let old_child = core::mem::replace(&mut self.children[parent_key][child_index], new_child);
        self.parents[old_child.into()] = None;

        self.mark_dirty(parent)?;

        Ok(old_child)
    }

    /// Returns the child node of the parent `node` at the provided `child_index`
    #[inline]
    pub fn child_at_index(&self, parent: NodeId, child_index: usize) -> TaffyResult<NodeId> {
        let parent_key = parent.into();
        let child_count = self.children[parent_key].len();
        if child_index >= child_count {
            return Err(TaffyError::ChildIndexOutOfBounds { parent, child_index, child_count });
        }

        Ok(self.children[parent_key][child_index])
    }

    /// Returns the total number of nodes in the tree
    #[inline]
    pub fn total_node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Returns the `NodeId` of the parent node of the specified node (if it exists)
    ///
    /// - Return None if the specified node has no parent
    /// - Panics if the specified node does not exist
    #[inline]
    pub fn parent(&self, child_id: NodeId) -> Option<NodeId> {
        self.parents[child_id.into()]
    }

    /// Returns a list of children that belong to the parent node
    pub fn children(&self, parent: NodeId) -> TaffyResult<Vec<NodeId>> {
        Ok(self.children[parent.into()].clone())
    }

    /// Sets the [`Style`] of the provided `node`
    #[inline]
    pub fn set_style(&mut self, node: NodeId, style: impl Into<Rc<Style>>) -> TaffyResult<()> {
        self.nodes[node.into()].style = style.into();
        self.mark_dirty(node)?;
        Ok(())
    }

    /// EXACT PATCH 9: [`Self::set_style`] without invalidation. The caller
    /// marks `node` dirty (`mark_dirty` or `mark_dirty_to`) before any layout.
    pub fn set_style_unmarked(&mut self, node: NodeId, style: impl Into<Rc<Style>>) {
        self.nodes[node.into()].style = style.into();
    }

    /// EXACT PATCH 9: [`Self::set_children`] without invalidation, for children
    /// that are detached or already `parent`'s; false (and nothing changed)
    /// otherwise. The caller marks `parent` dirty before any layout.
    pub fn set_children_unmarked(&mut self, parent: NodeId, children: &[NodeId]) -> bool {
        if children.iter().any(|c| self.parents[(*c).into()].is_some_and(|p| p != parent)) {
            return false;
        }
        let parent_key = parent.into();
        for child in &self.children[parent_key] {
            self.parents[(*child).into()] = None;
        }
        for &child in children {
            self.parents[child.into()] = Some(parent);
        }
        let parent_children = &mut self.children[parent_key];
        parent_children.clear();
        parent_children.extend(children.iter().copied());
        true
    }

    /// Gets the [`Style`] of the provided `node`
    #[inline]
    pub fn style(&self, node: NodeId) -> TaffyResult<&Style> {
        Ok(&*self.nodes[node.into()].style)
    }

    /// Return this node layout relative to its parent
    #[inline]
    pub fn layout(&self, node: NodeId) -> TaffyResult<&Layout> {
        if self.config.use_rounding {
            Ok(self.nodes[node.into()].final_layout())
        } else {
            Ok(&self.nodes[node.into()].unrounded_layout)
        }
    }

    /// Returns this node layout with unrounded values relative to its parent.
    #[inline]
    pub fn unrounded_layout(&self, node: NodeId) -> &Layout {
        &self.nodes[node.into()].unrounded_layout
    }

    /// Get the "detailed layout info" for a node.
    ///
    /// Currently this is only implemented for CSS Grid containers where it contains
    /// the computed size of each grid track and the computed placement of each grid item
    #[cfg(feature = "detailed_layout_info")]
    #[inline]
    pub fn detailed_layout_info(&self, node_id: NodeId) -> &DetailedLayoutInfo {
        &self.nodes[node_id.into()].detailed_layout_info
    }

    /// Marks the layout of this node and its ancestors as outdated
    pub fn mark_dirty(&mut self, node: NodeId) -> TaffyResult<()> {
        fn mark_dirty_recursive(
            nodes: &mut SlotMap<DefaultKey, NodeData>,
            parents: &SlotMap<DefaultKey, Option<NodeId>>,
            replays: &mut SecondaryMap<DefaultKey, Replay>,
            node_key: DefaultKey,
        ) {
            match nodes[node_key].mark_dirty() {
                ClearState::AlreadyEmpty => {
                    // Node was already marked as dirty.
                    // No need to visit ancestors
                    // as they should be marked as dirty already.
                }
                ClearState::Cleared => {
                    // EXACT PATCH 9: every ancestor that asked this node
                    // anything is invalidated with it and will ask again.
                    if nodes[node_key].replay_tracked {
                        if let Some(replay) = replays.get_mut(node_key) {
                            *replay = Replay::default();
                        }
                    }
                    if let Some(Some(node)) = parents.get(node_key) {
                        mark_dirty_recursive(nodes, parents, replays, (*node).into());
                    }
                }
            }
        }

        mark_dirty_recursive(&mut self.nodes, &self.parents, &mut self.layout_inputs, node.into());

        Ok(())
    }

    /// EXACT PATCH 9: observe unrounded writes without a whole-tree traversal.
    /// At most one entry per live node, including across nonpublishing passes.
    pub fn take_layout_changes(&mut self) -> Vec<NodeId> {
        // Do not iterate the sparse map: its retained hash-table capacity can
        // reflect a much larger preceding layout. Walk exactly the dirty nodes.
        for &node in &self.changed_layouts {
            self.changed_layout_indices.remove(node.into());
        }
        core::mem::take(&mut self.changed_layouts)
    }

    /// EXACT PATCH 29: remember `node`'s layout by what its subtree's
    /// algorithms read (`tree/memo.rs`), or stop. Only a flex or grid
    /// container is remembered; marking any other box does nothing.
    pub fn set_memo_root(&mut self, node: NodeId, on: bool) {
        self.nodes[node.into()].memo_root = on;
    }

    /// EXACT PATCH 30: a multi-column container's `min-height` and `max-height` as its last
    /// final layout resolved and applied them, border box: a larger minimum raises the maximum.
    pub fn multicol_bounds(&self, node: NodeId) -> (Option<f32>, Option<f32>) {
        self.multicol_bounds.get(node.into()).copied().unwrap_or_default()
    }

    /// EXACT PATCH 69: where a grid last placed `node`'s box from, in the grid's border-box
    /// coordinates (as its `location`): an in-flow item's place without its relative offset,
    /// an absolutely positioned child's grid area's origin; `None` for a node no grid placed.
    pub fn grid_origin(&self, node: NodeId) -> Option<Point<f32>> {
        self.grid_origins.get(node.into()).copied()
    }

    /// EXACT PATCH 34: forget recorded layouts when a calc handle's environment changes.
    pub fn forget_memo(&mut self) {
        self.memo.clear();
    }

    /// Remember marked roots' layouts (the default) or lay them out as any
    /// other box; turning it off forgets those held.
    pub fn enable_memo(&mut self, on: bool) {
        self.memo.off = !on;
        if !on {
            self.memo.clear();
        }
    }

    /// Marked roots whose layout was a replay, and those computed and
    /// recorded, since the tree was made.
    pub fn memo_counts(&self) -> (usize, usize) {
        (self.memo.hits, self.memo.records)
    }

    /// Retain final layout inputs only for a caller-proven containment candidate.
    pub fn track_layout_input(&mut self, node: NodeId, track: bool) {
        let key = node.into();
        self.nodes[key].replay_tracked = track;
        if track {
            if !self.layout_inputs.contains_key(key) {
                self.layout_inputs.insert(key, Replay::default());
            }
        } else {
            self.layout_inputs.remove(key);
        }
    }

    /// The exact prior final inputs and output, including definiteness/baselines,
    /// while no ancestor has consumed a content-dependent answer of this node's
    /// other than that output since they were last invalidated through it.
    pub fn last_layout_input(&self, node: NodeId) -> Option<(LayoutInput, LayoutOutput)> {
        self.layout_inputs.get(node.into()).filter(|r| !r.probed).and_then(|r| r.saved)
    }

    /// The prior final inputs and output whatever its ancestors asked: for a
    /// change none of those answers reads (one inside an absolutely
    /// positioned box this node contains). The caller checks the output.
    pub fn saved_layout(&self, node: NodeId) -> Option<(LayoutInput, LayoutOutput)> {
        self.layout_inputs.get(node.into()).and_then(|r| r.saved)
    }

    /// Clear caches through `boundary`, inclusive. The caller must either replay
    /// that boundary with its saved inputs or invalidate its ancestors too.
    pub fn mark_dirty_to(&mut self, node: NodeId, boundary: NodeId) {
        let mut at = Some(node);
        while let Some(node) = at {
            self.nodes[node.into()].mark_dirty();
            if node == boundary { break; }
            at = self.parent(node);
        }
    }

    /// Replay an independent formatting context without root sizing or moving
    /// its parent-assigned origin. The caller proves independence and checks the
    /// returned parent-facing output before reusing any ancestor caches.
    pub fn compute_boundary_with_measure<MeasureFunction>(
        &mut self,
        node: NodeId,
        inputs: LayoutInput,
        measure_function: MeasureFunction,
    ) -> LayoutOutput
    where
        MeasureFunction: FnMut(LayoutInput, NodeId, Option<&mut NodeContext>, &Style) -> LayoutOutput,
    {
        self.begin_layout_pass();
        let mut view = TaffyView::over(self, measure_function);
        let output = LayoutPartialTree::compute_child_layout(&mut view, node, inputs);
        let mut layout = view.taffy.nodes[node.into()].unrounded_layout;
        layout.size = output.size;
        #[cfg(feature = "content_size")]
        { layout.scrollable_overflow_rect = output.scrollable_overflow_rect; }
        view.set_unrounded_layout(node, &layout);
        output
    }

    /// Indicates whether the layout of this node needs to be recomputed
    #[inline]
    pub fn dirty(&self, node: NodeId) -> TaffyResult<bool> {
        Ok(self.nodes[node.into()].cache.is_empty())
    }

    /// Updates the stored layout of the provided `node` and its children
    pub fn compute_layout_with_measure<MeasureFunction>(
        &mut self,
        node_id: NodeId,
        available_space: Size<AvailableSpace>,
        measure_function: MeasureFunction,
    ) -> Result<(), TaffyError>
    where
        MeasureFunction: FnMut(LayoutInput, NodeId, Option<&mut NodeContext>, &Style) -> LayoutOutput,
    {
        self.begin_layout_pass();
        let use_rounding = self.config.use_rounding;
        let mut taffy_view = TaffyView::over(self, measure_function);
        compute_root_layout(&mut taffy_view, node_id, available_space);
        if use_rounding {
            round_layout(&mut taffy_view, node_id);
        }
        Ok(())
    }

    /// Updates the stored layout of the provided `node` and its children
    pub fn compute_layout(&mut self, node: NodeId, available_space: Size<AvailableSpace>) -> Result<(), TaffyError> {
        self.compute_layout_with_measure(node, available_space, |inputs, _, _, style| {
            compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO)
        })
    }

    /// Prints a debug representation of the tree's layout
    #[cfg(feature = "std")]
    pub fn print_tree(&mut self, root: NodeId) {
        crate::util::print_tree(self, root)
    }

    /// Returns an instance of LayoutTree representing the TaffyTree
    #[cfg(test)]
    pub(crate) fn as_layout_tree(&mut self) -> impl LayoutPartialTree + CacheTree + '_ {
        TaffyView::over(self, |inputs, _, _, style| compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO))
    }
}

#[cfg(test)]
mod tests;
