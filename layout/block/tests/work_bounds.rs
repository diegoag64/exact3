#![cfg(debug_assertions)]

mod common;
use common::*;
use exact_layout::*;
use std::time::{Duration, Instant};

const SLICE: u32 = 8;

#[derive(Clone, Copy, Debug)]
enum Operation {
    Lines,
    GridRatio,
    FlexColumns,
}

impl Operation {
    fn count(self, work: &LayoutWork) -> u32 {
        match self {
            Self::Lines => work.line_boxes,
            Self::GridRatio => work.grid_ratio_items,
            Self::FlexColumns => work.flex_items,
        }
    }
}

struct RepeatedTraversal {
    frame: Box<dyn SolverFrame>,
    seed: Option<Operation>,
}

impl SolverFrame for RepeatedTraversal {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if let Some(operation) = self.seed.take() {
            for _ in 0..2 {
                match operation {
                    Operation::Lines => {
                        for line in ctx.tree.text(ctx.node).lines() {
                            std::hint::black_box(line);
                            budget.layout_work.line_boxes += 1;
                        }
                    }
                    Operation::GridRatio | Operation::FlexColumns => {
                        let visits = match operation {
                            Operation::GridRatio => &mut budget.layout_work.grid_ratio_items,
                            _ => &mut budget.layout_work.flex_items,
                        };
                        for &child in ctx.tree.children(ctx.node) {
                            std::hint::black_box(ctx.tree.style(child));
                            *visits += 1;
                        }
                    }
                }
            }
        }
        self.frame.step(ctx, budget)
    }
}

fn seeded_registry(operation: Operation) -> SolverRegistry {
    registry().with_configured_factory(move |question| {
        let factory = match (operation, question.solver) {
            (Operation::Lines, Solver::Block) => exact_layout_block::block_factory,
            (Operation::GridRatio, Solver::Grid) => registry().grid,
            (Operation::FlexColumns, Solver::Flex) => exact_layout_flex::flex_factory,
            _ => return None,
        };
        Some(factory(question.node, &question.kind).map(|frame| {
            Box::new(RepeatedTraversal {
                frame,
                seed: Some(operation),
            }) as Box<dyn SolverFrame>
        }))
    })
}

#[derive(Debug, Default)]
struct Reading {
    charges: u32,
    questions: u32,
    peak_questions: u32,
    visits: u32,
    peak_visits: u32,
    time: Duration,
}

fn measure(
    job: &mut LayoutJob,
    root: NodeKey,
    solver: Solver,
    width: i32,
    operation: Operation,
) -> (FragmentId, Reading) {
    job.start(root, space(width), solver).unwrap();
    let start = Instant::now();
    let mut reading = Reading::default();
    let fragment = loop {
        let mut budget = Budget::new(SLICE);
        let result = job.step(&mut budget);
        let visits = operation.count(&budget.layout_work);
        reading.visits += visits;
        reading.peak_visits = reading.peak_visits.max(visits);
        reading.charges += budget.spent;
        reading.questions += budget.layout_work.child_questions;
        reading.peak_questions = reading
            .peak_questions
            .max(budget.layout_work.child_questions);
        match result {
            Poll::Yielded => assert!(budget.spent > 0),
            Poll::Done(accepted) => break accepted.root,
            Poll::NeedsShaping(batch) => {
                let mut shaper = DeterministicShaper::default();
                for (ticket, input) in batch.requests {
                    job.deliver_shaping(ticket, Ok(shaper.shape(&input.request())))
                        .unwrap();
                }
            }
            other => panic!("{other:?}"),
        }
    };
    reading.time = start.elapsed();
    (fragment, reading)
}

fn check_bound(
    reading: &Reading,
    visits: std::ops::RangeInclusive<u32>,
    charge_bound: u32,
    seeded: bool,
) {
    let accepted = visits.contains(&reading.visits)
        && reading.peak_visits <= SLICE
        && reading.peak_questions <= SLICE
        && reading.charges <= charge_bound;
    if seeded {
        assert!(
            reading.peak_visits > SLICE,
            "seed failed to repeat a traversal: {reading:?}"
        );
    }
    assert_eq!(accepted, !seeded, "{reading:?}");
}

