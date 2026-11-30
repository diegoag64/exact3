//! Admitted shapes the core lays out unlike the current engine, each recorded by its key in
//! `engine/core-plan/tests/awaited.tsv` (LLP 1190 C10): a core product's geometry is judged
//! against the pinned browser through the LLP 1186 solvers, and a difference from the
//! current engine is recorded, not refused. Each case pins the core's present frame for the
//! node at `path`, so that a change to it is seen; the current engine's frame is printed
//! beside it and not asserted, since that engine is not this record's to hold still.
//!
//! Each of the five is a text whose size is off the 1/64 grid: its width is raised to the
//! unit, its height rounded to it, and a line within a unit of its offer fits. Four more
//! shapes were recorded before the core asked the solvers (a percentage padding on a
//! column from its insets, a box whose only content is padding, a hidden child of a
//! button box and a native button in a fitted column); the solvers lay each out as the
//! current engine does, and the generated families hold them.
use super::*;

/// One recorded difference: its key, its plan, and the core's frame at each pinned path.
struct Difference {
    key: &'static str,
    source: String,
    pins: Vec<(Vec<usize>, [f32; 4])>,
}

fn app(view: &str) -> String {
    format!("component App\n  state on = false\n  action toggle\n    on = not on\n  view\n{view}")
}

fn differences() -> Vec<Difference> {
    vec![
        Difference {
            key: "layout.difference.text-own-width",
            source: app("    row width=100\n      text \"xxxxxxx\" font-size=9\n"),
            pins: vec![(vec![0, 0], [0.0, 0.0, 37.8125, 10.796875])],
        },
        Difference {
            key: "layout.difference.nested-text-width",
            source: app(
                "    row width=100\n      view width=28.796875\n        text \"xxx\" font-size=16\n",
            ),
            pins: vec![(vec![0, 0, 0], [0.0, 0.0, 28.796875, 19.203125])],
        },
        Difference {
            key: "layout.difference.rounded-row-sum",
            source: app(
                "    column\n      row width=59.765625 font-size=15.625 flex-wrap=\"wrap\"\n        text \"xxx\" font-size=\"1.0625em\"\n        text \"xxx\" font-size=\"1.0625em\"\n      row width=59.765625 font-size=15.625\n        text \"xxx\" font-size=\"1.0625em\"\n        text \"xxx\" font-size=\"1.0625em\"\n",
            ),
            pins: vec![
                (vec![0, 0, 1], [0.0, 19.921875, 29.890625, 19.921875]),
                (vec![0, 1, 0], [0.0, 0.0, 29.890625, 19.921875]),
                (vec![0, 1, 1], [29.890625, 0.0, 29.875, 19.921875]),
            ],
        },
        Difference {
            key: "layout.difference.rounded-column-sum",
            source: app(&format!(
                "    view width=320 height=189.9375\n      column position=\"absolute\" inset=0 gap=1\n{}        view height=20 padding=2\n",
                "        text \"x\" font-size=13 flex-shrink=0\n".repeat(10)
            )),
            pins: vec![(vec![0, 0, 10], [0.0, 165.9375, 320.0, 24.0])],
        },
        Difference {
            key: "layout.difference.padded-text-width",
            source: app(
                "    column width=36.796875\n      row\n        text \"xxx\" font-size=16 padding=4\n",
            ),
            pins: vec![(vec![0, 0, 0], [0.0, 0.0, 36.796875, 27.203125])],
        },
    ]
}

#[test]
fn each_recorded_difference_from_the_current_engine_pins_the_cores_frame() {
    let failures = check(differences());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Seed: a pinned frame one grid unit off the core's present one is refused by its key.
#[test]
fn a_pinned_frame_the_core_does_not_publish_is_refused() {
    let mut seeded = differences();
    seeded[0].pins[0].1[3] += 1. / 64.;
    let failures = check(seeded);
    assert!(
        failures.len() == 1 && failures[0].starts_with("layout.difference.text-own-width [0, 0]"),
        "{failures:#?}"
    );
}

/// Every difference the core's frames or the awaited record do not hold as pinned.
fn check(differences: Vec<Difference>) -> Vec<String> {
    let awaited = include_str!("../../../core-plan/tests/awaited.tsv");
    let mut failures = vec![];
    for d in differences {
        if !awaited.lines().any(|l| l.split('\t').next() == Some(d.key)) {
            failures.push(format!("{}: not in the awaited record", d.key));
        }
        let plan = contract::compile(&d.source).unwrap_or_else(|e| panic!("{}: {e:?}", d.key));
        match exact_core_link::admit(&plan) {
            Ok(a) if a.missing.is_empty() => {}
            Ok(a) => {
                failures.push(format!("{}: refused {:?}", d.key, a.missing.keys()));
                continue;
            }
            Err(e) => {
                failures.push(format!("{}: refused {e}", d.key));
                continue;
            }
        }
        let mut run = Run::default();
        let (mut core, mut interim) = hosts(&plan, false).unwrap();
        open(&mut run, &mut core, &mut interim);
        let (ours, theirs) = (frames_by_path(&core.scene), frames_by_path(&interim.scene));
        let float = |f: Option<&[u32; 4]>| f.map(|f| f.map(f32::from_bits));
        for (path, pinned) in &d.pins {
            let (core_frame, current) = (float(ours.get(path)), float(theirs.get(path)));
            println!(
                "{} {path:?}: core {core_frame:?}, current {current:?}",
                d.key
            );
            if core_frame != Some(*pinned) {
                failures.push(format!(
                    "{} {path:?}: the core's frame {core_frame:?}, pinned {pinned:?}",
                    d.key
                ));
            }
        }
    }
    failures
}
