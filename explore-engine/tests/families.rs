// The family table reads the search outcomes and the declared records only.
#[allow(dead_code)]
#[path = "support/findings.rs"]
mod records;
#[path = "support/scan.rs"]
mod scan;
#[allow(dead_code)]
#[path = "search/support.rs"]
mod support;

use exact_explore_engine::Harness;
use exact_explore_runner::Prepared;
use exact_model::{
    Answer, Call, Command, Completion, DoorSubject, Life, OwnerKind, Status, SyncCall, Verdict,
    fixtures::Fixture,
};
use records::Finding;
use scan::{Tests, scan, tests};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, time::Instant};
use support::{Corpus, Outcome};

/// One arm per family: the pattern that classifies a command, the family's
/// name and one command of it. `family` and `alphabet` are both made from the
/// arms, so the alphabet names every family the match returns; the match is
/// exhaustive over the model's `Command` and the call, life and owner kind it
/// carries, so a new variant fails to compile until it has an arm.
macro_rules! families {
    ($family:ident, $alphabet:ident;
     $($pattern:pat $(if $guard:expr)? => $name:literal, $example:expr;)*) => {
        fn $family(command: &Command) -> &'static str {
            match command {
                $($pattern $(if $guard)? => $name,)*
            }
        }
        fn $alphabet() -> Vec<(&'static str, Command)> {
            vec![$(($name, $example)),*]
        }
    };
}

/// The model's families, after the arms given first.
macro_rules! model_families {
    ($family:ident, $alphabet:ident; $($first:tt)*) => {
        families! { $family, $alphabet; $($first)*
            Command::Call { call: Call::Posted, .. } => "Call Posted", call(Call::Posted);
            Command::Call { call: Call::Sync(SyncCall::Boot), .. } => "Call Sync Boot",
                call(Call::Sync(SyncCall::Boot));
            Command::Call { call: Call::Sync(SyncCall::PlanSwap), .. } => "Call Sync PlanSwap",
                call(Call::Sync(SyncCall::PlanSwap));
            Command::Call { call: Call::Sync(SyncCall::Resize), .. } => "Call Sync Resize",
                call(Call::Sync(SyncCall::Resize));
            Command::Call { call: Call::Sync(SyncCall::Agent), .. } => "Call Sync Agent",
                call(Call::Sync(SyncCall::Agent));
            Command::Call { call: Call::Sync(SyncCall::Press), .. } => "Call Sync Press",
                call(Call::Sync(SyncCall::Press));
            Command::Life { life: Life::Active, .. } => "Life Active", life(Life::Active);
            Command::Life { life: Life::HiddenKept, .. } => "Life HiddenKept",
                life(Life::HiddenKept);
            Command::Life { life: Life::HiddenPaused, .. } => "Life HiddenPaused",
                life(Life::HiddenPaused);
            Command::Life { life: Life::Inactive, .. } => "Life Inactive", life(Life::Inactive);
            Command::Life { life: Life::Retired, .. } => "Life Retired", life(Life::Retired);
            Command::Create { kind: OwnerKind::Session, .. } => "Create Session",
                create(OwnerKind::Session);
            Command::Create { kind: OwnerKind::Visit, .. } => "Create Visit",
                create(OwnerKind::Visit);
            Command::Create { kind: OwnerKind::Component, .. } => "Create Component",
                create(OwnerKind::Component);
            Command::Create { kind: OwnerKind::Argument, .. } => "Create Argument",
                create(OwnerKind::Argument);
            Command::Drain => "Drain", Command::Drain;
            Command::Deliver { .. } => "Deliver", Command::Deliver { ticket: 1, completion: reply() };
            Command::ForeignDelivery { .. } => "ForeignDelivery",
                Command::ForeignDelivery { session: 1, ticket: 1, completion: reply() };
            Command::Delay => "Delay", Command::Delay;
            Command::Drop(_) => "Drop", Command::Drop(1);
            Command::Retire(_) => "Retire", Command::Retire(0);
            Command::Suspend => "Suspend", Command::Suspend;
            Command::Resume => "Resume", Command::Resume;
            Command::Reload => "Reload", Command::Reload;
            Command::RefuseNext => "RefuseNext", Command::RefuseNext;
            Command::End => "End", Command::End;
            Command::Restore => "Restore", Command::Restore;
            Command::RestoreFrom(_) => "RestoreFrom",
                Command::RestoreFrom(Box::new(Fixture::Durable.model().into_durable()));
        }
    };
}

model_families!(family, alphabet;);

fn call(call: Call) -> Command {
    Command::Call {
        call,
        owner: 0,
        action: 0,
    }
}

fn life(life: Life) -> Command {
    Command::Life { owner: 0, life }
}

fn create(kind: OwnerKind) -> Command {
    Command::Create {
        parent: 0,
        kind,
        key: 0,
    }
}

fn reply() -> Completion {
    Completion {
        sequence: 0,
        answer: Answer::Value(1),
    }
}

