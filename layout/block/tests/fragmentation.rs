use exact_layout::*;
use exact_layout_block::block_factory;

fn px(value: i32) -> LayoutUnit {
    LayoutUnit::from_raw(value * 64)
}

fn fragmentainer(height: i32) -> ConstraintSpace {
    let mut space = ConstraintSpace::root(
        [Available::Definite(px(80)), Available::MaxContent],
        EnvRevision(0),
    );
    space.fragmentainer = Some(Fragmentainer {
        available_block: px(height),
        break_rules: BreakRules::COLUMN_CONTENT,
    });
    space
}

fn fixture() -> (LayoutSession, NodeKey, [NodeKey; 3]) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Block,
            ..BoxStyle::default()
        },
    );
    let children = [20., 20., 12.].map(|height| {
        let mut style = BoxStyle::default();
        style.display = Display::Block;
        style.size[1] = LengthValue::Px(height);
        style.overflow = [Overflow::Hidden; 2];
        tree.insert(Some(root), style)
    });
    (
        LayoutReleases::default().into_job(1, 1, tree, SolverRegistry::new(block_factory)),
        root,
        children,
    )
}

fn finish(job: &mut LayoutJob) -> AcceptedLayout {
    for _ in 0..512 {
        match job.step(&mut Budget::new(1)) {
            Poll::Done(layout) => return layout,
            Poll::Yielded => (),
            other => panic!("unexpected layout answer {other:?}"),
        }
    }
    panic!("fragment did not finish");
}

fn children_of(job: &LayoutJob, id: FragmentId) -> Vec<(NodeKey, LayoutUnit)> {
    job.arena()
        .get(id)
        .children
        .iter()
        .map(|child| (job.arena().get(child.fragment).node, child.offset.y))
        .collect()
}

/// Block flow takes a column offer only as the unbounded one for anonymous
/// column contents, which it lays out unbroken; the columns crate cuts the
/// columns. A bounded offer or a continuation is refused by name.
#[test]
fn block_flow_lays_out_column_content_unbroken_and_refuses_a_bounded_offer() {
    let (mut job, root, children) = fixture();
    let mut space = fragmentainer(0);
    space.fragmentainer.as_mut().unwrap().available_block = LayoutUnit::MAX;
    job.start(root, space, Solver::Block).unwrap();
    let layout = finish(&mut job);
    assert_eq!(
        children_of(&job, layout.root),
        [
            (children[0], px(0)),
            (children[1], px(20)),
            (children[2], px(40))
        ]
    );
    assert_eq!(job.arena().get(layout.root).break_token, None);
    for height in [0, 35] {
        let (mut job, root, _) = fixture();
        job.start(root, fragmentainer(height), Solver::Block)
            .unwrap();
        loop {
            match job.step(&mut Budget::new(1)) {
                Poll::Yielded => (),
                Poll::Refused(reason) => {
                    assert_eq!(reason, LayoutRefusal::UnsupportedSpace);
                    break;
                }
                other => panic!("a bounded column offer was not refused: {other:?}"),
            }
        }
    }
}
