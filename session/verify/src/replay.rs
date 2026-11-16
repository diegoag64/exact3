//! A counterexample replayed by a session: a fresh one, started for the app under a
//! directory of its own, given the walk's inputs through its client, then read through the
//! same key. It names the checkpoint it stood at and the inputs as its record names them. A
//! panic's counterexample is replayed to the state before its last input, which must then end
//! the session: an engine that panics takes its session's thread with it.
use crate::key::{self, Work};
use crate::walk::Input;
use crate::Seed;
use exact_engine_api::{Engine, Event, Viewport};
use exact_session::api::{Answer, Code, Op, Range, Refused, Until};
use exact_session::client::Client;
use exact_session::{Carrying, Hosts, Started};
use std::path::{Path, PathBuf};

/// What the session reached: its state key, its checkpoint and its record's inputs.
pub struct Reached {
    pub key: u64,
    pub checkpoint: String,
    pub inputs: Vec<String>,
}

/// The session's directory, removed with what it holds when dropped.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Replay `path`; when `panics`, its last input must end the session.
pub fn replay(
    app: &Path,
    carrying: Carrying,
    (path, panics): (&[Input], bool),
    router: &str,
    seed: Option<Seed>,
) -> Result<Reached, String> {
    let dir = Dir(fresh()?);
    let started = match seed {
        Some(Seed::RestoresPanic) => {
            let made = app.to_path_buf();
            let make = move || exact_session::interim(&made).map(crate::seed::Panics);
            exact_session::start_for(Some(app), &dir.0, make, Hosts::default())?
        }
        _ => exact_session::start_app(&dir.0, app, Hosts::default(), carrying)?,
    };
    let Started::New(handle) = started else {
        return Err("a session already answered at a fresh directory".into());
    };
    let last = path.len() - panics as usize;
    let reached = drive(&dir.0, path.split_at(last), router);
    if panics && reached.is_ok() {
        // The session ended with its engine: there is nothing to close.
        return reached;
    }
    let closed = exact_session::close(&dir.0).map_err(|r| r.message);
    if closed.is_ok() {
        handle.join();
    }
    let reached = reached?;
    closed.map(|()| reached)
}

/// A directory no other replay holds: claimed by creating it, which fails if it exists, so
/// two replays started in one clock tick do not share a session.
fn fresh() -> Result<PathBuf, String> {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let at = at.unwrap_or_default().as_nanos();
    for attempt in 0..1000 {
        let name = format!("exact-verify-{}-{at}-{attempt}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("no directory for a replay's session: {e}")),
        }
    }
    Err("no free directory for a replay's session".into())
}

/// Give the session `path`, read the state it reaches, then give it `ending`, which must end
/// it.
fn drive(
    dir: &Path,
    (path, ending): (&[Input], &[Input]),
    router: &str,
) -> Result<Reached, String> {
    let mut client = Client::connect(dir).map_err(|e| e.to_string())?;
    let refused = |r: Refused| r.message;
    for input in path {
        send(&mut client, input).map_err(refused)?;
        settle(&client)?;
    }
    let checkpoint = client.checkpoint();
    let Answer::Record(turns) = client.call(Op::Record(Range::Since(None))).map_err(refused)?
    else {
        return Err("the session answered its record with something else".into());
    };
    let inputs = turns.iter().map(|t| t.input.to_string());
    let inputs = inputs.filter(|i| !i.starts_with("deliver")).collect();
    let url = client.url();
    let writes = client.turns(0).into_iter().flat_map(|t| t.writes);
    let work: Work = (client.outstanding().into_iter())
        .map(|w| (w.capability.ticket, (w.method, w.url, w.target, w.body)))
        .collect();
    let revision = match client.take_revision() {
        Ok(None) => {
            client.resize(Viewport { width: 390., height: 844., font: 17. });
            client.take_revision()
        }
        taken => taken,
    };
    let shown = revision.and_then(|r| {
        let mut shown = exact_scene::Snapshot::default();
        shown.apply(&r.ok_or("the session published no revision")?)?;
        Ok(shown)
    });
    let observed = key::observe(url, shown, writes.map(|w| (w.slot, w.value)), work, router)?;
    let mut inputs: Vec<String> = inputs;
    for input in ending {
        match send(&mut client, input) {
            Err(r) if r.code == Code::Closed => inputs.push(input.to_string()),
            other => return Err(format!("`{input}` did not end the session: {other:?}")),
        }
    }
    Ok(Reached { key: observed.key, checkpoint, inputs })
}

fn send(client: &mut Client, input: &Input) -> Result<(), Refused> {
    let refused = |r: exact_engine_api::Refusal| Refused::new(Code::Malformed, r.detail);
    match input {
        Input::Open(url) => client.open(url).map(drop).map_err(refused),
        Input::Press(node) => client.call(Op::Input(Event::Press { node: *node })).map(drop),
        Input::Back => client.call(Op::Input(Event::Back)).map(drop),
    }
}

/// Wait until no app call is outstanding: the carrier answers off the session's thread.
fn settle(client: &Client) -> Result<(), String> {
    loop {
        let Ok(Answer::Calls(calls)) = client.call(Op::Calls) else {
            return Err("the session did not list its calls".into());
        };
        let Some(call) = calls.iter().find(|c| c.settled == "outstanding") else {
            return Ok(());
        };
        let until = Until::Settled(call.ticket);
        let wait = Op::Wait { until, within_ms: 30_000, host: None };
        client.call(wait).map_err(|r| r.message)?;
    }
}
