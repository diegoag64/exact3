//! What a host does with a job, the same in every world: a job that lays out, is
//! written, cancelled and dropped; one whose shaping replies fail; one that is laid out
//! and read; and a job kept across turns, each kind of edit made in a turn that is
//! flushed and rolled back, abandoned half way through its flush, and flushed and
//! committed. Every call is one bracket of the counter.
use super::worlds::{leaf, sized, World};
use super::{Call, Trace};
use exact_layout::*;
use std::cell::Cell;
use std::rc::Rc;

fn solvers() -> SolverRegistry {
    let mut r = SolverRegistry::new(exact_layout_block::block_factory);
    exact_layout_flex::register_flex(&mut r);
    exact_layout_grid::register_grid(&mut r);
    exact_layout_columns::register_columns(&mut r);
    r.register_measured_leaves();
    r
}

/// The frame the current poll stepped last, by its solver and its question.
#[derive(Default)]
struct Seen(Cell<Option<&'static str>>);

/// Names the frame a poll steps, and is that frame in everything else.
struct Named {
    inner: Box<dyn SolverFrame>,
    name: &'static str,
    seen: Rc<Seen>,
}
impl SolverFrame for Named {
    fn finished_children(&self, run: CompletedChildren<'_>) {
        self.inner.finished_children(run)
    }
    fn resume(&mut self, saved: &SavedChildren<'_>) -> bool {
        self.inner.resume(saved)
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        self.seen.0.set(Some(self.name));
        self.inner.step(ctx, budget)
    }
}

fn frame_name(solver: Solver, kind: &QuestionKind) -> &'static str {
    let names = match solver {
        Solver::Block => ["block.layout", "block.measure", "block.intrinsic"],
        Solver::Flex => ["flex.layout", "flex.measure", "flex.intrinsic"],
        Solver::Grid => ["grid.layout", "grid.measure", "grid.intrinsic"],
        Solver::Columns => ["columns.layout", "columns.measure", "columns.intrinsic"],
        _ => ["other.layout", "other.measure", "other.intrinsic"],
    };
    match kind {
        QuestionKind::Layout(_) => names[0],
        QuestionKind::Measure(_) => names[1],
        QuestionKind::Intrinsic(_) => names[2],
    }
}

/// A host's font services, whose fallback answers with a face for each character: a
/// run each, alternately of two faces. A block frame calls it inside a poll.
struct Fallback;
impl Shaper for Fallback {
    fn shape(&mut self, request: &ShapeRequest<'_>) -> ShapedRun {
        DeterministicShaper::default().shape(request)
    }
    fn metrics(&mut self, font: FontId) -> FontMetrics {
        DeterministicShaper::default().metrics(font)
    }
    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        _: Lang,
    ) -> Vec<(std::ops::Range<usize>, FontId)> {
        let face = |at: usize| FontId(at as u32 % 2).at_size(style.size);
        let runs = text.char_indices();
        runs.map(|(at, ch)| (at..at + ch.len_utf8(), face(at)))
            .collect()
    }
    fn word_boundaries(&mut self, _: &str, _: Lang) -> Option<Segmentation> {
        None
    }
    fn capabilities(&self) -> ShaperCapabilities {
        DeterministicShaper::default().capabilities()
    }
}

/// Every solver, each frame wrapped to name itself when stepped: a poll's reading says
/// which frame it stepped, or that it stepped none (the receipt's diff, a batch being
/// posted, queued writes being applied, reclamation). A measured leaf's frame is the
/// job's own and is not named. With `fallback`, a block frame has the host's font
/// services.
fn registry(fallback: bool) -> (SolverRegistry, Rc<Seen>) {
    let seen = Rc::new(Seen::default());
    let (inner, named) = (solvers(), seen.clone());
    let registry = solvers().with_configured_factory(move |q| {
        let name = frame_name(q.solver, &q.kind);
        let frame = if fallback && q.solver == Solver::Block {
            let block = exact_layout_block::BlockFrame::new(&q.kind);
            Ok(Box::new(block.with_font_services(Box::new(Fallback))) as Box<dyn SolverFrame>)
        } else {
            (inner.factory(q.solver))(q.node, &q.kind)
        };
        Some(frame.map(|frame| {
            let seen = named.clone();
            Box::new(Named {
                inner: frame,
                name,
                seen,
            }) as Box<dyn SolverFrame>
        }))
    });
    (registry, seen)
}

