//! A job, a driver, a lookup and a release owner dropped at every unfinished return of
//! every operation that takes several calls.
use super::heap;
use super::page::{space, Page};
use super::stage::Stage;
use super::worlds::sized;
use exact_core::layout_seam::LayoutDriver;
use exact_layout::*;

/// The most blocks one step of a release owner frees here: 32 records, each of at most
/// a few blocks, or a page of a table.
const STEP: usize = 512;

/// Steps `owner` a unit at a time until nothing waits in it, and drops it. The steps.
pub fn drained(owner: LayoutReleases) -> usize {
    let mut steps = 0;
    loop {
        let mut unit = Budget::new(1);
        let (ended, freed) = heap::freed(|| owner.step(&mut unit));
        assert!(freed <= STEP, "a step of the owner frees {freed} blocks");
        if ended {
            return steps;
        }
        assert_eq!(unit.remaining, 0, "an unfinished step takes its charge");
        steps += 1;
        assert!(steps < 100_000, "the owner does not end");
    }
}

/// An operation that takes several calls, as its caller polls it.
#[derive(Clone, Copy, Debug)]
enum Op {
    /// A plain layout that shapes a text and publishes a line of 300 parts.
    Layout,
    /// A layout that holds 150 writes behind it to its end.
    Held,
    /// A layout that holds 150 writes until it waits on shaping, which cancels it.
    Waiting,
    /// 150 queued writes with no layout to wait for.
    Queue,
    /// A layout begun behind 150 queued writes.
    Behind,
    /// A revalidation of a turn of every edit, with a layout to report as gone.
    Revalidation,
    /// A removal of a box with 150 children.
    Removal,
    Commit,
    Rollback,
    /// The rollback of a turn whose revalidation was dropped half way.
    Given,
    /// A lookup of lines the arena does not hold, and of lines it does.
    Lookup,
    Found,
    /// The release owner of a job dropped while a turn of it is open.
    Owner,
    Flush,
    Unmount,
    DriverCommit,
    DriverRollback,
    /// The rollback of a driver's turn whose flush was dropped half way.
    DriverGiven,
    MountText,
    ReplaceText,
    /// The release owner of a driver closed while a turn of it is open.
    DriverOwner,
}
use Op::*;

/// Calls `poll` until it answers that the operation is finished, `n` times at most.
/// Whether it was still unfinished after the last.
pub fn unfinished(n: usize, mut poll: impl FnMut() -> bool) -> bool {
    (0..n).all(|_| !poll())
}

/// One call of a layout, its shaping answered.
fn stepped(job: &mut LayoutJob) -> bool {
    match job.step(&mut Budget::new(1)) {
        Poll::Yielded => {}
        Poll::NeedsShaping(batch) => {
            for (ticket, input) in batch.requests {
                let run = DeterministicShaper::default().shape(&input.request());
                // A reply to a layout the writes behind it cancelled is late.
                let _ = job.deliver_shaping(ticket, Ok(run));
            }
        }
        Poll::Done(_) => return true,
        Poll::Refused(refusal) => panic!("the layout is refused: {refusal:?}"),
    }
    false
}

/// 150 writes behind a layout of `root` whose host has cancelled two before it.
fn held(page: &mut Page, root: NodeKey) {
    for _ in 0..3 {
        page.job.cancel();
        let started = page.job.start(root, space(390), Solver::Block);
        started.unwrap();
        assert!(!stepped(&mut page.job));
    }
    for _ in 0..150 {
        let annex = page.annex;
        let edit = move |tree: &mut SimpleTree| {
            tree.insert(Some(annex), sized(1., 1.));
        };
        assert_eq!(page.job.write(edit), WriteDisposition::Queued);
    }
}

/// A turn of every edit, laid out, and edited again with a removal of many children, of
/// a boundary that held and of a root.
fn busy(page: &mut Page) {
    page.job.begin_txn();
    page.edit(0);
    page.flush(1, usize::MAX).unwrap().unwrap();
    page.restyle(9.);
    for node in [page.wide, page.rows[2], page.annex] {
        page.remove(node);
    }
}

/// Half the polls of a flush.
const HALF: usize = 300;

