//! Directed request assertions share the Contract test parser and the session's release queue.
use crate::api::{Claim, Evidence, Merge, Outcome, Replayed, Walked};
use crate::child::Journal;
use crate::replay::{fresh, Dir};
use crate::{Built, Options};
use contract_syntax::{Step, TapForm, TestDecl};
use exact_engine_api::{Answered, Event, Question, Verdict};
use exact_engine_interim::{Compiled, Interim};
use exact_session::api::{Answer, Handler, Input, Op, Range};
use exact_session::client::Client;
use exact_session::{Hosts, Started};
use std::path::Path;
use std::time::Instant;

pub fn read(app: &Path) -> Result<Vec<TestDecl>, String> {
    let file = app.join("app.test.contract");
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("app.test.contract: {e}")),
    };
    let tests = contract::tests(&text).map_err(|e| format!("app.test.contract: {e}"))?;
    fn asserts(steps: &[Step]) -> bool {
        steps.iter().any(|s| match s {
            Step::ExpectNoRequests { .. } => true,
            Step::Perf { steps, .. } => asserts(steps),
            _ => false,
        })
    }
    Ok(tests.into_iter().filter(|t| asserts(&t.steps)).collect())
}

struct Schedule<'a> {
    url: &'a str,
    taps: Vec<&'a str>,
}

impl<'a> Schedule<'a> {
    fn from(test: &'a TestDecl) -> Result<Self, String> {
        let (mut url, mut before_data, mut taps) = ("/", false, vec![]);
        let Some((Step::ExpectNoRequests { .. }, prefix)) = test.steps.split_last() else {
            return Err("place the request assertion immediately after the last tap".into());
        };
        for step in prefix {
            match step {
                Step::At { location, .. } if taps.is_empty() => url = location,
                Step::BeforeData { .. } if taps.is_empty() => before_data = true,
                Step::Tap { form: TapForm::Press, target, modifiers, .. }
                    if modifiers.is_empty() =>
                {
                    taps.push(target.as_str());
                }
                _ => {
                    return Err(format!(
                        "the hostless request check cannot execute {}",
                        step.kind()
                    ))
                }
            }
        }
        if !before_data || taps.is_empty() {
            return Err("the request check needs `before data` and a tap".into());
        }
        Ok(Self { url, taps })
    }
}

type Requests = Vec<(String, String, Vec<u8>)>;

struct Observation {
    inputs: Vec<String>,
    issued: Requests,
    checkpoint: String,
}

fn drive(client: &Client, schedule: &Schedule) -> Result<Observation, String> {
    let call = |op| client.call(op).map_err(|r| r.message);
    match call(Op::Open(schedule.url.into()))? {
        Answer::Opened(Ok(_)) => {}
        other => return Err(format!("open {}: {other:?}", schedule.url)),
    }
    for &id in &schedule.taps {
        // Drain the preceding input's releases, including any subsequently cancelled.
        if !matches!(call(Op::TakeWork)?, Answer::Work(_)) {
            return Err("the session did not return its released work".into());
        }
        let find = Question::Find { test_id: id.into() };
        let Answer::Answered(Answered::Node(Some(node))) = call(Op::Sync(find))? else {
            return Err(format!("no control with test ID {id:?} at this step"));
        };
        match call(Op::Input(Event::Press { node }))? {
            Answer::Verdict(Verdict::Accepted) => {}
            other => return Err(format!("press {id}: {other:?}")),
        }
    }
    let Answer::Work(work) = call(Op::TakeWork)? else {
        return Err("the session did not return its released work".into());
    };
    let issued = work.into_iter().map(|w| (w.method, w.url, w.body)).collect();
    let Answer::Record(turns) = call(Op::Record(Range::Since(None)))? else {
        return Err("the session did not return the inputs it recorded".into());
    };
    let recorded: Vec<_> = turns
        .iter()
        .filter_map(|turn| match (&turn.input, &turn.handler) {
            (Input::Press { target }, Handler::Action { .. }) => Some(target.as_str()),
            _ => None,
        })
        .collect();
    if recorded != schedule.taps {
        return Err("the recorded turns did not run a press handler at each named control".into());
    }
    let inputs = turns.iter().map(|t| t.input.to_string()).collect();
    Ok(Observation { inputs, issued, checkpoint: client.checkpoint() })
}

fn run(
    app: &Path,
    expected: &[u8],
    built: Built,
    schedule: &Schedule,
) -> Result<Observation, String> {
    let dir = Dir(fresh()?);
    let path = app.join("app.contract");
    let bytes = expected.to_vec();
    let make = move || match built {
        Built::Host(build) => build(&bytes, crate::SESSION),
        Built::Development => {
            let compiled = Compiled::new(&path)?;
            if compiled.plan().encode() != bytes {
                return Err("the app changed during verification".into());
            }
            Interim::compiled(&compiled, crate::SESSION)
        }
    };
    let Started::New(handle) = exact_session::start_for(Some(app), &dir.0, make, Hosts::default())?
    else {
        return Err("the replay directory already has a session".into());
    };
    let seen = Client::connect(&dir.0).map_err(|e| e.to_string()).and_then(|c| drive(&c, schedule));
    exact_session::close(&dir.0).map_err(|r| r.message)?;
    handle.join();
    seen
}

pub fn check(
    test: &TestDecl,
    app: &Path,
    compiled: &Compiled,
    options: &Options,
    calls: bool,
    journal: &Journal,
) -> Claim<String> {
    let checked = || -> Result<(Outcome, String), String> {
        if !test.hosts.is_empty() || calls {
            return Err("this check needs a hostless test without external app calls".into());
        }
        let schedule = Schedule::from(test)?;
        let depth = schedule.taps.len() as u32;
        let states = u64::from(depth) + 1;
        if depth > options.depth || states > options.budget {
            return Err(format!("the authored schedule needs depth {depth} and {states} states"));
        }
        let start = Instant::now();
        let bytes = compiled.plan().encode();
        let first = run(app, &bytes, options.built, &schedule)?;
        let evidence = Evidence::Tested(Walked {
            roots: vec![schedule.url.into()],
            depth,
            budget: states,
            states,
            deepest: depth,
            events: depth.into(),
            cut: 0,
            merge: Merge::Path,
            varied: vec![],
            fixed: first.inputs.clone(),
            elapsed_ms: start.elapsed().as_millis() as u64,
        });
        if first.issued.is_empty() {
            return Ok((
                Outcome::Held { evidence },
                "the final tap ran once and released no HTTP requests".into(),
            ));
        }
        let again = run(app, &bytes, options.built, &schedule)?;
        let detail = first
            .issued
            .iter()
            .map(|(method, url, body)| {
                format!("{method} {url} {}", String::from_utf8_lossy(body)).trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join(", ");
        let counterexample = Replayed::observed(
            (&first.inputs, &first.issued),
            (again.inputs, again.issued),
            again.checkpoint,
        )?;
        Ok((
            Outcome::False { evidence, counterexample },
            format!("the final tap released {detail}"),
        ))
    };
    let fork = format!("app.test.contract line {}", test.span.line);
    let checked = match journal.panicked(&fork) {
        Some(message) => Err(format!("the session ended while checking this test: {message}")),
        None => {
            journal.fork(&fork);
            let result = checked();
            journal.done();
            result
        }
    };
    let (outcome, detail) = checked.unwrap_or_else(|obligation| {
        (Outcome::Unknown { obligation }, "request assertion unconfirmed".into())
    });
    Claim::authored(test.name.clone(), outcome, detail)
}