impl Seen {
    /// Names the bracket just read by the frame it stepped.
    fn name(&self, t: &mut Trace) {
        t.detail(self.0.take().unwrap_or("no frame"));
    }
}

pub fn space(width: i32) -> ConstraintSpace {
    ConstraintSpace::root(
        [
            Available::Definite(LayoutUnit::from_raw(width * 64)),
            Available::MaxContent,
        ],
        EnvRevision(1),
    )
}

/// The polls one layout is given at most: a job that never answers ends its script.
const POLLS: usize = 20_000_000;

/// How a layout's polls ended, with the polls taken where it was accepted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    Done(usize),
    Refused,
    /// The polls allowed were spent.
    Stopped,
    /// The job cancelled it: a batch was posted with writes queued.
    Cancelled,
}

/// Polls the layout in flight a unit a poll, for `limit` polls at most, answering each
/// batch with shaped runs, or with failures where `fail` is set.
fn polls(job: &mut LayoutJob, seen: &Seen, t: &mut Trace, limit: usize, fail: bool) -> Ended {
    let (step, delivery) = match fail {
        true => (Call::StepUnshaped, Call::ReplyFailed),
        false => (Call::Step, Call::Reply),
    };
    for taken in 1..=limit.min(POLLS) {
        let poll = t.read(step, || job.step(&mut Budget::new(1)));
        seen.name(t);
        match poll {
            Poll::Done(_) => return Ended::Done(taken),
            Poll::Refused(_) => return Ended::Refused,
            Poll::Yielded => {}
            Poll::NeedsShaping(batch) => {
                let mut stale = false;
                for (ticket, input) in batch.requests {
                    let reply = if fail {
                        Err(ShapeFailure::Unavailable)
                    } else {
                        Ok(DeterministicShaper::default().shape(&input.request()))
                    };
                    stale |= t
                        .read(delivery, || job.deliver_shaping(ticket, reply))
                        .is_err();
                }
                if stale {
                    return Ended::Cancelled;
                }
            }
        }
    }
    Ended::Stopped
}

fn layout(
    job: &mut LayoutJob,
    (root, solver, seen): (NodeKey, Solver, &Seen),
    width: i32,
    t: &mut Trace,
    limit: usize,
) -> Ended {
    match t.read(Call::Start, || job.start(root, space(width), solver)) {
        Ok(()) => polls(job, seen, t, limit, false),
        Err(_) => Ended::Refused,
    }
}

/// With no layout in flight, asks the job for one release and then polls it, until a
/// release finds nothing left. A poll of an idle job releases 256 times what the one
/// call does, so most of what is released here is released by the polls.
fn reclaim(job: &mut LayoutJob, t: &mut Trace) {
    while t.read(Call::Release, || job.drain_releases(1)) != 0 {
        t.read(Call::Step, || job.step(&mut Budget::new(1)));
        t.detail("idle");
    }
}

/// With no layout in flight, asks the job for one release at a time until nothing is
/// left: every release is a call of its own.
fn release(job: &mut LayoutJob, t: &mut Trace) {
    while t.read(Call::Release, || job.drain_releases(1)) != 0 {}
}

/// The lines of the accepted layout's longest list of them.
fn longest_lines(job: &LayoutJob) -> Option<Vec<LineRecord>> {
    let arena = job.arena();
    let mut fragments = vec![job.accepted_root()?];
    let mut longest: Option<Rc<Vec<LineRecord>>> = None;
    while let Some(id) = fragments.pop() {
        let fragment = arena.get(id);
        if let Some(lines) = fragment.lines.map(|id| arena.lines(id)) {
            if longest.as_ref().is_none_or(|l| l.len() < lines.len()) {
                longest = Some(lines);
            }
        }
        fragments.extend(fragment.children.iter().map(|child| child.fragment));
    }
    longest.map(|lines| lines.to_vec())
}

