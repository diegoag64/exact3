use super::{
    read::read,
    tests::{browser_captures, captures_for, ledger_for},
    Control, Extra, Part, C,
};
use crate::property::{Border, Extent, Property as P, Ratio, Size};
use exact_layout::{AlignItems, BoxSizing, Display};

const FILE: &str = "controls-auto-ratio-box.tsv";

fn controls() -> Vec<Control> {
    let mut cases = Vec::new();
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (w, h, padding, border) in [(1, 3, 1, 0), (2, 1, 5, 2), (13, 7, 29, 13)] {
            for (axis, size) in [
                ("width", 87),
                ("width", 383),
                ("height", 115),
                ("height", 257),
            ] {
                let item = C::div()
                    .p(P::BoxSizing(BoxSizing::BorderBox))
                    .x(Extra::AutoRatio(w, h))
                    .p(if axis == "width" {
                        P::Width(Size::Px(size))
                    } else {
                        P::Height(Size::Px(size))
                    })
                    .p(P::PaddingLeft(Extent::Px(padding)))
                    .p(P::PaddingBottom(Extent::Px(2 * padding)))
                    .p(P::BorderRight(Border(border)));
                cases.push(Control {
                    family: "auto-ratio-box",
                    name: format!(
                        "{display:?} {axis} {size}px {w}/{h} {padding}px padding {border}px border"
                    ),
                    root: C::div()
                        .p(P::Display(display))
                        .p(P::AlignItems(AlignItems::Start))
                        .p(P::Width(Size::Px(697)))
                        .child(item),
                    job_root: false,
                });
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_auto_ratio_boxes_match_their_captures() {
    browser_captures(FILE, &controls());
}

#[test]
fn auto_ratio_boxes_match_browser() {
    let cases = controls();
    let stored = captures_for(FILE);
    let readings: Vec<_> = cases.iter().map(read).collect();
    let ledger = ledger_for(&cases, &readings, &stored);
    assert_eq!(
        ledger,
        "# family\tcontrols\tdiffering\n# auto-ratio-box\t36\t0\n"
    );
    let seeded: Vec<_> = cases
        .iter()
        .cloned()
        .map(|mut case| {
            let Part::Box(item) = &mut case.root.parts[0] else {
                unreachable!()
            };
            let Extra::AutoRatio(w, h) = item.extra.pop().unwrap() else {
                unreachable!()
            };
            item.properties.push(P::AspectRatio(Ratio::new(w, h)));
            read(&case)
        })
        .collect();
    let ledger = ledger_for(&cases, &seeded, &stored);
    assert_eq!(ledger.lines().skip(2).count(), cases.len(), "{ledger}");
}