#[test]
fn line_overflow_has_constant_work_per_published_line() {
    let operation = Operation::Lines;
    for n in [8, 64] {
        for seeded in [false, true] {
            let text = |word| {
                std::iter::repeat_n(word, n as usize)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, sized(50., 5.));
            tree.set_text(root, text("x"));
            tree.set_text_style(
                root,
                TextStyle {
                    white_space: WhiteSpace::Pre,
                    line_height: Some(px(20)),
                    ..Default::default()
                },
            );
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let mut job = LayoutJob::new(1, 1, tree, factories);
            for word in ["x", "y"] {
                if word == "y" {
                    let edited = text(word);
                    job.write(move |tree| tree.set_text(root, edited));
                }
                let (id, reading) = measure(&mut job, root, Solver::Block, 50, operation);
                let fragment = job.arena().get(id);
                assert_eq!(fragment.overflow.height, px(20 * n as i32));
                assert_eq!(fragment.size.height, px(5));
                println!("{n} lines, seed {seeded}, text {word}: {reading:?}");
                check_bound(&reading, n..=n, 128 + 96 * n, seeded);
            }
        }
    }
}

#[test]
fn grid_ratio_column_review_bounds_the_work_of_each_turn() {
    let operation = Operation::GridRatio;
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Grid,
                    size: [LengthValue::Px(50.), LengthValue::Auto],
                    ..block()
                },
            );
            let children: Vec<_> = (0..n)
                .map(|_| {
                    let item = tree.insert(
                        Some(root),
                        BoxStyle {
                            aspect_ratio: Some(AspectRatio::new(1., 1.)),
                            ..block()
                        },
                    );
                    tree.insert(Some(item), sized(10., 70.))
                })
                .collect();
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let mut job = LayoutJob::new(1, 1, tree, factories);
            for size in [70, 90] {
                if size == 90 {
                    let first = children[0];
                    job.write(move |tree| tree.set_style(first, sized(10., 90.)));
                }
                let (id, reading) = measure(&mut job, root, Solver::Grid, 50, operation);
                let grid = job.arena().get(id);
                assert_eq!(grid.children.len(), n as usize);
                let item = job.arena().get(grid.children.get(0).unwrap().fragment);
                assert_eq!(item.size.width, px(size));
                assert!(reading.questions >= n);
                println!("{n} grid items, seed {seeded}, width {size}: {reading:?}");
                check_bound(&reading, n..=n, 160 + 256 * n, seeded);
            }
        }
    }
}

#[test]
fn capped_column_work_is_bounded_in_cold_and_restarted_layouts() {
    let operation = Operation::FlexColumns;
    for n in [8, 64] {
        for seeded in [false, true] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, sized(3000., 300.));
            let columns = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    position: Position::Absolute,
                    flex_direction: FlexDirection::ColumnReverse,
                    flex_wrap: FlexWrap::Wrap,
                    max_size: [LengthValue::Auto, LengthValue::Px(100.)],
                    ..block()
                },
            );
            let item = BoxStyle {
                flex_shrink: 0.,
                ..sized(30., 60.)
            };
            let first = tree.insert(Some(columns), item.clone());
            for _ in 1..n {
                tree.insert(Some(columns), item.clone());
            }
            let factories = if seeded {
                seeded_registry(operation)
            } else {
                registry()
            };
            let mut job = LayoutJob::new(1, 1, tree, factories);
            for delta in [0, 10] {
                if delta == 10 {
                    let mut smaller = item.clone();
                    smaller.size[0] = LengthValue::Px(20.);
                    job.write(move |tree| tree.set_style(first, smaller));
                }
                let (id, reading) = measure(&mut job, root, Solver::Block, 3000, operation);
                let parent = job.arena().get(id);
                let flex = job.arena().get(parent.children.get(0).unwrap().fragment);
                assert_eq!(flex.size.width, px(30 * n as i32 - delta));
                assert!(reading.questions >= n);
                println!("{n} flex items, seed {seeded}, delta {delta}: {reading:?}");
                check_bound(&reading, n..=4 * n, 160 + 100 * n, seeded);
            }
        }
    }
}
