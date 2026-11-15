//! The operations of `exact` that reach a session, one handler per row of the operation
//! table. Each runs in its own process: it attaches to the session of the app in the
//! current directory, makes its requests, and reports the checkpoint it left.
// A refusal is the one record a command returns, built once per process.
#![allow(clippy::result_large_err)]

use crate::api::{Answer, Code, Op, Refused, Until};
use crate::client::Client;
use exact_diag::{ids, Applicability, Diagnostic, Fix, Id};
use exact_engine_api::{Answered, CapabilityInfo, Event, Question, Reply, Verdict, Work};
use exact_op::{Outcome, Request};
use serde_json::{json, Value};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Done = Result<Outcome, Diagnostic>;

/// Attach to the app's session and act; any refusal is the outcome's one finding.
fn run(request: &Request, act: impl FnOnce(&Request, &Client) -> Done) -> Outcome {
    let attached = app(request).and_then(|app| attach(&app));
    acted(attached, |client| act(request, client))
}

/// A refusal once a session answered carries the checkpoint it stands at.
fn acted(client: Result<Client, Diagnostic>, act: impl FnOnce(&Client) -> Done) -> Outcome {
    let client = match client {
        Ok(client) => client,
        Err(refused) => return Outcome::refused(vec![refused]),
    };
    act(&client).unwrap_or_else(|refused| Outcome {
        result: json!({ "checkpoint": client.checkpoint() }),
        ..Outcome::refused(vec![refused])
    })
}

fn record(id: Id, message: impl Into<String>, fix: Fix) -> Diagnostic {
    Diagnostic::new(id, message).lost("Nothing ran.").fix(fix)
}

fn explained(id: Id, message: impl Into<String>) -> Diagnostic {
    let title = format!("Read the rule for {}", id.name);
    let fix = Fix::command(title, Applicability::None, ["exact", "explain", id.name]);
    record(id, message, fix)
}

fn app(request: &Request) -> Result<PathBuf, Diagnostic> {
    let found = request.cwd.join("app.contract").is_file();
    let message = "no app.contract in the current directory";
    let missing = || explained(ids::SESSION_NO_APP, message).expected("an app directory");
    found.then(|| request.cwd.clone()).ok_or_else(missing)
}

fn attach(app: &Path) -> Result<Client, Diagnostic> {
    let dir = crate::default_dir(app).map_err(|e| internal(&e.to_string()))?;
    attached(Client::connect(&dir).map_err(|_| not_running())?)
}

/// A first request, so the client knows the checkpoint it starts from.
fn attached(client: Client) -> Result<Client, Diagnostic> {
    ask(&client, Op::Url, pick!(Answer::Url, u => u))?;
    Ok(client)
}

fn not_running() -> Diagnostic {
    let (title, argv) = ("Open the app's first URL", ["exact", "open", "/"]);
    let fix = Fix::command(title, Applicability::PossiblyWrong, argv);
    record(
        ids::SESSION_NOT_RUNNING,
        "no session runs for this app",
        fix,
    )
}

fn internal(message: &str) -> Diagnostic {
    let argv = ["exact", "version", "--json"];
    let fix = Fix::command("Report this defect", Applicability::None, argv);
    let message = format!("the session failed: {message}");
    record(ids::CLI_INTERNAL, message, fix)
}

fn refused(r: Refused) -> Diagnostic {
    let id = match r.code {
        Code::Closed => return not_running(),
        Code::Missed => ids::SESSION_WAIT_MISSED,
        Code::UnknownCheckpoint => ids::SESSION_UNKNOWN_CHECKPOINT,
        Code::NotReproduced => ids::SESSION_NOT_REPRODUCED,
        Code::OutOfOrder | Code::Malformed => return internal(&r.message),
    };
    explained(id, r.message)
}

