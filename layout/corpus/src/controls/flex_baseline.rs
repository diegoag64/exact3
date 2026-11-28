use super::{
    read::read,
    tests::{browser_captures, captures_for, ledger_for},
    Control, C,
};
use crate::property::{Extent, Length, Property as P, Size};
use exact_layout::{AlignItems, Direction, Display, FlexDirection, FlexWrap};

const FILE: &str = "controls-flex-column-baseline.tsv";

fn cases() -> Vec<Control> {
    let mut out = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for flow in [FlexDirection::Column, FlexDirection::ColumnReverse] {
            for wrap in [FlexWrap::Nowrap, FlexWrap::Wrap, FlexWrap::WrapReverse] {
                for (width, margin) in [(19, 0), (211, 13), (379, -4)] {
                    let item = |width, margin_left| {
                        C::div()
                            .p(P::Width(Size::Px(width)))
                            .p(P::Height(Size::Px(57)))
                            .p(P::FlexShrink(crate::property::Factor(0)))
                            .p(P::MarginLeft(Length::Px(margin_left)))
                            .p(P::MarginRight(Length::Px(margin)))
                    };
                    let root = C::div()
                        .p(P::Display(Display::Flex))
                        .p(P::Direction(direction))
                        .p(P::FlexDirection(flow))
                        .p(P::FlexWrap(wrap))
                        .p(P::AlignItems(AlignItems::Baseline))
                        .p(P::Width(Size::Px(613)))
                        .p(P::Height(Size::Px(135)))
                        .p(P::RowGap(Extent::Px(3)))
                        .children([
                            item(width, margin),
                            item(width / 2 + 1, margin + 3),
                            item(width + 9, 1),
                        ]);
                    out.push(Control {
                        family: "flex-column-baseline",
                        name: format!(
                            "{direction:?} {flow:?} {wrap:?} {width}px {margin}px margin"
                        ),
                        root,
                        job_root: false,
                    });
                }
            }
        }
    }
    out
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_flex_column_baseline_matches_its_capture() {
    browser_captures(FILE, &cases());
}

#[test]
fn flex_column_baseline_matches_the_browser() {
    let cases = cases();
    let stored = captures_for(FILE);
    let readings: Vec<_> = cases.iter().map(read).collect();
    let actual = ledger_for(&cases, &readings, &stored);
    assert_eq!(
        actual,
        "# family\tcontrols\tdiffering\n# flex-column-baseline\t36\t0\n"
    );
    let seeded: Vec<_> = cases
        .iter()
        .cloned()
        .map(|mut case| {
            case.root
                .properties
                .push(P::AlignItems(AlignItems::FlexStart));
            read(&case)
        })
        .collect();
    let seeded = ledger_for(&cases, &seeded, &stored);
    assert!(seeded.lines().skip(2).count() >= 12, "{seeded}");
}