/// The operation on a job, stopped after `n` calls of it, and the job dropped there.
/// Whether it was unfinished.
fn job(op: Op, n: usize) -> bool {
    let mut page = Page::new();
    let unit = || Budget::new(1);
    let stopped = match op {
        Layout => {
            let started = page.job.start(page.text, space(390), Solver::Block);
            started.unwrap();
            unfinished(n, || stepped(&mut page.job))
        }
        Held => {
            let root = page.plain;
            held(&mut page, root);
            let stopped = unfinished(n, || stepped(&mut page.job));
            assert!(stopped || page.job.queued_writes() == 0);
            stopped
        }
        Waiting | Queue => {
            let root = page.text;
            held(&mut page, root);
            if let Queue = op {
                page.job.cancel();
            }
            unfinished(n, || {
                assert!(!stepped(&mut page.job));
                page.job.queued_writes() == 0
            })
        }
        Behind => {
            let root = page.text;
            held(&mut page, root);
            page.job.cancel();
            let started = page.job.start(root, space(390), Solver::Block);
            started.unwrap();
            unfinished(n, || stepped(&mut page.job))
        }
        Revalidation => {
            page.job.begin_txn();
            page.edit(0);
            for node in [page.wide, page.rows[2], page.annex] {
                page.remove(node);
            }
            page.flush(1, n).is_none()
        }
        Removal => {
            page.job.begin_txn();
            page.restyle(7.);
            page.flush(1, usize::MAX).unwrap().unwrap();
            page.job.txn_remove_begin(page.wide);
            unfinished(n, || page.job.txn_remove_step())
        }
        Commit => {
            busy(&mut page);
            page.flush(1, usize::MAX).unwrap().unwrap();
            unfinished(n, || page.job.commit_txn(&mut unit()))
        }
        Rollback => {
            busy(&mut page);
            unfinished(n, || page.job.rollback_txn(&mut unit()).is_some())
        }
        Given => {
            busy(&mut page);
            assert!(page.flush(1, HALF).is_none());
            unfinished(n, || page.job.rollback_txn(&mut unit()).is_some())
        }
        Owner => {
            busy(&mut page);
            let arena = page.job.arena().clone();
            let owner = page.job.retire();
            let stopped = unfinished(n, || owner.step(&mut unit()));
            drop(owner);
            assert_eq!(arena.fragment_count(), 0);
            return stopped;
        }
        _ => unreachable!("{op:?}"),
    };
    page.drop_bounded();
    stopped
}

/// The operation on a driver, stopped after `n` calls of it, and the driver closed there.
fn driver(op: Op, n: usize) -> bool {
    let mut stage = Stage::new();
    stage.driver.begin();
    stage.edit(0);
    let unit = || Budget::new(1);
    let stopped = match op {
        Flush => stage.flush_until(1, n).is_none(),
        Unmount => {
            stage.flush(1);
            let wide = stage.wide;
            unfinished(n, || stage.driver.unmount(wide).unwrap())
        }
        DriverCommit => {
            stage.unmount(stage.wide);
            stage.flush(1);
            unfinished(n, || stage.driver.commit_step(&mut unit()))
        }
        DriverRollback => {
            stage.flush(1);
            stage.unmount(stage.wide);
            unfinished(n, || stage.driver.rollback_step(&mut unit()).is_some())
        }
        DriverGiven => {
            stage.unmount(stage.wide);
            assert!(stage.flush_until(1, HALF).is_none());
            unfinished(n, || stage.driver.rollback_step(&mut unit()).is_some())
        }
        MountText | ReplaceText => {
            use exact_core::{layout_seam::LayoutKind, style_ir::ComputedStyle, SlotId};
            let text: String = (1..=1400)
                .map(|len| format!("{}\n", "x".repeat(len)))
                .collect();
            let id = stage.texts[0];
            let style = ComputedStyle::default();
            unfinished(n, || {
                match op {
                    MountText => stage.driver.mount(
                        SlotId::initial(900),
                        Some(stage.root),
                        LayoutKind::Text,
                        &style,
                        &text,
                        None,
                    ),
                    ReplaceText => stage.driver.set_text(id, &text),
                    _ => unreachable!(),
                }
                .unwrap()
            })
        }
        DriverOwner => {
            stage.flush(1);
            stage.unmount(stage.wide);
            let owner = stage.driver.retire();
            return unfinished(n, || owner.step(&mut unit()));
        }
        _ => unreachable!("{op:?}"),
    };
    stage.drop_bounded();
    stopped
}

