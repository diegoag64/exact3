//! A `border-box` item with `aspect-ratio: auto w / h` relates its content
//! box: a minimum height transfers through the ratio after its padding and
//! border are taken off (CSS Sizing 4 §5.1). The same item sizes a
//! min-content grid column, a flex row item and a float, in all three
//! solvers.
use super::{
    read::read,
    tests::{browser_captures, captures_for, ledger_for},
    Control, Extra, C,
};
use crate::property::{Border, Breadth, Extent, Floor, Property as P, Size, Template, Track};
use exact_layout::{AlignItems, BoxSizing, Display, FloatSide};

const FILE: &str = "controls-auto-ratio-minimum-solvers.tsv";

fn controls() -> Vec<Control> {
    let mut cases = Vec::new();
    for container in ["grid", "flex", "float"] {
        for (w, h) in [(2, 1), (3, 7)] {
            for (padding, border) in [(0, 0), (20, 0), (13, 3)] {
                for (minimum, sizing) in [
                    (100, BoxSizing::BorderBox),
                    (57, BoxSizing::BorderBox),
                    (100, BoxSizing::ContentBox),
                ] {
                    let mut item = C::div()
                        .p(P::BoxSizing(sizing))
                        .x(Extra::AutoRatio(w, h))
                        .p(P::MinHeight(Size::Px(minimum)))
                        .p(P::PaddingTop(Extent::Px(padding)))
                        .p(P::PaddingLeft(Extent::Px(padding / 2)))
                        .p(P::BorderBottom(Border(border)));
                    let root = C::div().p(P::Width(Size::Px(611)));
                    let root = match container {
                        "grid" => root
                            .p(P::Display(Display::Grid))
                            .p(P::AlignItems(AlignItems::Start))
                            .p(P::GridColumns(Template::tracks(vec![Track::Breadth(
                                Breadth::Floor(Floor::MinContent),
                            )]))),
                        "flex" => root
                            .p(P::Display(Display::Flex))
                            .p(P::AlignItems(AlignItems::Start)),
                        _ => {
                            item = item.x(Extra::Float(FloatSide::Left));
                            root
                        }
                    };
                    cases.push(Control {
                        family: "auto-ratio-minimum-solvers",
                        name: format!(
                            "{container} {w}/{h} {padding}px padding {border}px border {minimum}px {sizing:?}"
                        ),
                        root: root.child(item),
                        job_root: false,
                    });
                }
            }
        }
    }
    cases
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_auto_ratio_minimum_solvers_match_their_captures() {
    browser_captures(FILE, &controls());
}

#[test]
fn auto_ratio_minimum_solvers_match_browser() {
    let cases = controls();
    let stored = captures_for(FILE);
    let readings: Vec<_> = cases.iter().map(read).collect();
    let ledger = ledger_for(&cases, &readings, &stored);
    assert_eq!(
        ledger,
        "# family\tcontrols\tdiffering\n# auto-ratio-minimum-solvers\t54\t0\n"
    );
}
