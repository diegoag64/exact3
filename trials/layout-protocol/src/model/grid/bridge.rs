use super::probe::{Role, Space};
use super::*;
use exact_kernel::{BoxSizing, NodeType};
use std::cell::Cell;
use taffy::{
    Baselines, LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree, NodeId,
    Rect as CssRect, RequestedAxis, SizingMode, Style, TraversePartialTree,
};

const ROOT: NodeId = NodeId::new(0);

#[derive(Clone, Copy, Debug, Default)]
pub struct GridWork {
    pub invocations: usize,
    pub callbacks: usize,
    pub computed_callbacks: usize,
    pub mapped_requests: usize,
    pub final_placements: usize,
    pub track_entries: usize,
    pub basis_records: usize,
    pub spans: usize,
    pub line_reads: usize,
    pub line_conversions: usize,
    pub records: usize,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in super::super) enum GridSeed {
    #[default]
    None,
    RoundExtent,
    AvailablePercentage,
}

#[cfg(test)]
#[derive(Default)]
pub(in super::super) struct GridTrace {
    pub placements: Vec<(String, LayoutInput)>,
    pub lines: Vec<(Axis, f32, Length)>,
    #[cfg(debug_assertions)]
    pub runs: Vec<GridWork>,
}

pub(in super::super) struct Bridge<'pass, 'tree, 'text> {
    pass: &'pass mut Pass<'tree, 'text>,
    root: &'tree Node,
    context: Context,
    units: Units,
    pub phase: Phase,
    container: Style,
    item_styles: Vec<Style>,
    intrinsic_bases: Vec<CssSize<Option<f32>>>,
    children: Vec<Option<Child<'tree>>>,
    lines: [HashMap<u32, Length>; 2],
    baseline: Option<NodeId>,
    sizing: Option<NodeId>,
    error: Option<Diagnostic>,
    missing_calculation: Cell<bool>,
    #[cfg(debug_assertions)]
    work: GridWork,
}

impl<'pass, 'tree, 'text> Bridge<'pass, 'tree, 'text> {
    pub fn new(
        pass: &'pass mut Pass<'tree, 'text>,
        root: &'tree Node,
        grid: &Grid,
        context: Context,
    ) -> Result<Self, Diagnostic> {
        let count = root.children.len();
        if count != grid.items.len() {
            return Err(Diagnostic::at(
                root,
                "grid-item-count",
                "provide an envelope for each in-flow child",
            ));
        }
        let units = Units::new(context);
        let mut container = grid.style.clone();
        container.box_sizing = BoxSizing::BorderBox;
        container.direction = direction(root);
        let container = container.to_taffy(NodeType::View, &grid.env);
        let item_styles = root
            .children
            .iter()
            .zip(&grid.items)
            .map(|(child, item)| {
                let node_type = match child.builtin {
                    Builtin::Text(_) => NodeType::Text,
                    Builtin::FixedBox(_) => NodeType::Image,
                    Builtin::Control { .. } => NodeType::Control,
                    _ => NodeType::View,
                };
                let mut envelope = StyleProps::default();
                envelope.box_sizing = BoxSizing::BorderBox;
                envelope.direction = direction(child);
                envelope.rare.grid_column = item.column.clone();
                envelope.rare.grid_row = item.row.clone();
                let mut style = envelope.to_taffy(node_type, &grid.env);
                style.justify_self = item.align[0];
                style.align_self = item.align[1];
                if let Builtin::Control { size, .. } = child.builtin {
                    style.min_size = CssSize {
                        width: taffy::style_helpers::length(units.px(child, size[0])?),
                        height: taffy::style_helpers::length(units.px(child, size[1])?),
                    };
                } else if node_type == NodeType::View {
                    style.min_size = CssSize::zero();
                }
                Ok(style)
            })
            .collect::<Result<_, Diagnostic>>()?;
        Ok(Self {
            pass,
            root,
            context,
            units,
            phase: Phase::Dry(Selection::Intrinsic),
            container,
            item_styles,
            intrinsic_bases: vec![CssSize::NONE; count],
            children: std::iter::repeat_with(|| None).take(count).collect(),
            lines: [HashMap::new(), HashMap::new()],
            baseline: None,
            sizing: None,
            error: None,
            missing_calculation: Cell::new(false),
            #[cfg(debug_assertions)]
            work: GridWork {
                invocations: 1,
                records: count,
                ..GridWork::default()
            },
        })
    }