#[test]
fn public_equal_text_writes_allocate_nothing_and_preserve_turn_order() {
    use exact_core::layout_seam::{Constraints, LayoutKind, SessionInputs};
    let mut inputs = SessionInputs::from(1);
    inputs.driver = Some(exact_core_layout::driver_all_without_inline);
    let mut session = inputs.session();
    for len in [128 << 10, 1 << 20] {
        let original = "x".repeat(len);
        let reposted = original.clone();
        let slot = session
            .turn(|turn| {
                turn.layout_node(
                    &original,
                    None,
                    LayoutKind::Text,
                    Constraints::new(390 * 64, 640 * 64),
                    Default::default(),
                )
            })
            .unwrap();
        let revision = session.take_revision().unwrap();
        session.acknowledge(revision.epoch).unwrap();

        let start = std::time::Instant::now();
        session
            .turn(|turn| {
                let (result, bytes) = heap::allocated(|| turn.set_text(slot, &reposted));
                assert_eq!(bytes, 0, "an equal public write copied text");
                result
            })
            .unwrap();
        println!(
            "{len} bytes reposted into a fresh turn, {} ns",
            start.elapsed().as_nanos()
        );
        assert!(session.take_revision().is_none());

        session
            .turn(|turn| {
                turn.set_text(slot, "changed")?;
                let (result, bytes) = heap::allocated(|| turn.set_text(slot, "changed"));
                assert_eq!(bytes, 0, "an equal staged write copied text");
                result?;
                turn.set_text(slot, &reposted)
            })
            .unwrap();
        assert!(session.take_revision().is_none());
        assert!(session.reader().get(slot).unwrap().text == original.as_str());
        let refused = session.turn(|turn| -> Result<(), exact_core::CoreFault> {
            turn.set_text(slot, "refused")?;
            Err(exact_core::CoreFault::InvalidPlan)
        });
        assert!(refused.is_err());
        assert!(session.reader().get(slot).unwrap().text == original.as_str());
        assert!(session.take_revision().is_none());
        session
            .turn(|turn| {
                turn.set_text(slot, &reposted)?;
                turn.set_text(slot, "final")
            })
            .unwrap();
        assert!(session.reader().get(slot).unwrap().text == "final");
        let revision = session.take_revision().unwrap();
        session.acknowledge(revision.epoch).unwrap();
    }
}

#[test]
fn reposting_an_identical_long_text_allocates_nothing_and_publishes_nothing() {
    use exact_core::{layout_seam::LayoutKind, style_ir::ComputedStyle};
    let mut stage = Stage::new();
    for len in [128 << 10, 1 << 20] {
        let original = "x".repeat(len);
        let reposted = original.clone();
        stage.driver.begin();
        let slot = stage.mount(None, LayoutKind::Text, &ComputedStyle::default(), &original);
        assert!(stage.flush(1).iter().any(|delta| delta.id == slot));
        while !stage.driver.commit_step(&mut Budget::new(1)) {}
        stage.driver.begin();
        let start = std::time::Instant::now();
        let (polls, bytes) = heap::allocated(|| {
            (1..)
                .find(|_| stage.driver.set_text(slot, &reposted).unwrap())
                .unwrap()
        });
        assert_eq!(bytes, 0);
        assert_eq!(polls, len / 4096);
        assert!(stage.flush(1).is_empty());
        while !stage.driver.commit_step(&mut Budget::new(1)) {}
        println!(
            "{len} bytes, {polls} comparisons, {bytes} allocated, {} ns",
            start.elapsed().as_nanos()
        );
    }
    stage.drop_bounded();
}

/// The operation of an arena that holds the same lines, or others, dropped after `n`
/// calls of it: the drop of one begun and not finished frees no more than a step does.
fn lookup(op: Op, n: usize) -> bool {
    let lines = |at: usize| -> Vec<_> {
        let range = LineTextRange {
            character: 'a',
            source: 0..1,
            position: LayoutPoint::default(),
            width: LayoutUnit::from_raw(at as i32),
        };
        let line = |_| LineRecord {
            text_ranges: vec![range.clone()],
            ..Default::default()
        };
        (0..700).map(line).collect()
    };
    let arena = FragmentArena::default();
    if let Found = op {
        let mut first = LineIntern::of(lines(1));
        while arena.poll_lines(&mut first, &mut Budget::new(1)).is_none() {}
    }
    let mut lookup = LineIntern::of(lines(1));
    let stopped = unfinished(n, || {
        arena.poll_lines(&mut lookup, &mut Budget::new(1)).is_some()
    });
    let ((), freed) = heap::freed(|| drop(lookup));
    let begun = stopped && n > 0;
    assert!(!begun || freed <= STEP, "its drop frees {freed} blocks");
    while arena.release_queue().drain(1) != 0 {}
    stopped
}

/// Drops at every unfinished return of `op`: each leaves the thread's heap holding what
/// it held before. The returns.
fn every_return<O: Copy + std::fmt::Debug>(op: O, run: fn(O, usize) -> bool) -> usize {
    run(op, 0);
    let before = heap::held();
    for n in 0.. {
        let stopped = run(op, n);
        assert_eq!(heap::held(), before, "{op:?} dropped after {n} calls leaks");
        if !stopped {
            return n;
        }
    }
    unreachable!()
}