/// Candidate schedules of the search corpus that contain a family, and what
/// the family's steps in them did.
#[derive(Default)]
struct Tally {
    contain: usize,
    matched: usize,
    differs: usize,
    refused: usize,
    /// Schedules whose last step is of the family and was driven at the boundary.
    driven: usize,
    /// Schedules whose last step is of the family and supplied only the
    /// witness, by the adapter's reason and fixture.
    witness: BTreeMap<(&'static str, u16), usize>,
    /// Steps of the family the adapter took, at any position of a schedule.
    taken: usize,
    /// Law failures at a step of the family: law, fixture, schedule to the failing step.
    failed: Vec<(String, Fixture, Vec<Command>)>,
    /// Steps of the family the adapter could not take, by reason and fixture.
    lacks: BTreeMap<(String, u16), usize>,
    /// Matched schedules whose step of the family exempts them from the shared laws.
    unreplayed: BTreeMap<(String, u16), usize>,
}

type Table = BTreeMap<&'static str, Tally>;

fn measure() -> Vec<(Fixture, Outcome)> {
    std::thread::scope(|scope| {
        let runs: Vec<_> = Fixture::ALL
            .into_iter()
            .map(|app| {
                scope.spawn(move || {
                    let prepared = Prepared::compile(app).unwrap();
                    let harness = Harness::new(&prepared).unwrap();
                    let corpus = Corpus {
                        harness: &harness,
                        app,
                    };
                    let outcomes = corpus.search().outcomes;
                    outcomes.into_iter().map(move |run| (app, run))
                })
            })
            .collect();
        runs.into_iter()
            .flat_map(|run| run.join().unwrap())
            .collect()
    })
}

fn tally(outcomes: &[(Fixture, Outcome)], family: fn(&Command) -> &'static str) -> Table {
    let mut table = Table::new();
    for (app, outcome) in outcomes {
        let (commands, taken) = match outcome {
            Outcome::Refused(commands, at, _) => (commands, &commands[..*at]),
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
        for step in taken {
            table.get_mut(family(step)).unwrap().taken += 1;
        }
        match outcome {
            Outcome::Refused(_, index, reason) => {
                let lacks = &mut table.get_mut(family(&commands[*index])).unwrap().lacks;
                let mut reason = reason.lacks.clone();
                if model_ends(*app, &commands[..=*index]) {
                    reason.push_str(ENDED);
                }
                *lacks.entry((reason, *app as u16)).or_default() += 1;
            }
            Outcome::Differs(_, law, failing) => {
                let failure = (law.clone(), *app, failing.clone());
                let tally = table.get_mut(family(failing.last().unwrap())).unwrap();
                tally.failed.push(failure);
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

/// A refused step whose model answers Ended is its own case: the host has ended.
const ENDED: &str = ", where the model answers Ended";

fn model_ends(app: Fixture, steps: &[Command]) -> bool {
    let (last, prefix) = steps.split_last().unwrap();
    if !prefix.contains(&Command::End) {
        return false;
    }
    let mut model = app.model();
    prefix
        .iter()
        .for_each(|step| drop(model.step(step.clone())));
    model.step(last.clone()).verdict == Verdict::Ended
}

#[derive(Clone, Copy, Debug)]
enum Reach {
    /// The adapter drives the family's step at the boundary; the named test drives it.
    Built(&'static str),
    /// Taken, with the step supplying only the model witness, for the adapter's reason.
    Witness(&'static str),
    /// The adapter takes no step of this family; its gaps say why.
    Refused,
    /// The explorer's shared alphabet generates no command of this family.
    Unreached(&'static str),
}

#[derive(Clone, Copy, Debug)]
enum State {
    /// A declared difference pinned against both sides by the named test, for
    /// the fixtures the records list.
    Contracted {
        records: &'static [&'static str],
        test: &'static str,
    },
    /// Neither: `door` names an engine input that does not exist, or is None
    /// when the smallest move is an adapter change in `explore-engine/`.
    Open {
        smallest: &'static str,
        door: Option<&'static str>,
    },
}

#[derive(Clone, Copy, Debug)]
struct Gap {
    lacks: &'static str,
    /// Empty covers every fixture.
    fixtures: &'static [Fixture],
    state: State,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    family: &'static str,
    reach: Reach,
    gaps: &'static [Gap],
    /// The adapter's reasons for a last step of the family that supplied only
    /// the witness, each with its fixtures (empty covers every fixture).
    witnesses: &'static [(&'static str, &'static [Fixture])],
    /// Records of `findings.toml` that account for the family's law failures.
    findings: &'static [&'static str],
}

use Fixture as F;
use Reach::{Built, Refused, Unreached, Witness};
use State::{Contracted, Open};

const SEARCH: &str = "ten_counterparts_at_runner_bounds";
const PRESSES: &str = "fixture_controls_take_the_representable_families";
const SHARED: &str = "the shared alphabet (exact-explore search) generates no such command";
const SCHEDULE: &str = "command supplies only the schedule witness";
const FIFO: &str = "the fixture's control is a posted input that runs after the presses queued before it; a host input outside the FIFO, or a contract pinning that order";
const HIDING: &str = "hiding the sender cannot retire or inactivate its root-owned work";
/// Not the pinned difference: the fixture's authored `retire` sets
/// `primary = none`, so hiding the sender cancels the root-owned stream on the
/// engine's side, where the model refuses the stream's delivery to its gone or
/// inactive owner. No root reply stays live.
const STREAM_HIDING: Gap = Gap {
    lacks: HIDING,
    fixtures: &[F::Subscription],
    state: Open {
        smallest: "a contract that the authored `retire` cancels the root-owned stream where the model retires it with its owner, pinned on both sides by the cancellation the host reports",
        door: None,
    },
};
/// Not the pinned difference: the model issues durable work from the root, as
/// the engine does, so with the sender hidden both sides accept its reply. The
/// adapter's refusal covers every hiding on the fixture, not a difference.
const DURABLE_HIDING: Gap = Gap {
    lacks: HIDING,
    fixtures: &[F::Durable, F::Unrecoverable, F::DurableOrdered],
    state: Open {
        smallest: "the adapter drives the hiding control where the sender owns no live work in the witness, and the search compares both sides",
        door: None,
    },
};
/// Not the pinned schedule: the fixture's setup issues no call, so every hiding
/// the search measures there has nothing in flight. The records pin the hiding
/// after a press; the search does not reach that within its bound.
const IDLE_HIDING: Gap = Gap {
    lacks: HIDING,
    fixtures: &[F::RefusedCommit],
    state: Open {
        smallest: "the adapter drives the hiding control where the sender owns no live work in the witness, and the search compares both sides",
        door: None,
    },
};
const QUEUED: &str = "fixture visibility cannot overtake queued presses";
const RELOAD: &str = "Engine has no code reload preserving state and advancing generation";
const STREAM: &str = "the completion door has no numbered stream receiver";
const STREAM_ENDED: &str =
    "the completion door has no numbered stream receiver, where the model answers Ended";
const PAUSE: &str = "Engine has no entry to pause one owner";
const PAUSE_ENDED: &str = "Engine has no entry to pause one owner, where the model answers Ended";
// The adapter's reasons for a step it takes as the witness only.
const NO_HOST: &str = "no live engine receiver";
const NO_CONTROL: &str = "no shown control for that owner";
const UNCHANGED: &str = "no change to a fixture sender's visibility";
const NO_SENDER: &str = "no fixture sender";
const NO_TICKET: &str = "no retained issued capability for this ticket";
const SETTLED: &str = "issued call has already settled";
const NO_HELD: &str = "no held work for the authored cancellation";
const SPENT_ARM: &str = "the arm has already retired";
const RELOAD_ENDED: &str = "Engine has no code reload preserving state and advancing generation, where the model answers Ended";
/// A step of an ended host: the model answers Ended and no engine receiver is
/// live, as after End for the steps the adapter takes as the witness.
const ENDED_OPEN: State = Open {
    smallest: "the adapter takes the step as the witness of the ended host, as it takes the steps it can drive after End",
    door: None,
};
const FIFO_OPEN: State = Open {
    smallest: FIFO,
    door: None,
};

const ROWS: &[Row] = &[
    Row {
        family: "Call Posted",
        reach: Built(PRESSES),
        gaps: &[],
        witnesses: &[
            (NO_HOST, &[]),
            (
                NO_CONTROL,
                &[
                    F::Counter,
                    F::RetiredReply,
                    F::Overlap,
                    F::Subscription,
                    F::Timer,
                    F::Durable,
                    F::RefusedCommit,
                    F::Unrecoverable,
                ],
            ),
        ],
        findings: &[],
    },
    Row {
        family: "Call Sync Press",
        reach: Built(PRESSES),
        gaps: &[Gap {
            lacks: records::UNREPLAYED,
            fixtures: &[],
            state: FIFO_OPEN,
        }],
        witnesses: &[(NO_HOST, &[F::Counter]), (NO_CONTROL, &[F::Counter])],
        findings: &[],
    },
    Row {
        family: "Call Sync Boot",
        reach: Unreached(SHARED),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Call Sync PlanSwap",
        reach: Unreached(SHARED),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Call Sync Resize",
        reach: Unreached(SHARED),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Call Sync Agent",
        reach: Unreached(SHARED),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Drain",
        reach: Built(PRESSES),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Deliver",
        reach: Built(PRESSES),
        gaps: &[
            Gap {
                lacks: STREAM,
                fixtures: &[F::Subscription],
                state: Contracted {
                    records: &["ordered-stream-message"],
                    test: "ordered_stream_messages_have_no_numbered_receiver",
                },
            },
            Gap {
                lacks: STREAM_ENDED,
                fixtures: &[F::Subscription],
                state: ENDED_OPEN,
            },
            Gap {
                lacks: "fixture timer payload configuration cannot overtake queued presses",
                fixtures: &[F::Timer],
                state: FIFO_OPEN,
            },
        ],
        witnesses: &[
            (
                NO_HOST,
                &[
                    F::RetiredReply,
                    F::MutationRefetch,
                    F::Overlap,
                    F::Timer,
                    F::Durable,
                    F::Unrecoverable,
                    F::DurableOrdered,
                ],
            ),
            (
                NO_TICKET,
                &[
                    F::RetiredReply,
                    F::Overlap,
                    F::Timer,
                    F::Durable,
                    F::Unrecoverable,
                ],
            ),
        ],
        findings: &[
            "timer-drop-uses-owner-refusal",
            "spent-timer-uses-owner-refusal",
            "inactive-timer-uses-owner-refusal",
        ],
    },
    Row {
        family: "ForeignDelivery",
        reach: Built(SEARCH),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Delay",
        reach: Witness(SCHEDULE),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Drop",
        reach: Built(PRESSES),
        gaps: &[Gap {
            lacks: "authored cancellation cannot overtake earlier queued presses",
            fixtures: &[],
            state: FIFO_OPEN,
        }],
        witnesses: &[
            (
                SETTLED,
                &[
                    F::RetiredReply,
                    F::MutationRefetch,
                    F::Overlap,
                    F::Subscription,
                    F::Durable,
                    F::Unrecoverable,
                    F::DurableOrdered,
                ],
            ),
            (NO_HELD, &[F::Overlap, F::Subscription, F::Timer]),
            (
                NO_HOST,
                &[
                    F::RetiredReply,
                    F::MutationRefetch,
                    F::Overlap,
                    F::Subscription,
                    F::Timer,
                    F::Durable,
                    F::Unrecoverable,
                    F::DurableOrdered,
                ],
            ),
            (SPENT_ARM, &[F::Timer]),
        ],
        findings: &[],
    },
    Row {
        family: "Retire",
        reach: Built(SEARCH),
        gaps: &[
            Gap {
                lacks: HIDING,
                fixtures: &[F::RetiredReply, F::Overlap, F::MutationRefetch],
                state: Contracted {
                    records: RETIRED_RECORDS,
                    test: "removing_a_sender_leaves_root_replies_live",
                },
            },
            STREAM_HIDING,
            DURABLE_HIDING,
            IDLE_HIDING,
            Gap {
                lacks: QUEUED,
                fixtures: &[],
                state: FIFO_OPEN,
            },
        ],
        witnesses: &[
            (UNCHANGED, &[F::Counter, F::Timer]),
            (
                NO_SENDER,
                &[
                    F::Counter,
                    F::RetiredReply,
                    F::Overlap,
                    F::Subscription,
                    F::Timer,
                    F::Durable,
                    F::RefusedCommit,
                    F::Unrecoverable,
                ],
            ),
            (NO_HOST, &[]),
        ],
        findings: &[],
    },
    Row {
        family: "Life Active",
        reach: Built(SEARCH),
        gaps: &[],
        witnesses: &[
            (UNCHANGED, &[]),
            (
                NO_SENDER,
                &[
                    F::Counter,
                    F::Overlap,
                    F::Subscription,
                    F::Timer,
                    F::RefusedCommit,
                ],
            ),
            (NO_HOST, &[]),
        ],
        findings: &[],
    },
    Row {
        family: "Life HiddenKept",
        reach: Built(SEARCH),
        gaps: &[],
        witnesses: &[
            (UNCHANGED, &[]),
            (
                NO_SENDER,
                &[
                    F::RetiredReply,
                    F::Overlap,
                    F::Subscription,
                    F::Timer,
                    F::Durable,
                    F::Unrecoverable,
                ],
            ),
            (NO_HOST, &[]),
        ],
        findings: &[],
    },
    Row {
        family: "Life HiddenPaused",
        reach: Refused,
        gaps: &[
            Gap {
                lacks: PAUSE,
                fixtures: &[F::RetiredReply, F::MutationRefetch, F::Overlap, F::Timer],
                state: Contracted {
                    records: &["owner-pause"],
                    test: "owner_pause_holds_child_replies_only_in_the_model",
                },
            },
            Gap {
                lacks: PAUSE,
                fixtures: &[F::Subscription],
                state: Open {
                    smallest: "a numbered stream receiver at the completion door, so the engine's side of a paused stream reply can be driven",
                    door: None,
                },
            },
            Gap {
                lacks: PAUSE,
                fixtures: &[F::Counter, F::RefusedCommit],
                state: Open {
                    smallest: "drive the measured pause with no issued child reply as a witness step",
                    door: None,
                },
            },
            Gap {
                lacks: PAUSE,
                fixtures: &[F::Durable, F::Unrecoverable, F::DurableOrdered],
                state: Open {
                    smallest: "drive the sender pause as a witness step and compare delivery to the root",
                    door: None,
                },
            },
            Gap {
                lacks: PAUSE_ENDED,
                fixtures: &[],
                state: ENDED_OPEN,
            },
        ],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Life Inactive",
        reach: Built(SEARCH),
        gaps: &[
            Gap {
                lacks: HIDING,
                fixtures: &[F::RetiredReply, F::MutationRefetch, F::Overlap],
                state: Contracted {
                    records: &[
                        "inactive-sender-leaves-root-call",
                        "inactive-sender-leaves-pressed-root-call",
                    ],
                    test: "removing_a_sender_leaves_root_replies_live",
                },
            },
            STREAM_HIDING,
            DURABLE_HIDING,
            IDLE_HIDING,
            Gap {
                lacks: QUEUED,
                fixtures: &[],
                state: FIFO_OPEN,
            },
        ],
        witnesses: &[
            (UNCHANGED, &[F::Counter, F::Timer]),
            (
                NO_SENDER,
                &[
                    F::Counter,
                    F::Overlap,
                    F::Subscription,
                    F::Timer,
                    F::RefusedCommit,
                ],
            ),
            (NO_HOST, &[]),
        ],
        findings: &[],
    },
    Row {
        family: "Life Retired",
        reach: Unreached(SHARED),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Create Session",
        reach: Unreached(SHARED),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Create Visit",
        reach: Witness(SCHEDULE),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Create Component",
        reach: Witness(SCHEDULE),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Create Argument",
        reach: Witness("fixture owner creation is a witness step"),
        gaps: &[],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "Suspend",
        reach: Built("session_suspension_schedule_and_control_agree"),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Resume",
        reach: Built("session_suspension_schedule_and_control_agree"),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Reload",
        reach: Refused,
        gaps: &[
            Gap {
                lacks: RELOAD,
                fixtures: &[F::Timer],
                state: Contracted {
                    records: &["armed-timer-reload"],
                    test: "armed_timer_reload_has_no_live_plan_replacement_input",
                },
            },
            Gap {
                lacks: RELOAD_ENDED,
                fixtures: &[],
                state: ENDED_OPEN,
            },
            Gap {
                lacks: RELOAD,
                fixtures: &[
                    F::Counter,
                    F::RetiredReply,
                    F::MutationRefetch,
                    F::Overlap,
                    F::Subscription,
                    F::Durable,
                    F::RefusedCommit,
                    F::Unrecoverable,
                    F::DurableOrdered,
                ],
                state: Open {
                    smallest: "a live code reload that keeps state, advances the generation and keeps pending durable work",
                    door: Some("code reload (record durable-work-reload declares the gap)"),
                },
            },
        ],
        witnesses: &[],
        findings: &[],
    },
    Row {
        family: "RefuseNext",
        reach: Witness(SCHEDULE),
        gaps: &[Gap {
            lacks: "a fixture refusal must be chosen before its press is posted",
            fixtures: &[],
            state: Open {
                smallest: "the fixture's refusal is chosen when its press is posted; a refusal input at commit, or a contract pinning that order",
                door: None,
            },
        }],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "End",
        reach: Witness("host destruction has no engine entry"),
        gaps: &[],
        witnesses: &[(NO_HOST, &[])],
        findings: &[],
    },
    Row {
        family: "Restore",
        reach: Built("durable_reload_and_checkpoint_import_pin_the_model_and_boundary"),
        gaps: &[],
        witnesses: &[(SCHEDULE, &[])],
        findings: &[
            "cold-restore-loses-primary-durable-work",
            "cold-restore-loses-secondary-durable-work",
        ],
    },
    Row {
        family: "RestoreFrom",
        reach: Refused,
        gaps: &[Gap {
            lacks: "Engine has no durable checkpoint import",
            fixtures: &[],
            state: Open {
                smallest: "an engine input that imports a saved checkpoint and reconnects its pending operations",
                door: Some("checkpoint import (record durable-checkpoint-import declares the gap)"),
            },
        }],
        witnesses: &[],
        findings: &[],
    },
];

const RETIRED_RECORDS: &[&str] = &[
    "retired-sender-leaves-root-call",
    "retired-sender-leaves-second-root-call",
    "retired-sender-leaves-pressed-root-call",
];

/// Declared differences: the rows of `findings.toml` that pin both sides, and
/// the fixtures each lists.
fn contracts() -> BTreeMap<String, Vec<Fixture>> {
    let rows = records::contracts()
        .into_iter()
        .chain(records::comparisons());
    rows.map(|row| (row.name, row.fixtures)).collect()
}

/// What the table is judged against.
#[derive(Clone, Copy)]
struct Inputs<'a> {
    alphabet: &'a [(&'static str, Command)],
    family: fn(&Command) -> &'static str,
    rows: &'a [Row],
    table: &'a Table,
    tests: &'a Tests,
    contracts: &'a BTreeMap<String, Vec<Fixture>>,
    findings: &'a [Finding],
}

fn refusals(inputs: Inputs) -> Vec<String> {
    let mut errors = vec![];
    let mut families = BTreeSet::new();
    for (name, command) in inputs.alphabet {
        let classified = (inputs.family)(command);
        if classified != *name {
            errors.push(format!("{name}: its alphabet command is of {classified}"));
        }
        if !families.insert(*name) {
            errors.push(format!("{name}: two arms of the match name it"));
        }
    }
    families.extend(inputs.table.keys().copied());
    let named: BTreeMap<_, _> = inputs.rows.iter().map(|row| (row.family, row)).collect();
    if named.len() != inputs.rows.len() {
        errors.push("a family has two rows".into());
    }
    for family in &families {
        if !named.contains_key(family) {
            errors.push(format!("{family}: family without a row"));
        }
    }
    for row in inputs.rows {
        errors.extend(row_refusals(row, &families, inputs));
    }
    errors
}

fn row_refusals(row: &Row, families: &BTreeSet<&str>, inputs: Inputs) -> Vec<String> {
    let mut errors = vec![];
    let name = row.family;
    if !families.contains(name) {
        errors.push(format!("{name}: names no family of the model's Command"));
    }
    let empty = Tally::default();
    let tally = inputs.table.get(name).unwrap_or(&empty);
    let mut named_tests = vec![];
    match row.reach {
        Built(_) if tally.driven == 0 => errors.push(format!(
            "{name}: BUILT, but the adapter drove none of its {} schedules",
            tally.contain
        )),
        Built(test) => named_tests.push(test),
        Witness(reason) if !tally.witness.keys().any(|(why, _)| *why == reason) => {
            errors.push(format!("{name}: the adapter does not state `{reason}`"));
        }
        Refused if tally.taken > 0 => errors.push(format!(
            "{name}: REFUSED, but the adapter took {} of its steps",
            tally.taken
        )),
        Refused if tally.lacks.is_empty() || row.gaps.is_empty() => {
            errors.push(format!("{name}: REFUSED, but no refusal of it is measured"));
        }
        Unreached(_) if tally.contain > 0 => {
            errors.push(format!("{name}: {} schedules reach it", tally.contain));
        }
        Witness("") | Unreached("") => errors.push(format!("{name}: no reason stated")),
        Witness(_) | Refused | Unreached(_) => {}
    }
    for gap in row.gaps {
        match gap.state {
            Contracted { records, test } => {
                named_tests.push(test);
                for record in records {
                    if !inputs.contracts.contains_key(*record) {
                        errors.push(format!("{name}: CONTRACTED record `{record}` is absent"));
                    }
                }
            }
            Open { smallest, door } if smallest.is_empty() || door == Some("") => {
                errors.push(format!("{name}: OPEN `{}` names no move", gap.lacks));
            }
            Open { .. } => {}
        }
    }
    for test in named_tests {
        match inputs.tests.get(test) {
            None => errors.push(format!("{name}: no test named `{test}`")),
            Some(Some(why)) => errors.push(format!("{name}: test `{test}` {why}")),
            Some(None) => {}
        }
    }
    for ((lacks, app), count) in tally.lacks.iter().chain(&tally.unreplayed) {
        let app = Fixture::from_id(*app).unwrap();
        let covering: Vec<_> = row
            .gaps
            .iter()
            .filter(|gap| {
                gap.lacks == lacks && (gap.fixtures.is_empty() || gap.fixtures.contains(&app))
            })
            .collect();
        match covering[..] {
            [] => errors.push(format!(
                "{name}: {count} {app:?} schedules lack `{lacks}`, in no state"
            )),
            [gap] => {
                if let Contracted { records, .. } = gap.state {
                    let listed: Vec<Fixture> = records
                        .iter()
                        .filter_map(|record| inputs.contracts.get(*record))
                        .flatten()
                        .copied()
                        .collect();
                    if !listed.contains(&app) {
                        errors.push(format!(
                            "{name}: {count} {app:?} schedules lack `{lacks}`, CONTRACTED by {records:?}, which list {listed:?}"
                        ));
                    }
                }
            }
            _ => errors.push(format!(
                "{name}: {app:?} `{lacks}` has {} states",
                covering.len()
            )),
        }
    }
    for ((reason, app), count) in &tally.witness {
        let app = Fixture::from_id(*app).unwrap();
        let stated = matches!(row.reach, Witness(why) if why == *reason);
        let named = row.witnesses.iter().any(|(why, fixtures)| {
            why == reason && (fixtures.is_empty() || fixtures.contains(&app))
        });
        if !stated && !named {
            errors.push(format!(
                "{name}: {count} {app:?} schedules end in a witness step, `{reason}`, not named on the row"
            ));
        }
    }
    for finding in row.findings {
        if !inputs.findings.iter().any(|row| row.name == *finding) {
            errors.push(format!(
                "{name}: finding `{finding}` is not in findings.toml"
            ));
        }
    }
    let mut unrecorded = BTreeMap::<(&str, u16), usize>::new();
    for (law, app, failing) in &tally.failed {
        let recorded = inputs.findings.iter().any(|finding| {
            row.findings.contains(&finding.name.as_str()) && finding.matches(*app, law, failing)
        });
        if !recorded {
            *unrecorded.entry((law, *app as u16)).or_default() += 1;
        }
    }
    for ((law, app), count) in unrecorded {
        let app = Fixture::from_id(app).unwrap();
        errors.push(format!(
            "{name}: {count} {app:?} schedules fail {law}, and no finding named on the row matches"
        ));
    }
    errors
}

fn print(inputs: Inputs) {
    let empty = Tally::default();
    for (family, _) in inputs.alphabet {
        let t = inputs.table.get(family).unwrap_or(&empty);
        let row = inputs.rows.iter().find(|row| row.family == *family);
        println!(
            "{family}: contain {}, matched {}, differ {}, not driven {}; steps taken {}; last step driven {}, witness {}, failed {}; {:?}",
            t.contain,
            t.matched,
            t.differs,
            t.refused,
            t.taken,
            t.driven,
            t.witness.values().sum::<usize>(),
            t.failed.len(),
            row.map(|row| row.reach)
        );
        let witness = t
            .witness
            .iter()
            .map(|((why, app), count)| ((why.to_string(), *app), count));
        let witness: BTreeMap<_, _> = witness.map(|(key, count)| (key, *count)).collect();
        for (heading, map) in [
            ("cannot take", &t.lacks),
            ("unreplayed", &t.unreplayed),
            ("witness", &witness),
        ] {
            let mut lacks = BTreeMap::<&str, (usize, Vec<(Fixture, usize)>)>::new();
            for ((reason, app), count) in map {
                let entry = lacks.entry(reason).or_default();
                entry.0 += count;
                entry.1.push((Fixture::from_id(*app).unwrap(), *count));
            }
            for (reason, (count, apps)) in lacks {
                println!("  {heading} {count} {apps:?}: {reason}");
            }
        }
        let mut failures = BTreeMap::<(&str, u16), (usize, BTreeSet<&str>)>::new();
        for (law, app, failing) in &t.failed {
            let entry = failures.entry((law, *app as u16)).or_default();
            entry.0 += 1;
            let matching = inputs
                .findings
                .iter()
                .filter(|f| f.matches(*app, law, failing));
            entry.1.extend(matching.map(|f| f.name.as_str()));
        }
        for ((law, app), (count, names)) in failures {
            let app = Fixture::from_id(app).unwrap();
            println!("  failed {count} {app:?} {law}: findings {names:?}");
        }
        for gap in row.map_or(&[][..], |row| row.gaps) {
            println!("  {:?} {:?}: {:?}", gap.lacks, gap.fixtures, gap.state);
        }
    }
}

#[test]
fn every_model_transition_family_has_its_measured_state() {
    let started = Instant::now();
    let outcomes = measure();
    let measured = started.elapsed();
    let table = tally(&outcomes, family);
    let alphabet = alphabet();
    let (tests, contracts, findings) = (tests(), contracts(), records::findings());
    let inputs = Inputs {
        alphabet: &alphabet,
        family,
        rows: ROWS,
        table: &table,
        tests: &tests,
        contracts: &contracts,
        findings: &findings,
    };
    print(inputs);
    println!(
        "{} families, {} schedules, measured in {:.3}s",
        alphabet.len(),
        outcomes.len(),
        measured.as_secs_f64()
    );
    let errors = refusals(inputs);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    // Subscription also holds a child's reply at the pause, but the completion door has no
    // numbered stream receiver, so the engine's side of that delivery is not driven: open.
    let paused: Vec<_> = measure_child_replies(&outcomes)
        .into_iter()
        .filter(|&app| app != F::Subscription)
        .collect();
    assert_eq!(
        contracts["owner-pause"], paused,
        "fixtures with measured owner-pause refusals that hold a child's reply the engine can be offered"
    );
    seeds(inputs, &outcomes);
    println!("checked in {:.3}s", started.elapsed().as_secs_f64());
}

fn measure_child_replies(outcomes: &[(Fixture, Outcome)]) -> Vec<Fixture> {
    let mut counts = BTreeMap::new();
    for (app, outcome) in outcomes {
        let Outcome::Refused(commands, at, refusal) = outcome else {
            continue;
        };
        if refusal.lacks != PAUSE {
            continue;
        }
        let count = counts.entry(*app as u16).or_insert(0);
        let mut model = app.model();
        for command in &commands[..*at] {
            model.step(command.clone());
        }
        if model.step(commands[*at].clone()).verdict != Verdict::Accepted {
            continue;
        }
        if model.observe().capabilities.iter().any(|view| {
            let Status::Pending { next } = view.status else {
                return false;
            };
            let identity = &view.work.identity;
            identity.owner != 0
                && model
                    .clone()
                    .step(Command::Deliver {
                        ticket: identity.ticket,
                        completion: Completion {
                            sequence: next,
                            ..reply()
                        },
                    })
                    .verdict
                    == Verdict::OwnerPaused
        }) {
            *count += 1;
        }
    }
    let mut paused = vec![];
    for (app, count) in counts {
        let app = Fixture::from_id(app).unwrap();
        println!("owner pause {app:?}: {count} schedules hold a child's reply");
        if count > 0 {
            paused.push(app);
        }
    }
    paused
}

/// Each seed mutates what the table is judged against and must be refused for
/// its own reason, through the same `refusals`.
fn seeds(inputs: Inputs, outcomes: &[(Fixture, Outcome)]) {
    let refused = |inputs: Inputs, expected: Vec<String>| {
        let seeded = refusals(inputs);
        assert_eq!(seeded, expected);
        for line in seeded {
            println!("seed refused: {line}");
        }
    };
    let rows_with = |family: &str, change: &dyn Fn(&mut Row)| {
        let mut rows = ROWS.to_vec();
        change(rows.iter_mut().find(|row| row.family == family).unwrap());
        rows
    };
    let tally_of = |family: &str| inputs.table.get(family).unwrap();

    // 1. A family added to the match, as a person adds one: an arm of the table
    // both `family` and `alphabet` are made from. The measurement then produces it.
    model_families!(seeded_family, seeded_alphabet;
        Command::Drop(ticket) if *ticket > 1 => "Drop Later", Command::Drop(2););
    let (table, alphabet) = (tally(outcomes, seeded_family), seeded_alphabet());
    assert!(table["Drop Later"].contain > 0);
    let seeded = Inputs {
        alphabet: &alphabet,
        family: seeded_family,
        table: &table,
        ..inputs
    };
    refused(seeded, vec!["Drop Later: family without a row".into()]);

    // 1. An alphabet command of another family than its arm names.
    let mut alphabet = inputs.alphabet.to_vec();
    alphabet
        .iter_mut()
        .find(|(name, _)| *name == "Drop")
        .unwrap()
        .1 = Command::Drain;
    let seeded = Inputs {
        alphabet: &alphabet,
        ..inputs
    };
    refused(
        seeded,
        vec!["Drop: its alphabet command is of Drain".into()],
    );

    // 1. A family the alphabet omits, with its row removed: the measured family still needs one.
    let alphabet = inputs
        .alphabet
        .iter()
        .filter(|(name, _)| *name != "Life HiddenPaused");
    let alphabet: Vec<_> = alphabet.cloned().collect();
    let rows: Vec<Row> = ROWS
        .iter()
        .copied()
        .filter(|row| row.family != "Life HiddenPaused")
        .collect();
    let seeded = Inputs {
        alphabet: &alphabet,
        rows: &rows,
        ..inputs
    };
    refused(
        seeded,
        vec!["Life HiddenPaused: family without a row".into()],
    );

    // 2. A contracted gap claimed for every fixture, while its records list four.
    let rows = rows_with("Retire", &|row| {
        let mut gaps = row.gaps.to_vec();
        gaps[0].fixtures = &[];
        gaps.retain(|gap| gap.lacks != HIDING || matches!(gap.state, Contracted { .. }));
        row.gaps = Box::leak(gaps.into_boxed_slice());
    });
    let mut expected = vec![];
    let listed = [
        F::RetiredReply,
        F::MutationRefetch,
        F::Overlap,
        F::RefusedCommit,
    ];
    for ((lacks, app), count) in &tally_of("Retire").lacks {
        let app = Fixture::from_id(*app).unwrap();
        if lacks == HIDING && !listed.contains(&app) {
            expected.push(format!(
                "Retire: {count} {app:?} schedules lack `{HIDING}`, CONTRACTED by {RETIRED_RECORDS:?}, which list {listed:?}"
            ));
        }
    }
    assert_eq!(expected.len(), 4);
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        expected,
    );

    // 3. A built family whose schedules skip the shared laws, with no gap saying so.
    let rows = rows_with("Call Sync Press", &|row| row.gaps = &[]);
    let expected = tally_of("Call Sync Press")
        .unreplayed
        .iter()
        .map(|((lacks, app), count)| {
            let app = Fixture::from_id(*app).unwrap();
            format!("Call Sync Press: {count} {app:?} schedules lack `{lacks}`, in no state")
        });
    let expected: Vec<_> = expected.collect();
    assert!(!expected.is_empty());
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        expected,
    );

    // 4. A refused family the adapter takes: once before a later step, once
    // as the step that then fails a law. Neither is a schedule's last driven step.
    let mut taken: Vec<(Fixture, Outcome)> = vec![];
    let setup = F::Timer.setup();
    let reload = [setup.clone(), vec![Command::Reload]].concat();
    let then_drain = [reload.clone(), vec![Command::Drain]].concat();
    taken.push((F::Timer, Outcome::Matched(then_drain, None, true)));
    let law = "AcceptedEffects".to_owned();
    taken.push((F::Timer, Outcome::Differs(reload.clone(), law, reload)));
    let all: Vec<_> = outcomes.iter().cloned().chain(taken).collect();
    let table = tally(&all, family);
    let seeded = Inputs {
        table: &table,
        ..inputs
    };
    refused(
        seeded,
        vec![
            "Reload: REFUSED, but the adapter took 2 of its steps".into(),
            "Reload: 1 Timer schedules fail AcceptedEffects, and no finding named on the row matches"
                .into(),
        ],
    );

    // 5. A measured law failure whose row names no finding.
    let rows = rows_with("Restore", &|row| row.findings = &[]);
    let mut expected = BTreeMap::<u16, usize>::new();
    for (_, app, _) in &tally_of("Restore").failed {
        *expected.entry(*app as u16).or_default() += 1;
    }
    let expected = expected.into_iter().map(|(app, count)| {
        let app = Fixture::from_id(app).unwrap();
        format!(
            "Restore: {count} {app:?} schedules fail DurableOnceOrUnknown, and no finding named on the row matches"
        )
    });
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        expected.collect(),
    );

    // 6. Named tests that the hourly unit does not run: ignored, under a `cfg`
    // the scanner cannot evaluate, and in a file whose declaration is under one.
    let dir = std::env::temp_dir().join(format!("families-scan-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = "#[test] #[ignore] fn ignored_probe() {}\n\
        #[cfg(any())] mod off { #[test] fn unbuilt_probe() {} }\n\
        #[cfg(any())] mod declared;";
    fs::write(dir.join("lib.rs"), source).unwrap();
    fs::write(
        dir.join("declared.rs"),
        "#[test] fn declared_off_probe() {}",
    )
    .unwrap();
    let mut tests = inputs.tests.clone();
    scan(&dir.join("lib.rs"), true, None, &mut tests);
    fs::remove_dir_all(&dir).unwrap();
    let mut rows = rows_with("Suspend", &|row| row.reach = Built("ignored_probe"));
    for (family, test) in [("Resume", "unbuilt_probe"), ("Drain", "declared_off_probe")] {
        rows.iter_mut()
            .find(|row| row.family == family)
            .unwrap()
            .reach = Built(test);
    }
    let seeded = Inputs {
        rows: &rows,
        tests: &tests,
        ..inputs
    };
    refused(
        seeded,
        vec![
            "Drain: test `declared_off_probe` is under `cfg(any ())`, which the scanner cannot evaluate"
                .into(),
            "Suspend: test `ignored_probe` is ignored, and the hourly unit runs no ignored test".into(),
            "Resume: test `unbuilt_probe` is under `cfg(any ())`, which the scanner cannot evaluate"
                .into(),
        ],
    );

    // 7. Two arms that share a family name.
    model_families!(shared_family, shared_alphabet;
        Command::Drop(ticket) if *ticket > 1 => "Drop", Command::Drop(2););
    let (table, alphabet) = (tally(outcomes, shared_family), shared_alphabet());
    let seeded = Inputs {
        alphabet: &alphabet,
        family: shared_family,
        table: &table,
        ..inputs
    };
    refused(seeded, vec!["Drop: two arms of the match name it".into()]);

    // 8. A witness step the row does not name: the Counter sender's unchanged visibility.
    let unchanged = UNCHANGED;
    let rows = rows_with("Life HiddenKept", &|row| {
        let named = row.witnesses.iter().filter(|(why, _)| *why != unchanged);
        row.witnesses = Box::leak(named.copied().collect::<Vec<_>>().into_boxed_slice());
    });
    let expected = tally_of("Life HiddenKept")
        .witness
        .iter()
        .filter(|((why, _), _)| *why == unchanged);
    let expected: Vec<String> = expected
        .map(|((_, app), count)| {
            let app = Fixture::from_id(*app).unwrap();
            format!("Life HiddenKept: {count} {app:?} schedules end in a witness step, `{unchanged}`, not named on the row")
        })
        .collect();
    assert!(expected.iter().any(|line| line.contains(" Counter ")));
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        expected,
    );

    // 9. A refused reload of an ended Timer host, without its own state.
    let ended = RELOAD_ENDED;
    let rows = rows_with("Reload", &|row| {
        let gaps = row.gaps.iter().filter(|gap| gap.lacks != RELOAD_ENDED);
        row.gaps = Box::leak(gaps.copied().collect::<Vec<_>>().into_boxed_slice());
    });
    let expected = tally_of("Reload")
        .lacks
        .iter()
        .filter(|((why, _), _)| why == ended);
    let expected: Vec<String> = expected
        .map(|((_, app), count)| {
            let app = Fixture::from_id(*app).unwrap();
            format!("Reload: {count} {app:?} schedules lack `{ended}`, in no state")
        })
        .collect();
    assert!(expected.iter().any(|line| line.contains(" Timer ")));
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        expected,
    );

    // A family the adapter cannot drive, claimed as built.
    let rows = rows_with("Reload", &|row| row.reach = Built(SEARCH));
    let count = tally_of("Reload").contain;
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        vec![format!(
            "Reload: BUILT, but the adapter drove none of its {count} schedules"
        )],
    );

    // A contracted gap whose record is absent.
    let rows = rows_with("Deliver", &|row| {
        let mut gaps = row.gaps.to_vec();
        gaps[0].state = Contracted {
            records: &["unnumbered-stream-message"],
            test: "ordered_stream_messages_have_no_numbered_receiver",
        };
        row.gaps = Box::leak(gaps.into_boxed_slice());
    });
    refused(
        Inputs {
            rows: &rows,
            ..inputs
        },
        vec![
            "Deliver: CONTRACTED record `unnumbered-stream-message` is absent".into(),
            format!(
                "Deliver: {} Subscription schedules lack `the completion door has no numbered stream receiver`, CONTRACTED by [\"unnumbered-stream-message\"], which list []",
                tally_of("Deliver").lacks[&(
                    "the completion door has no numbered stream receiver".to_owned(),
                    F::Subscription as u16
                )]
            ),
        ],
    );
}

#[test]
fn the_ended_reason_extends_the_adapter_reason() {
    for (ended, reason) in [
        (RELOAD_ENDED, RELOAD),
        (STREAM_ENDED, STREAM),
        (PAUSE_ENDED, PAUSE),
    ] {
        assert_eq!(ended, format!("{reason}{ENDED}"));
    }
}
