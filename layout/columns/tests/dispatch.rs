use exact_layout::*;
use std::num::NonZeroU16;

fn fixture(columns: bool, linked: bool) -> (LayoutJob, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut style = BoxStyle {
        display: Display::Block,
        size: [LengthValue::Px(63.), LengthValue::Px(15.)],
        ..BoxStyle::default()
    };
    if columns {
        style.column_style_mut().count = NonZeroU16::new(2);
        style.column_style_mut().fill = ColumnFill::Auto;
    }
    let root = tree.insert(None, style);
    for _ in 0..2 {
        tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                size: [LengthValue::Auto, LengthValue::Px(15.)],
                ..BoxStyle::default()
            },
        );
    }
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
    if linked {
        exact_layout_columns::register_columns(&mut registry);
    }
    (LayoutJob::new(1, 1, tree, registry), root)
}

fn run(job: &mut LayoutJob, root: NodeKey) -> Result<AcceptedLayout, LayoutRefusal> {
    let space = ConstraintSpace::root([Available::MaxContent; 2], EnvRevision(0));
    job.start(root, space, Solver::Block)?;
    for _ in 0..1024 {
        match job.step(&mut Budget::new(1)) {
            Poll::Done(layout) => return Ok(layout),
            Poll::Refused(reason) => return Err(reason),
            Poll::Yielded => (),
            other => panic!("{other:?}"),
        }
    }
    panic!("layout did not finish");
}

#[test]
fn only_a_multicol_container_selects_the_optional_factory() {
    let make = |columns, linked| {
        let (mut job, root) = fixture(columns, linked);
        let layout = run(&mut job, root)?;
        let fragment = job.arena().get(layout.root);
        let second = fragment.children.get(1).unwrap();
        Ok(second.offset)
    };
    assert_eq!(make(false, false), make(false, true));
    assert_eq!(
        make(true, false),
        Err(LayoutRefusal::UnlinkedSolver("columns"))
    );
    let second = make(true, true).unwrap();
    assert!(second.x > LayoutUnit::ZERO);
    assert_eq!(second.y, LayoutUnit::ZERO);
}
