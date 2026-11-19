use super::*;
use crate::{replay, Seed};
use exact_engine_interim::Compiled;

fn timer_law(seed: Option<Seed>) -> Result<(), String> {
    let dir = replay::Dir(replay::fresh()?);
    let app = dir.0.join("app.contract");
    std::fs::write(&app, "component Ticks\n  state count = 0\n  action tick\n    count = count + 1\n  task ticker mount\n    every(10, tick)\n  view\n    text `${count}`\n")
        .map_err(|e| e.to_string())?;
    let compiled = Compiled::new(&app)?;
    let plan = compiled.plan();
    let projection = urls::Projection::new(plan)?;
    let journal = Journal::default();
    let context = Context::new("", &journal, &projection, plan);
    let make = || Interim::compiled(&compiled, crate::SESSION);
    let mut errors = vec![];
    for budget in [1, 8] {
        let options = Options { depth: 16, budget, seed, ..Options::default() };
        let start = Instant::now();
        let walked = walk(&make, &mut World::new(None), &["/".into()], &context, &options)?;
        let states = walked.walked.states;
        let steps = walked.timer_steps;
        println!("{states} reached states, {steps} due inputs in {:?}", start.elapsed());
        if states != budget || steps != states {
            errors.push(format!(
                "{states} reached states, {steps} due inputs, expected {budget} each"
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[test]
fn one_due_input_is_offered_for_each_eligible_state() {
    timer_law(None).unwrap();
}

#[test]
fn seeded_extra_timer_input_is_refused_at_both_sizes() {
    assert_eq!(
        timer_law(Some(Seed::TimerExtraInput)).unwrap_err(),
        "1 reached states, 2 due inputs, expected 1 each; 8 reached states, 16 due inputs, expected 8 each"
    );
}
