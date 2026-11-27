use crate::document::{viewport, Node, VIEWPORT};
use crate::geometry::{Frame, Frames};
use exact_layout::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// What the engine made of a document. Only the solver's own execution can
/// trap; a failure of tree construction, shaping delivery, projection or the
/// harness's slice budget is the instrument's, and `read` returns it as an
/// error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    Frames(Frames),
    /// The engine emitted this many fragments for one authored box.
    Fragments {
        node: usize,
        count: usize,
    },
    Refused(String),
    Trapped(String),
}

/// Slices of 4,096 steps the harness allows one layout.
const SLICES: usize = 4096;

/// Seeded failures the tests drive through the real reading path.
#[derive(Default)]
pub(crate) struct Seeds {
    /// Font metrics in place of the pinned face's.
    pub metrics: Option<fn(f32) -> FontMetrics>,
    /// A block solver that panics on its first step.
    pub panicking_solver: bool,
    pub slices: Option<usize>,
    /// Moves every emitted authored fragment before projection.
    pub shift: [i32; 2],
    /// Emits a copy of the root's fragment for this authored box.
    pub extra_fragment: Option<usize>,
}

pub fn read(document: &Node) -> Result<Reading, String> {
    read_seeded(document, &Seeds::default())
}

pub(crate) fn read_seeded(document: &Node, seeds: &Seeds) -> Result<Reading, String> {
    let (tree, root, count) = build(document)?;
    let metrics = seeds.metrics.unwrap_or(face_metrics);
    let panicking = seeds.panicking_solver;
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_flex::register_flex(&mut registry);
    exact_layout_grid::register_grid(&mut registry);
    let registry = registry.with_configured_factory(move |question| {
        (question.solver == Solver::Block).then(|| {
            if panicking {
                return Ok(Box::new(Panicking) as Box<dyn SolverFrame>);
            }
            let frame = exact_layout_block::BlockFrame::new(&question.kind)
                .with_font_services(Box::new(Ahem { metrics }));
            Ok(Box::new(frame) as Box<dyn SolverFrame>)
        })
    });
    let mut job = LayoutJob::new(1, 1, tree, registry);
    let accepted = match solve(&mut job, root, seeds.slices.unwrap_or(SLICES))? {
        Solved::Done(fragment) => fragment,
        Solved::Refused(reason) => return Ok(Reading::Refused(format!("{reason:?}"))),
        Solved::Trapped(reason) => return Ok(Reading::Trapped(reason)),
    };
    let mut emitted = collect(&job, accepted)?;
    for fragment in &mut emitted {
        fragment.origin[0] += seeds.shift[0];
        fragment.origin[1] += seeds.shift[1];
    }
    if let Some(index) = seeds.extra_fragment {
        let copy = Emitted {
            index,
            ..emitted
                .first()
                .ok_or("no authored fragment to copy")?
                .clone()
        };
        emitted.push(copy);
    }
    project(&emitted, count)
}

fn insert(
    node: &Node,
    tree: &mut SimpleTree,
    parent: NodeKey,
    count: &mut usize,
) -> Result<(), String> {
    let (style, text_style) = node.computed(
        tree.style(parent).writing.direction,
        tree.text_style(parent),
    );
    let key = tree.insert(Some(parent), style);
    *count += 1;
    if key.index as usize != *count {
        return Err(format!(
            "authored box {} has tree key {}",
            *count - 1,
            key.index
        ));
    }
    tree.set_text_style(key, text_style);
    if !node.text.is_empty() {
        tree.set_text(key, node.text.clone());
    }
    for child in &node.children {
        insert(child, tree, key, count)?;
    }
    Ok(())
}

/// The tree: the 800 × 600 shell at key 0, then the authored boxes in preorder.
fn build(document: &Node) -> Result<(SimpleTree, NodeKey, usize), String> {
    let mut tree = SimpleTree::default();
    let (style, text) = viewport().computed(Direction::Ltr, &TextStyle::default());
    let root = tree.insert(None, style);
    tree.set_text_style(root, text);
    let mut count = 0;
    insert(document, &mut tree, root, &mut count)?;
    Ok((tree, root, count))
}

