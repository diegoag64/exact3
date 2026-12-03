//! Public calls that the host cannot interrupt.
use super::*;

fn settle(job: &mut LayoutJob, mut left: Option<usize>) -> Vec<usize> {
    let mut batches = Vec::new();
    loop {
        if left == Some(0) {
            job.cancel();
            return batches;
        }
        let mut budget =
            Budget::new(left.unwrap_or(u32::MAX as usize).min(u32::MAX as usize) as u32);
        let poll = job.step(&mut budget);
        if let Some(left) = &mut left {
            *left -= budget.spent as usize;
        }
        match poll {
            Poll::Yielded => (),
            Poll::Done(_) => return batches,
            Poll::Refused(reason) => panic!("{reason:?}"),
            Poll::NeedsShaping(batch) => {
                batches.push(batch.requests.len());
                for (ticket, input) in batch.requests {
                    let run = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(run)).unwrap();
                }
            }
        }
    }
}

#[test]
fn a_paragraph_posts_all_its_missing_runs_together() {
    for (text, runs) in [
        ("one אב.".into(), 3),
        ("one אב two".into(), 4),
        ("oneאבtwo".into(), 3),
        ("aא".repeat(25), 50),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        tree.set_text(root, text);
        let owner = LayoutReleases::default();
        let mut job = owner.job(1, 1, tree, solvers());
        job.start(root, space(390), Solver::Block).unwrap();
        let batches = settle(&mut job, None);
        println!("BATCH {runs} runs {batches:?}");
        assert_eq!(batches, [runs]);
    }
}

#[test]
fn a_tab_posts_its_space_measurement_with_the_paragraph() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    tree.set_text(root, "a\tא".into());
    tree.set_text_style(
        root,
        TextStyle {
            white_space: WhiteSpace::Pre,
            ..Default::default()
        },
    );
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, tree, solvers());
    job.start(root, space(390), Solver::Block).unwrap();
    assert_eq!(settle(&mut job, None), [4]);
}

/// A block of more than one chunk of lines publishes them as one list, under the hash
/// taken as they were written: its measure and its layout offer equal lists, and the
/// second is found to be the first.
#[test]
fn lines_of_several_chunks_are_published_as_one_list() {
    let mut tree = SimpleTree::default();
    let root = BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        ..Default::default()
    };
    let root = tree.insert(None, root);
    let column = BoxStyle {
        size: [LengthValue::Px(10.), LengthValue::Auto],
        ..block()
    };
    let column = tree.insert(Some(root), column);
    tree.set_text(column, "of ".repeat(600));
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, tree, solvers());
    job.start(root, space(390), Solver::Flex).unwrap();
    settle(&mut job, None);
    let arena = job.arena();
    let root = arena.get(job.accepted_root().unwrap());
    let column = arena.get(root.children.iter().next().unwrap().fragment);
    let lines = arena.lines(column.lines.expect("the column holds its lines"));
    assert_eq!(lines.len(), 600);
    assert!(lines
        .windows(2)
        .all(|pair| pair[0].origin.y < pair[1].origin.y));
    let mut lookup = LineIntern::of(lines.to_vec());
    let again = loop {
        if let Some(id) = arena.poll_lines(&mut lookup, &mut Budget::new(u32::MAX)) {
            break id;
        }
    };
    assert_eq!(*lines, *arena.lines(again));
}

