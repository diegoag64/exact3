//! One column of a multi-column flow, cut from the unbroken column content
//! (CSS Fragmentation 3 §§3–4). The content is laid out once at the column
//! width; a column is the band of it from the previous break to the break
//! this module chooses. A box the band cuts is a piece: it keeps the part of
//! its border box inside the band, fills to the column's end when it
//! continues, and its block-start and block-end decorations stay with its
//! first and last pieces (`box-decoration-break: slice`).
use exact_layout::*;
use exact_layout_block::{is_inline, lines as line_output, positioned, sides};

type U = LayoutUnit;
const Z: U = U::ZERO;

fn point(x: U, y: U) -> LayoutPoint {
    LayoutPoint { x, y }
}

/// Break appeal, best last: a column breaks at the latest possible point of
/// the best appeal whose content before it fits.
const LAST_RESORT: u8 = 0;
const VIOLATES_AVOID: u8 = 1;
const VIOLATES_LINES: u8 = 2;
const PERFECT: u8 = 3;

/// Where a column resumes: its ordinal, the block offset in the unbroken
/// content where it starts, and the next ordinal of each box the previous
/// break cut. The default is the first column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resume {
    column: u32,
    start: U,
    after: Option<Break>,
    open: Vec<(NodeKey, u32)>,
}

impl Resume {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let after = self.after;
        let words = [
            self.column,
            self.start.raw() as u32,
            u32::from(after.is_some()),
            after.map_or(0, |at| at.owner.index),
            after.map_or(0, |at| at.owner.generation),
            after.map_or(0, |at| at.ordinal),
            after.map_or(0, |at| u32::from(at.forced)),
        ];
        let open = self
            .open
            .iter()
            .flat_map(|(node, index)| [node.index, node.generation, *index]);
        for word in words.into_iter().chain(open) {
            bytes.extend(word.to_le_bytes());
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() % 4 != 0 {
            return None;
        }
        let words: Vec<u32> = bytes
            .chunks(4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
            .collect();
        let [column, start, has_after, index, generation, ordinal, forced, open @ ..] =
            words.as_slice()
        else {
            return None;
        };
        if open.len() % 3 != 0 {
            return None;
        }
        Some(Self {
            column: *column,
            start: U::from_raw(*start as i32),
            after: (*has_after != 0).then_some(Break {
                owner: NodeKey {
                    index: *index,
                    generation: *generation,
                },
                ordinal: *ordinal,
                forced: *forced != 0,
            }),
            open: open
                .chunks(3)
                .map(|e| {
                    let node = NodeKey {
                        index: e[0],
                        generation: e[1],
                    };
                    (node, e[2])
                })
                .collect(),
        })
    }

    /// This continuation moved by `delta` in block offset, with top-level
    /// children renumbered by `shift` (`root` is the content's node).
    pub fn moved(&self, delta: U, root: NodeKey, shift: i64) -> Resume {
        let after = self.after.map(|at| Break {
            ordinal: if at.owner == root {
                (i64::from(at.ordinal) + shift) as u32
            } else {
                at.ordinal
            },
            ..at
        });
        Resume {
            column: self.column,
            start: self.start + delta,
            after,
            open: self.open.clone(),
        }
    }

    /// Whether this continuation is `old` moved by `delta` in block offset,
    /// with the top-level children after the change renumbered by `shift`
    /// (`root` is the content's node): the columns after both are the same.
    pub fn moved_from(&self, old: &Resume, delta: U, root: NodeKey, shift: i64) -> bool {
        let after = match (self.after, old.after) {
            (Some(new), Some(old)) => {
                let ordinal = if new.owner == root {
                    i64::from(old.ordinal) + shift
                } else {
                    i64::from(old.ordinal)
                };
                new.owner == old.owner
                    && new.forced == old.forced
                    && i64::from(new.ordinal) == ordinal
            }
            (None, None) => true,
            _ => false,
        };
        after && self.start == old.start + delta && self.open == old.open
    }

    /// The block offset in the unbroken content where the column starts.
    pub fn start(&self) -> U {
        self.start
    }

    /// The first column of the run of top-level children that starts at
    /// `index`, after a column spanner: like a forced break, it keeps the
    /// child's block-start margin.
    pub fn segment(
        ctx: &StepContext<'_>,
        content: &Fragment,
        index: usize,
    ) -> Result<Self, LayoutRefusal> {
        let Some(c) = content.children.get(index) else {
            return Ok(Self::default());
        };
        let style = ctx.tree.style(ctx.arena.get(c.fragment).node);
        let margin = sides(
            style.margin,
            Some(content.size.width),
            ctx.tree.calc_table(),
        )
        .map_err(|_| refuse("margin across a break"))?;
        Ok(Self {
            column: 0,
            start: c.offset.y - margin.top.max(Z),
            after: Some(Break {
                owner: content.node,
                ordinal: index as u32,
                forced: true,
            }),
            open: Vec::new(),
        })
    }
}

/// A break's identity, which its position alone does not give when boxes
/// have no block size: the box it is inside, the index of the child (or
/// line) after it, `u32::MAX` for a division of the box's own block size,
/// and whether it is the forced break that keeps the next margin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Break {
    pub owner: NodeKey,
    pub ordinal: u32,
    pub forced: bool,
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    /// Where the next column starts.
    pos: U,
    /// Where the content before the break ends.
    fit: U,
    appeal: u8,
    forced: bool,
    at: Break,
}