enum Solved {
    Done(FragmentId),
    Refused(LayoutRefusal),
    Trapped(String),
}

fn panic_text(reason: Box<dyn std::any::Any + Send>) -> String {
    reason
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| reason.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic")
        .replace(['\r', '\n', '\t'], " ")
}

fn solve(job: &mut LayoutJob, root: NodeKey, slices: usize) -> Result<Solved, String> {
    let available =
        VIEWPORT.map(|px| Available::Definite(LayoutUnit::from_raw(i32::from(px) * 64)));
    let space = ConstraintSpace::root(available, EnvRevision(1));
    match catch_unwind(AssertUnwindSafe(|| job.start(root, space, Solver::Block))) {
        Err(reason) => return Ok(Solved::Trapped(panic_text(reason))),
        Ok(Err(reason)) => return Ok(Solved::Refused(reason)),
        Ok(Ok(_)) => (),
    }
    for _ in 0..slices {
        let poll = match catch_unwind(AssertUnwindSafe(|| job.step(&mut Budget::new(4096)))) {
            Err(reason) => return Ok(Solved::Trapped(panic_text(reason))),
            Ok(poll) => poll,
        };
        match poll {
            Poll::Done(accepted) => return Ok(Solved::Done(accepted.root)),
            Poll::Refused(reason) => return Ok(Solved::Refused(reason)),
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let run = shape(&input.request())?;
                    job.deliver_shaping(ticket, Ok(run))
                        .map_err(|e| format!("the job refused its own shaping reply: {e:?}"))?;
                }
            }
        }
    }
    Err(format!(
        "the harness's budget of {slices} slices ended before the layout did"
    ))
}

/// One fragment the engine emitted for an authored box, in page coordinates.
#[derive(Clone, Debug)]
struct Emitted {
    index: usize,
    origin: [i32; 2],
    size: [i32; 2],
    /// Top, right, bottom, left.
    border: [i32; 4],
    /// The fragment's overflow: its border box united with its content.
    overflow: [i32; 4],
    /// The union of the children's contributions and the line boxes, before
    /// any border box: left, top, right, bottom.
    content: Option<[i32; 4]>,
    leftward: bool,
    upward: bool,
}

/// The directions toward which the box's scrolling area extends past its
/// padding box. The pinned browser follows `direction` alone for a box that
/// is not a scroll container and always extends down; a flex scroll
/// container's reversed main or cross axis turns its axis around (the
/// browser's reversed-axis controls measure each case).
pub(crate) fn overflow_directions(style: &BoxStyle) -> (bool, bool) {
    let rtl = style.writing.direction == Direction::Rtl;
    let scroll_container = style
        .overflow
        .iter()
        .any(|o| !matches!(o, Overflow::Visible | Overflow::Clip));
    let flex = matches!(style.display, Display::Flex | Display::InlineFlex);
    if !(scroll_container && flex) {
        return (rtl, false);
    }
    let row = matches!(
        style.flex_direction,
        FlexDirection::Row | FlexDirection::RowReverse
    );
    let main = matches!(
        style.flex_direction,
        FlexDirection::RowReverse | FlexDirection::ColumnReverse
    );
    let cross = style.flex_wrap == FlexWrap::WrapReverse;
    (
        rtl ^ (row && main) ^ (!row && cross),
        (!row && main) ^ (row && cross),
    )
}

fn rect(r: LayoutRect) -> [i32; 4] {
    [r.x.raw(), r.y.raw(), r.width.raw(), r.height.raw()]
}

