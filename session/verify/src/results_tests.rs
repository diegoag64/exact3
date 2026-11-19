use super::*;
use crate::{child::Journal, urls::Projection};
use exact_engine_interim::{Compiled, Interim};
use std::time::Instant;

fn arrivals_law(seed: Option<Seed>) -> Result<(), String> {
    let mut errors = vec![];
    for requests in [1, 8] {
        let dir = replay::Dir(replay::fresh()?);
        let app = dir.0.join("app.contract");
        let mut text = String::from("shape Item\n  title: string\n\nsource load(id: string) as shape Item\n  url \"https://fixture.example/{id}\"\n\ncomponent Requests\n");
        for n in 0..requests {
            text += &format!("  resource item{n} = load(\"{n}\") as shape Item else empty()\n");
        }
        text += "  view\n    column\n";
        for n in 0..requests {
            text += &format!("      text item{n}.title\n");
        }
        std::fs::write(&app, text).map_err(|e| e.to_string())?;
        let compiled = Compiled::new(&app)?;
        let plan = compiled.plan();
        let projection = Projection::new(plan)?;
        let context =
            walk::Context { router: "", journal: &Journal::default(), urls: &projection, plan };
        let opts = Options { depth: 1, budget: 1, seed, ..Options::default() };
        let make = || Interim::compiled(&compiled, crate::SESSION);
        let start = Instant::now();
        let walk = walk::walk(&make, &mut World::new(None), &["/".into()], &context, &opts)?;
        let w = &walk.results;
        let actual = (w.forks, w.late, w.duplicates, w.pairs, w.arrivals);
        let expected = (requests, requests, requests, requests - 1, 3 * requests - 1);
        println!(
            "forks, later turns, duplicates, reordered pairs, deliveries {actual:?}, {:?} elapsed",
            start.elapsed()
        );
        if actual != expected || w.violation.is_some() || w.gaps.is_some() {
            errors.push(format!("expected {expected:?}, counted {actual:?}, gap {:?}", w.gaps));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[test]
fn delivery_schedules_are_bounded_by_releases() {
    arrivals_law(None).unwrap();
}

#[test]
fn seeded_an_extra_delivery_is_refused_at_both_sizes() {
    assert_eq!(
        arrivals_law(Some(Seed::ResultExtraArrival)).unwrap_err(),
        "expected (1, 1, 1, 0, 2), counted (1, 1, 1, 0, 3), gap None; expected (8, 8, 8, 7, 23), counted (8, 8, 8, 7, 31), gap None"
    );
}