/// One column cut from unbroken content: its pieces at offsets from the
/// column's top, its used block size and where the next column resumes.
pub struct Column {
    pub children: Vec<PlacedChild>,
    pub next: Option<Resume>,
    /// For an unforced break, how much taller the column had to be to take
    /// the content up to the next break point no worse than the chosen one.
    pub shortage: Option<U>,
    /// Whether the chosen break broke a break-avoidance rule; balancing
    /// grows past it while it can.
    pub violates: bool,
    /// The farthest point of the unbroken content the cut read: the column
    /// end or the last break point it weighed.
    pub reach: U,
    /// Pieces this column inserted, released by `release` once the caller
    /// holds what it placed.
    inserted: Vec<FragmentId>,
}

impl Column {
    pub fn release(self, arena: &FragmentArena) {
        for id in self.inserted {
            arena.release(id);
        }
    }
}

/// The deepest box nesting a cut visits; deeper content is refused by
/// name, so no tree, however deep, exhausts the native stack.
pub const MAX_DEPTH: u32 = 64;

struct Cutter<'a, 'b> {
    ctx: &'a StepContext<'b>,
    depth: u32,
    start: U,
    end: U,
    candidates: Vec<Candidate>,
    done: bool,
    tallest: U,
    /// Whether the content holds a nested multi-column container.
    nested: bool,
    /// The break this column starts after, and whether the scan has passed
    /// it: a later break at the column's start is one only when a box lies
    /// between the two.
    after: Option<Break>,
    started: bool,
    /// The content's top-level children this cut may take: the run between
    /// two column spanners.
    segment: std::ops::Range<usize>,
}

fn refuse(reason: &'static str) -> LayoutRefusal {
    LayoutRefusal::UnsupportedFragmentation(reason)
}

fn inner_flow(tree: &dyn LayoutTree, node: NodeKey) -> bool {
    tree.style(node).establishes_columns()
        && (!tree.children(node).is_empty() || !tree.text(node).is_empty())
}

/// A box no break enters: it moves whole to the next column, and overflows
/// one it is taller than.
pub(crate) fn monolithic(tree: &dyn LayoutTree, node: NodeKey) -> bool {
    let style = tree.style(node);
    style.is_scroll_container()
        || style.leaf_sizing.is_replaced()
        || tree.has_measured_leaf(node)
        || !matches!(
            style.display,
            Display::Block | Display::Flex | Display::Grid
        )
        || inner_flow(tree, node)
}

/// Whether a flex or grid container's items stand in rows one below the
/// other, each starting at or below the previous one's end: its breaks are
/// between rows and inside items, as in block flow. A container with items side by side
/// moves whole, as the captured browser documents show.
fn stacked(arena: &FragmentArena, frag: &Fragment) -> bool {
    let mut previous: Option<(U, U)> = None;
    frag.children.iter().all(|c| {
        let child = arena.get(c.fragment);
        let (top, end) = (c.offset.y, c.offset.y + child.size.height);
        // An item at the top of an empty one before it stands beside it.
        let below = previous.is_none_or(|(t, e)| top >= e && (top > t || e > t));
        previous = Some((top, end));
        below
    })
}

fn bottom(frag: &Fragment, top: U) -> U {
    top + frag.size.height
}

/// The index to start visiting a box's children from for a band starting
/// at `y`: the first child that reaches `y`. Tops need not increase (a
/// negative margin lifts a child above its predecessor's end), so every
/// child before is read.
fn first_reaching(ctx: &StepContext<'_>, frag: &Fragment, top: U, y: U) -> usize {
    frag.children
        .iter()
        .position(|c| bottom(&ctx.arena.get(c.fragment), top + c.offset.y) >= y)
        .unwrap_or(frag.children.len())
}

/// The break property a box carries at its block-start (`side` 0) or
/// block-end edge, with what its first or last in-flow child carries there
/// (CSS Fragmentation 3 §3.1): a forced value wins, then avoid.
fn edge_break(ctx: &StepContext<'_>, id: FragmentId, side: usize) -> ColumnBreak {
    let mut value = ColumnBreak::Auto;
    let mut frag = ctx.arena.get(id);
    let mut current = Some(frag.node);
    for _ in 0..MAX_DEPTH {
        let Some(node) = current else { break };
        let own = ctx.tree.style(node).column_style().breaks[side];
        value = match (value, own) {
            (ColumnBreak::Force, _) | (_, ColumnBreak::Force) => ColumnBreak::Force,
            (ColumnBreak::Avoid, _) | (_, ColumnBreak::Avoid) => ColumnBreak::Avoid,
            _ => ColumnBreak::Auto,
        };
        current = None;
        if frag.lines.is_some() || monolithic(ctx.tree, node) {
            break;
        }
        let edge = {
            let mut in_flow = frag.children.iter().filter(|c| {
                let style = ctx.tree.style(ctx.arena.get(c.fragment).node);
                style.float == FloatSide::None && !positioned(style)
            });
            if side == 0 {
                in_flow.next()
            } else {
                in_flow.last()
            }
            .map(|c| c.fragment)
        };
        if let Some(id) = edge {
            frag = ctx.arena.get(id);
            current = Some(frag.node);
        }
    }
    value
}

