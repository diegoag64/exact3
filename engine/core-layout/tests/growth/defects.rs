//! Two repairs a reading asked for (LLP 1186 §3.3). Each test here failed before its
//! repair and stands beside a control that passed then too: the same schedule without
//! the step the reading blamed.
use super::scripts::space;
use super::worlds::{block, sized};
use exact_layout::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// The batches a job's root frame posts, one a step, and nothing after them. A frame
/// may post runs of more than one paragraph in a batch: the block solver posts a tab's
/// space, a paragraph of one character, with the runs of the paragraph that holds the
/// tab (`text/engine/src/lines/prepare.rs`).
type Batches = Rc<RefCell<VecDeque<Vec<ShapeInput>>>>;
/// The second field counts the frame's steps after its last batch: it is stepped
/// again only when every run it posted has its answer.
struct Poster(Batches, Rc<Cell<usize>>);
impl SolverFrame for Poster {
    fn step(&mut self, ctx: &mut StepContext<'_>, _: &mut Budget) -> FrameStep {
        match self.0.borrow_mut().pop_front() {
            Some(inputs) => FrameStep::Shape(inputs.into_iter().map(|i| (ctx.node, i)).collect()),
            None => {
                self.1.set(self.1.get() + 1);
                FrameStep::Continue
            }
        }
    }
}

/// A job whose root posts `batches`, one a step, with the batches left and the count
/// of its steps after the last.
fn posts(batches: [Vec<ShapeInput>; 2]) -> (LayoutSession, NodeKey, Batches, Rc<Cell<usize>>) {
    let batches: Batches = Rc::new(RefCell::new(batches.into()));
    let (posted, after) = (batches.clone(), Rc::new(Cell::new(0)));
    let stepped = after.clone();
    let registry =
        SolverRegistry::new(exact_layout_block::block_factory).with_configured_factory(move |_| {
            Some(Ok(Box::new(Poster(posted.clone(), stepped.clone()))))
        });
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let job = LayoutReleases::default().into_job(1, 1, tree, registry);
    (job, root, batches, after)
}

fn shaped(input: &ShapeInput) -> ShapedRun {
    DeterministicShaper::default().shape(&input.request())
}

fn input(paragraph: &ShapeParagraph, revision: u64) -> ShapeInput {
    ShapeInput {
        paragraph: paragraph.clone(),
        target: 0..1,
        context: 0..1,
        font: FontId(0),
        features: FeatureSetId(0),
        level: BidiLevel(0),
        script: Script(0),
        lang: Lang(0),
        metric_revision: revision,
    }
}

/// A paragraph longer than one poll compares is being compared with the cached text
/// of its hash when, with `late`, a reply to a cancelled batch arrives and evicts that
/// text's only cached run. The poll after it is made, and panics where it did before
/// the repair.
///
/// The first layout posts 257 runs: one of the long paragraph, 255 of a short one and
/// one more of the short one that is never answered. The 256 answered fill the cache,
/// the long paragraph's the oldest, and the layout is cancelled. The second layout
/// posts a run of an equal long paragraph under another allocation, then one of an
/// equal short paragraph under another allocation.
fn compares_a_long_paragraph(late: bool) {
    let long = "a".repeat(70_000);
    let (cached_long, cached_short) = (ShapeParagraph::from(long.clone()), "short".into());
    let mut first = vec![input(&cached_long, 0)];
    first.extend((1..=256).map(|revision| input(&cached_short, revision)));
    let second = vec![input(&long.into(), 0), input(&"short".into(), 1)];
    let (mut job, root, batches, _) = posts([first, second]);
    job.start(root, space(390), Solver::Block).unwrap();
    let Poll::NeedsShaping(batch) = job.step(&mut Budget::new(u32::MAX)) else {
        panic!("the first layout posts its batch");
    };
    let mut requests = batch.requests;
    let (unanswered, _) = requests.pop().unwrap();
    assert_eq!(requests.len(), 256);
    for (ticket, input) in &requests {
        job.deliver_shaping(*ticket, Ok(shaped(input))).unwrap();
    }
    job.cancel();
    job.start(root, space(400), Solver::Block).unwrap();
    // The poll in which the frame posts compares the first 65,536 bytes of the long
    // paragraph and keeps it; the polls before it reclaim the cancelled layout.
    while !batches.borrow().is_empty() {
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    }
    if late {
        let reply = shaped(&input(&cached_short, 256));
        assert_eq!(job.deliver_shaping(unanswered, Ok(reply)), Err(Stale));
    }
    // The long paragraph's run is asked for again where the reply evicted it.
    let asked = matches!(job.step(&mut Budget::new(1)), Poll::NeedsShaping(batch) if batch.requests.len() == 1);
    assert_eq!(asked, late);
}

