//! Drives an app's `slice.toml` through any [`Engine`] and reports every step's verdict in
//! one run. A step marked `holds = false` must fail at the observation it names, so the
//! list cannot rot: one that passes is a failure that says to flip it.
#![forbid(unsafe_code)]

use exact_engine_api::{
    Answered, Cause, Engine, Event, Question, Read, Reply, Source, Verdict, Write,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// Style property and the token it read.
type Tokens = Vec<(String, String)>;

#[derive(Deserialize)]
struct Slice {
    step: Vec<Step>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Step {
    name: String,
    holds: bool,
    awaits: String,
    fails: String,
    open: Option<String>,
    events: Vec<Input>,
    reply: Option<ReplyTo>,
    inspect: Option<String>,
    set_token: Option<(String, String)>,
    verdict: Option<String>,
    url: Option<String>,
    work: Vec<Asked>,
    cancelled: Vec<String>,
    shows: BTreeMap<String, Vec<String>>,
    writes: Option<Vec<Written>>,
    /// Reads the step's turns must include, each as `kind name` (`derive openId`).
    reads: Vec<String>,
    site: Option<(String, String, Tokens)>,
    diff: Option<Vec<String>>,
    restored: Option<String>,
    /// Whether the step publishes a scene revision; `false` takes any pending one first.
    revision: Option<bool>,
    /// The events stay queued for the step's first question to drain.
    posted: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase")]
enum Input {
    Press(String),
    Text(String, String),
    Back(bool),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyTo {
    to: String,
    status: Option<u16>,
    body: Option<String>,
    failed: Option<String>,
}

#[derive(Deserialize, PartialEq, Debug, Default)]
#[serde(default, deny_unknown_fields)]
struct Asked {
    label: String,
    method: String,
    url: String,
    forced: bool,
    body: Option<String>,
    turn: Option<u64>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Written {
    slot: String,
    value: String,
    source: Option<String>,
}

/// One step's result: the observations that failed, each with what was seen.
pub struct Outcome {
    pub name: String,
    pub awaits: String,
    pub holds: bool,
    pub fails: String,
    pub failed: Vec<(String, String)>,
}

impl Outcome {
    /// Why this step's result differs from what the slice records, if it does.
    pub fn wrong(&self) -> Option<String> {
        let names: Vec<&str> = self.failed.iter().map(|(o, _)| o.as_str()).collect();
        let (failed, awaits) = (&self.failed, &self.awaits);
        match (self.holds, names.as_slice()) {
            (true, []) => None,
            (false, [one]) if *one == self.fails => None,
            (false, []) => Some(format!(
                "passes: flip it to holds = true; it awaited {awaits}"
            )),
            (true, _) => Some(format!("fails: {failed:?}")),
            (false, _) => Some(format!("fails other than at {}: {failed:?}", self.fails)),
        }
    }
}

pub struct Report(pub Vec<Outcome>);

impl Report {
    pub fn failures(&self) -> Vec<String> {
        let steps = self.0.iter().enumerate();
        let wrong =
            |(i, o): (usize, &Outcome)| Some(format!("step {} ({}) {}", i + 1, o.name, o.wrong()?));
        steps.filter_map(wrong).collect()
    }
}

/// Run `app/slice.toml` against a fresh engine.
pub fn run<E: Engine>(engine: &mut E, app: &Path) -> Result<Report, String> {
    let read = |name: &str| std::fs::read(app.join(name)).map_err(|e| format!("{name}: {e}"));
    let text = String::from_utf8(read("slice.toml")?).map_err(|e| e.to_string())?;
    let slice: Slice = toml::from_str(&text).map_err(|e| format!("slice.toml: {e}"))?;
    let mut kept = BTreeMap::new();
    for name in slice.step.iter().filter_map(|s| s.restored.as_ref()) {
        kept.insert(name.clone(), read(name)?);
    }
    let mut labels: BTreeMap<String, E::Capability> = BTreeMap::new();
    let mut outcomes = vec![];
    for step in &slice.step {
        let mut failed = vec![];
        let mut fail = |o: &str, seen: String| failed.push((o.to_string(), seen));
        let (from, before) = (engine.turns(0).len() as u64, engine.url());
        let mut verdicts = vec![];
        if step.revision == Some(false) {
            // What earlier steps published, refused or not, is not this step's.
            let _ = engine.take_revision();
        }
        if let Some(url) = &step.open {
            verdicts.push(
                engine
                    .open(url)
                    .map_or("Refused".into(), |_| "Accepted".into()),
            );
        }
        // Every node of a batch is resolved before any of it is posted: a question
        // asked between two posts would drain the first.
        let events: Result<Vec<Event>, String> = (step.events.iter())
            .map(|input| match input {
                Input::Press(id) => find(engine, id).map(|node| Event::Press { node }),
                Input::Text(id, text) => find(engine, id).map(|node| Event::Text {
                    node,
                    text: text.clone(),
                }),
                Input::Back(back) => back
                    .then_some(Event::Back)
                    .ok_or("write back = true".into()),
            })
            .collect();
        let posted = events.map(|e| e.into_iter().map(|e| engine.post(e)).collect::<Vec<_>>());
        if !posted
            .as_ref()
            .is_ok_and(|p| p.iter().all(|v| *v == Verdict::Queued))
        {
            fail("do", format!("{posted:?}"));
        }
        while !step.posted && engine.run() != Verdict::Idle {}
        if let Some(r) = &step.reply {
            let body = r.body.as_deref().map_or(Ok(vec![]), read);
            let reply = match (&r.failed, body) {
                (Some(message), _) => Ok(Reply::Failed {
                    message: message.clone(),
                }),
                (None, body) => body.map(|body| Reply::Response {
                    status: r.status.unwrap_or(200),
                    headers: vec![],
                    body,
                }),
            };
            match (labels.get(&r.to), reply) {
                (Some(c), Ok(reply)) => verdicts.push(format!("{:?}", engine.deliver(c, reply))),
                (c, reply) => fail("do", format!("{}: {c:?} {:?}", r.to, reply.err())),
            }
        }
        if let (Some(id), Some((file, text, tokens))) = (&step.inspect, &step.site) {
            let site = find(engine, id).and_then(|node| ask(engine, Question::Site { node }));
            let seen = match &site {
                Ok(Answered::Site(s)) if s.tokens == *tokens => at(engine, app, s.source),
                _ => None,
            };
            // `site`: the file, the tokens and where the range starts; `extent`: where it ends.
            match seen {
                Some((f, t)) if f == *file && !t.is_empty() && text.starts_with(&t) => {
                    if t != *text {
                        fail("extent", t);
                    }
                }
                seen => fail("site", format!("{seen:?} from {site:?}")),
            }
        }
        if let Some((name, value)) = &step.set_token {
            let diff = ask(
                engine,
                Question::SetToken {
                    name: name.clone(),
                    value: value.clone(),
                },
            );
            match (&diff, &step.diff) {
                (Ok(Answered::Texts(d)), Some(want)) if d == want => {}
                (Err(refused), _) => fail("set_token", refused.clone()),
                _ => fail("diff", format!("{diff:?}")),
            }
        }
        for (id, want) in &step.shows {
            let shown = match find(engine, id) {
                Ok(node) => ask(engine, Question::Text { node }),
                Err(_) => Ok(Answered::Texts(vec![])),
            };
            if !matches!(&shown, Ok(Answered::Texts(t)) if t == want) {
                fail("shows", format!("{id}: {shown:?}"));
            }
        }
        let turns = engine.turns(from);
        let ran = turns.iter().filter(|t| matches!(t.cause, Cause::Event(_)));
        verdicts.extend(ran.map(|t| format!("{:?}", t.verdict)));
        let want = step.verdict.as_deref().unwrap_or("Accepted");
        let all =
            verdicts.len() == step.events.len() + step.open.iter().len() + step.reply.iter().len();
        if !all || verdicts.iter().any(|v| v != want) {
            fail("verdict", format!("{verdicts:?}"));
        }
        if engine.url() != *step.url.as_ref().unwrap_or(&before) {
            fail("url", engine.url());
        }
        let held: Vec<_> = labels.iter().map(|(l, c)| (E::info(c).ticket, l)).collect();
        let label = |t: &u64| {
            held.iter()
                .find(|h| h.0 == *t)
                .map_or(t.to_string(), |h| h.1.clone())
        };
        let mut cancelled: Vec<String> = engine.take_cancelled().iter().map(label).collect();
        cancelled.sort();
        if cancelled != step.cancelled {
            fail("cancelled", format!("{cancelled:?}"));
        }
        let mut seen = vec![];
        for w in engine.take_work() {
            let ticket = E::info(&w.capability).ticket;
            let want = step.work.get(seen.len());
            let turn = turns
                .iter()
                .find(|t| t.released.contains(&ticket))
                .map(|t| t.index);
            let body = String::from_utf8_lossy(&w.body).into_owned();
            let asked = Asked {
                label: want.map_or(String::new(), |a| a.label.clone()),
                method: w.method,
                url: w.url,
                forced: w.forced,
                body: want.and_then(|a| a.body.as_ref()).and(Some(body)),
                turn: want.and_then(|a| a.turn).and(turn),
            };
            labels.insert(asked.label.clone(), w.capability);
            seen.push(asked);
        }
        if seen != step.work {
            fail("work", format!("{seen:?}"));
        }
        if let Some(want) = &step.writes {
            // `writes`: slot and value; `source`: the assignment's range, apart.
            let writes: Vec<_> = turns.iter().flat_map(|t| &t.writes).collect();
            let seen: Vec<_> = writes.iter().map(|w| (&w.slot, &w.value)).collect();
            if seen != want.iter().map(|w| (&w.slot, &w.value)).collect::<Vec<_>>() {
                fail("writes", format!("{seen:?}"));
            }
            let range = |w: &&Write| Some(at(engine, app, w.source?)?.1);
            let seen: Vec<_> = writes.iter().map(range).collect();
            if seen != want.iter().map(|w| w.source.clone()).collect::<Vec<_>>() {
                fail("source", format!("{seen:?}"));
            }
        }
        let seen: Vec<_> = turns.iter().flat_map(|t| &t.reads).collect();
        let named = |want: &String| {
            let kind = |r: &Read| format!("{:?}", r.kind).to_lowercase();
            seen.iter()
                .any(|r| format!("{} {}", kind(r), r.name) == *want)
        };
        if !step.reads.iter().all(named) {
            fail("reads", format!("{seen:?}"));
        }
        if step
            .restored
            .as_ref()
            .is_some_and(|f| read(f).ok().as_ref() != kept.get(f))
        {
            fail("restored", "differs from its bytes at the start".into());
        }
        // `revision`: one was published and refused; `published`: whether one was.
        if let Some(want) = step.revision {
            match engine.take_revision() {
                Ok(r) if r.is_some() == want => {}
                Err(refused) if want => fail("revision", refused),
                r => fail("published", format!("{:?}", r.map(|r| r.is_some()))),
            }
        }
        let (name, awaits, fails) = (step.name.clone(), step.awaits.clone(), step.fails.clone());
        outcomes.push(Outcome {
            name,
            awaits,
            holds: step.holds,
            fails,
            failed,
        });
    }
    Ok(Report(outcomes))
}

/// The file a source range names, and the text it covers.
fn at<E: Engine>(engine: &mut E, app: &Path, s: Source) -> Option<(String, String)> {
    let Ok(Answered::Texts(files)) = engine.sync(Question::Sources) else {
        return None;
    };
    let file = files.get(s.file as usize)?;
    let text = std::fs::read_to_string(app.join(file)).ok()?;
    Some((
        file.clone(),
        text.get(s.start as usize..s.end as usize)?.to_string(),
    ))
}

fn ask<E: Engine>(engine: &mut E, question: Question) -> Result<Answered, String> {
    engine
        .sync(question)
        .map_err(|v| format!("{v:?}: {}", v.fix()))
}

fn find<E: Engine>(engine: &mut E, test_id: &str) -> Result<u32, String> {
    match ask(
        engine,
        Question::Find {
            test_id: test_id.to_string(),
        },
    )? {
        Answered::Node(Some(node)) => Ok(node),
        other => Err(format!("no node has test id {test_id}: {other:?}")),
    }
}