/// At a forced break the following box keeps the adjoining margins on
/// its side of the break. The preceding sibling's margin is discarded.
fn following_margin(
    ctx: &StepContext<'_>,
    mut frag: std::rc::Rc<Fragment>,
    own: U,
) -> Result<U, LayoutRefusal> {
    let (mut positive, mut negative) = (own.max(Z), own.min(Z));
    for _ in 0..MAX_DEPTH {
        let style = ctx.tree.style(frag.node);
        if style.display != Display::Block
            || monolithic(ctx.tree, frag.node)
            || style.align_content != AlignContent::Normal
            || frag.padding.top != Z
            || frag.border.top != Z
            || frag.lines.is_some()
        {
            break;
        }
        let Some(c) = frag.children.iter().find(|c| {
            let s = ctx.tree.style(ctx.arena.get(c.fragment).node);
            !positioned(s) && s.float == FloatSide::None
        }) else {
            break;
        };
        if c.offset.y != Z {
            break;
        }
        let child = ctx.arena.get(c.fragment);
        let s = ctx.tree.style(child.node);
        let width = frag.size.width
            - frag.padding.left
            - frag.padding.right
            - frag.border.left
            - frag.border.right;
        let margin = resolve_length(s.margin[0], Some(width), ctx.tree.calc_table())
            .map_err(|_| refuse("margin across a break"))?
            .unwrap_or_default();
        positive = positive.max(margin);
        negative = negative.min(margin);
        frag = child;
    }
    Ok((positive + negative).max(Z))
}

impl Cutter<'_, '_> {
    fn push(&mut self, candidate: Candidate, holds_content: bool) {
        if self.done {
            return;
        }
        if Some(candidate.at) == self.after && candidate.pos == self.start {
            self.started = true;
            return;
        }
        // The boundary the column resumes after is spent: its other break
        // point, past a forced break's kept margin, is a last resort, taken
        // only when the box after the margin does not fit.
        let mut candidate = candidate;
        if self.after.is_some_and(|after| {
            (after.owner, after.ordinal) == (candidate.at.owner, candidate.at.ordinal)
                && after.ordinal != u32::MAX
        }) {
            candidate.appeal = LAST_RESORT;
        }
        let at_start = candidate.pos == self.start && self.started && holds_content;
        if candidate.pos < self.start || (candidate.pos == self.start && !at_start) {
            return;
        }
        // The scan ends at the first perfect point whose content does not
        // fit: no later point can be chosen, and balancing reads how much
        // more room it needed.
        if candidate.fit > self.end && candidate.appeal == PERFECT {
            self.done = true;
        }
        self.candidates.push(candidate);
    }

    /// Refuses what the cutter cannot place; `Ok(false)` for a box outside
    /// the flow (an absolute box the columns solver places, at the top level
    /// only).
    fn check(&self, node: NodeKey, parent: NodeKey) -> Result<bool, LayoutRefusal> {
        let style = self.ctx.tree.style(node);
        let top_level = parent == self.ctx.node;
        if positioned(style) {
            if !top_level {
                let tree = self.ctx.tree;
                let direct = tree.parent(parent) == Some(self.ctx.node)
                    && super::positioned_flow::can_place(tree.style(parent));
                if !direct
                    || !tree.text(node).is_empty()
                    || !tree.children(node).is_empty()
                    || style.size.iter().any(|s| s.is_percentage())
                    || (style.inset[0] == LengthValue::Auto
                        && style.inset[2] == LengthValue::Auto
                        && !matches!(style.margin[0], LengthValue::Auto | LengthValue::Px(0.)))
                {
                    return Err(refuse("positioned subtree in fragmented flow"));
                }
            }
            return Ok(false);
        }
        if style.position == Position::Relative
            && style.inset.iter().any(|inset| *inset != LengthValue::Auto)
        {
            return Err(refuse("relative positioning across columns"));
        }
        if style.column_style().spans_all && !top_level {
            return Err(refuse("column spanner inside a child"));
        }
        Ok(true)
    }

    /// A grid container with items side by side divides at the column end
    /// when every item the end crosses is an empty box that divides there
    /// too; otherwise it moves whole, as a flex row does.
    fn slice_parallel(&mut self, frag: &Fragment, top: U, avoid: bool) {
        let ctx = self.ctx;
        let floor = (top + frag.border.top + frag.padding.top).max(self.start);
        let ceiling = bottom(frag, top) - frag.border.bottom - frag.padding.bottom;
        if !(floor < self.end && self.end < ceiling) {
            return;
        }
        let divides = frag.children.iter().all(|c| {
            let item = ctx.arena.get(c.fragment);
            let item_top = top + c.offset.y;
            let crossed = item_top < self.end && self.end < bottom(&item, item_top);
            !crossed
                || (item.children.is_empty()
                    && item.lines.is_none()
                    && !monolithic(ctx.tree, item.node)
                    && !ctx.tree.style(item.node).column_style().avoid_inside)
        });
        if divides {
            let avoid = avoid || ctx.tree.style(frag.node).column_style().avoid_inside;
            let at = Break {
                owner: frag.node,
                ordinal: u32::MAX,
                forced: false,
            };
            let candidate = Candidate {
                pos: self.end,
                fit: self.end,
                appeal: if avoid { VIOLATES_AVOID } else { PERFECT },
                forced: false,
                at,
            };
            self.push(candidate, false);
        }
    }