/// The drop of a job hands its storage to its release owner, whoever runs it: the
/// destructor called plainly on every tree, and called by an unwind through a live job,
/// bracketed where the unwind runs it. The rest of that unwind is the runtime's
/// unwinder, which the property excludes: it is printed and compared with nothing.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn the_drop_of_a_job_and_an_outstanding_batch() {
    refuse_a_debug_build();
    let mut failures = Vec::new();
    for tree in Tree::ALL {
        let (data, root, solver) = build(tree);
        let owner = LayoutReleases::default();
        let mut job = owner.job(1, 1, data, solvers());
        job.start(root, space(390), solver).unwrap();
        settle(&mut job, None);
        job.start(root, space(430), solver).unwrap();
        settle(&mut job, cancel(tree, Seed::None));
        let (_, reading) = bracket(|| drop(job));
        println!("END {} plain-drop {}", tree.name(), reading.instructions);
        if reading.instructions > BOUND {
            failures.push(tree.name());
        }
    }
    {
        let owner = LayoutReleases::default();
        let (data, root, solver) = build(Tree::List);
        let mut job = owner.job(1, 1, data, solvers());
        job.start(root, space(390), solver).unwrap();
        settle(&mut job, None);
        struct Share<'a>(
            Option<LiveJob<SimpleTree, &'a LayoutReleases>>,
            &'a Cell<u64>,
        );
        impl Drop for Share<'_> {
            fn drop(&mut self) {
                let job = self.0.take();
                self.1.set(bracket(|| drop(job)).1.instructions);
            }
        }
        let share = Cell::new(0);
        let live = Share(Some(job), &share);
        let (_, whole) = bracket(|| {
            let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let _live = live;
                std::panic::resume_unwind(Box::new(()));
            }));
            assert!(unwind.is_err());
        });
        println!(
            "RUNTIME unwind through a live list job {} system {}, the job's share {}",
            whole.instructions,
            whole.system,
            share.get()
        );
        println!("END list drop-inside-an-unwind {}", share.get());
        if share.get() > BOUND {
            failures.push("drop-inside-an-unwind");
        }
    }

    let (data, root, solver) = build(Tree::MixedWord);
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, data, solvers());
    job.start(root, space(390), solver).unwrap();
    let batch = loop {
        match job.step(&mut Budget::new(4096)) {
            Poll::NeedsShaping(batch) => break batch,
            Poll::Yielded => (),
            _ => panic!("expected the outstanding mixed-script batch"),
        }
    };
    assert_eq!(batch.requests.len(), 50_000);
    let (_, cancel) = bracket(|| job.cancel());
    let (_, stop) = bracket(|| drop(job));
    println!(
        "END mixed-word outstanding-batch cancel {} drop {}",
        cancel.instructions, stop.instructions
    );
    if cancel.instructions.max(stop.instructions) > BOUND {
        failures.push("outstanding-batch");
    }
    drop(batch);
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn list_transaction_end() {
    refuse_a_debug_build();
    let mut failures = Vec::new();
    for rollback in [false, true] {
        let (data, root, solver) = build(Tree::List);
        let owner = LayoutReleases::default();
        let mut job = owner.job(1, 1, data, solvers());
        job.start(root, space(390), solver).unwrap();
        settle(&mut job, None);
        job.begin_txn();
        // Set a geometry-affecting field on every box. This exercises the undo
        // log even when the boxes' other computed values stay the same.
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            nodes.extend_from_slice(job.tree().children(node));
            let mut style = job.tree().style(node).clone();
            style.padding[0] = LengthValue::Px(7.);
            job.txn_set_style(node, style);
        }
        let ending = if rollback { "rollback" } else { "commit" };
        let mut peak = 0;
        loop {
            let (done, reading) = bracket(|| {
                let mut budget = Budget::new(1);
                if rollback {
                    job.rollback_txn(&mut budget).is_some()
                } else {
                    job.commit_txn(&mut budget)
                }
            });
            peak = peak.max(reading.instructions);
            if done {
                break;
            }
        }
        println!("END list {ending} {peak}");
        if peak > BOUND {
            failures.push(ending);
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn every_box_changes_in_the_revalidation_receipt() {
    refuse_a_debug_build();
    let (data, root, solver) = build(Tree::Removal);
    let owner = LayoutReleases::default();
    let mut job = owner.job(1, 1, data, solvers());
    let roots = [(root, space(390), solver)];
    let mut peaks = Vec::new();
    for changed in [false, true] {
        job.begin_txn();
        if changed {
            let mut nodes = vec![root];
            while let Some(node) = nodes.pop() {
                nodes.extend_from_slice(job.tree().children(node));
                let mut style = job.tree().style(node).clone();
                style.size = [LengthValue::Px(8.), LengthValue::Px(9.)];
                job.txn_set_style(node, style);
            }
        }
        let slices = LayoutCheckpoints::default();
        let (result, peak) = {
            let mut poll = std::pin::pin!(job.txn_revalidate_roots(&roots, &slices));
            let mut peak = 0;
            loop {
                let (next, sample) = bracket(|| slices.poll(poll.as_mut(), &mut Budget::new(1)));
                peak = peak.max(sample.instructions);
                if let std::task::Poll::Ready(answer) = next {
                    break (answer.unwrap(), peak);
                }
            }
        };
        if changed {
            let updates = result
                .receipts
                .iter()
                .flat_map(|(_, _, r)| &r.ops)
                .filter(|op| matches!(op, ReceiptOp::Update { .. }))
                .count();
            assert_eq!(updates, 10_001);
        }
        println!("END all-changed revalidate-{changed} {peak}");
        peaks.push(peak);
        // The commit of what the revalidation changed, a step a call.
        let mut peak = 0;
        loop {
            let (done, sample) = bracket(|| job.commit_txn(&mut Budget::new(1)));
            peak = peak.max(sample.instructions);
            if done {
                break;
            }
        }
        println!("END all-changed commit-{changed} {peak}");
        peaks.push(peak);
    }
    assert!(peaks.into_iter().all(|p| p <= BOUND));
}

/// A panic raised inside a solver's step: the job's frames reach its owner, and the
/// whole unwind is read. The reading is the runtime's unwinder, which the property
/// excludes; it is held to the same figure here so that it does not grow unseen, by the
/// hourly unit and not by the property's command, which skips the tests named `unwind`.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn unwind_inside_a_poll_hands_the_active_frame_to_its_owner() {
    refuse_a_debug_build();
    struct UnwindOnReply(Box<dyn SolverFrame>);
    impl SolverFrame for UnwindOnReply {
        fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
            if ctx.shaping.len() == 50_000 {
                std::panic::resume_unwind(Box::new(()));
            }
            self.0.step(ctx, budget)
        }
    }
    let (data, root, solver) = build(Tree::MixedWord);
    let owner = LayoutReleases::default();
    let registry = SolverRegistry::new(|n, q| {
        Ok(Box::new(UnwindOnReply(exact_layout_block::block_factory(
            n, q,
        )?)))
    });
    let mut job = owner.job(1, 1, data, registry);
    job.start(root, space(390), solver).unwrap();
    let batch = loop {
        match job.step(&mut Budget::new(4096)) {
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => break batch,
            _ => panic!("expected the mixed-script batch"),
        }
    };
    assert_eq!(batch.requests.len(), 50_000);
    for (ticket, input) in batch.requests {
        let run = DeterministicShaper::default().shape(&input.request());
        job.deliver_shaping(ticket, Ok(run)).unwrap();
    }
    let mut live = Some(job);
    loop {
        let (outcome, sample) = bracket(|| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut job = live.take().unwrap();
                let result = job.step(&mut Budget::new(1));
                live = Some(job);
                result
            }))
        });
        match outcome {
            Err(_) => {
                println!(
                    "END mixed-word unwind-in-poll {} system {}",
                    sample.instructions, sample.system
                );
                assert!(sample.instructions <= BOUND);
                break;
            }
            Ok(Poll::Yielded) => (),
            Ok(_) => panic!("expected the frame to unwind"),
        }
    }
}

