//! Drives `slice.toml` through an engine and reports every step, including awaited failures.
#![forbid(unsafe_code)]
use exact_engine_api::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;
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
    reads: Vec<String>,
    site: Option<(String, String, Tokens)>,
    diff: Option<Vec<String>>,
    restored: Option<String>,
    revision: Option<bool>,
    posted: bool,
    resize: Option<(f32, f32, f32)>,
    acknowledge: bool,
    withhold: bool,
    shown: Option<u32>,
    root_width: Option<f32>,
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
pub struct Outcome {
    pub name: String,
    pub awaits: String,
    pub holds: bool,
    pub fails: String,
    pub failed: Vec<(String, String)>,
}
impl Outcome {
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
    let mut snapshot = exact_scene::Snapshot::default();
    for step in &slice.step {
        let mut failed = vec![];
        let mut fail = |o: &str, seen: String| failed.push((o.to_string(), seen));
        let (from, before) = (engine.turns(0).len() as u64, engine.url());
        let mut verdicts = vec![];
        if step.revision == Some(false) {
            // What earlier steps published, refused or not, is not this step's.
            if let Err(e) = take(engine, &mut snapshot, true) {
                fail("revision", e);
            }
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
        let events = events.and_then(|events| {
            events
                .into_iter()
                .map(|input| {
                    let Some(offset) = step.shown else {
                        return Ok(input);
                    };
                    let node = match &input {
                        Event::Press { node } | Event::Text { node, .. } => *node,
                        _ => return Err("aim Press or Text".into()),
                    };
                    let item = snapshot
                        .item(node)
                        .ok_or("take the node's revision first")?;
                    let generation = item.node.generation;
                    Ok(Event::Shown {
                        revision: snapshot.header.revision,
                        generation: generation + offset,
                        input: Box::new(input),
                    })
                })
                .collect::<Result<Vec<_>, String>>()
        });
        let posted = events.map(|e| e.into_iter().map(|e| engine.post(e)).collect::<Vec<_>>());
        if !posted
            .as_ref()
            .is_ok_and(|p| p.iter().all(|v| *v == Verdict::Queued))
        {
            fail("do", format!("{posted:?}"));
        }
        while !step.posted && engine.run() != Verdict::Idle {}
        if let Some((width, height, font)) = step.resize {
            verdicts.push(format!(
                "{:?}",
                engine.resize(Viewport {
                    width,
                    height,
                    font
                })
            ));
        }
        if step.acknowledge {
            let h = snapshot.header;
            verdicts.push(format!(
                "{:?}",
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation))
            ));
        }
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
        let all = verdicts.len()
            == step.events.len()
                + step.open.iter().len()
                + step.reply.iter().len()
                + step.resize.iter().len()
                + usize::from(step.acknowledge);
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
        if let Some(want) = step.revision {
            match take(engine, &mut snapshot, !step.withhold) {
                Ok(seen) if seen == want => {}
                Ok(seen) => fail("published", seen.to_string()),
                Err(e) => fail("revision", e),
            }
            let width = snapshot.tables().items.first().map(|i| i.node.width);
            if step.root_width.is_some() && width != step.root_width {
                fail("root_width", format!("{width:?}"));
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
fn take<E: Engine>(
    engine: &mut E,
    held: &mut exact_scene::Snapshot,
    ack: bool,
) -> Result<bool, String> {
    let Some(r) = engine.take_revision()? else {
        return Ok(false);
    };
    held.apply(&r)?;
    let h = r.header;
    let shown = Acknowledgement::new(h.session, h.revision, h.generation);
    if ack && engine.acknowledge(shown) != Verdict::Accepted {
        return Err("presentation acknowledgement refused".into());
    }
    Ok(true)
}