#[test]
fn a_paused_comparison_resumes_where_no_reply_arrives_between_its_polls() {
    compares_a_long_paragraph(false);
}

/// Before the repair the reply evicted the cached text a paused comparison was
/// reading, and the next poll carried the comparison's offset into the next input, a
/// shorter text: `range start index 65536 out of range for slice of length 5`. A
/// comparison now holds its input, the cached text and the offset together
/// (`layout/api/src/job/shaping.rs`, `post`).
#[test]
fn a_late_reply_between_two_polls_of_a_comparison_does_not_abort_the_next_poll() {
    compares_a_long_paragraph(true);
}

/// A job over `boxes` boxes under one root, two of its layouts cancelled with none
/// accepted between, so that a write waits behind a layout in flight.
fn cancelled_twice(boxes: usize) -> (LayoutSession, NodeKey, Vec<NodeKey>) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let kids: Vec<_> = (0..boxes)
        .map(|_| tree.insert(Some(root), sized(3., 4.)))
        .collect();
    let registry = SolverRegistry::new(exact_layout_block::block_factory);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    for width in [300, 310] {
        job.start(root, space(width), Solver::Block).unwrap();
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
        job.cancel();
    }
    assert_eq!(job.consecutive_cancellations(), 2);
    (job, root, kids)
}

/// Queues a write for each of `kids`, which makes it wider.
fn queue(job: &mut LayoutJob, kids: &[NodeKey]) {
    for &kid in kids {
        let queued = job.write(move |tree| tree.set_style(kid, sized(5., 4.)));
        assert_eq!(queued, WriteDisposition::Queued);
    }
}

/// Before the repair a poll with no layout in flight went on with a batch already
/// begun and began none: writes queued behind a layout its host then cancelled waited
/// for the next `start` or `write`, 8 still queued after 10,000 polls.
#[test]
fn queued_writes_are_applied_by_the_polls_after_a_cancellation() {
    let (mut job, root, kids) = cancelled_twice(8);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids);
    job.cancel();
    for _ in 0..10_000 {
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    }
    assert_eq!(
        (written(&job, &kids), job.queued_writes()),
        (8, 0),
        "after 10,000 polls of the idle job: the children a queued write made wider, and \
         the writes still queued"
    );
}

/// A layout started with more writes queued than one call applies, whose host adds
/// `more` writes before each poll. The polls until it is accepted, 4,096 at most.
fn polls_while_writing(more: usize) -> Option<usize> {
    let (mut job, root, kids) = cancelled_twice(200);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids);
    job.cancel();
    job.start(root, space(390), Solver::Block).unwrap();
    (1..=4_096).find(|_| {
        queue(&mut job, &kids[..more]);
        matches!(job.step(&mut Budget::new(1)), Poll::Done(_))
    })
}

#[test]
fn a_layout_behind_a_queue_is_accepted_while_its_host_adds_63_writes_a_poll() {
    assert!(polls_while_writing(63).is_some());
}

/// Before the repair the root waited for the queue to be empty, and a host that added
/// as many writes before each poll as a poll applies kept it from ever being asked. It
/// now waits for its batch, the writes queued before `start`.
#[test]
fn a_layout_behind_a_queue_is_accepted_while_its_host_adds_64_writes_a_poll() {
    assert!(
        polls_while_writing(64).is_some(),
        "no poll of 4,096 accepted the layout: each applied 64 writes and 64 more were \
         queued"
    );
}

/// How many of `kids` a queued write has made wider.
fn written(job: &LayoutJob, kids: &[NodeKey]) -> usize {
    let wide = |kid: &&NodeKey| job.tree().style(**kid).size[0] == LengthValue::Px(5.);
    kids.iter().filter(wide).count()
}

