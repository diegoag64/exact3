//! The constraint-to-fragment interface (LLP 1172.004 E5, step 13): a constraint space in,
//! an immutable fragment out, behind a resumable job. Types only; `wrap.rs` is the first
//! solver behind them.
use std::ops::{Add, Sub};
use std::rc::Rc;

/// One CSS length, in px. Its representation is the solver's own `f32`, carried unconverted:
/// a conversion at the copied solver's boundary lowers Chrome parity (LLP 1177.005), and a
/// fragment must equal what the solver published bit for bit. The representation changes in
/// this one place when a solver computes in 1/64 px throughout (LLP 1172.004 E1, step 15).
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Length(f32);

impl Length {
    /// A value the solver computed, as it computed it.
    pub fn solved(px: f32) -> Length {
        Length(px)
    }
    pub fn px(self) -> f32 {
        self.0
    }
    pub fn bits(self) -> u32 {
        self.0.to_bits()
    }
}
impl Add for Length {
    type Output = Length;
    fn add(self, o: Length) -> Length {
        Length(self.0 + o.0)
    }
}
impl Sub for Length {
    type Output = Length;
    fn sub(self, o: Length) -> Length {
        Length(self.0 - o.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub inline: Length,
    pub block: Length,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: Length,
    pub y: Length,
}

/// Top, right, bottom, left.
pub type Sides = [Length; 4];

/// The room one axis offers (CSS Sizing 3 §2, "available space").
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Available {
    Definite(Length),
    /// Not known: an auto block size. The copied solver treats it as `MaxContent`.
    Indefinite,
    MinContent,
    MaxContent,
}

/// A shape text flows around (a box, circle, ellipse or polygon), in the space of the
/// context that holds it.
pub type Exclusion = exact_textflow::FlowShape;

/// The fragmentainer a box is cut into (CSS Break 3 §2): the block size left in the current
/// one, and the size of each after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fragmentainer {
    pub remaining: Length,
    pub each: Length,
}

/// What a parent asks a child to be laid out in. Everything a fragment depends on from outside
/// its own subtree is here: what a sibling or an ancestor contributes (a stretched size, a
/// percentage basis, exclusions, margins it collapses with) reaches the child only through
/// its space. Two equal spaces give the same fragment for the same node and `Inputs`.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub inline: Available,
    pub block: Available,
    /// A size the parent has already fixed (a stretched flex or grid item's cross size;
    /// CSS Flexbox 1 §9.4 step 11), border box. The solver does not size that axis.
    pub fixed: [Option<Length>; 2],
    /// Whether each fixed size counts as definite for the child's own percentages and line
    /// breaking (CSS Flexbox 1 §9.8); a size derived from the child's content does not.
    pub fixed_definite: [bool; 2],
    /// Size from content alone, without the node's own sizes (a flex item's content-based
    /// minimum, CSS Flexbox 1 §4.5).
    pub content_only: bool,
    /// Percentage bases, inline then block (CSS Values 4 §4.3); `None` is indefinite.
    pub percent: [Option<Length>; 2],
    /// Whether the child's block-start and block-end margins may collapse through it with its
    /// parent's (CSS 2 §8.3.1). The solver asks each end separately.
    pub collapse_margins: [bool; 2],
    /// Exclusions inherited from an enclosing context; empty for an independent one.
    pub exclusions: Rc<[Exclusion]>,
    pub fragmentainer: Option<Fragmentainer>,
    /// The region's environment (safe area, root font size, text scale, direction defaults;
    /// LLP 1172.004 E2), by revision. Not the viewport: a viewport unit resolves into the
    /// computed style of the node that has one, so it is in that node's `Inputs`, and a
    /// rotation leaves every box that has none reusable.
    pub environment: u64,
}

/// A digest of everything in a node's subtree that its fragment depends on besides its
/// space: each box's computed style (inherited values and viewport units resolved), its
/// content (text, an intrinsic size) and its children, in order. A change anywhere inside
/// changes it; a change outside reaches the node only through its space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Inputs(pub u64);

/// A node's identity, generation-checked: a fragment never answers for a reused slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeKey {
    pub id: u32,
    pub generation: u32,
}

/// One child placed in its parent, relative to the parent's border-box origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub offset: Point,
    pub fragment: Rc<Fragment>,
}

/// The result of laying a node out under one space. Immutable; shared by `Rc` wherever an
/// unchanged subtree is reused. Its position is not in it: an offset belongs to the parent's
/// `Placed`, so a reused fragment is placed afresh by a parent that was laid out again.
#[derive(Clone, Debug, PartialEq)]
pub struct Fragment {
    pub node: NodeKey,
    /// The space it was laid out under and its subtree's inputs then. A solver may hand it back
    /// unchanged for `node` only while both are equal to the node's current ones. `None`: no
    /// space of its own (a box inside a hidden one), so it is never handed back.
    pub space: Option<Space>,
    pub inputs: Inputs,
    /// Border box.
    pub size: Size,
    /// Scrollable overflow in the box's own space (what a scroll container's document is sized
    /// to; CSS Overflow 3 §2.2).
    pub overflow: Size,
    pub padding: Sides,
    pub border: Sides,
    /// First baseline from the border box's top, where the solver reports one.
    pub baseline: Option<Length>,
    /// A text field's content rectangle, where the platform's chrome takes part of the box.
    pub field_content: Option<(Point, Size)>,
    /// A text leaf's exclusions, resolved into its border box: what its lines flow around.
    pub flow: Rc<[Exclusion]>,
    pub hidden: bool,
    /// Text whose size is an estimate until the host measures it (LLP 1172.004 E7).
    pub provisional: bool,
    pub children: Vec<Placed>,
}

/// Content-based sizes of a node's inline axis (CSS Sizing 3 §5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Intrinsic {
    pub min_content: Length,
    pub max_content: Length,
}

/// A layout job's identity: whose it is and which request, so that a cancelled or superseded
/// job's result is never applied (LLP 1172 P14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId {
    pub session: u64,
    pub serial: u64,
}

/// Work a job may do before it yields, in the solver's checkpoints (an item placed, a track
/// sized, a line broken).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget(pub u32);

#[derive(Debug)]
pub enum Step {
    /// Out of budget; nothing is published until a later step is `Done`.
    Yielded { job: JobId, spent: u32 },
    Done { job: JobId, fragment: Rc<Fragment>, spent: u32 },
    /// The solver cannot take this space or node; the text names the fix.
    Refused(String),
}

/// A solver behind the interface.
pub trait Solver {
    /// Lay `node` out under `space`. `previous` is the fragment tree of its last layout, offered
    /// for reuse: a fragment in it whose node, space and inputs still hold may come back
    /// unchanged, the same `Rc`.
    fn start(&mut self, node: NodeKey, space: &Space, previous: Option<&Rc<Fragment>>, budget: Budget) -> Step;
    fn resume(&mut self, job: JobId, budget: Budget) -> Step;
    /// Drop a job's partial state. A later `resume` of it is refused.
    fn cancel(&mut self, job: JobId);
    fn intrinsic(&mut self, node: NodeKey) -> Result<Intrinsic, String>;
}