fn engine_refused(what: &str, verdict: Verdict) -> Diagnostic {
    let message = format!("{what}: the engine answered {verdict:?}");
    let d = explained(ids::SESSION_REFUSED, message);
    d.expected("Accepted").actual(verdict.fix())
}

type Pick<T> = fn(Answer) -> Result<T, Answer>;

/// One request, and the one kind of answer it should give.
fn ask<T>(client: &Client, op: Op, pick: Pick<T>) -> Result<T, Diagnostic> {
    let answer = client.call(op).map_err(refused)?;
    pick(answer).map_err(|other| internal(&format!("an answer of another kind: {other:?}")))
}

fn sync(client: &Client, question: Question) -> Result<Answered, Diagnostic> {
    let either: Pick<Result<Answered, Verdict>> = |a| match a {
        Answer::Answered(answered) => Ok(Ok(answered)),
        Answer::Verdict(v) => Ok(Err(v)),
        other => Err(other),
    };
    let answered = ask(client, Op::Sync(question), either)?;
    answered.map_err(|v| engine_refused("the question", v))
}

/// The first node carrying the test id.
fn find(client: &Client, test_id: &str) -> Result<u32, Diagnostic> {
    let (test_id, message) = (
        test_id.to_string(),
        format!("no node has test id `{test_id}`"),
    );
    match sync(client, Question::Find { test_id })? {
        Answered::Node(Some(node)) => Ok(node),
        _ => Err(explained(ids::SESSION_NO_TARGET, message)),
    }
}

fn texts(answered: Answered) -> Result<Vec<String>, Diagnostic> {
    match answered {
        Answered::Texts(texts) => Ok(texts),
        other => Err(internal(&format!("{other:?}"))),
    }
}

/// The turn count of the client's last checkpoint.
fn turns(client: &Client) -> u64 {
    crate::api::parse_checkpoint(&client.checkpoint()).map_or(0, |c| c.0)
}

fn released(w: &Work<CapabilityInfo>) -> Value {
    let (ticket, body) = (w.capability.ticket, String::from_utf8_lossy(&w.body));
    let (target, method, url, forced) = (&w.target, &w.method, &w.url, w.forced);
    json!({ "ticket": ticket, "target": target, "method": method, "url": url, "forced": forced, "body": body })
}

fn outstanding(client: &Client) -> Result<Vec<Work<CapabilityInfo>>, Diagnostic> {
    ask(client, Op::Outstanding, pick!(Answer::Work, w => w))
}

fn verdict(client: &Client, op: Op) -> Result<Verdict, Diagnostic> {
    ask(client, op, pick!(Answer::Verdict, v => v))
}

/// What the turns since `from` released and cancelled; a refused turn is a finding.
fn settle(client: &Client, from: u64) -> Done {
    let turns = ask(client, Op::Turns(from), pick!(Answer::Turns, t => t))?;
    if let Some(t) = turns.iter().find(|t| t.verdict != Verdict::Accepted) {
        return Err(engine_refused(&format!("turn {}", t.index), t.verdict));
    }
    let tickets: Vec<u64> = turns.iter().flat_map(|t| t.released.clone()).collect();
    let mine = |w: &&Work<CapabilityInfo>| tickets.contains(&w.capability.ticket);
    let all = outstanding(client)?;
    let released: Vec<Value> = all.iter().filter(mine).map(released).collect();
    let cancelled: Vec<u64> = turns.iter().flat_map(|t| t.cancelled.clone()).collect();
    let url = turns.last().map(|t| t.url.clone()).unwrap_or_default();
    let (checkpoint, count) = (client.checkpoint(), released.len());
    let text = format!("{url} at {checkpoint}: {count} released, cancelled {cancelled:?}\n");
    let result = json!({ "checkpoint": checkpoint, "url": url, "released": released, "cancelled": cancelled });
    Ok(Outcome::new(result, text))
}

