use crate::{CannotTake, Prepared};
use exact_explore::{Exploration, Failure, Law, alphabet};
use exact_model::fixtures::Fixture;
use exact_model::*;
use std::collections::{BTreeSet, VecDeque};

/// Check real releases as well as the shared laws; unavailable inputs are not findings.
pub fn replay_checked(
    prepared: &Prepared,
    schedule: &Schedule,
) -> Result<Option<Failure>, CannotTake> {
    replay_runner(prepared, schedule).map(|(failure, _)| failure)
}

pub fn replay_checked_on<S: crate::Subject>(
    prepared: &Prepared,
    schedule: &Schedule,
) -> Result<Option<Failure>, CannotTake> {
    replay_with_subject(prepared, schedule, |mode| prepared.subject_with::<S>(mode))
        .map(|(failure, _)| failure)
}

fn replay_runner(
    prepared: &Prepared,
    schedule: &Schedule,
) -> Result<(Option<Failure>, crate::RunnerSubject), CannotTake> {
    replay_with_subject(prepared, schedule, |mode| prepared.subject(mode))
}

fn replay_with_subject<S: crate::Subject>(
    prepared: &Prepared,
    schedule: &Schedule,
    subject: impl Fn(PressMode) -> crate::RunnerSubject<S>,
) -> Result<(Option<Failure>, crate::RunnerSubject<S>), CannotTake> {
    let mut posted = subject(PressMode::Posted);
    for (index, command) in schedule.commands.iter().enumerate() {
        let before = posted.observe();
        posted.try_step(command.clone())?;
        if let Some(detail) = posted.mismatches().first() {
            let failure = Failure {
                law: if *command == Command::Restore
                    && matches!(
                        prepared.app,
                        Fixture::Durable | Fixture::Unrecoverable | Fixture::DurableOrdered
                    ) {
                    Law::DurableOnceOrUnknown
                } else if before.refuse_next {
                    Law::RefusedCheckpoint
                } else {
                    Law::AcceptedEffects
                },
                detail: detail.clone(),
                schedule: Schedule {
                    commands: schedule.commands[..=index].to_vec(),
                    ..schedule.clone()
                },
            };
            return Ok((Some(failure), posted));
        }
    }
    Ok((exact_explore::replay(&subject, schedule), posted))
}

pub fn shrink_checked(prepared: &Prepared, mut failure: Failure) -> Failure {
    let mut index = 0;
    while index < failure.schedule.commands.len() {
        let mut candidate = failure.schedule.clone();
        candidate.commands.remove(index);
        if let Ok(Some(smaller)) = replay_checked(prepared, &candidate)
            && smaller.law == failure.law
        {
            failure = smaller;
            index = 0;
        } else {
            index += 1;
        }
    }
    failure
}

/// The shared finite alphabet and laws over only inputs the subject can take.
/// Counts cover history states; the copied API has no complete snapshot key.
pub fn search_checked(
    prepared: &Prepared,
    app: Fixture,
    bound: usize,
    seed: u64,
    steps: usize,
) -> (Exploration, Exploration, Vec<CannotTake>) {
    let result = search_checked_detailed(prepared, app, bound, seed, steps);
    (result.exhaustive, result.seeded, result.unavailable)
}

pub struct CheckedSearch {
    pub exhaustive: Exploration,
    pub seeded: Exploration,
    pub unavailable: Vec<CannotTake>,
    pub root_findings: Vec<Failure>,
    pub empty_reason: Option<String>,
}

pub fn search_checked_detailed(
    prepared: &Prepared,
    app: Fixture,
    bound: usize,
    seed: u64,
    steps: usize,
) -> CheckedSearch {
    let mut unavailable = BTreeSet::new();
    let mut root_findings = vec![];
    let exhaustive = enumerate(prepared, app, bound, &mut unavailable, &mut root_findings);
    let empty_reason = (exhaustive.transitions == 0).then(|| {
        if bound == 0 {
            "The requested bound is zero.".into()
        } else {
            "Every root failed or was unavailable; inspect root_findings and cannot_take.".into()
        }
    });
    let seeded = seeded(prepared, app, seed, steps, &mut unavailable);
    CheckedSearch {
        exhaustive,
        seeded,
        unavailable: unavailable.into_iter().collect(),
        root_findings,
        empty_reason,
    }
}

fn supported(prepared: &Prepared, commands: &[Command]) -> crate::RunnerSubject {
    let mut subject = prepared.subject(PressMode::Posted);
    for command in commands {
        subject.try_step(command.clone()).expect("admitted prefix");
    }
    subject
}