    pub fn run(
        &mut self,
        known: [Extent; 2],
        available: CssSize<AvailableSpace>,
        run_mode: RunMode,
    ) -> Result<LayoutOutput, Diagnostic> {
        let to_px = |ticks: Extent| {
            ticks
                .map(|ticks| self.units.px(self.root, ticks))
                .transpose()
        };
        let known_dimensions = CssSize {
            width: to_px(known[0])?,
            height: to_px(known[1])?,
        };
        let parent_size = CssSize {
            width: to_px(self.context.percent[0])?,
            height: to_px(self.context.percent[1])?,
        };
        let available_space = CssSize {
            width: known_dimensions
                .width
                .map_or(available.width, AvailableSpace::Definite),
            height: known_dimensions
                .height
                .map_or(available.height, AvailableSpace::Definite),
        };
        let result = taffy::compute_grid_layout(
            self,
            ROOT,
            LayoutInput {
                known_dimensions,
                known_dimensions_are_definite: CssSize {
                    width: true,
                    height: true,
                },
                parent_size,
                available_space,
                run_mode,
                sizing_mode: SizingMode::InherentSize,
                axis: RequestedAxis::Both,
                vertical_margins_are_collapsible: taffy::Line::FALSE,
            },
        );
        #[cfg(debug_assertions)]
        {
            let counts = &mut self.pass.work.node(self.root).grid;
            counts.push_invocation(self.work);
            #[cfg(test)]
            if let Some(trace) = self.pass.grid_trace.as_mut() {
                trace.runs.push(self.work);
            }
        }
        if self.missing_calculation.get() {
            return Err(Diagnostic::at(self.root, "grid-calculation-resolver", "use fixed, percentage or intrinsic tracks until the kernel exports grid calculation resolution"));
        }
        self.error.take().map_or(Ok(result), Err)
    }