/// Post one input and run it as one turn, in one request, so no other runs it.
fn input(client: &Client, event: Event) -> Done {
    let from = turns(client);
    let verdict = verdict(client, Op::Input(event))?;
    if turns(client) == from {
        return Err(engine_refused("the input", verdict));
    }
    settle(client, from)
}

fn target(request: &Request) -> &str {
    request.target.as_deref().unwrap_or_default()
}

pub fn open(request: &Request) -> Outcome {
    acted(app(request).and_then(|app| start(&app)), |client| {
        let (from, url) = (turns(client), target(request).to_string());
        match ask(client, Op::Open(url), pick!(Answer::Opened, o => o))? {
            Ok(_) => settle(client, from),
            Err(r) => {
                let message = format!("the engine refused the URL: {:?}: {}", r.reason, r.detail);
                Err(explained(ids::SESSION_REFUSED, message).actual(r.fix))
            }
        }
    })
}

/// Attach to the app's session, or start one with `exact-session`, which `exact-cli`
/// builds beside `exact` and which prints one line once it answers.
fn start(app: &Path) -> Result<Client, Diagnostic> {
    let dir = crate::default_dir(app).map_err(|e| internal(&e.to_string()))?;
    if let Ok(client) = Client::connect(&dir) {
        return attached(client);
    }
    let exe = std::env::current_exe().map_err(|e| internal(&e.to_string()))?;
    let server = exe.with_file_name("exact-session");
    let mut command = Command::new(&server);
    command.args([app, &dir]).stderr(Stdio::null());
    let child = command.stdout(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| internal(&format!("{}: {e}", server.display())))?;
    let mut line = String::new();
    let mut out = std::io::BufReader::new(child.stdout.take().expect("piped"));
    let _ = out.read_line(&mut line);
    if !matches!(line.trim(), "ready" | "attached") {
        let _ = child.wait();
        let message = format!("the session did not start: {}", line.trim());
        return Err(explained(ids::SESSION_NO_APP, message));
    }
    attached(Client::connect(&dir).map_err(|_| not_running())?)
}

pub fn press(request: &Request) -> Outcome {
    run(request, |r, client| {
        let node = find(client, target(r))?;
        input(client, Event::Press { node })
    })
}

pub fn type_text(request: &Request) -> Outcome {
    let text = request.string("text").unwrap_or_default().to_string();
    run(request, |r, client| {
        let node = find(client, target(r))?;
        input(client, Event::Text { node, text })
    })
}

pub fn back(request: &Request) -> Outcome {
    run(request, |_, client| input(client, Event::Back))
}

pub fn show(request: &Request) -> Outcome {
    run(request, |r, client| {
        let node = find(client, target(r))?;
        let texts = texts(sync(client, Question::Text { node })?)?;
        let text = format!("{}\n", texts.join("\n"));
        let (checkpoint, target) = (client.checkpoint(), target(r));
        let result = json!({ "checkpoint": checkpoint, "target": target, "texts": texts });
        Ok(Outcome::new(result, text))
    })
}

pub fn requests(request: &Request) -> Outcome {
    run(request, |_, client| {
        let work = outstanding(client)?;
        let line =
            |w: &Work<CapabilityInfo>| format!("{} {} {}\n", w.capability.ticket, w.method, w.url);
        let text: String = work.iter().map(line).collect();
        let outstanding: Vec<Value> = work.iter().map(released).collect();
        let result = json!({ "checkpoint": client.checkpoint(), "outstanding": outstanding });
        Ok(Outcome::new(result, text))
    })
}

fn conflicting(message: &str) -> Outcome {
    Outcome::refused(vec![explained(ids::SESSION_CONFLICTING_ARGUMENTS, message)])
}

