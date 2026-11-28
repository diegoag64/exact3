use super::{
    effects::Effect,
    read::read,
    tests::{browser_captures, captures_for, ledger_for},
    Control, Extra, Part, C,
};
use crate::property::{Border, Extent, Length, Property as P, Size};
use exact_layout::{Display, Position};

const FILE: &str = "controls-positioning-effects.tsv";

fn controls() -> Vec<Control> {
    let effects = [
        Effect::Filter,
        Effect::BackdropFilter,
        Effect::Rotate,
        Effect::Scale,
        Effect::Transform,
        Effect::Translate([-11.25, 37.5]),
        Effect::Translate([63., -19.]),
    ];
    let mut controls = Vec::new();
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (w, h, padding) in [(19, 43, 0), (257, 111, 19), (401, 87, 47)] {
            for effect in effects {
                let child = C::div()
                    .p(P::Position(Position::Absolute))
                    .p(P::Left(Length::Percent(11)))
                    .p(P::Bottom(Length::Px(3)))
                    .p(P::Width(Size::Percent(53)))
                    .p(P::Height(Size::Px(11)));
                let containing = C::div()
                    .p(P::Display(display))
                    .p(P::Width(Size::Px(w)))
                    .p(P::Height(Size::Px(h)))
                    .p(P::MarginLeft(Length::Px(73)))
                    .p(P::MarginTop(Length::Px(71)))
                    .p(P::PaddingLeft(Extent::Px(padding)))
                    .p(P::BorderBottom(Border(3)))
                    .x(Extra::Effect(effect))
                    .child(child);
                controls.push(Control {
                    family: "positioning-effects",
                    name: format!("{display:?} {w}x{h} padding {padding} {effect:?}"),
                    root: C::div()
                        .p(P::Position(Position::Relative))
                        .p(P::Height(Size::Px(351)))
                        .p(P::Width(Size::Px(697)))
                        .p(P::PaddingTop(Extent::Px(1)))
                        .child(containing),
                    job_root: false,
                });
            }
        }
    }
    controls
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_positioning_effects_match_their_captures() {
    browser_captures(FILE, &controls());
}

#[test]
fn positioning_effects_match_browser() {
    let controls = controls();
    let stored = captures_for(FILE);
    let readings: Vec<_> = controls.iter().map(read).collect();
    let ledger = ledger_for(&controls, &readings, &stored);
    assert_eq!(
        ledger,
        "# family\tcontrols\tdiffering\n# positioning-effects\t63\t0\n"
    );
    let seeded: Vec<_> = controls
        .iter()
        .cloned()
        .map(|mut control| {
            let Part::Box(containing) = &mut control.root.parts[0] else {
                unreachable!()
            };
            containing.extra.clear();
            read(&control)
        })
        .collect();
    let ledger = ledger_for(&controls, &seeded, &stored);
    assert_eq!(ledger.lines().skip(2).count(), controls.len(), "{ledger}");
}
