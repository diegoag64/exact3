#![forbid(unsafe_code)]
//! Block flow registered without inline formatting: a plan that lays out
//! no text links none of the text crates.
use exact_layout::*;
fn main() {
    let registry = SolverRegistry::new(exact_layout_block::block_factory_without_inline);
    let mut tree = SimpleTree::default();
    let block = |height: f32| BoxStyle {
        display: Display::Block,
        size: [LengthValue::Auto, LengthValue::Px(height)],
        ..Default::default()
    };
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Block,
            ..Default::default()
        },
    );
    for height in [12., 30., 7.] {
        tree.insert(Some(root), block(height));
    }
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, registry);
    let width = LayoutUnit::from_raw(160 * 64);
    job.start(
        root,
        ConstraintSpace::root(
            [Available::Definite(width), Available::MaxContent],
            EnvRevision(0),
        ),
        Solver::Block,
    )
    .unwrap();
    loop {
        match job.step(&mut Budget::new(64)) {
            Poll::Done(a) => {
                let f = job.arena().get(a.root);
                println!("{} × {} px", f.size.width.to_f64(), f.size.height.to_f64());
                break;
            }
            Poll::Yielded => (),
            other => panic!("unexpected {other:?}"),
        }
    }
}