/// What a host reads of an accepted layout: the accessors, the two projections, the
/// job written out, and a list of lines offered to the arena again.
fn reads<O: std::borrow::Borrow<LayoutReleases>>(
    job: &mut LiveJob<SimpleTree, O>,
    target: NodeKey,
    t: &mut Trace,
) {
    t.read(Call::Accessors, || std::ptr::from_ref(job.releases()));
    t.read(Call::Accessors, || job.arena().fragment_count());
    t.read(Call::Accessors, || job.tree().contains(target));
    t.read(Call::Accessors, || job.accepted_root());
    t.read(Call::Accessors, || job.consecutive_cancellations());
    t.read(Call::Accessors, || job.queued_writes());
    t.read(Call::Accessors, || job.accepted_fragment(target));
    t.read(Call::Accessors, || job.accepted_child_layout(target));
    let plain = |_| PaintStyle {
        z_index: None,
        isolates: false,
    };
    let _ = t.read(Call::PaintOrder, || job.paint_order(plain));
    let viewport = LayoutSize {
        width: LayoutUnit::from_raw(390 * 64),
        height: LayoutUnit::from_raw(844 * 64),
    };
    let _ = t.read(Call::Sticky, || {
        job.sticky_constraints(viewport, LayoutPoint::default())
    });
    t.read(Call::StateText, || job.state_text());
    match longest_lines(job) {
        Some(lines) => {
            let id = t.read(Call::InternLines, || job.arena().intern_lines(lines));
            job.arena().release_lines(id);
        }
        None => t.skip(&[Call::InternLines], "the accepted layout holds no lines"),
    }
}

/// A job that lays out the first root and is then read, each read a call.
pub fn read(world: World, t: &mut Trace) {
    let (root, target) = (world.roots[0], world.edits[0]);
    let (registry, seen) = registry(world.fallback);
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, world.tree, registry);
    let at = (root, world.solver, &*seen);
    match layout(&mut job, at, 390, &mut Trace::unread(), usize::MAX) {
        Ended::Done(_) => reads(&mut job, target, t),
        _ => t.skip(&Call::READS, "the world's layout is refused"),
    }
}

/// A job that lays out the first root twice with a write between, is cancelled part
/// of the way through eight more layouts, takes the world's queue of writes behind
/// another, and is dropped half way through a last one.
pub fn plain(world: World, t: &mut Trace) {
    let (root, target, queued) = (world.roots[0], world.edits[0], world.queued);
    let (registry, seen) = registry(world.fallback);
    let at = (root, world.solver, &*seen);
    let owner = t.read(Call::Owner, LayoutReleases::default);
    let mut job = t.read(Call::Job, || owner.job(1, 1, world.tree, registry));
    layout(&mut job, at, 390, t, usize::MAX);
    reclaim(&mut job, t);
    let _ = t.read(Call::Write, || job.write(move |tree| tree.touch(target)));
    let whole = match layout(&mut job, at, 430, t, usize::MAX) {
        Ended::Done(polls) => polls,
        _ => 2,
    };
    reclaim(&mut job, t);
    // Cancelled at each eighth of its polls and at nine tenths of them: what a frame
    // holds at that point is released by the calls that follow, a release a call after
    // the second and the sixth eighth and by the polls after the others.
    let parts = (1..8)
        .map(|eighth| whole * eighth / 8)
        .chain([whole * 9 / 10]);
    for (width, part) in (410..).zip(parts) {
        layout(&mut job, at, width, t, part.max(1));
        t.read(Call::Cancel, || job.cancel());
        match width {
            411 | 415 => release(&mut job, t),
            _ => reclaim(&mut job, t),
        }
    }
    // After two cancellations with no layout accepted between, a write waits behind
    // the layout in flight.
    for width in [395, 396] {
        layout(&mut job, at, width, t, 1);
        t.read(Call::Cancel, || job.cancel());
    }
    let mut in_flight = layout(&mut job, at, 397, t, 1) == Ended::Stopped;
    for _ in 0..queued {
        let _ = t.read(Call::Write, || job.write(move |tree| tree.touch(target)));
    }
    t.queued = job.queued_writes();
    // The host polls, and starts a layout whenever none is in flight, until one is
    // accepted with the queue empty.
    for _ in 0..queued + 8 {
        if !in_flight && layout(&mut job, at, 397, t, 0) == Ended::Refused {
            break;
        }
        in_flight = false;
        match polls(&mut job, &seen, t, usize::MAX, false) {
            Ended::Done(_) if job.queued_writes() == 0 => break,
            Ended::Refused => break,
            _ => {}
        }
    }
    reclaim(&mut job, t);
    layout(&mut job, at, 405, t, (whole / 2).max(1));
    t.read(Call::Drop, || drop(job));
    while !t.read(Call::OwnerStep, || owner.step(&mut Budget::new(1))) {}
    t.read(Call::OwnerDrop, || drop(owner));
}