#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn unwinding_without_a_job_reads_the_host_runtime() {
    refuse_a_debug_build();
    let (unwind, sample) =
        bracket(|| std::panic::catch_unwind(|| std::panic::resume_unwind(Box::new(()))));
    assert!(unwind.is_err());
    println!(
        "HOST unwind {} system {}",
        sample.instructions, sample.system
    );
}

/// The same unwind in a fresh image of this binary, where the runtime's unwinder reads
/// its tables for the first time: beside the property, as the test it runs is.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn freshly_mapped_solver_unwind_is_bounded() {
    refuse_a_debug_build();
    let dir = std::env::temp_dir().join(format!("exact-layout-unwind-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let image = dir.join("bounded_runs");
    let child = std::fs::copy(std::env::current_exe().unwrap(), &image).and_then(|_| {
        std::process::Command::new(image)
            .args([
                "--ignored",
                "--exact",
                "endings::unwind_inside_a_poll_hands_the_active_frame_to_its_owner",
                "--nocapture",
            ])
            .output()
    });
    std::fs::remove_dir_all(dir).unwrap();
    let child = child.unwrap();
    let out = String::from_utf8(child.stdout).unwrap();
    let reading = out
        .lines()
        .find(|s| s.contains("END mixed-word unwind-in-poll"))
        .unwrap();
    println!("FRESH {reading}");
    assert!(child.status.success(), "{out}");
}

/// Polls the layout in flight for at most `limit` charges: the charges spent, and
/// whether it was accepted.
fn spend(job: &mut LayoutJob, limit: u64) -> (u64, bool) {
    let mut spent = 0;
    while spent < limit {
        let mut budget = Budget::new((limit - spent).min(u64::from(u32::MAX)) as u32);
        let poll = job.step(&mut budget);
        spent += u64::from(budget.spent);
        match poll {
            Poll::Yielded => (),
            Poll::Done(_) => return (spent, true),
            Poll::Refused(reason) => panic!("{reason:?}"),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let run = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(run)).unwrap();
                }
            }
        }
    }
    (spent, false)
}