fn collect(job: &LayoutJob, root: FragmentId) -> Result<Vec<Emitted>, String> {
    let tree = job.tree();
    let mut emitted = Vec::new();
    let mut stack = vec![(root, [0, 0])];
    while let Some((id, [x, y])) = stack.pop() {
        let f = job.arena().get(id);
        let mut content: Option<[i32; 4]> = None;
        for child in f.children.iter() {
            let c = job.arena().get(child.fragment);
            let [cx, cy, cw, ch] = rect(c.overflow_for_parent(tree.style(c.node)));
            let r = [
                child.offset.x.raw() + cx,
                child.offset.y.raw() + cy,
                child.offset.x.raw() + cx + cw,
                child.offset.y.raw() + cy + ch,
            ];
            content = Some(content.map_or(r, |u| {
                [
                    u[0].min(r[0]),
                    u[1].min(r[1]),
                    u[2].max(r[2]),
                    u[3].max(r[3]),
                ]
            }));
            stack.push((
                child.fragment,
                [x + child.offset.x.raw(), y + child.offset.y.raw()],
            ));
        }
        if let Some(lines) = f.lines {
            if let Some(r) = line_extent(&job.arena().lines(lines))
                .map_err(|e| format!("box {}: {e}", f.node.index))?
            {
                content = Some(content.map_or(r, |u| {
                    [
                        u[0].min(r[0]),
                        u[1].min(r[1]),
                        u[2].max(r[2]),
                        u[3].max(r[3]),
                    ]
                }));
            }
        }
        let Some(index) = (f.node.index as usize).checked_sub(1) else {
            continue;
        };
        let (leftward, upward) = overflow_directions(tree.style(f.node));
        let b = f.border;
        emitted.push(Emitted {
            index,
            origin: [x, y],
            size: [f.size.width.raw(), f.size.height.raw()],
            border: [b.top.raw(), b.right.raw(), b.bottom.raw(), b.left.raw()],
            overflow: rect(f.overflow),
            content,
            leftward,
            upward,
        });
    }
    Ok(emitted)
}

/// The browser's whole-pixel scroll extent for an extent in sixty-fourths:
/// the pinned browser rounds half up, whatever the box's position (its
/// controls just below, at and just above a half pixel).
pub fn browser_pixels(units: i32) -> i32 {
    (units + 32).div_euclid(64)
}

/// The scrolling area's extent on one axis, in sixty-fourths: from the padding
/// edge at the start of the overflow direction to the farthest content edge.
/// The fragment's overflow is united with its border box, so an end that lies
/// within the end border is read from the children and line boxes.
fn axis_extent(
    reversed: bool,
    size: i32,
    [start_border, end_border]: [i32; 2],
    [overflow_start, overflow_end]: [i32; 2],
    content: Option<(i32, i32)>,
) -> i32 {
    if reversed {
        let start = if overflow_start < 0 {
            overflow_start
        } else {
            content.map_or(start_border, |(low, _)| low.clamp(0, start_border))
        };
        size - end_border - start
    } else {
        let end = if overflow_end > size {
            overflow_end
        } else {
            content.map_or(size - end_border, |(_, high)| {
                high.clamp(size - end_border, size)
            })
        };
        end - start_border
    }
}

/// The union of a fragment's line boxes: each line's inline start and used
/// width, and its block offset and height, read from the block solver's line
/// records. A record that does not parse to the end fails the instrument.
fn line_extent(bytes: &[u8]) -> Result<Option<[i32; 4]>, String> {
    struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        fn take(&mut self, n: usize) -> Result<&[u8], String> {
            if self.0.len() < n {
                return Err("the line records end early; their format has changed".into());
            }
            let (head, rest) = self.0.split_at(n);
            self.0 = rest;
            Ok(head)
        }
        fn int(&mut self) -> Result<i32, String> {
            Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
        }
        fn count(&mut self) -> Result<usize, String> {
            Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()) as usize)
        }
    }
    let mut reader = Reader(bytes);
    let mut union: Option<[i32; 4]> = None;
    while !reader.0.is_empty() {
        reader.take(32)?;
        let [x, y, height, _baseline, used] = [
            reader.int()?,
            reader.int()?,
            reader.int()?,
            reader.int()?,
            reader.int()?,
        ];
        reader.take(1)?;
        let glyphs = reader.count()?;
        reader.take(glyphs.saturating_mul(48))?;
        let atomics = reader.count()?;
        reader.take(atomics.saturating_mul(40))?;
        let r = [x, y, x + used, y + height];
        union = Some(union.map_or(r, |u| {
            [
                u[0].min(r[0]),
                u[1].min(r[1]),
                u[2].max(r[2]),
                u[3].max(r[3]),
            ]
        }));
    }
    Ok(union)
}