/// Before the repair the poll that accepted a layout applied the first 64 of the
/// writes queued behind it and answered `Done`, 64 of 200 applied and 136 queued.
#[test]
fn a_poll_that_answers_done_has_applied_every_write_queued_behind_its_layout() {
    let (mut job, root, kids) = cancelled_twice(200);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids);
    while !matches!(job.step(&mut Budget::new(u32::MAX)), Poll::Done(_)) {}
    let (applied, queued) = (written(&job, &kids), job.queued_writes());
    assert_eq!(
        (applied, queued),
        (kids.len(), 0),
        "the poll returned Done with {applied} of {} queued writes applied and readable \
         through tree(), and {queued} still queued",
        kids.len()
    );
}

/// What a host reads through `tree()` between two calls that apply one batch: the
/// batch's oldest writes, 64 more a call, and `queued_writes` counting the rest.
#[test]
fn between_two_polls_of_one_batch_the_tree_holds_its_oldest_writes() {
    let (mut job, root, kids) = cancelled_twice(200);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids);
    job.cancel();
    job.start(root, space(390), Solver::Block).unwrap();
    for applied in [64, 128, 192, 200] {
        assert_eq!(job.queued_writes(), kids.len() - applied);
        assert_eq!(written(&job, &kids[..applied]), applied);
        assert_eq!(written(&job, &kids[applied..]), 0);
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    }
}

/// A write that arrives while a finished layout's batch is applied waits behind the
/// batch: the poll that answers `Done` has applied the batch and not that write, and
/// a poll of the idle job applies it.
#[test]
fn a_write_that_arrives_while_a_batch_is_applied_waits_behind_it() {
    let (mut job, root, kids) = cancelled_twice(200);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids);
    while written(&job, &kids) == 0 {
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    }
    assert_eq!((written(&job, &kids), job.queued_writes()), (64, 136));
    let first = kids[0];
    let late = job.write(move |tree| tree.set_style(first, sized(7., 4.)));
    assert_eq!(late, WriteDisposition::Queued);
    for applied in [128, 192] {
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
        assert_eq!(
            (written(&job, &kids), job.queued_writes()),
            (applied, 201 - applied)
        );
    }
    assert!(matches!(job.step(&mut Budget::new(1)), Poll::Done(_)));
    assert_eq!((written(&job, &kids), job.queued_writes()), (200, 1));
    assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    assert_eq!((written(&job, &kids), job.queued_writes()), (199, 0));
}

/// The queued writes each call of `polls` applied, a poll of `budget` units each,
/// until one answers `Done`: the calls that applied none are left out.
fn applied_a_poll(job: &mut LayoutJob, kids: &[NodeKey], budget: u32) -> Vec<usize> {
    let mut applied = vec![];
    for _ in 0..100_000 {
        let before = written(job, kids);
        let done = matches!(job.step(&mut Budget::new(budget)), Poll::Done(_));
        applied.push(written(job, kids) - before);
        if done {
            applied.retain(|&writes| writes != 0);
            return applied;
        }
    }
    panic!("no poll of 100,000 accepted the layout");
}

/// A queue is applied at most 64 writes a call, whatever the call's budget (LLP 1186
/// §3.1). Before the repair a poll went on with an open batch for as long as it had
/// budget: of 200 writes behind a finished layout a poll of three units applied the
/// last 136, and a poll that applied the last 36 of a starting batch went on to lay
/// out and to apply the 64 behind that layout, 100 in one call.
#[test]
fn no_call_applies_more_than_64_queued_writes_whatever_its_budget() {
    let (mut job, root, kids) = cancelled_twice(200);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids);
    assert_eq!(applied_a_poll(&mut job, &kids, 3), [64, 64, 64, 8]);

    let (mut job, root, kids) = cancelled_twice(164);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids[..100]);
    job.cancel();
    job.start(root, space(390), Solver::Block).unwrap();
    assert_eq!(written(&job, &kids), 64);
    queue(&mut job, &kids[100..]);
    assert_eq!(applied_a_poll(&mut job, &kids, u32::MAX), [36, 64]);
    assert_eq!(job.queued_writes(), 0);
}

