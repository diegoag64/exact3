//! Boundary between the model's tick protocol and the copied CSS grid.
pub(super) mod bridge;
mod numeric;
pub(super) mod probe;

use super::{evaluation::block_question, *};
use exact_kernel::{style::GridPlacement, Env, StyleProps};
use taffy::prelude::TaffyMaxContent;
use taffy::{AvailableSpace, RunMode, Size as CssSize};

use bridge::Bridge;
pub use bridge::GridWork;
use numeric::Units;
pub(super) use probe::{ProbeKey, ProbeResult};

#[cfg(test)]
pub(super) use bridge::{GridSeed, GridTrace};

/// Authored grid placement and alignment only. All sizing stays in the model node.
#[derive(Debug, Default)]
pub struct GridItem {
    pub column: GridPlacement,
    pub row: GridPlacement,
    pub align: [Option<taffy::AlignSelf>; 2],
}

/// The container's admitted grid declarations and its in-flow item envelopes.
#[derive(Debug)]
pub struct Grid {
    pub style: StyleProps,
    pub items: Vec<GridItem>,
    pub env: Env,
}

impl<'tree> Pass<'tree, '_> {
    pub(super) fn grid_answer(
        &mut self,
        node: &'tree Node,
        grid: &Grid,
        q: Question,
    ) -> Result<Extent, Diagnostic> {
        if q.kind == Kind::Maximum {
            return Ok(None);
        }
        let mut known = [None; 2];
        known[q.axis.other().index()] = q.cross;
        let mut available = CssSize::MAX_CONTENT;
        match q.axis {
            Axis::Inline => available.width = probe::kind_space(q.kind),
            Axis::Block => available.height = probe::kind_space(q.kind),
        }
        let mut bridge = Bridge::new(self, node, grid, q.context)?;
        let result = bridge.run(known, available, RunMode::ComputeSize)?;
        let size = result.size.get_abs(probe::axis(q.axis));
        Ok(Some(Units::new(q.context).dimension(node, size)?))
    }

    pub(super) fn grid_kind(
        &mut self,
        node: &'tree Node,
        grid: &Grid,
        q: Evaluate,
        kind: Kind,
    ) -> Result<Dry, Diagnostic> {
        let block = self.grid_answer(node, grid, block_question(q, kind))?;
        let Some(block) = block else {
            return Ok(Dry::intrinsic(q.inline, None, None));
        };
        let offer = Offer {
            axis: Axis::Inline,
            definite: q.inline,
            cross: Range::exact(block),
            context: q.context,
        };
        self.measure_grid(node, grid, offer, Phase::Dry(q.selection))
            .map(Into::into)
    }

    pub(super) fn measure_grid(
        &mut self,
        node: &'tree Node,
        grid: &Grid,
        offer: Offer,
        phase: Phase,
    ) -> Result<Layout, Diagnostic> {
        let [inline, block] = offer.ranges();
        let width = match inline.singleton() {
            Some(width) => width,
            None => inline.clamp(finite(
                node,
                self.grid_answer(
                    node,
                    grid,
                    Question {
                        axis: Axis::Inline,
                        kind: Kind::Ideal,
                        cross: None,
                        context: offer.context,
                    },
                )?,
            )?),
        };
        let units = Units::new(offer.context);
        let block = match block.singleton() {
            Some(block) => block,
            None => {
                let output = Bridge::new(self, node, grid, offer.context)?.run(
                    [Some(width), None],
                    CssSize::MAX_CONTENT,
                    RunMode::ComputeSize,
                )?;
                block.clamp(units.dimension(node, output.size.height)?)
            }
        };
        let size = [width, block];
        let mut bridge = Bridge::new(self, node, grid, offer.context)?;
        bridge.phase = phase;
        let output = bridge.run(size.map(Some), CssSize::MAX_CONTENT, RunMode::PerformLayout)?;
        let children = bridge.children(width)?;
        let baselines = [
            units.optional_offset(node, output.baselines.first)?,
            units.optional_offset(node, output.baselines.last)?,
        ];
        let mut layout = self.finish(node, phase, size, children, [0; 2], Vec::new())?;
        layout.baselines = tagged_baselines(baselines, block);
        Ok(layout)
    }
}