    pub fn children(self, width: Length) -> Result<Vec<Child<'tree>>, Diagnostic> {
        self.children
            .into_iter()
            .enumerate()
            .map(|(index, child)| {
                let Some(mut child) = child else {
                    return Err(Diagnostic::at(
                        &self.root.children[index],
                        "grid-missing-placement",
                        "provide a grid cell for every in-flow item",
                    ));
                };
                if self.root.direction == Direction::Rtl {
                    child.offset[0] = length(
                        self.root,
                        i128::from(width)
                            - i128::from(child.offset[0])
                            - i128::from(child.layout.size[0]),
                    )?;
                }
                Ok(child)
            })
            .collect()
    }

    fn item_context(&self, node: &Node, input: LayoutInput) -> Result<Context, Diagnostic> {
        let convert = |px: Option<f32>| px.map(|px| self.units.dimension(node, px)).transpose();
        let percent = [
            convert(input.parent_size.width)?,
            convert(input.parent_size.height)?,
        ];
        #[cfg(test)]
        let percent = if self.pass.grid_seed == GridSeed::AvailablePercentage {
            let definite = |space| match space {
                AvailableSpace::Definite(value) => Some(value),
                _ => None,
            };
            [
                percent[0].or(convert(definite(input.available_space.width))?),
                percent[1].or(convert(definite(input.available_space.height))?),
            ]
        } else {
            percent
        };
        Ok(self.context.with_percent(percent))
    }

    fn extents(
        &self,
        node: &Node,
        input: LayoutInput,
    ) -> Result<([Extent; 2], [Space; 2]), Diagnostic> {
        let convert = |px: Option<f32>| px.map(|px| self.units.dimension(node, px)).transpose();
        let known = [
            convert(input.known_dimensions.width)?,
            convert(input.known_dimensions.height)?,
        ];
        let spaces = [
            Space::from_css(node, input.available_space.width, self.units)?,
            Space::from_css(node, input.available_space.height, self.units)?,
        ];
        Ok((known, spaces))
    }

    fn ask(
        &mut self,
        node: &'tree Node,
        axis: Axis,
        cross: Extent,
        space: Space,
        context: Context,
    ) -> Result<Length, Diagnostic> {
        #[cfg(debug_assertions)]
        {
            self.work.mapped_requests += 1;
        }
        let answer = self.pass.ask(
            node,
            Question {
                axis,
                kind: space.question(),
                cross,
                context,
            },
        )?;
        Ok(space.fit(finite(node, answer.size)?))
    }

    fn eval(&mut self, node: &'tree Node, request: Evaluate) -> Result<Dry, Diagnostic> {
        #[cfg(debug_assertions)]
        {
            self.work.mapped_requests += 1;
        }
        self.pass.eval(node, request)
    }

    fn output(
        &self,
        node: &Node,
        [width, height]: Size,
        baselines: Option<[Baseline; 2]>,
    ) -> Result<LayoutOutput, Diagnostic> {
        let first = baselines
            .map(|values| self.units.px(node, values[0].distance))
            .transpose()?;
        Ok(LayoutOutput::from_sizes_and_baselines(
            CssSize {
                width: self.units.px(node, width)?,
                height: self.units.px(node, height)?,
            },
            CssRect::ZERO,
            Baselines::from_first(first),
        ))
    }

    pub(in super::super) fn probe(
        &mut self,
        node: &'tree Node,
        role: Role,
        input: LayoutInput,
    ) -> Result<ProbeResult, Diagnostic> {
        #[cfg(debug_assertions)]
        {
            self.work.callbacks += 1;
        }
        let key = ProbeKey::new(node, self.context, role, input);
        if let Some(&memo) = self.pass.grid_probes.get(&key) {
            self.pass.provisional |= memo.provisional;
            return Ok(memo);
        }
        #[cfg(debug_assertions)]
        {
            self.work.computed_callbacks += 1;
        }
        let outer = std::mem::take(&mut self.pass.provisional);
        let result = self.compute_probe(node, role, input);
        let provisional = std::mem::replace(&mut self.pass.provisional, outer);
        let (output, baselines) = result?;
        self.pass.provisional |= provisional;
        let memo = ProbeResult {
            output,
            provisional,
            baselines,
        };
        self.pass.grid_probes.insert(key, memo);
        Ok(memo)
    }

    fn compute_probe(
        &mut self,
        node: &'tree Node,
        role: Role,
        input: LayoutInput,
    ) -> Result<(LayoutOutput, Option<[Baseline; 2]>), Diagnostic> {
        let context = self.item_context(node, input)?;
        let ([known_width, known_block], [inline, block]) = self.extents(node, input)?;
        let width = match known_width {
            Some(width) => width,
            None => self.ask(node, Axis::Inline, None, inline, context)?,
        };
        let mut baselines = None;
        let height = if input.axis == RequestedAxis::Horizontal {
            0
        } else if role == Role::Baseline {
            let question = match (known_block, block) {
                (Some(height), _) => BlockQuestion::Range(Range::exact(height)),
                (_, Space::Kind(kind)) => BlockQuestion::Kind(kind),
                (_, Space::Bounded(bound)) => BlockQuestion::Range(Range::up_to(Some(bound))),
            };
            let dry = self.eval(
                node,
                Evaluate {
                    inline: width,
                    block: question,
                    context,
                    selection: Selection::Intrinsic,
                },
            )?;
            baselines = dry.baselines();
            finite(node, dry.value.size[1])?
        } else {
            match known_block {
                Some(height) => height,
                None => self.ask(node, Axis::Block, Some(width), block, context)?,
            }
        };
        Ok((self.output(node, [width, height], baselines)?, baselines))
    }

    fn line(&mut self, axis: Axis, px: f32) -> Result<Length, Diagnostic> {
        let key = if px == 0.0 { 0 } else { px.to_bits() };
        #[cfg(debug_assertions)]
        {
            self.work.line_reads += 1;
        }
        if let Some(&ticks) = self.lines[axis.index()].get(&key) {
            return Ok(ticks);
        }
        let ticks = self.units.offset(self.root, px)?;
        self.lines[axis.index()].insert(key, ticks);
        #[cfg(test)]
        if self.phase == Phase::Final {
            if let Some(trace) = self.pass.grid_trace.as_mut() {
                trace.lines.push((axis, px, ticks));
            }
        }
        #[cfg(debug_assertions)]
        {
            self.work.line_conversions += 1;
            self.work.records += 1;
        }
        Ok(ticks)
    }

    pub(in super::super) fn place_item(
        &mut self,
        node: &'tree Node,
        input: LayoutInput,
        area: CssRect<f32>,
        stretch: CssSize<bool>,
    ) -> Result<(Child<'tree>, LayoutOutput), Diagnostic> {
        #[cfg(debug_assertions)]
        {
            self.work.callbacks += 1;
            self.work.computed_callbacks += 1;
            self.work.final_placements += 1;
            self.work.records += 2;
        }
        let context = self.item_context(node, input)?;
        let (mut known, [inline, block]) = self.extents(node, input)?;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        for (axis, start, end, stretched, assigned, extent) in [
            (
                Axis::Inline,
                area.left,
                area.right,
                stretch.width,
                input.known_dimensions.width,
                width,
            ),
            (
                Axis::Block,
                area.top,
                area.bottom,
                stretch.height,
                input.known_dimensions.height,
                height,
            ),
        ] {
            let first = self.line(axis, start)?;
            let last = self.line(axis, end)?;
            #[cfg(test)]
            let stretched = stretched && self.pass.grid_seed != GridSeed::RoundExtent;
            if stretched && assigned == Some(extent) {
                known[axis.index()] = Some(length(node, i128::from(last) - i128::from(first))?);
            }
        }
        let width = match known[0] {
            Some(width) => width,
            None => self.ask(node, Axis::Inline, None, inline, context)?,
        };
        let cross = known[1].map_or_else(|| block.range(), Range::exact);
        let offer = Offer {
            axis: Axis::Inline,
            definite: width,
            cross,
            context,
        };
        let selection = match self.phase {
            Phase::Final => Selection::Offered,
            Phase::Dry(selection) => selection,
        };
        let dry = self
            .eval(
                node,
                Evaluate {
                    inline: width,
                    block: BlockQuestion::Range(cross),
                    context,
                    selection,
                },
            )?
            .into_layout();
        let child = if self.phase == Phase::Final {
            let child = self.pass.place(node, offer, [0; 2], Phase::Final)?;
            if dry.size != child.layout.size {
                return Err(Diagnostic::at(
                    node,
                    "grid-offer-disagreement",
                    format!(
                        "match dry grid size {:?} during final measurement, got {:?}",
                        dry.size, child.layout.size
                    ),
                ));
            }
            child
        } else {
            Child {
                node,
                offer,
                offset: [0; 2],
                layout: dry,
            }
        };
        let output = self.output(node, child.layout.size, Some(child.layout.baselines))?;
        Ok((child, output))
    }

    fn keep_result(&mut self, result: Result<LayoutOutput, Diagnostic>) -> LayoutOutput {
        result.unwrap_or_else(|error| {
            self.error.get_or_insert(error);
            LayoutOutput::HIDDEN
        })
    }

    fn item(&self, id: NodeId) -> &'tree Node {
        &self.root.children[usize::from(id) - 1]
    }
}

