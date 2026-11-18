pub use exact_kernel::TextMeasurer;

/// Nonnegative sizes and signed positions are in ticks of the pass quantum.
pub type Length = i64;
pub type Size = [Length; 2];
/// None denotes an unbounded extent.
pub type Extent = Option<Length>;
pub type PercentageBases = [Option<Length>; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Inline,
    Block,
}

impl Axis {
    pub const ALL: [Self; 2] = [Self::Inline, Self::Block];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn other(self) -> Self {
        match self {
            Self::Inline => Self::Block,
            Self::Block => Self::Inline,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Minimum,
    Ideal,
    Maximum,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Minimum, Self::Ideal, Self::Maximum];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ratio {
    pub numerator: i64,
    pub denominator: i64,
}

impl Ratio {
    pub const ZERO: Self = Self::integer(0);
    pub const ONE: Self = Self::integer(1);

    pub const fn integer(numerator: i64) -> Self {
        Self {
            numerator,
            denominator: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Range {
    pub lower: Length,
    pub upper: Extent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Context {
    pub percent: PercentageBases,
    pub environment: u64,
    pub quantum: Ratio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Offer {
    pub axis: Axis,
    pub definite: Length,
    pub cross: Range,
    pub context: Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Question {
    pub axis: Axis,
    pub kind: Kind,
    pub cross: Option<Length>,
    pub context: Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub size: Extent,
    pub provisional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockQuestion {
    Kind(Kind),
    Range(Range),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Selection {
    Intrinsic,
    Offered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Evaluate {
    pub inline: Length,
    pub block: BlockQuestion,
    pub context: Context,
    pub selection: Selection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaselineSource {
    Real,
    Synthesized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Baseline {
    pub distance: Length,
    pub source: BaselineSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evaluation {
    pub size: [Extent; 2],
    pub first: Option<Baseline>,
    pub last: Option<Baseline>,
    pub provisional: bool,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub start: Size,
    pub end: Size,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Placement {
    pub offset: Size,
    pub fragment: Fragment,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Fragment {
    pub node: String,
    pub offer: Offer,
    pub direction: Direction,
    pub size: Size,
    pub first: Baseline,
    pub last: Baseline,
    pub children: Vec<Placement>,
    pub visible_overflow: Rect,
    pub scrollable: Option<Rect>,
    pub provisional: bool,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Development,
    Release,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Stretch,
    FirstBaseline,
    LastBaseline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizing {
    Ticks(Length),
    Percent(Ratio),
    Fill,
    Infinity,
}

#[derive(Debug, Default)]
pub struct Frame {
    pub minimum: [Option<Sizing>; 2],
    pub ideal: [Option<Sizing>; 2],
    pub maximum: [Option<Sizing>; 2],
    pub align: [Align; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Edges {
    pub start: Size,
    pub end: Size,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stack {
    pub gap: Length,
    pub align: Align,
    pub justify: Align,
}

#[derive(Debug)]
pub struct Wrap {
    pub line: Stack,
    pub line_gap: Length,
    pub last_align: Align,
}

#[derive(Debug)]
pub struct Text {
    pub content: String,
    pub paragraph: exact_kernel::text::Paragraph,
    pub clip: bool,
}

#[derive(Debug)]
pub enum Builtin {
    Padding(Edges),
    Frame(Frame),
    Spacer,
    Row(Stack),
    Column(Stack),
    Wrap(Wrap),
    Fits,
    Scroll {
        axis: Axis,
        cap: [Extent; 2],
    },
    Layer {
        sizing: Vec<usize>,
    },
    FixedBox(Size),
    Control {
        size: Size,
        baselines: [Option<Length>; 2],
    },
    Text(Text),
    Grid(Box<super::Grid>),
}

#[derive(Debug)]
pub struct Node {
    pub id: String,
    pub subtree_stamp: u64,
    pub source: Option<String>,
    pub direction: Direction,
    pub grow: Option<Ratio>,
    pub align_self: Option<Align>,
    pub layer_align: [Align; 2],
    pub builtin: Builtin,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub node: String,
    pub source: Option<String>,
    pub detail: String,
}

impl Diagnostic {
    pub(crate) fn at(node: &Node, code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            node: node.id.clone(),
            source: node.source.clone(),
            detail: detail.into(),
        }
    }
}
