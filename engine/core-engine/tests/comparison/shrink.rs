//! Rows of two, three and four measured text items that must shrink, with bases on
//! every fifth of a layout unit: the worst frame against the current engine, in units.
use super::fit::run;
use super::generated::{Outcome, Tally};

fn cases() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for count in 2..=4 {
        for step in 0..40 {
            let mut s = String::from("component App\n  view\n    row width=100 height=40\n");
            for i in 0..count {
                // A glyph advances 0.6 of the size: 38.4 units a point, so integer
                // sizes and lengths put each base on every fifth of a unit.
                let size = 9 + (step * 7 + i * 13) % 12;
                let text = &"abcdefghi"[..3 + ((step * 5 + i * 3) % 7) as usize];
                s += &format!("      text \"{text}\" font-size={size}\n");
            }
            out.push((format!("{count}\t{step}"), s));
        }
    }
    out
}

/// The largest coordinate difference between the engines' frames, in layout units.
fn worst(source: &str) -> f64 {
    use super::super::*;
    let plan = contract::compile(source).unwrap();
    let (mut core, mut interim) = hosts(&plan, false).unwrap();
    let mut run = Run::default();
    open(&mut run, &mut core, &mut interim);
    let (a, b) = (observe(&mut core, true), observe(&mut interim, true));
    a.scene
        .geometry
        .iter()
        .filter_map(|(k, v)| Some((v.as_f64()? - b.scene.geometry.get(k)?.as_f64()?).abs()))
        .fold(0., f64::max)
        * 64.
}

#[test]
fn three_measured_items_that_shrink_stay_within_one_unit() {
    let all = cases();
    let mut tally = Tally::default();
    let mut by_count = [0f64; 5];
    for ((name, source), outcome) in all.iter().zip(run(&all, 0)) {
        if matches!(outcome, Outcome::Ran(_)) {
            let count: usize = name[..1].parse().unwrap();
            by_count[count] = by_count[count].max(worst(source));
        }
        tally.note(name, outcome);
    }
    println!("worst frame in units by item count: {:?}", &by_count[2..]);
    let mut failures = tally.check("shrinking-text", 40);
    for (count, w) in by_count.iter().enumerate() {
        if *w > 1. {
            failures.push(format!("{count} items: worst frame {w} units"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