impl TraversePartialTree for Bridge<'_, '_, '_> {
    type ChildIter<'a>
        = std::iter::Map<std::ops::Range<usize>, fn(usize) -> NodeId>
    where
        Self: 'a;

    fn child_ids(&self, node: NodeId) -> Self::ChildIter<'_> {
        (1..self.child_count(node) + 1).map(NodeId::from)
    }

    fn child_count(&self, node: NodeId) -> usize {
        if node == ROOT {
            self.root.children.len()
        } else {
            0
        }
    }

    fn get_child_id(&self, _node: NodeId, index: usize) -> NodeId {
        NodeId::from(index + 1)
    }
}

impl LayoutPartialTree for Bridge<'_, '_, '_> {
    type CustomIdent = String;
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_core_container_style(&self, node: NodeId) -> &Style {
        if node == ROOT {
            &self.container
        } else {
            self.get_grid_child_style(node)
        }
    }

    fn resolve_calc_value(&self, _handle: *const (), _basis: f32) -> f32 {
        // The current kernel keeps its calculation resolver private.
        // A request using such a handle refuses the whole grid transaction.
        self.missing_calculation.set(true);
        0.0
    }

    fn set_unrounded_layout(&mut self, id: NodeId, layout: &taffy::Layout) {
        if self.error.is_some() {
            return;
        }
        let node = self.item(id);
        let position = [layout.location.x, layout.location.y].map(|px| self.units.offset(node, px));
        match position {
            [Ok(x), Ok(y)] => {
                if let Some(child) = &mut self.children[usize::from(id) - 1] {
                    child.offset = [x, y];
                    #[cfg(debug_assertions)]
                    {
                        self.work.records += 1;
                    }
                }
            }
            [Err(error), _] | [_, Err(error)] => {
                self.error = Some(error);
            }
        }
    }

    fn compute_child_layout(&mut self, node: NodeId, mut input: LayoutInput) -> LayoutOutput {
        if self.error.is_some() || self.missing_calculation.get() {
            return LayoutOutput::HIDDEN;
        }
        let role = if self.baseline.take() == Some(node) {
            Role::Baseline
        } else if self.sizing == Some(node) {
            Role::FinalSize
        } else {
            Role::Contribution
        };
        if matches!(role, Role::Contribution | Role::Baseline) {
            input.parent_size = self.intrinsic_bases[usize::from(node) - 1];
        }
        let child = self.item(node);
        #[cfg(all(test, debug_assertions))]
        if self.pass.repeat_grid_probe {
            // The check counts actual cache-hit callbacks even when no additional model question computes.
            for _ in 0..64 {
                if let Err(error) = self.probe(child, role, input) {
                    return self.keep_result(Err(error));
                }
            }
        }
        let result = self.probe(child, role, input).map(|result| {
            debug_assert_eq!(
                result.baselines.is_some(),
                result.output.baselines.first.is_some()
            );
            result.output
        });
        self.keep_result(result)
    }

    fn grid_baseline_probe(&mut self, node: NodeId) {
        self.baseline = Some(node);
    }

    fn grid_item_sizing(&mut self, node: NodeId) {
        self.sizing = Some(node);
    }

    fn grid_item_final(
        &mut self,
        node: NodeId,
        input: LayoutInput,
        area: CssRect<f32>,
        stretch: CssSize<bool>,
    ) -> Option<LayoutOutput> {
        self.sizing = None;
        if self.error.is_some() || self.missing_calculation.get() {
            return Some(LayoutOutput::HIDDEN);
        }
        let result =
            self.place_item(self.item(node), input, area, stretch)
                .map(|(child, output)| {
                    #[cfg(test)]
                    if self.phase == Phase::Final {
                        if let Some(trace) = self.pass.grid_trace.as_mut() {
                            trace.placements.push((child.node.id.clone(), input));
                        }
                    }
                    self.children[usize::from(node) - 1] = Some(child);
                    output
                });
        Some(self.keep_result(result))
    }

    fn reads_grid_item_bases(&self) -> bool {
        true
    }

    fn grid_item_bases(&mut self, node: NodeId, bases: CssSize<Option<f32>>) {
        self.intrinsic_bases[usize::from(node) - 1] = bases;
    }

    fn grid_basis_records(&mut self, _records: usize, _spans: usize) {
        #[cfg(debug_assertions)]
        {
            self.work.basis_records += _records;
            self.work.spans += _spans;
            self.work.records += _records;
        }
    }

    fn grid_track_entries(&mut self, _entries: usize) {
        #[cfg(debug_assertions)]
        {
            self.work.track_entries += _entries;
        }
    }
}

impl LayoutGridContainer for Bridge<'_, '_, '_> {
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_grid_container_style(&self, _node: NodeId) -> &Style {
        &self.container
    }

    fn get_grid_child_style(&self, node: NodeId) -> &Style {
        &self.item_styles[usize::from(node) - 1]
    }
}

fn direction(node: &Node) -> exact_kernel::Direction {
    match node.direction {
        Direction::Ltr => exact_kernel::Direction::Ltr,
        Direction::Rtl => exact_kernel::Direction::Rtl,
    }
}

#[cfg(debug_assertions)]
impl GridWork {
    fn push_invocation(&mut self, work: Self) {
        self.invocations += work.invocations;
        self.callbacks += work.callbacks;
        self.computed_callbacks += work.computed_callbacks;
        self.mapped_requests += work.mapped_requests;
        self.final_placements += work.final_placements;
        self.track_entries += work.track_entries;
        self.basis_records += work.basis_records;
        self.spans += work.spans;
        self.line_reads += work.line_reads;
        self.line_conversions += work.line_conversions;
        self.records += work.records;
    }
}