/// A write that arrives while a layout applies its batch waits behind the batch,
/// whatever the count of cancellations (LLP 1186 §3.1). Before the repair only a
/// layout protected by two cancellations held it: 65 writes left at `Done`, which
/// clears the count, made the next `start` apply 64 and keep its root's question, and
/// one more write then cancelled that layout, applied the two and answered `Applied`.
#[test]
fn a_write_during_a_starting_batch_waits_behind_it_and_the_root_is_asked() {
    let (mut job, root, kids) = cancelled_twice(265);
    job.start(root, space(390), Solver::Block).unwrap();
    queue(&mut job, &kids[..200]);
    while written(&job, &kids) == 0 {
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    }
    queue(&mut job, &kids[200..]);
    while !matches!(job.step(&mut Budget::new(1)), Poll::Done(_)) {}
    assert_eq!(
        (job.queued_writes(), job.consecutive_cancellations()),
        (65, 0)
    );
    job.start(root, space(400), Solver::Block).unwrap();
    assert_eq!((written(&job, &kids), job.queued_writes()), (264, 1));
    let first = kids[0];
    let late = job.write(move |tree| tree.set_style(first, sized(7., 4.)));
    assert_eq!(
        (late, job.consecutive_cancellations(), job.queued_writes()),
        (WriteDisposition::Queued, 0, 2),
        "a write during a starting batch: its answer, the cancellations and the queue"
    );
    let accepted = (0..4_096).any(|_| matches!(job.step(&mut Budget::new(1)), Poll::Done(_)));
    assert!(
        accepted,
        "the layout started behind the batch was never accepted"
    );
    assert_eq!((written(&job, &kids), job.queued_writes()), (264, 0));
}

/// `write` answers by where its own callback is: `Applied` once it has run with no
/// layout in flight. Before the repair the answer was the whole batch's, the boxes it
/// removed among it: a write that removed 65 boxes ran at once, left one of them for
/// the next call to forget, and was answered `Queued` with nothing queued.
#[test]
fn a_write_that_has_run_is_answered_applied_while_removed_boxes_are_still_forgotten() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let branch = tree.insert(Some(root), block());
    for _ in 0..64 {
        tree.insert(Some(branch), sized(3., 4.));
    }
    let kept = tree.insert(Some(root), sized(3., 4.));
    let registry = SolverRegistry::new(exact_layout_block::block_factory);
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    job.start(root, space(390), Solver::Block).unwrap();
    while !matches!(job.step(&mut Budget::new(u32::MAX)), Poll::Done(_)) {}
    let removed = job.write(move |tree| tree.remove(branch));
    assert_eq!(
        (removed, job.tree().contains(branch), job.queued_writes()),
        (WriteDisposition::Applied, false, 0),
        "a write that removes 65 boxes: its answer, whether the tree still holds them, \
         and the writes queued"
    );
    // The box left to forget is the next call's, and a layout over the tree is right.
    job.start(root, space(390), Solver::Block).unwrap();
    while !matches!(job.step(&mut Budget::new(u32::MAX)), Poll::Done(_)) {}
    assert_eq!(job.tree().children(root), [kept]);
}

/// What the polls after a late reply did with the run a second layout posts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Posted {
    /// The cache answered it: the frame was stepped again.
    Cached,
    /// The host was asked for it.
    Asked,
}

