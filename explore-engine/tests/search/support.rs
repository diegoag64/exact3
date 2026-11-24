use crate::records::checked_subject;
use exact_explore::{Exploration, Failure, alphabet};
use exact_explore_engine::Harness;
use exact_explore_runner::CannotTake;
use exact_model::{Call, Command, DoorSubject, Schedule, fixtures::Fixture};
use std::collections::{BTreeSet, VecDeque};

pub const BOUND: usize = 2;
pub const SEED: u64 = 4660;
pub const STEPS: usize = 80;

pub struct Search {
    pub exhaustive: Exploration,
    pub seeded: Exploration,
    pub unavailable: BTreeSet<CannotTake>,
    pub roots: Vec<Failure>,
}

pub struct Corpus<'a> {
    pub harness: &'a Harness,
    pub app: Fixture,
}

impl Corpus<'_> {
    pub fn search(&self) -> Search {
        self.search_from(roots(self.app))
    }

    /// Explore the same bounded alphabet from a specified transition family.
    pub fn search_from(&self, roots: Vec<Vec<Command>>) -> Search {
        let mut unavailable = BTreeSet::new();
        let mut failures = vec![];
        let exhaustive = self.enumerate(&roots, &mut unavailable, &mut failures);
        let seeded = self.seeded(&roots[0], &mut unavailable, &mut failures);
        Search {
            exhaustive,
            seeded,
            unavailable,
            roots: failures,
        }
    }

    fn enumerate(
        &self,
        roots: &[Vec<Command>],
        unavailable: &mut BTreeSet<CannotTake>,
        failures: &mut Vec<Failure>,
    ) -> Exploration {
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        let mut transitions = 0;
        for commands in roots {
            let schedule = self.schedule(commands.clone(), 0);
            match checked_subject(self.harness, &schedule) {
                Err(reason) => {
                    unavailable.insert(reason);
                }
                Ok((Some(failure), _)) => failures.push(failure),
                Ok((None, subject)) => {
                    let key = subject.state_key();
                    if seen.insert(key) {
                        queue.push_back((commands.clone(), 0));
                    }
                }
            }
        }
        while let Some((commands, depth)) = queue.pop_front() {
            if depth == BOUND {
                continue;
            }
            let prefix = checked_subject(self.harness, &self.schedule(commands.clone(), 0))
                .expect("accepted frontier")
                .1;
            for command in alphabet(&prefix.observe(), self.app) {
                if let Err(reason) = prefix.can_step(&command) {
                    unavailable.insert(reason);
                    continue;
                }
                let mut next = commands.clone();
                next.push(command);
                let schedule = self.schedule(next, 0);
                transitions += 1;
                match checked_subject(self.harness, &schedule) {
                    Err(reason) => {
                        unavailable.insert(reason);
                    }
                    Ok((Some(failure), _)) => {
                        failures.push(failure);
                    }
                    Ok((None, subject)) => {
                        let key = subject.state_key();
                        if seen.insert(key) {
                            queue.push_back((schedule.commands, depth + 1));
                        }
                    }
                }
            }
        }
        result(&seen, transitions, BOUND, None)
    }

    fn seeded(
        &self,
        root: &[Command],
        unavailable: &mut BTreeSet<CannotTake>,
        failures: &mut Vec<Failure>,
    ) -> Exploration {
        let mut rng = SEED;
        let mut schedule = self.schedule(root.to_vec(), SEED);
        let mut seen = BTreeSet::new();
        let mut subject = match checked_subject(self.harness, &schedule) {
            Ok((None, subject)) => subject,
            Ok((Some(_), _)) => return result(&seen, 0, 0, None),
            Err(reason) => {
                unavailable.insert(reason);
                return result(&seen, 0, 0, None);
            }
        };
        seen.insert(subject.state_key());
        for index in 0..STEPS {
            let choices: Vec<_> = alphabet(&subject.observe(), self.app)
                .into_iter()
                .filter(|command| match subject.can_step(command) {
                    Ok(()) => true,
                    Err(reason) => {
                        unavailable.insert(reason);
                        false
                    }
                })
                .collect();
            if choices.is_empty() {
                return result(&seen, index, index, None);
            }
            rng ^= rng >> 12;
            rng ^= rng << 25;
            rng ^= rng >> 27;
            let choice = rng.wrapping_mul(0x2545f4914f6cdd1d) % choices.len() as u64;
            schedule.commands.push(choices[choice as usize].clone());
            match checked_subject(self.harness, &schedule) {
                Ok((None, reached)) => {
                    subject = reached;
                    seen.insert(subject.state_key());
                }
                Ok((Some(failure), _)) => {
                    failures.push(failure);
                    schedule.commands.pop();
                }
                Err(reason) => {
                    unavailable.insert(reason);
                    schedule.commands.pop();
                }
            }
        }
        result(&seen, STEPS, STEPS, None)
    }

    fn schedule(&self, commands: Vec<Command>, seed: u64) -> Schedule {
        Schedule {
            scenario: self.app as u16,
            seed,
            commands,
        }
    }
}

fn result(
    seen: &BTreeSet<Vec<u8>>,
    transitions: usize,
    bound: usize,
    failure: Option<Failure>,
) -> Exploration {
    Exploration {
        states: seen.len(),
        transitions,
        bound,
        failure,
    }
}

// Extra roots match the copied runner's checked search.
fn roots(app: Fixture) -> Vec<Vec<Command>> {
    let setup = app.setup();
    let post = |action| Command::Call {
        call: Call::Posted,
        owner: 3,
        action,
    };
    let mut roots = vec![setup.clone()];
    match app {
        Fixture::Counter => roots.push([setup, vec![post(4); 8]].concat()),
        Fixture::Durable => {
            let mut model = app.model();
            for command in &setup {
                model.step(command.clone());
            }
            roots.push([setup, vec![Command::End, Command::Restore, Command::End]].concat());
            roots.push(vec![Command::RestoreFrom(Box::new(model.into_durable()))]);
        }
        Fixture::DurableOrdered => {
            roots.push([setup, vec![post(1), Command::Drain, Command::End]].concat())
        }
        Fixture::MutationRefetch => {
            roots.push([setup, vec![Command::Reload, post(1), Command::Drain]].concat())
        }
        _ => {}
    }
    roots
}