pub fn answer(request: &Request) -> Outcome {
    let (body, failed) = (
        request.path("body"),
        request.string("failed").map(String::from),
    );
    let reply = match (body, failed, request.integer("status")) {
        // The table bounds the status to 100..=599.
        (Some(body), None, status) => match std::fs::read(&body) {
            Ok(body) => Reply::Response {
                status: status.unwrap_or(200) as u16,
                headers: vec![],
                body,
            },
            Err(e) => return Outcome::refused(vec![internal(&e.to_string())]),
        },
        (None, Some(message), None) => Reply::Failed {
            kind: exact_engine_api::FailureKind::Network,
            message,
        },
        _ => return conflicting("give `--body` (with `--status` if not 200) or `--failed`"),
    };
    let ticket: Option<u64> = target(request).parse().ok();
    run(request, |_, client| {
        let from = turns(client);
        let unknown = || engine_refused("the ticket", Verdict::UnknownCapability);
        let mut listed = outstanding(client)?.into_iter().map(|w| w.capability);
        let found = listed.find(|c| Some(c.ticket) == ticket);
        let capability = found.ok_or_else(unknown)?;
        let ticket = capability.ticket;
        match verdict(client, Op::Answer { capability, reply })? {
            Verdict::Accepted => settle(client, from),
            v => Err(engine_refused(&format!("answering {ticket}"), v)),
        }
    })
}

pub fn wait(request: &Request) -> Outcome {
    // The table bounds both to non-negative values.
    let within_ms = request.integer("within").unwrap_or_default() as u64;
    let shows = request.string("shows").map(String::from);
    let until = match (request.target.clone(), shows, request.integer("settled")) {
        (Some(test_id), Some(text), None) => Until::Shows { test_id, text },
        (None, None, Some(ticket)) => Until::Settled(ticket as u64),
        _ => return conflicting("wait for a test id and `--shows`, or for `--settled`"),
    };
    run(request, |_, client| {
        let op = Op::Wait { until, within_ms };
        let held = ask(client, op, pick!(Answer::Held, h => h))?;
        let result = json!({ "checkpoint": client.checkpoint(), "held": held });
        Ok(Outcome::new(result, format!("{held}\n")))
    })
}

pub fn inspect(request: &Request) -> Outcome {
    run(request, |r, client| {
        let node = find(client, target(r))?;
        let Answered::Site(site) = sync(client, Question::Site { node })? else {
            return Err(internal("a site of another kind"));
        };
        let files = texts(sync(client, Question::Sources)?)?;
        let file = files.get(site.source.file as usize).cloned();
        let file = file.unwrap_or_default();
        let source = std::fs::read_to_string(r.cwd.join(&file)).unwrap_or_default();
        let range = site.source.start as usize..site.source.end as usize;
        let text = source.get(range).unwrap_or_default();
        let token = |(p, t): &(String, String)| json!({ "property": p, "token": t });
        let tokens: Vec<Value> = site.tokens.iter().map(token).collect();
        let shown = format!("{file}: {text}\n{:?}\n", site.tokens);
        let (checkpoint, target) = (client.checkpoint(), target(r));
        let result = json!({
            "checkpoint": checkpoint, "target": target, "file": file, "text": text, "tokens": tokens,
        });
        Ok(Outcome::new(result, shown))
    })
}

pub fn set_token(request: &Request) -> Outcome {
    let value = request.string("value").unwrap_or_default().to_string();
    run(request, |r, client| {
        let name = target(r).to_string();
        let diff = texts(sync(client, Question::SetToken { name, value })?)?;
        let text = format!("{}\n", diff.join("\n"));
        let result = json!({ "checkpoint": client.checkpoint(), "diff": diff });
        Ok(Outcome::new(result, text))
    })
}

pub fn reopen(request: &Request) -> Outcome {
    run(request, |r, client| {
        let op = Op::Reopen(target(r).into());
        let url = ask(client, op, pick!(Answer::Url, u => u))?;
        let checkpoint = client.checkpoint();
        let text = format!("{url} at {checkpoint}\n");
        Ok(Outcome::new(
            json!({ "checkpoint": checkpoint, "url": url }),
            text,
        ))
    })
}