/// A paragraph of `bytes` bytes is being compared with the cached text of its hash
/// when replies to a cancelled batch arrive, the last of them a run of an equal text
/// under another allocation, with the metric key the paragraph's own run needs. With
/// `evicted` a reply before it evicts the cached text's only run, so that the last
/// installs its own text as the one cached for the hash; without, the cached text
/// still stands when it arrives. What became of the posted run, and the polls it took
/// after the replies. `call` makes each of those calls, the replies and the polls.
///
/// The first layout posts 258 runs: one of the long text, 256 of a short one and one
/// of the long text under a second allocation. The first 256 are answered and fill
/// the cache, the long text's the oldest, and the layout is cancelled. The second
/// layout posts one run, of the long text under a third allocation.
fn replies_under_a_comparison(
    bytes: usize,
    evicted: bool,
    call: &mut dyn FnMut(&mut dyn FnMut()),
) -> (Posted, usize) {
    let long = "a".repeat(bytes);
    let [cached, late, posted] = [(); 3].map(|_| ShapeParagraph::from(long.clone()));
    let short: ShapeParagraph = "short".into();
    let mut first = vec![input(&cached, 0)];
    first.extend((1..=256).map(|revision| input(&short, revision)));
    first.push(input(&late, 300));
    let (mut job, root, batches, stepped) = posts([first, vec![input(&posted, 300)]]);
    job.start(root, space(390), Solver::Block).unwrap();
    let Poll::NeedsShaping(batch) = job.step(&mut Budget::new(u32::MAX)) else {
        panic!("the first layout posts its batch");
    };
    let mut requests = batch.requests;
    let mut replies = requests.split_off(256);
    for (ticket, input) in &requests {
        job.deliver_shaping(*ticket, Ok(shaped(input))).unwrap();
    }
    job.cancel();
    job.start(root, space(400), Solver::Block).unwrap();
    while !batches.borrow().is_empty() {
        assert!(matches!(job.step(&mut Budget::new(1)), Poll::Yielded));
    }
    if !evicted {
        replies.remove(0);
    }
    for (ticket, input) in &replies {
        let reply = shaped(input);
        call(&mut || assert_eq!(job.deliver_shaping(*ticket, Ok(reply.clone())), Err(Stale)));
    }
    for polls in 1..=4_096 {
        let mut asked = false;
        call(&mut || match job.step(&mut Budget::new(1)) {
            Poll::NeedsShaping(batch) => asked = batch.requests.len() == 1,
            Poll::Yielded => {}
            _ => panic!("the frame never answers"),
        });
        if asked || stepped.get() != 0 {
            let posted = [Posted::Cached, Posted::Asked][usize::from(asked)];
            return (posted, polls);
        }
    }
    panic!("the posted run had no answer in 4,096 polls");
}

/// The cache holds a text under one allocation, the one that stands for its hash, so
/// that a lookup never compares a text whole (`ShapeTables::texts`). A reply that
/// brings an equal text longer than one poll compares under another allocation is
/// not cached, and the run a comparison with the standing text ends on is asked for.
/// Before the repair it was cached, and the poll that ended the comparison found it
/// by comparing the two texts whole.
#[test]
fn a_reply_of_a_cached_text_under_another_allocation_is_not_cached() {
    let (posted, _) = replies_under_a_comparison(70_000, false, &mut |call| call());
    assert_eq!(posted, Posted::Asked);
}

/// A comparison that ends on a text the cache no longer holds for its hash, another
/// allocation having taken its place between two polls, compares with that one from
/// its first byte, 65,536 bytes a poll, before the cache is searched: 33 polls for
/// these 2,100,000 bytes, after the 32 that end the comparison begun. Before the
/// repair the poll that ended the first comparison found the run by comparing the two
/// texts whole.
#[test]
fn a_cached_text_replaced_under_a_comparison_is_compared_a_part_a_poll() {
    let (posted, polls) = replies_under_a_comparison(2_100_000, true, &mut |call| call());
    assert_eq!(posted, Posted::Cached);
    assert!(
        polls >= 32 + 33,
        "the run was found {polls} polls after the replies, fewer than compare the \
         replacing text a part a poll"
    );
}

/// The reading the two tests above stand for, by the suites' bracket and read alone
/// with the matrix: the longest run of a reply or a poll after the replies, at a
/// paragraph of 262,144 bytes and at the envelope's 1,048,576, the least of three
/// passes each. It grows, by the matrix's measure, when the reading at four times
/// the size is more than one and a half times that at the size.
#[test]
#[ignore = "reads the process's counter: run alone with the matrix"]
fn no_call_after_a_late_reply_grows_with_the_paragraph() {
    for evicted in [false, true] {
        let longest = |bytes: usize| {
            let passes = (0..3).map(|_| {
                let mut longest = 0;
                replies_under_a_comparison(bytes, evicted, &mut |call| {
                    let ((), cost, _) = super::counter::marked(call);
                    longest = longest.max(cost.instructions);
                });
                longest
            });
            passes.min().unwrap()
        };
        let (small, large) = (longest(1 << 18), longest(1 << 20));
        println!(
            "a late reply under a comparison, evicted {evicted}: the longest call \
             {small} at 262,144 bytes and {large} at 1,048,576"
        );
        assert!(
            large * 2 <= small * 3,
            "a call after a late reply grows with the paragraph: {small} instructions \
             at 262,144 bytes and {large} at 1,048,576 (evicted {evicted})"
        );
    }
}