    /// Gathers the break points of a box at `top` in document order, until
    /// the first whose content does not fit.
    fn scan(&mut self, frag: &Fragment, top: U, avoid: bool) -> Result<(), LayoutRefusal> {
        if self.depth >= MAX_DEPTH {
            return Err(refuse("boxes nested deeper than a cut visits"));
        }
        self.depth += 1;
        let result = self.scan_box(frag, top, avoid);
        self.depth -= 1;
        result
    }

    fn scan_box(&mut self, frag: &Fragment, top: U, avoid: bool) -> Result<(), LayoutRefusal> {
        let ctx = self.ctx;
        if let Some(lines) = frag.lines {
            // Inline pieces and atomic inlines go with the line their top is
            // on; a block beside lines is not cut.
            if frag.children.iter().any(|c| {
                let node = ctx.arena.get(c.fragment).node;
                !is_inline(ctx.tree.style(node))
            }) {
                return Err(refuse("lines beside a block across columns"));
            }
            let text = ctx.tree.text_style(frag.node);
            let [orphans, widows] = [text.orphans, text.widows].map(|n| usize::from(n.0.get()));
            let boxes = line_output::line_boxes(&ctx.arena.lines(lines));
            self.tallest = boxes.iter().fold(self.tallest, |t, &(_, h)| t.max(h));
            // A paragraph too short to keep `orphans` lines before a break
            // and `widows` after it keeps `orphans`: a break with as many
            // before it is no violation, as the pinned browser balances.
            let unsatisfiable = boxes.len() < orphans + widows;
            let first = boxes.partition_point(|&(y, _)| top + y < self.start);
            let content_top = top + frag.border.top + frag.padding.top;
            for j in first..boxes.len() {
                let (before, after) = (j - first, boxes.len() - j);
                // Before the first line the content before the break is the
                // box's own block-start edge.
                let fit = match j.checked_sub(1) {
                    Some(previous) => top + boxes[previous].0 + boxes[previous].1,
                    None => content_top,
                };
                let appeal = if j == 0 {
                    LAST_RESORT
                } else if avoid {
                    VIOLATES_AVOID
                } else if before < orphans || (after < widows && !unsatisfiable) {
                    VIOLATES_LINES
                } else {
                    PERFECT
                };
                let at = Break {
                    owner: frag.node,
                    ordinal: j as u32,
                    forced: false,
                };
                self.push(
                    Candidate {
                        pos: top + boxes[j].0,
                        fit,
                        appeal,
                        forced: false,
                        at,
                    },
                    false,
                );
                if self.done {
                    return Ok(());
                }
            }
            return Ok(());
        }
        let start = first_reaching(ctx, frag, top, self.start);
        let mut content_end = U::MIN;
        let mut previous: Option<(FragmentId, U, bool)> = None;
        for (index, c) in frag.children.iter().enumerate().skip(start) {
            if frag.node == ctx.node && !self.segment.contains(&index) {
                continue;
            }
            let child = ctx.arena.get(c.fragment);
            if !self.check(child.node, frag.node)? {
                continue;
            }
            let style = ctx.tree.style(child.node);
            let child_top = top + c.offset.y;
            let child_bottom = bottom(&child, child_top);
            // A float is beside the flow: the only break point between it
            // and the sibling before it is a forced one.
            let float = style.float != FloatSide::None;
            if let Some((id, fit, holds_content)) = previous {
                let before = edge_break(ctx, id, 1);
                let after = if float {
                    ColumnBreak::Auto
                } else {
                    edge_break(ctx, c.fragment, 0)
                };
                let forced = before == ColumnBreak::Force || after == ColumnBreak::Force;
                let margin = sides(
                    style.margin,
                    Some(frag.size.width - frag.padding.left - frag.padding.right),
                    ctx.tree.calc_table(),
                )
                .map_err(|_| refuse("margin across a break"))?;
                let avoided = avoid || before == ColumnBreak::Avoid || after == ColumnBreak::Avoid;
                let at = Break {
                    owner: frag.node,
                    ordinal: index as u32,
                    forced: false,
                };
                if forced {
                    // A forced break keeps the following margin (a negative one
                    // is not kept above the column top); the box
                    // can still move on past it, truncating it.
                    let kept = following_margin(ctx, child.clone(), margin.top)?;
                    if monolithic(ctx.tree, child.node) {
                        self.tallest = self.tallest.max(kept + child.size.height);
                    }
                    let candidate = Candidate {
                        pos: (child_top - kept).max(fit),
                        fit,
                        appeal: PERFECT,
                        forced,
                        at: Break { forced, ..at },
                    };
                    self.push(candidate, holds_content);
                }
                let appeal = if avoided && !forced {
                    VIOLATES_AVOID
                } else {
                    PERFECT
                };
                if !float {
                    // A negative margin lifts the box above the content
                    // before it: the next column starts where that ends.
                    let candidate = Candidate {
                        pos: child_top.max(fit),
                        fit,
                        appeal,
                        forced: false,
                        at,
                    };
                    self.push(candidate, holds_content);
                }
            }
            if self.done {
                return Ok(());
            }
            content_end = content_end.max(child_bottom);
            let parallel = style.display != Display::Block && !stacked(&ctx.arena, &child);
            if parallel
                && child.children.iter().any(|p| {
                    let item = ctx.arena.get(p.fragment);
                    let s = ctx.tree.style(item.node);
                    positioned(s)
                        && (s.size.iter().any(|v| v.is_percentage()) || s.establishes_columns())
                })
            {
                return Err(refuse("positioned contents of parallel column flows"));
            }
            let item_container = matches!(style.display, Display::Flex | Display::Grid);
            if parallel
                && item_container
                && !monolithic(ctx.tree, child.node)
                && child_bottom > self.start
            {
                self.slice_parallel(&child, child_top, avoid);
                if self.done {
                    return Ok(());
                }
            }
            if style.establishes_columns() {
                let direct = frag.node == ctx.node;
                let independently_sized = matches!(style.size[1], LengthValue::Px(_));
                self.nested |= !direct
                    || !independently_sized
                    || style.size[0].is_percentage()
                    || style.margin.iter().any(|v| v.is_percentage())
                    || (inner_flow(ctx.tree, child.node)
                        && ctx
                            .tree
                            .children(child.node)
                            .iter()
                            .any(|&n| positioned(ctx.tree.style(n))))
                    || (inner_flow(ctx.tree, child.node)
                        && !style.is_scroll_container()
                        && (!style.column_style().avoid_inside
                            || style.column_style().breaks.contains(&ColumnBreak::Force)));
            }
            if parallel || monolithic(ctx.tree, child.node) {
                self.tallest = self.tallest.max(child.size.height);
            } else if child_bottom > self.start {
                // Balancing takes a box that avoids breaks inside for one
                // that has none.
                if style.column_style().avoid_inside {
                    self.tallest = self.tallest.max(child.size.height);
                }
                let avoid = avoid || style.column_style().avoid_inside;
                self.scan(&child, child_top, avoid)?;
                if self.done {
                    return Ok(());
                }
            }
            if !float {
                // A resumed first child still precedes the next boundary
                // when it has zero height and both starts coincide.
                self.started |= self
                    .after
                    .is_some_and(|at| at.owner == frag.node && at.ordinal == index as u32);
                previous = Some((c.fragment, child_bottom, self.started));
            } else if let Some(p) = &mut previous {
                // A forced break before the float is offered once; the next
                // boundary is after the float.
                if edge_break(ctx, p.0, 1) == ColumnBreak::Force {
                    *p = (c.fragment, p.1, self.started);
                }
            }
        }
        // The column's end inside the box's own block size and past its
        // last child: the box divides there.
        let floor = (top + frag.border.top + frag.padding.top).max(self.start);
        let ceiling = bottom(frag, top) - frag.border.bottom - frag.padding.bottom;
        if self.end >= content_end
            && floor < self.end
            && self.end < ceiling
            && frag.node != ctx.node
        {
            let avoid = avoid || ctx.tree.style(frag.node).column_style().avoid_inside;
            let at = Break {
                owner: frag.node,
                ordinal: u32::MAX,
                forced: false,
            };
            let candidate = Candidate {
                pos: self.end,
                fit: self.end,
                appeal: if avoid { VIOLATES_AVOID } else { PERFECT },
                forced: false,
                at,
            };
            self.push(candidate, false);
        }
        Ok(())
    }
}