/// A job whose every shaping reply is a failure: the paragraph is laid out from runs
/// the job makes itself.
pub fn failed(world: World, t: &mut Trace) {
    let (registry, seen) = registry(world.fallback);
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, world.tree, registry);
    let (root, solver) = (world.roots[0], world.solver);
    if t.read(Call::Start, || job.start(root, space(390), solver))
        .is_ok()
    {
        polls(&mut job, &seen, t, usize::MAX, true);
    }
    t.read(Call::Drop, || drop(job));
    while !t.read(Call::OwnerStep, || owner.step(&mut Budget::new(1))) {}
    t.read(Call::OwnerDrop, || drop(owner));
}

/// The edit a kept job's turn makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// None: the first layout is the turn read.
    First,
    SetStyle,
    SetSharedStyle,
    SetText,
    SetLeaf,
    Insert,
    InsertShared,
    Reparent,
    Remove,
    MarkDirty,
    InternCalc,
}
impl Kind {
    pub const ALL: [(Kind, &'static str); 11] = [
        (Kind::First, "kept:first-layout"),
        (Kind::SetStyle, "kept:txn_set_style"),
        (Kind::SetSharedStyle, "kept:txn_set_shared_style"),
        (Kind::SetText, "kept:txn_set_text"),
        (Kind::SetLeaf, "kept:txn_set_leaf"),
        (Kind::Insert, "kept:txn_insert"),
        (Kind::InsertShared, "kept:txn_insert_shared"),
        (Kind::Reparent, "kept:txn_reparent"),
        (Kind::Remove, "kept:txn_remove"),
        (Kind::MarkDirty, "kept:mark_dirty"),
        (Kind::InternCalc, "kept:intern_calc"),
    ];
}

type Roots = [(NodeKey, ConstraintSpace, Solver)];

/// One revalidation: the call that makes it, each poll of a unit, and its drop, after
/// `limit` polls where it has not answered by then. The polls taken, where it answered.
fn flush(
    job: &mut LayoutJob,
    (roots, seen): (&Roots, &Seen),
    t: &mut Trace,
    limit: usize,
) -> Option<usize> {
    let slices = LayoutCheckpoints::default();
    let mut work = t.read(Call::Revalidate, || {
        job.txn_revalidate_roots(roots, &slices)
    });
    let mut taken = 0;
    let answer = loop {
        if taken == limit {
            break None;
        }
        taken += 1;
        let poll = t.read(Call::RevalidatePoll, || {
            slices.poll(work.as_mut(), &mut Budget::new(1))
        });
        seen.name(t);
        if let std::task::Poll::Ready(answer) = poll {
            break Some(answer);
        }
    };
    t.read(Call::RevalidateDrop, || drop(work));
    answer.and_then(|answer| answer.is_ok().then_some(taken))
}

fn end(job: &mut LayoutJob, t: &mut Trace, commit: bool) {
    loop {
        let done = if commit {
            t.read(Call::Commit, || job.commit_txn(&mut Budget::new(1)))
        } else {
            t.read(Call::Rollback, || {
                job.rollback_txn(&mut Budget::new(1)).is_some()
            })
        };
        if done {
            return;
        }
    }
}

/// The edits of one turn. `turn` varies what is written, so that a turn after a
/// rollback or a commit still changes each box.
fn edit(job: &mut LayoutJob, kind: Kind, world: &Handles, t: &mut Trace, turn: usize) {
    let varied = turn as f32;
    match kind {
        Kind::First => {}
        Kind::SetStyle | Kind::SetSharedStyle => {
            for &node in &world.edits {
                let mut style = job.tree().style(node).clone();
                style.padding[0] = LengthValue::Px(7. + varied);
                if kind == Kind::SetStyle {
                    t.read(Call::SetStyle, || job.txn_set_style(node, style));
                } else {
                    let style = Rc::new(style);
                    t.read(Call::SetSharedStyle, || {
                        job.txn_set_shared_style(node, style)
                    });
                }
            }
        }
        Kind::SetText => {
            for &node in &world.edits {
                // Equal to the text held but for its last character.
                let mut text = job.tree().text(node).to_string();
                text.pop();
                text.push(['y', 'z', 'w'][turn % 3]);
                t.read(Call::SetText, || job.txn_set_text(node, text));
            }
        }
        Kind::SetLeaf => {
            for &node in &world.edits {
                if !job.tree().children(node).is_empty() {
                    t.skip(&[Call::SetLeaf], "the box edited has children");
                    continue;
                }
                let source = leaf(20 + turn as i32);
                t.read(Call::SetLeaf, || job.txn_set_leaf(node, Some(source)));
            }
        }
        Kind::Insert => {
            for _ in 0..world.inserts.1 {
                let style = sized(3., 4.);
                t.read(Call::Insert, || {
                    job.txn_insert(Some(world.inserts.0), style)
                });
            }
        }
        Kind::InsertShared => {
            let shared = Rc::new(sized(3., 4.));
            for _ in 0..world.inserts.1 {
                let style = shared.clone();
                t.read(Call::InsertShared, || {
                    job.txn_insert_shared(Some(world.inserts.0), style)
                });
            }
        }
        Kind::Reparent => {
            let (node, parent, index) = world.mover;
            t.read(Call::Reparent, || job.txn_reparent(node, parent, index));
        }
        Kind::Remove => {
            let node = world.edits[0];
            t.read(Call::RemoveBegin, || job.txn_remove_begin(node));
            while !t.read(Call::RemoveStep, || job.txn_remove_step()) {}
        }
        Kind::MarkDirty => {
            for &node in &world.edits {
                t.read(Call::MarkDirty, || job.mark_dirty(node));
            }
        }
        Kind::InternCalc => {
            let value = CalcExpression {
                px: -1. - f64::from(varied),
                fraction: 0.25,
                ..Default::default()
            };
            t.read(Call::InternCalc, || job.intern_calc(value));
        }
    }
}

struct Handles {
    edits: Vec<NodeKey>,
    mover: (NodeKey, NodeKey, usize),
    inserts: (NodeKey, usize),
}

/// A job kept across turns. Its first layout is a turn of its own, read where `kind`
/// is `First`. Then three turns make the same edits: one flushed and rolled back, one
/// whose flush is dropped half way and which is rolled back, one flushed and committed.
pub fn kept(world: World, kind: Kind, t: &mut Trace) {
    let handles = Handles {
        edits: world.edits,
        mover: world.mover,
        inserts: world.inserts,
    };
    let roots = world.roots.iter();
    let roots: Vec<_> = roots.map(|&r| (r, space(390), world.solver)).collect();
    let (registry, seen) = registry(world.fallback);
    let roots = (&roots[..], &*seen);
    let owner = LayoutReleases::default();
    let mut job = t.read(Call::IntoJob, || owner.into_job(1, 1, world.tree, registry));
    let mut unread = Trace::unread();
    let first = if kind == Kind::First {
        &mut *t
    } else {
        &mut unread
    };
    first.read(Call::Begin, || job.begin_txn());
    let laid_out = flush(&mut job, roots, first, usize::MAX).is_some();
    end(&mut job, first, laid_out);
    if !laid_out {
        t.skip(&[Call::Commit], "the world's layout is refused");
    }
    if laid_out && !world.prelude.is_empty() {
        job.begin_txn();
        for &node in &world.prelude {
            job.txn_set_leaf(node, Some(leaf(12)));
        }
        flush(&mut job, roots, &mut unread, usize::MAX);
        end(&mut job, &mut unread, true);
    }
    if kind != Kind::First {
        t.read(Call::Begin, || job.begin_txn());
        edit(&mut job, kind, &handles, t, 0);
        let whole = flush(&mut job, roots, t, usize::MAX).unwrap_or(2);
        end(&mut job, t, false);
        t.read(Call::Begin, || job.begin_txn());
        edit(&mut job, kind, &handles, t, 1);
        flush(&mut job, roots, t, whole / 2);
        end(&mut job, t, false);
        t.read(Call::Begin, || job.begin_txn());
        edit(&mut job, kind, &handles, t, 2);
        let flushed = flush(&mut job, roots, t, usize::MAX).is_some();
        end(&mut job, t, flushed);
    }
    let owner = t.read(Call::Retire, || job.retire());
    while !t.read(Call::OwnerStep, || owner.step(&mut Budget::new(1))) {}
    t.read(Call::OwnerDrop, || drop(owner));
}
