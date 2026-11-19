use exact_kernel::{Kernel, Offer};
use exact_runner::Runner;
use exact_scene::*;

fn start(level: u32) -> Runner<()> {
    let plan = contract::compile(&format!(
        "component Title\n  view\n    text \"Title\" role=\"heading\" aria-level={level}\n"
    ))
    .unwrap();
    let mut runner =
        Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    for root in runner.roots() {
        runner.kernel_mut().compute_layout(root, Offer::definite(390., 844.)).unwrap();
    }
    runner
}
fn revision(runner: &Runner<()>) -> Revision {
    Producer::new(1, 1).unwrap().publish(runner.kernel(), &Facts::default()).unwrap().unwrap()
}
fn agrees(runner: &Runner<()>, revision: &Revision) -> Result<(), String> {
    let mut snapshot = Snapshot::default();
    snapshot.apply(revision)?;
    for node in runner.kernel().roots() {
        let n = runner.kernel().node(node).unwrap();
        let heading = snapshot.row::<Heading>(node).ok_or("missing heading level and style")?.0;
        if snapshot.role(node) != Some(Role::Heading)
            || Some(i64::from(heading.level)) != n.props.heading()
            || heading.size != n.text_style().font_size
            || heading.weight != u32::from(n.text_style().font_weight)
        {
            return Err("heading differs from the kernel".into());
        }
    }
    Ok(())
}
#[test]
fn headings_keep_each_level_and_the_resolved_default_text_style() {
    for level in 1..=6 {
        let runner = start(level);
        agrees(&runner, &revision(&runner)).unwrap();
    }
    assert!(SWIFT.contains("case .`heading`: return .header"));
}
#[test]
fn seeded_heading_level_style_and_role_changes_are_refused() {
    let runner = start(2);
    let original = revision(&runner);
    agrees(&runner, &original).unwrap();
    let mut missing = original.clone();
    missing.headings.clear();
    assert!(agrees(&runner, &missing).unwrap_err().contains("missing heading"));
    for level in [0, 7, u32::MAX] {
        let mut bad = original.clone();
        bad.headings[0].level = level;
        assert!(agrees(&runner, &bad).unwrap_err().contains("Heading.level"));
    }
    let mut wrong = original.clone();
    wrong.headings[0].level = 6;
    assert!(agrees(&runner, &wrong).unwrap_err().contains("differs"));
    let mut wrong = original.clone();
    wrong.headings[0].weight = 100;
    assert!(agrees(&runner, &wrong).unwrap_err().contains("differs"));
    let mut wrong = original;
    wrong.roles[0].role = Role::Text as u32;
    assert!(agrees(&runner, &wrong).unwrap_err().contains("differs"));
}

#[test]
fn authored_direction_resolves_alignment_in_each_text_subtree() {
    use exact_kernel::{Direction, TextAlign};
    let plan = contract::compile(
        "component App\n  view\n    column\n      text \"Platform\"\n      column direction=\"rtl\"\n        text \"RTL\"\n        column direction=\"ltr\"\n          text \"LTR\"\n",
    ).unwrap();
    let mut runner =
        Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    for root in runner.roots() {
        runner.kernel_mut().compute_layout(root, Offer::definite(320., 320.)).unwrap();
    }
    let mut snapshot = Snapshot::default();
    snapshot.apply(&revision(&runner)).unwrap();
    let text: Vec<_> = snapshot
        .reading_order()
        .into_iter()
        .filter(|&node| snapshot.role(node) == Some(Role::Text))
        .collect();
    assert_eq!(text.len(), 3);
    for (node, (align, direction)) in text.into_iter().zip([
        (None, None),
        (Some(TextAlign::Right), Some(Direction::Rtl)),
        (Some(TextAlign::Left), Some(Direction::Ltr)),
    ]) {
        let row = snapshot.row::<TextStyle>(node).map(|(style, _)| style);
        assert_eq!(row.map_or(0, |r| r.alignment), align.map_or(0, |a| a as u32 + 1));
        #[cfg(exact_typography)]
        assert_eq!(row.unwrap().direction, direction.map_or(0, |d| d as u32 + 1));
        #[cfg(not(exact_typography))]
        let _ = direction;
    }
}