pub fn dropped<O: Copy + std::fmt::Debug>(ops: &[O], run: fn(O, usize) -> bool) {
    for &op in ops {
        let returns = every_return(op, run);
        println!("DROPS {returns} unfinished returns of {op:?}");
        assert!(returns > 1, "{op:?} takes {returns} calls");
    }
}

#[test]
fn a_job_dropped_at_any_unfinished_return_of_a_layout_or_a_write_leaks_nothing() {
    dropped(&[Layout, Held, Waiting, Queue, Behind], job);
    dropped(&[Lookup, Found], lookup);
}

#[test]
fn a_job_dropped_at_any_unfinished_return_of_a_revalidation_leaks_nothing() {
    dropped(&[Revalidation], job);
}

#[test]
fn a_job_dropped_at_any_unfinished_return_of_a_turns_end_leaks_nothing() {
    dropped(&[Removal, Commit, Rollback, Given, Owner], job);
}

#[test]
fn a_driver_dropped_at_any_unfinished_return_of_a_flush_leaks_nothing() {
    dropped(&[Flush], driver);
}

#[test]
fn a_driver_dropped_at_any_unfinished_return_of_its_other_operations_leaks_nothing() {
    let ops = [
        Unmount,
        DriverCommit,
        DriverRollback,
        DriverGiven,
        MountText,
        ReplaceText,
        DriverOwner,
    ];
    dropped(&ops, driver);
}

/// A removal holds its box out of the tree, with the references its record will own.
#[test]
fn a_job_dropped_inside_a_removal_releases_the_box() {
    let mut page = Page::new();
    page.job.begin_txn();
    page.job.txn_remove_begin(page.wide);
    assert!(!page.job.txn_remove_step());
    page.drop_bounded();
}

/// A root a turn removed is held until a flush has reported its layout's boxes gone.
#[test]
fn a_job_dropped_before_a_removed_root_is_reported_releases_its_layout() {
    let mut page = Page::new();
    page.job.begin_txn();
    page.remove(page.annex);
    page.drop_bounded();
}

/// A turn that edited 65,536 boxes and asked for no layout: the owner frees the list of
/// them, and their boxes, a bounded part a step.
#[test]
fn a_job_dropped_before_its_edits_are_laid_out_frees_their_list_a_part_a_step() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, sized(1., 1.));
    let nodes = (0..65_536).map(|_| tree.insert(Some(root), sized(1., 1.)));
    let nodes: Vec<_> = nodes.collect();
    let mut job = LayoutReleases::default().into_job(1, 1, tree, super::page::solvers());
    job.begin_txn();
    for node in nodes {
        job.mark_dirty(node);
    }
    drained(job.retire());
}

#[derive(Clone, Copy, Debug)]
enum InlineWork {
    FailedReply,
    Marks,
    Atomics,
}

fn inline_work(op: InlineWork, n: usize) -> bool {
    use super::worlds;
    let world = match op {
        InlineWork::FailedReply => {
            let mut world = worlds::shifted(1);
            world.tree.set_text(world.edits[0], "Ḋ".repeat(1450));
            world
        }
        InlineWork::Marks => worlds::marks(1030),
        InlineWork::Atomics => worlds::atomics(70),
    };
    let root = world.roots[0];
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, world.tree, super::page::solvers());
    job.start(root, space(390), Solver::Block).unwrap();
    let mut failed_run = false;
    let stopped = unfinished(n, || match job.step(&mut Budget::new(1)) {
        Poll::Yielded => false,
        Poll::NeedsShaping(batch) => {
            for (ticket, input) in batch.requests {
                let result = if matches!(op, InlineWork::FailedReply) {
                    failed_run |= input.target.len() > 4096;
                    Err(ShapeFailure::Unavailable)
                } else {
                    Ok(DeterministicShaper::default().shape(&input.request()))
                };
                job.deliver_shaping(ticket, result).unwrap();
            }
            false
        }
        Poll::Done(_) => true,
        Poll::Refused(refusal) => panic!("layout refused: {refusal:?}"),
    });
    let ((), freed) = heap::freed(|| drop(job));
    assert!(freed <= STEP, "{op:?} after {n} calls frees {freed} blocks");
    assert!(stopped || !matches!(op, InlineWork::FailedReply) || failed_run);
    drained(owner);
    stopped
}

#[test]
fn inline_preparation_and_fallback_release_every_unfinished_return() {
    dropped(
        &[
            InlineWork::FailedReply,
            InlineWork::Marks,
            InlineWork::Atomics,
        ],
        inline_work,
    );
}