/// The tallest piece of the content no break enters: a monolithic box or a
/// line box. Balancing never chooses a column shorter. Refused for content
/// holding a nested multi-column container, which the browser balances
/// through and this cutter does not divide.
pub fn tallest_unbreakable(
    ctx: &StepContext<'_>,
    content: &Fragment,
    segment: std::ops::Range<usize>,
) -> Result<U, LayoutRefusal> {
    let mut cutter = Cutter {
        depth: 0,
        segment,
        ctx,
        start: Z,
        end: U::MAX,
        candidates: Vec::new(),
        done: false,
        tallest: Z,
        nested: false,
        after: None,
        started: true,
    };
    cutter.scan(content, Z, false)?;
    if cutter.nested {
        return Err(refuse("a nested multi-column container in a balanced row"));
    }
    Ok(cutter.tallest)
}

struct Pieces<'a, 'b> {
    single_row: bool,
    ctx: &'a StepContext<'b>,
    start: U,
    end: U,
    stop: Option<U>,
    stop_at: Option<Break>,
    after: Option<Break>,
    open: &'a [(NodeKey, u32)],
    next: Vec<(NodeKey, u32)>,
    inserted: Vec<FragmentId>,
    depth: u32,
    publish: bool,
    /// Whether the chosen break is a forced one.
    stop_forced: bool,
    /// The first column, which also holds what a negative margin lifts
    /// above the content's top.
    first: bool,
    /// Inside a box placed from its own top though that is above the
    /// column's start: the first column's, or one after the break that a
    /// negative margin lifts above it.
    lifted: bool,
}

impl Drop for Pieces<'_, '_> {
    fn drop(&mut self) {
        for id in self.inserted.drain(..) {
            self.ctx.arena.release(id);
        }
    }
}