fn scroll_extent(e: &Emitted) -> [i32; 2] {
    let [top, right, bottom, left] = e.border;
    let [ox, oy, ow, oh] = e.overflow;
    let x = axis_extent(
        e.leftward,
        e.size[0],
        [left, right],
        [ox, ox + ow],
        e.content.map(|c| (c[0], c[2])),
    );
    let y = axis_extent(
        e.upward,
        e.size[1],
        [top, bottom],
        [oy, oy + oh],
        e.content.map(|c| (c[1], c[3])),
    );
    [x, y].map(browser_pixels)
}

/// Presence comes from the fragments the engine emitted: a box with none is
/// absent, whatever its style says.
fn project(emitted: &[Emitted], count: usize) -> Result<Reading, String> {
    let mut frames: Frames = vec![None; count];
    let mut fragments = vec![0; count];
    for e in emitted {
        let slot = frames
            .get_mut(e.index)
            .ok_or_else(|| format!("a fragment names box {} of {count}", e.index))?;
        fragments[e.index] += 1;
        *slot = Some(Frame {
            rect: [e.origin[0], e.origin[1], e.size[0], e.size[1]],
            scroll: scroll_extent(e),
        });
    }
    if let Some(node) = fragments.iter().position(|&n| n > 1) {
        return Ok(Reading::Fragments {
            node,
            count: fragments[node],
        });
    }
    Ok(Reading::Frames(frames))
}

struct Panicking;

impl SolverFrame for Panicking {
    fn step(&mut self, _: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
        panic!("seeded solver panic")
    }
}

fn shape(request: &ShapeRequest<'_>) -> Result<ShapedRun, String> {
    if !request.paragraph.is_ascii() {
        return Err("the corpus shapes only single-em ASCII glyphs".into());
    }
    Ok(DeterministicShaper {
        em: request.font.size(),
    }
    .shape(request))
}

struct Ahem {
    metrics: fn(f32) -> FontMetrics,
}

/// The pinned Ahem face: ascent 800 and descent 200 of 1,000 units, no line
/// gap. The browser's font backend rounds each to a whole pixel at the used
/// size (its baseline control measures this at every size the generator
/// uses), so both are handed over as those whole pixels, which `f32` holds
/// exactly and which sum to the em.
fn face_metrics(em: f32) -> FontMetrics {
    let ascent = (0.8 * f64::from(em)).round() as f32;
    let descent = (0.2 * f64::from(em)).round() as f32;
    FontMetrics {
        ascent,
        descent,
        line_gap: 0.,
        x_height: ascent,
        alphabetic_baseline: 0.,
        ideographic_baseline: -descent,
        hanging_baseline: ascent,
    }
}

impl Shaper for Ahem {
    fn shape(&mut self, request: &ShapeRequest<'_>) -> ShapedRun {
        DeterministicShaper {
            em: request.font.size(),
        }
        .shape(request)
    }

    fn metrics(&mut self, font: FontId) -> FontMetrics {
        (self.metrics)(font.size())
    }

    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(std::ops::Range<usize>, FontId)> {
        DeterministicShaper::default().fallback(text, style, lang)
    }

    fn word_boundaries(&mut self, _: &str, _: Lang) -> Option<Segmentation> {
        None
    }

    fn capabilities(&self) -> ShaperCapabilities {
        DeterministicShaper::default().capabilities()
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