/// The dearest call a host makes after a layout is cancelled nine tenths of the way
/// through, when its frames have released nothing: the cancellation, each release asked
/// of the job (`reclaim`) or none, the job's drop and each poll of its retirement.
fn cancelled(build: &dyn Fn() -> (SimpleTree, NodeKey, Solver), reclaim: bool) -> u64 {
    let laid_out = |limit: Option<u64>| {
        let (data, root, solver) = build();
        let owner = LayoutReleases::default();
        let mut job = owner.job(1, 1, data, solvers());
        job.start(root, space(390), solver).unwrap();
        assert!(spend(&mut job, u64::MAX).1);
        while job.drain_releases(RELEASE_PER_CHARGE) != 0 {}
        job.start(root, space(430), solver).unwrap();
        let (spent, accepted) = spend(&mut job, limit.unwrap_or(u64::MAX));
        assert_eq!(accepted, limit.is_none());
        let mut peak = 0;
        if limit.is_some() {
            peak = bracket(|| job.cancel()).1.instructions;
            while reclaim {
                let (released, reading) = bracket(|| job.drain_releases(1));
                peak = peak.max(reading.instructions);
                if released == 0 {
                    break;
                }
            }
        }
        peak = peak.max(bracket(|| drop(job)).1.instructions);
        loop {
            let (finished, reading) = bracket(|| owner.step(&mut Budget::new(1)));
            peak = peak.max(reading.instructions);
            if finished {
                break;
            }
        }
        (spent, peak)
    };
    let (whole, _) = laid_out(None);
    laid_out(Some(whole * 9 / 10)).1
}

/// A finished frame has released what it held a step at a time; a cancelled one has
/// not. The list and the grid, and a root of each solver over 60,000 boxes.
#[test]
#[ignore = "release arm64 macOS instruction readings; run alone"]
fn a_cancelled_frame_is_released_a_step_at_a_time() {
    refuse_a_debug_build();
    let wide = |solver| move || trees::wide(solver, 60_000);
    let endings: [(&str, Box<dyn Fn() -> (SimpleTree, NodeKey, Solver)>); 5] = [
        ("list", Box::new(|| build(Tree::List))),
        ("grid", Box::new(|| build(Tree::Grid))),
        ("wide-flex", Box::new(wide(Solver::Flex))),
        ("wide-grid", Box::new(wide(Solver::Grid))),
        ("wide-block", Box::new(wide(Solver::Block))),
    ];
    let mut failures = Vec::new();
    for (name, build) in &endings {
        for reclaim in [false, true] {
            let peak = cancelled(build, reclaim);
            let path = if reclaim { "released" } else { "dropped" };
            println!("END {name} cancelled-and-{path} {peak}");
            if peak > BOUND {
                failures.push(format!("{name} {path} {peak}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}
