use super::*;
use crate::{child::Journal, urls::Projection, Options};
use exact_engine_interim::{Compiled, Interim};
use std::time::Instant;

fn failure_law(seed: Option<Seed>) -> Result<(), String> {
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
            text += &format!("      text `${{failed(item{n})}}`\n");
        }
        std::fs::write(&app, text).map_err(|e| e.to_string())?;
        let compiled = Compiled::new(&app)?;
        let plan = compiled.plan();
        let projection = Projection::new(plan)?;
        let context =
            walk::Context { router: "", journal: &Journal::default(), urls: &projection, plan };
        let opts = Options { depth: 0, budget: 1, seed, ..Options::default() };
        let make = || Interim::compiled(&compiled, crate::SESSION);
        let start = Instant::now();
        let walk = walk::walk(&make, &mut World::new(None), &["/".into()], &context, &opts)?;
        let w = &walk.requests;
        let actual = (w.requests, w.forks, w.replayed_inputs, w.outcomes);
        let bound = 5 * requests;
        let expected = (requests, bound, bound, bound);
        println!(
            "HTTP releases, forks, replayed inputs and deliveries {actual:?}, {:?} elapsed",
            start.elapsed()
        );
        if actual != expected || w.first.is_some() || w.gap.is_some() {
            errors.push(format!("expected {expected:?}, counted {actual:?}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[test]
fn failure_work_is_bounded_by_releases_and_the_length_of_their_paths() {
    failure_law(None).unwrap();
}

#[test]
fn seeded_extra_failure_is_refused_at_both_sizes() {
    assert_eq!(
        failure_law(Some(Seed::RequestExtraFailure)).unwrap_err(),
        "expected (1, 5, 5, 5), counted (1, 6, 6, 6); expected (8, 40, 40, 40), counted (8, 48, 48, 48)"
    );
}