impl Pieces<'_, '_> {
    /// Refuses, by name, a box placed across the column end whose division
    /// the cutter does not implement: a float, a nested multi-column
    /// container, or a flex or grid container whose items stand side by
    /// side (each a flow of its own that would resume independently). A
    /// grid row of empty items, divided at the column end, is implemented.
    fn refuse_crossing(
        &self,
        frag: &Fragment,
        style: &BoxStyle,
        continues: bool,
    ) -> Result<(), LayoutRefusal> {
        if style.float != FloatSide::None {
            return Err(refuse("a float across a column boundary"));
        }
        if inner_flow(self.ctx.tree, frag.node) && !style.is_scroll_container() {
            return Err(refuse(
                "a nested multi-column container across a column boundary",
            ));
        }
        let parallel = matches!(style.display, Display::Flex | Display::Grid)
            && !stacked(&self.ctx.arena, frag);
        let simple_flex_slice = || {
            frag.children.iter().all(|c| {
                let item = self.ctx.arena.get(c.fragment);
                item.children.is_empty()
                    && item.lines.is_none()
                    && !monolithic(self.ctx.tree, item.node)
            })
        };
        // A row of empty items may be sliced in parallel within a direct
        // block sequence. Text, floats and forced breaks in adjacent flows
        // have competing break points the unbroken row cannot propagate.
        let direct_sequence = || {
            self.ctx.tree.parent(frag.node) == Some(self.ctx.node)
                && self.ctx.tree.children(self.ctx.node).iter().all(|&node| {
                    let tree = self.ctx.tree;
                    let s = tree.style(node);
                    node == frag.node
                        || (s.display == Display::Block
                            && s.float == FloatSide::None
                            && tree.children(node).is_empty()
                            && tree.text(node).is_empty()
                            && s.column_style().breaks == [ColumnBreak::Auto; 2])
                })
        };
        if parallel
            && (!continues
                || style.display == Display::Flex && !(simple_flex_slice() && direct_sequence()))
        {
            return Err(refuse(
                "side-by-side flex or grid items across a column boundary",
            ));
        }
        Ok(())
    }

    /// A float or positioned box, whose place is not in flow order.
    fn beside(&self, c: &PlacedChild) -> bool {
        let style = self.ctx.tree.style(self.ctx.arena.get(c.fragment).node);
        style.float != FloatSide::None || positioned(style)
    }

