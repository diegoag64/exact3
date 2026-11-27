use super::records;
use crate::support::{LastStep, Outcome};
use exact_model::{Command, fixtures::Fixture};
use std::collections::{BTreeMap, BTreeSet};

/// Candidate schedules of the search corpus that contain a family, and what
/// the family's steps in them did.
#[derive(Default)]
pub(super) struct Tally {
    pub(super) contain: usize,
    pub(super) matched: usize,
    pub(super) differs: usize,
    pub(super) refused: usize,
    /// Schedules whose last step is of the family and was driven at the boundary.
    pub(super) driven: usize,
    /// Matched schedules whose last step is of the family and supplied only
    /// the witness, by the adapter's reason and fixture.
    pub(super) witness: BTreeMap<(&'static str, u16), usize>,
    /// Steps of the family the adapter took, at any position of a schedule.
    pub(super) taken: usize,
    /// Of those, the steps taken with a live host: no `End` before them, or a
    /// `Restore` after the last `End`.
    pub(super) live: usize,
    /// Law failures at a step of the family: law, fixture, schedule to the failing step.
    pub(super) failed: Vec<(String, Fixture, Vec<Command>)>,
    /// Steps of the family the adapter could not take, by reason and fixture.
    pub(super) lacks: BTreeMap<(String, u16), usize>,
    /// Matched schedules whose step of the family exempts them from the shared laws.
    pub(super) unreplayed: BTreeMap<(String, u16), usize>,
}

pub(super) type Table = BTreeMap<&'static str, Tally>;

pub(super) fn tally(
    outcomes: &[(Fixture, Outcome)],
    family: fn(&Command) -> &'static str,
) -> Table {
    let mut table = Table::new();
    for (app, outcome) in outcomes {
        let (commands, taken) = match outcome {
            Outcome::Refused(commands, at, _) => (commands, &commands[..*at]),
            Outcome::Differs(commands, _, _, LastStep::Refused(at)) => (commands, &commands[..*at]),
            Outcome::Differs(commands, ..) | Outcome::Matched(commands, ..) => {
                (commands, &commands[..])
            }
        };
        for name in commands.iter().map(family).collect::<BTreeSet<_>>() {
            let tally = table.entry(name).or_default();
            tally.contain += 1;
            match outcome {
                Outcome::Refused(..) => tally.refused += 1,
                Outcome::Differs(..) => tally.differs += 1,
                Outcome::Matched(..) => tally.matched += 1,
            }
        }
        let mut ended = false;
        for step in taken {
            let tally = table.get_mut(family(step)).unwrap();
            tally.taken += 1;
            tally.live += usize::from(!ended);
            match step {
                Command::End => ended = true,
                Command::Restore => ended = false,
                _ => {}
            }
        }
        match outcome {
            Outcome::Refused(_, index, reason) => {
                let lacks = &mut table.get_mut(family(&commands[*index])).unwrap().lacks;
                *lacks
                    .entry((reason.lacks.clone(), *app as u16))
                    .or_default() += 1;
            }
            Outcome::Differs(_, law, failing, step) => {
                if matches!(step, LastStep::Driven) {
                    table
                        .get_mut(family(commands.last().unwrap()))
                        .unwrap()
                        .driven += 1;
                }
                let failure = (law.clone(), *app, failing.clone());
                // A schedule that inherits a recorded difference names the same
                // failing steps as the shorter one: one failed edge, not two.
                let tally = table.get_mut(family(failing.last().unwrap())).unwrap();
                if !tally.failed.contains(&failure) {
                    tally.failed.push(failure);
                }
            }
            Outcome::Matched(_, edge, replayed) => {
                let tally = table.get_mut(family(commands.last().unwrap())).unwrap();
                match edge {
                    None => tally.driven += 1,
                    Some(why) => *tally.witness.entry((why, *app as u16)).or_default() += 1,
                }
                let exempt = commands
                    .iter()
                    .filter(|step| !replayed && records::presses(step));
                for name in exempt.map(family).collect::<BTreeSet<_>>() {
                    let key = (records::UNREPLAYED.to_owned(), *app as u16);
                    *table
                        .get_mut(name)
                        .unwrap()
                        .unreplayed
                        .entry(key)
                        .or_default() += 1;
                }
            }
        }
    }
    table
}

#[cfg(test)]
use super::records::{call, family};
#[cfg(test)]
use exact_model::Call;

#[test]
fn a_driven_last_step_is_counted_when_it_differs() {
    let app = Fixture::Counter;
    let commands = [app.setup(), vec![call(Call::Posted)]].concat();
    let outcome = Outcome::Differs(
        commands.clone(),
        "press verdict".into(),
        commands,
        LastStep::Driven,
    );
    let table = tally(&[(app, outcome)], family);
    let post = &table["Call Posted"];
    assert_eq!(
        (post.contain, post.matched, post.differs, post.driven),
        (1, 0, 1, 1)
    );
}
