//! Recheck the complete frames and scroll geometry of disputed admissions.
use super::{attribution, corpus, departures, engine, generated, Outcome};

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_admission() {
    let inventory = corpus::inventory();
    let mut browser = attribution::Browser::start().unwrap();
    let mut failures = Vec::new();
    let mut refusals = std::collections::BTreeMap::<String, usize>::new();
    let mut agrees = 0;
    let mut replay = generated::Replay::default();
    let mut worlds = 0;
    let mut captures = 0;
    let clamps = super::clamp_verdicts::load();
    for line in include_str!("../../admission-controls.tsv").lines().skip(1) {
        let (id, turn) = line.split_once('\t').unwrap();
        let (family, seed, rounds, baseline) = attribution::world(id, &inventory).unwrap();
        worlds += 1;
        let reading = replay.run((family, seed, rounds, baseline), false, clamps.get(id));
        let mut turns = std::collections::BTreeSet::new();
        if turn != "-" {
            for observed in turn.split(',') {
                captures += 1;
                assert!(turns.insert(observed.parse::<usize>().unwrap()));
            }
        }
        if let Outcome::Differs(detail) = &reading.outcome {
            turns.insert(attribution::difference_turn(detail).unwrap());
        } else if reading.outcome == Outcome::Matched {
            turns.insert(0);
        }
        for turn in turns {
            generated::walk_to(family, seed, rounds, baseline, turn, |case| {
                let measured = browser.measure(&[departures::page(case)]).unwrap();

                match engine::solved(case) {
                    Err(Outcome::Unsupported(reason)) => {
                        *refusals.entry(reason).or_insert(0) += 1;
                    }
                    Err(error) => failures.push(format!("{id}: {error:?}")),
                    Ok(solved) => {
                        for error in super::document::check(case, &measured[0]) {
                            failures.push(format!("{id} turn {turn}: document {error}"));
                        }
                        let order = case.nodes.iter().map(|n| n.id).collect::<Vec<_>>();
                        let comparison = attribution::compare(
                            &order,
                            &measured[0],
                            &attribution::solver_values(&solved.nodes),
                            &solved.scrollers,
                            attribution::Side::Solver,
                            "solver",
                        );
                        if let Some(error) = comparison.disagreements.first() {
                            failures.push(format!("{id} turn {turn}: {error}"));
                        } else {
                            agrees += 1;
                        }
                    }
                }
            });
        }
    }
    eprintln!(
        "{} disagreements, {agrees} agree, refusals {refusals:?}",
        failures.len()
    );
    assert_eq!((worlds, captures), (312, 134));
    assert!(agrees >= 27, "only {agrees} admitted turns agree");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
