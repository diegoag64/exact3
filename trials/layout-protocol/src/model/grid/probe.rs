use super::*;
use taffy::{LayoutInput, LayoutOutput, RequestedAxis};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in super::super) enum Role {
    Contribution,
    Baseline,
    FinalSize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum SpaceKey {
    Minimum,
    Ideal,
    Definite(u32),
}

impl From<AvailableSpace> for SpaceKey {
    fn from(space: AvailableSpace) -> Self {
        match space {
            AvailableSpace::MinContent => Self::Minimum,
            AvailableSpace::MaxContent => Self::Ideal,
            AvailableSpace::Definite(value) => Self::Definite(value.to_bits()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in super::super) struct ProbeKey {
    node: *const Node,
    stamp: u64,
    role: Role,
    axes: [bool; 2],
    known: [Option<u32>; 2],
    available: [SpaceKey; 2],
    percent: [Option<u32>; 2],
    context: Context,
}

impl ProbeKey {
    pub fn new(node: &Node, context: Context, role: Role, input: LayoutInput) -> Self {
        let options = |v: CssSize<Option<f32>>| [v.width, v.height].map(|v| v.map(f32::to_bits));
        Self {
            node,
            stamp: node.subtree_stamp,
            role,
            axes: [
                input.axis != RequestedAxis::Vertical,
                input.axis != RequestedAxis::Horizontal,
            ],
            known: options(input.known_dimensions),
            available: [
                input.available_space.width.into(),
                input.available_space.height.into(),
            ],
            percent: options(input.parent_size),
            context,
        }
    }
}

#[derive(Clone, Copy)]
pub(in super::super) struct ProbeResult {
    pub output: LayoutOutput,
    pub provisional: bool,
    // Both survive the probe even though the copied grid consumes only the first.
    pub baselines: Option<[Baseline; 2]>,
}

pub(super) fn axis(axis: Axis) -> taffy::AbsoluteAxis {
    match axis {
        Axis::Inline => taffy::AbsoluteAxis::Horizontal,
        Axis::Block => taffy::AbsoluteAxis::Vertical,
    }
}

pub(super) fn kind_space(kind: Kind) -> AvailableSpace {
    match kind {
        Kind::Minimum => AvailableSpace::MinContent,
        Kind::Ideal | Kind::Maximum => AvailableSpace::MaxContent,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Space {
    Kind(Kind),
    Bounded(Length),
}

impl Space {
    pub fn from_css(node: &Node, space: AvailableSpace, units: Units) -> Result<Self, Diagnostic> {
        Ok(match space {
            AvailableSpace::MinContent => Self::Kind(Kind::Minimum),
            AvailableSpace::MaxContent => Self::Kind(Kind::Ideal),
            AvailableSpace::Definite(px) => Self::Bounded(units.dimension(node, px)?),
        })
    }

    pub fn question(self) -> Kind {
        match self {
            Self::Kind(kind) => kind,
            Self::Bounded(_) => Kind::Ideal,
        }
    }

    pub fn fit(self, value: Length) -> Length {
        match self {
            Self::Kind(_) => value,
            Self::Bounded(bound) => value.min(bound),
        }
    }

    pub fn range(self) -> Range {
        match self {
            Self::Kind(_) => Range::up_to(None),
            Self::Bounded(bound) => Range::up_to(Some(bound)),
        }
    }
}