    fn child(
        &mut self,
        c: &PlacedChild,
        (parent, index): (NodeKey, u32),
        top: U,
        parent_top: U,
    ) -> Result<Option<PlacedChild>, LayoutRefusal> {
        let frag = self.ctx.arena.get(c.fragment);
        let style = self.ctx.tree.style(frag.node);
        let absolute = positioned(style);
        if absolute
            && (parent == self.ctx.node
                || !self.publish
                || self.single_row
                    && self.ctx.tree.parent(parent) == Some(self.ctx.node)
                    && super::positioned_flow::can_place(self.ctx.tree.style(parent)))
        {
            return Ok(None);
        }
        let float = style.float != FloatSide::None;
        let bottom = bottom(&frag, top);
        // The unbroken containing block has already resolved the child's
        // insets. A fragment of that block carries the part of the child in
        // its own band. An independently laid out subtree can move whole.
        if absolute {
            let stop = self.stop.unwrap_or(U::MAX);
            if top >= stop || (top < self.start && bottom <= self.start) {
                return Ok(None);
            }
            if (top >= self.start || self.first) && bottom <= stop {
                return Ok(Some(PlacedChild {
                    fragment: c.fragment,
                    offset: point(c.offset.x, top - parent_top),
                }));
            }
            if !frag.children.is_empty()
                || frag.lines.is_some()
                || monolithic(self.ctx.tree, frag.node)
                || style.column_style().clone_decorations
            {
                return Err(refuse("positioned contents across a column boundary"));
            }
        }
        let holds_break = self
            .stop_at
            .map(|at| at.owner)
            .is_some_and(|mut owner| loop {
                if owner == frag.node {
                    break true;
                }
                if owner == self.ctx.node {
                    break false;
                }
                match self.ctx.tree.parent(owner) {
                    Some(parent) => owner = parent,
                    None => break false,
                }
            });
        let later = !absolute
            && match self.stop_at {
                Some(at) if at.owner == parent && at.ordinal != u32::MAX && !float => {
                    index >= at.ordinal
                }
                _ => self
                    .stop
                    .is_some_and(|stop| top > stop || (top == stop && !holds_break)),
            };
        let earlier = !absolute
            && match self.after {
                Some(at) if at.owner == parent && at.ordinal != u32::MAX && !float => {
                    index < at.ordinal
                }
                _ => bottom <= self.start && top < self.start && !self.first && !self.lifted,
            };
        // A box of a class the cutter cannot divide, moved whole to the
        // next column only because it crosses this one's end, is divided
        // there by the browser: refused by name.
        let pushed = later && !self.stop_forced && top >= self.start && top < self.end;
        if self.publish
            && pushed
            && bottom > self.end
            && !(style.establishes_columns() && style.column_style().avoid_inside)
        {
            self.refuse_crossing(&frag, style, false)?;
        }
        if later || earlier {
            return Ok(None);
        }
        // A box the chosen break is inside has content after it, whatever
        // its own block size.
        let continues = self.stop.is_some_and(|stop| bottom > stop) || holds_break;
        let open = self
            .open
            .iter()
            .find(|(node, _)| *node == frag.node)
            .map(|&(_, index)| index);
        // A box no break enters is placed whole in the column it starts in,
        // even where a float beside it divides at the column end.
        let whole = monolithic(self.ctx.tree, frag.node);
        let after_break = matches!(self.after, Some(at)
            if at.owner == parent && at.ordinal != u32::MAX && !float && index >= at.ordinal);
        let lifted = self.first || self.lifted || (after_break && top < self.start);
        let before_start = top < self.start && !lifted;
        if whole && before_start {
            return Ok(None);
        }
        if self.publish && bottom > self.end && top < self.end {
            self.refuse_crossing(&frag, style, continues)?;
        }
        if !before_start && (whole || !continues) && open.is_none() {
            return Ok(Some(PlacedChild {
                offset: point(c.offset.x, top - parent_top),
                fragment: c.fragment,
            }));
        }
        if self.publish
            && !(self.single_row
                && parent == self.ctx.node
                && super::positioned_flow::can_place(style))
            && frag.children.iter().any(|p| {
                let child = self.ctx.arena.get(p.fragment);
                positioned(self.ctx.tree.style(child.node))
                    && (p.offset.y < Z || p.offset.y + child.size.height > frag.size.height)
            })
        {
            return Err(refuse(
                "positioned box outside its fragmented containing block",
            ));
        }
        let piece_top = if lifted { top } else { top.max(self.start) };
        let piece_bottom = if continues {
            self.end.max(piece_top)
        } else {
            bottom
        };
        if self.publish && style.column_style().clone_decorations && (continues || open.is_some()) {
            return Err(refuse("a cloned box decoration across a column boundary"));
        }
        let index = match open {
            Some(index) => index,
            None if before_start => return Err(refuse("stale block continuation")),
            None => 0,
        };
        if self.depth >= MAX_DEPTH {
            return Err(refuse("boxes nested deeper than a cut visits"));
        }
        self.depth += 1;
        let mut children = Vec::new();
        let first = if lifted {
            0
        } else {
            first_reaching(self.ctx, &frag, top, self.start)
        };
        let outer = std::mem::replace(&mut self.lifted, lifted);
        for (i, grandchild) in frag.children.iter().enumerate().skip(first) {
            let top = top + grandchild.offset.y;
            if self.stop.is_some_and(|stop| top > stop) && !self.beside(grandchild) {
                break;
            }
            match self.child(grandchild, (frag.node, i as u32), top, piece_top) {
                Ok(Some(placed)) => children.push(placed),
                Ok(None) => (),
                Err(refusal) => {
                    self.depth -= 1;
                    self.lifted = outer;
                    return Err(refusal);
                }
            }
        }
        self.depth -= 1;
        self.lifted = outer;
        let lines = frag.lines.map(|lines| {
            let bytes = line_output::cut_lines(
                &self.ctx.arena.lines(lines),
                self.start - top,
                self.stop.map_or(U::MAX, |stop| stop - top),
                top - piece_top,
            );
            self.ctx.arena.intern_lines(bytes)
        });
        // A continuing piece reaches the column end, or the end of a line
        // or a box no break enters that it holds, if that is lower.
        let cut = lines.map(|id| self.ctx.arena.lines(id));
        let line_ends = cut.iter().flat_map(|bytes| line_output::line_boxes(bytes));
        let held = children
            .iter()
            .map(|p| p.offset.y + self.ctx.arena.get(p.fragment).size.height)
            .chain(line_ends.map(|(y, h)| y + h))
            .max()
            .map_or(piece_top, |end| piece_top + end);
        let piece_bottom = if continues {
            piece_bottom.max(held)
        } else {
            piece_bottom
        };
        let size = LayoutSize {
            width: frag.size.width,
            height: piece_bottom - piece_top,
        };
        // The piece's overflow is its own border box, the lines it holds
        // and its pieces' overflow: not the whole box's.
        let mut overflow = LayoutRect {
            width: size.width,
            height: size.height,
            ..LayoutRect::default()
        };
        if let Some(bytes) = &cut {
            let boxes = line_output::line_boxes(bytes);
            for ((x, used), (y, h)) in line_output::line_inline_extents(bytes)
                .into_iter()
                .zip(boxes)
            {
                let line = LayoutRect {
                    x,
                    y,
                    width: used,
                    height: h,
                };
                overflow = union(overflow, line);
            }
        }
        for placed in &children {
            let child = self.ctx.arena.get(placed.fragment);
            let rect = child.overflow_for_parent(self.ctx.tree.style(child.node));
            overflow = union(
                overflow,
                LayoutRect {
                    x: rect.x + placed.offset.x,
                    y: rect.y + placed.offset.y,
                    ..rect
                },
            );
        }
        let mut border = frag.border;
        let mut padding = frag.padding;
        if index > 0 {
            (border.top, padding.top) = (Z, Z);
        }
        if continues {
            (border.bottom, padding.bottom) = (Z, Z);
            self.next.push((frag.node, index + 1));
        }
        let id = self.ctx.arena.insert(Fragment {
            index,
            size,
            children: children.into(),
            lines,
            overflow,
            border,
            padding,
            baselines: Baselines::default(),
            break_token: None,
            scroll: None,
            ..(*frag).clone()
        });
        if let Some(lines) = lines {
            self.ctx.arena.release_lines(lines);
        }
        self.inserted.push(id);
        Ok(Some(PlacedChild {
            offset: point(c.offset.x, piece_top - parent_top),
            fragment: id,
        }))
    }
}

