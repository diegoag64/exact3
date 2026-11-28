//! A static box translated by pixels: the recorded adapter lowers the
//! translation to relative positioning. These controls ask whether the
//! scrollable overflow it propagates is the same: a child wider than its
//! parent, translated toward and away from the overflowing edge, inside an
//! overflow-visible parent and a scroller.
use super::{
    effects::Effect,
    read::read,
    tests::{browser_captures, captures_for, ledger_for},
    Control, Extra, C,
};
use crate::property::{Property as P, Size};
use exact_layout::Overflow;

const FILE: &str = "controls-translate-overflow.tsv";

fn controls() -> Vec<Control> {
    let mut controls = Vec::new();
    for (child, parent) in [(130, 100), (90, 100)] {
        for x in [-40., -10., 0., 25., 40.] {
            for y in [0., 17.] {
                let moved = C::div()
                    .p(P::Width(Size::Px(child)))
                    .p(P::Height(Size::Px(20)))
                    .x(Extra::Effect(Effect::Translate([x, y])));
                let parent_box = C::div()
                    .p(P::Width(Size::Px(parent)))
                    .p(P::Height(Size::Px(30)))
                    .child(moved);
                controls.push(Control {
                    family: "translate-overflow",
                    name: format!("{child}px child in {parent}px parent translated {x} {y}"),
                    root: C::div()
                        .p(P::Width(Size::Px(110)))
                        .p(P::Height(Size::Px(40)))
                        .p(P::Overflow(Overflow::Auto))
                        .child(parent_box),
                    job_root: false,
                });
            }
        }
    }
    controls
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_translate_overflow_matches_its_captures() {
    browser_captures(FILE, &controls());
}

#[test]
fn translate_overflow_matches_browser() {
    let cases = controls();
    let stored = captures_for(FILE);
    let readings: Vec<_> = cases.iter().map(read).collect();
    let ledger = ledger_for(&cases, &readings, &stored);
    assert_eq!(
        ledger,
        "# family\tcontrols\tdiffering\n# translate-overflow\t20\t0\n"
    );
}