fn enumerate(
    prepared: &Prepared,
    app: Fixture,
    bound: usize,
    unavailable: &mut BTreeSet<CannotTake>,
    root_findings: &mut Vec<Failure>,
) -> Exploration {
    let roots = roots(app);
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::new();
    let mut transitions = 0;
    for commands in roots {
        let schedule = Schedule {
            scenario: app as u16,
            seed: 0,
            commands: commands.clone(),
        };
        match replay_checked(prepared, &schedule) {
            Err(reason) => {
                unavailable.insert(reason);
                continue;
            }
            Ok(Some(failure)) => {
                root_findings.push(shrink_checked(prepared, failure));
                continue;
            }
            Ok(None) => {}
        }
        seen.insert(supported(prepared, &commands).state_key());
        queue.push_back((commands, 0));
    }
    while let Some((commands, depth)) = queue.pop_front() {
        if depth == bound {
            continue;
        }
        let subject = supported(prepared, &commands);
        for command in alphabet(&subject.observe(), app) {
            if let Err(reason) = subject.can_step(&command) {
                unavailable.insert(reason);
                continue;
            }
            let mut next = commands.clone();
            next.push(command);
            let schedule = Schedule {
                scenario: app as u16,
                seed: 0,
                commands: next.clone(),
            };
            transitions += 1;
            match replay_runner(prepared, &schedule) {
                Err(reason) => {
                    unavailable.insert(reason);
                }
                Ok((Some(failure), _)) => {
                    return Exploration {
                        states: seen.len(),
                        transitions,
                        bound: depth + 1,
                        failure: Some(shrink_checked(prepared, failure)),
                    };
                }
                Ok((None, reached)) => {
                    let key = reached.state_key();
                    if seen.insert(key) {
                        queue.push_back((next, depth + 1));
                    }
                }
            }
        }
    }
    Exploration {
        states: seen.len(),
        transitions,
        bound,
        failure: root_findings.first().cloned(),
    }
}

fn seeded(
    prepared: &Prepared,
    app: Fixture,
    seed: u64,
    steps: usize,
    unavailable: &mut BTreeSet<CannotTake>,
) -> Exploration {
    let mut rng = if seed == 0 { 0x9e3779b97f4a7c15 } else { seed };
    let mut commands = app.setup();
    let mut subject = supported(prepared, &commands);
    let mut seen = BTreeSet::from([subject.state_key()]);
    for index in 0..steps {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        let words: Vec<_> = alphabet(&subject.observe(), app)
            .into_iter()
            .filter(|command| match subject.can_step(command) {
                Ok(()) => true,
                Err(reason) => {
                    unavailable.insert(reason);
                    false
                }
            })
            .collect();
        let choice = rng.wrapping_mul(0x2545f4914f6cdd1d) % words.len() as u64;
        let command = words[choice as usize].clone();
        commands.push(command.clone());
        let schedule = Schedule {
            scenario: app as u16,
            seed,
            commands: commands.clone(),
        };
        let (failure, reached) = replay_runner(prepared, &schedule).expect("supported schedule");
        if let Some(failure) = failure {
            return Exploration {
                states: seen.len(),
                transitions: index + 1,
                bound: index + 1,
                failure: Some(shrink_checked(prepared, failure)),
            };
        }
        subject = reached;
        seen.insert(subject.state_key());
    }
    Exploration {
        states: seen.len(),
        transitions: steps,
        bound: steps,
        failure: None,
    }
}

fn roots(app: Fixture) -> Vec<Vec<Command>> {
    let setup = app.setup();
    let mut roots = vec![setup.clone()];
    match app {
        Fixture::Counter => roots.push(
            [
                setup,
                vec![
                    Command::Call {
                        call: Call::Posted,
                        owner: 3,
                        action: 4
                    };
                    8
                ],
            ]
            .concat(),
        ),
        Fixture::Durable => {
            roots.push(
                [
                    setup.clone(),
                    vec![Command::End, Command::Restore, Command::End],
                ]
                .concat(),
            );
            let mut model = app.model();
            for command in setup {
                model.step(command);
            }
            roots.push(vec![Command::RestoreFrom(Box::new(model.into_durable()))]);
        }
        Fixture::DurableOrdered => roots.push(
            [
                setup,
                vec![
                    Command::Call {
                        call: Call::Posted,
                        owner: 3,
                        action: 1,
                    },
                    Command::Drain,
                    Command::End,
                ],
            ]
            .concat(),
        ),
        Fixture::MutationRefetch => roots.push(
            [
                setup,
                vec![
                    Command::Reload,
                    Command::Call {
                        call: Call::Posted,
                        owner: 3,
                        action: 1,
                    },
                    Command::Drain,
                ],
            ]
            .concat(),
        ),
        _ => {}
    }
    roots
}