pub(super) fn union(a: LayoutRect, b: LayoutRect) -> LayoutRect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    LayoutRect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

/// Cuts a column from the top-level children in `segment` only.
///
/// `publish` is set for the cut a layout publishes; a balancing probe
/// leaves it clear, so content refused only where it is cut across is
/// judged at the height actually used.
pub fn column_in(
    ctx: &StepContext<'_>,
    content: &Fragment,
    resume: &Resume,
    limit: U,
    segment: std::ops::Range<usize>,
    publish: bool,
) -> Result<Column, LayoutRefusal> {
    let start = resume.start;
    let end = start + limit;
    let mut cutter = Cutter {
        depth: 0,
        segment: segment.clone(),
        ctx,
        start,
        end,
        candidates: Vec::new(),
        done: false,
        tallest: Z,
        nested: false,
        after: resume.after,
        started: resume.after.is_none(),
    };
    cutter.scan(content, Z, false)?;
    let content_end = content
        .children
        .iter()
        .enumerate()
        .filter(|(i, _)| segment.contains(i))
        .map(|(_, c)| (ctx.arena.get(c.fragment), c.offset.y))
        .filter(|(f, _)| !positioned(ctx.tree.style(f.node)))
        .map(|(f, top)| bottom(&f, top))
        .max()
        .unwrap_or(Z)
        .max(content.lines.map_or(Z, |lines| {
            line_output::line_boxes(&ctx.arena.lines(lines))
                .last()
                .map_or(Z, |&(y, h)| y + h)
        }));
    let fitting = || {
        cutter
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.fit <= end)
    };
    let chosen = if let Some((i, forced)) = fitting().find(|(_, c)| c.forced) {
        Some((i, *forced))
    } else if content_end <= end {
        None
    } else {
        fitting()
            .max_by_key(|(i, c)| (c.appeal, c.pos, *i))
            .map(|(i, c)| (i, *c))
            .or_else(|| {
                cutter.candidates.first().map(|c| {
                    let c = Candidate {
                        appeal: LAST_RESORT,
                        ..*c
                    };
                    (0, c)
                })
            })
    };
    // How much taller the column had to be to reach the next point no worse
    // than the chosen one, or the content's end.
    let shortage = chosen.filter(|(_, c)| !c.forced).map(|(i, c)| {
        let next = cutter.candidates[i + 1..]
            .iter()
            .find(|n| n.appeal >= c.appeal && n.fit > end)
            .map_or(content_end, |n| n.fit);
        (next - end).max(U::from_raw(1))
    });
    // Balancing stretches past a broken break-avoidance rule, not past a
    // line rule, as the pinned browser does.
    let violates = chosen.is_some_and(|(_, c)| !c.forced && c.appeal == VIOLATES_AVOID);
    // Balancing grows a column whose break violates a rule until it reaches
    // the next perfect point, or the content's end.
    let shortage = match chosen {
        Some((i, _)) if violates => {
            let next = cutter.candidates[i + 1..]
                .iter()
                .find(|n| n.appeal == PERFECT && n.fit > end)
                .map_or(content_end, |n| n.fit);
            Some((next - end).max(U::from_raw(1)))
        }
        _ => shortage,
    };
    let reach = cutter
        .candidates
        .iter()
        .map(|c| c.pos.max(c.fit))
        .fold(end, U::max);
    let chosen = chosen.map(|(_, c)| c);
    let stop = chosen.map(|c| c.pos);
    let mut pieces = Pieces {
        single_row: segment.start == 0 && segment.end == content.children.len(),
        ctx,
        start,
        end,
        stop,
        stop_at: chosen.map(|c| c.at),
        stop_forced: chosen.is_some_and(|c| c.forced),
        after: resume.after,
        open: &resume.open,
        next: Vec::new(),
        inserted: Vec::new(),
        depth: 0,
        publish,
        first: resume.after.is_none() && resume.open.is_empty() && start == Z,
        lifted: false,
    };
    let mut children = Vec::new();
    let first = if pieces.first {
        0
    } else {
        first_reaching(ctx, content, Z, start)
    };
    for (i, c) in content.children.iter().enumerate().skip(first) {
        if !segment.contains(&i) {
            continue;
        }
        if stop.is_some_and(|stop| c.offset.y > stop) && !pieces.beside(c) {
            break;
        }
        if let Some(placed) = pieces.child(c, (content.node, i as u32), c.offset.y, start)? {
            children.push(placed);
        }
    }
    Ok(Column {
        children,
        next: chosen.map(|chosen| Resume {
            column: resume.column + 1,
            start: chosen.pos,
            after: Some(chosen.at),
            open: std::mem::take(&mut pieces.next),
        }),
        inserted: std::mem::take(&mut pieces.inserted),
        shortage,
        violates,
        reach,
    })
}
