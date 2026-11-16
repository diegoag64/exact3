//! The session holds hosts by name and routes a verb to the one it names (LLP 1172.025 A2a),
//! through the built `exact`, one process per verb. The hosts are the interim host, the
//! session's own engine behind the host interface, registered under table host names (the
//! parser reads a host only among the table's), each in its own session under the outer
//! session's directory. The seeds are refused at a named step.
mod support;

use exact_session::{Hosts, Launch};
use exact_session_host::{About, Answer, Answered, Host, Record};
use exact_session_host_interim::Interim;
use serde_json::{json, Value};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use support::walk::{asked, passes, refused, req, run, walk, Wrong};
use support::{Scratch, Seed};

/// A mutation of the interim host's answers.
#[derive(Clone, Copy, PartialEq)]
enum Mutation {
    /// Answers a relaunch and keeps the running app: a reopen that replays without
    /// relaunching.
    KeepsOnRelaunch,
    /// Answers a close and keeps answering.
    AnswersAfterClose,
    /// After a relaunch, reads its URL with a query it was never given.
    Drifts,
}

/// The interim host under a table host name, stating that name and the verbs it refuses.
struct Named {
    host: Interim,
    about: About,
    mutation: Option<Mutation>,
    relaunched: bool,
}

impl Host for Named {
    fn about(&self) -> &About {
        &self.about
    }

    fn send(&mut self, record: Record) -> Answer {
        let ignored = match (self.mutation, &record) {
            (Some(Mutation::KeepsOnRelaunch), Record::Relaunch) => Some(Answered::Relaunched),
            (Some(Mutation::AnswersAfterClose), Record::Close) => Some(Answered::Closed),
            _ => None,
        };
        if let Some(answered) = ignored {
            let at = self.host.send(Record::Revisions).at;
            return Answer {
                at,
                result: Ok(answered),
            };
        }
        let mutation = self.mutation;
        self.relaunched |= record == Record::Relaunch;
        let mut answer = self.host.send(record);
        if let (Some(Mutation::Drifts), true, Ok(Answered::Url(url))) =
            (mutation, self.relaunched, &mut answer.result)
        {
            url.push_str("?drifted");
        }
        answer
    }
}

/// A launcher of the interim host on `app`, named `name`.
fn named(app: &Path, name: &'static str, refuses: &[&str], mutation: Option<Mutation>) -> Launch {
    let (app, refuses): (PathBuf, Vec<String>) =
        (app.into(), refuses.iter().map(|v| v.to_string()).collect());
    Box::new(move |dir: &Path| {
        let host = Interim::launch(&app, dir)?;
        let about = About {
            host: name.into(),
            refuses: refuses.clone(),
            ..host.about().clone()
        };
        let relaunched = false;
        Ok(Box::new(Named {
            host,
            about,
            mutation,
            relaunched,
        }))
    })
}

/// A copy of the notes app, and its session holding `hosts`, which `exact` reaches through
/// `seed`'s carrier when there is one. Returns the app and the session's directory.
fn held(
    scratch: &Scratch,
    hosts: impl Fn(&Path) -> Hosts,
    seed: Option<Seed>,
) -> (PathBuf, PathBuf) {
    let app = scratch.0.join("app");
    support::copy_app(&app);
    let front = exact_session::default_dir(&app).unwrap();
    let dir = match seed {
        Some(_) => app.join(".exact/real"),
        None => front.clone(),
    };
    let served = app.clone();
    let make = move || exact_session::interim(&served);
    let started = exact_session::start_with(&dir, make, hosts(&app));
    assert!(matches!(started, Ok(exact_session::Started::New(_))));
    if let Some(seed) = seed {
        support::proxy(&front, &dir, seed);
    }
    (app, dir)
}

/// Close the session; then no host it held answers on its socket.
fn closes(dir: &Path, hosts: &[&str]) -> Result<(), Wrong> {
    let _ = exact_session::close(dir);
    for host in hosts {
        // The interim host's own session, under the copy of the app it runs.
        let inner = exact_session::default_dir(&dir.join(host).join("app")).unwrap();
        let socket = exact_session::socket(&inner);
        let gone = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            UnixStream::connect(&socket).is_err()
        });
        if !gone {
            return Err((
                format!("closing the session closes `{host}`"),
                "it answers".into(),
            ));
        }
    }
    Ok(())
}

/// A refusal by name: the finding `id`, naming `host`, whose message names `word`.
fn by_name(name: &str, e: &Value, host: &str, word: &str) -> Result<(), Wrong> {
    let f = &e["findings"][0];
    let named =
        f["host_fact"]["host"] == host && f["message"].as_str().unwrap_or("").contains(word);
    let fine = e["verdict"] != "pass" && f["id"] == "cli.host-unsupported" && named;
    fine.then_some(()).ok_or((name.into(), e.to_string()))
}

fn checkpoint(e: &Value) -> String {
    e["result"]["checkpoint"]
        .as_str()
        .unwrap_or_default()
        .into()
}

/// Two hosts in one session: driving one moves neither the other's journal, URL, requests
/// nor checkpoint, nor the engine's; a wait on one is woken by that host's answers; a verb a
/// host states it refuses is refused by name; closing the session closes both.
fn apart(app: &Path, dir: &Path) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| run(app, name, words);
    let list = || vec![req(1, "GET", "/notes")];
    let e = at("open web /", &["open", "web", "/"])?;
    let web = passes("open web /", &e, 1, |r| asked(&r["released"]) == list())?;
    let e = at("open ios /", &["open", "ios", "/"])?;
    let ios = passes("open ios /", &e, 1, |r| asked(&r["released"]) == list())?;
    let distinct = (web != ios)
        .then_some(())
        .ok_or(("each host its own checkpoint".to_string(), ios.clone()));
    distinct?;
    let e = at(
        "answer web's list",
        &["answer", "web", "1", "--body", "data/notes.json"],
    )?;
    passes("answer web's list", &e, 2, |r| r["url"] == "/")?;
    let e = at("press a row on web", &["press", "web", "row-2"])?;
    let pressed = passes("press a row on web", &e, 3, |r| r["url"] == "/notes/2")?;
    let e = at("ios has not moved", &["requests", "ios"])?;
    passes("ios has not moved", &e, 1, |r| {
        r["checkpoint"] == ios.as_str() && asked(&r["outstanding"]) == list()
    })?;
    let e = at("ios shows no list", &["show", "ios", "title-1"])?;
    refused("ios shows no list", &e, "session.no-target", 1)?;
    let e = at("the engine has not moved", &["requests"])?;
    passes("the engine has not moved", &e, 0, |r| {
        r["outstanding"] == json!([])
    })?;

    let shows = ["wait", "ios", "title-1", "--shows", "Groceries", "--within"];
    let e = at("a wait on ios that misses", &[&shows[..], &["50"]].concat())?;
    refused("a wait on ios that misses", &e, "session.wait-missed", 1)?;
    let missed = e["findings"][0]["message"].as_str().unwrap_or("");
    let named = missed.contains("last seen: no node has test id title-1");
    named.then_some(()).ok_or((
        "the miss names the last value".to_string(),
        missed.to_string(),
    ))?;
    let waiter = {
        let app = app.to_path_buf();
        let words: Vec<String> = [&shows[..], &["5000"]]
            .concat()
            .iter()
            .map(|w| w.to_string())
            .collect();
        std::thread::spawn(move || {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            run(&app, "a wait ios's answer wakes", &words)
        })
    };
    std::thread::sleep(Duration::from_millis(300));
    let e = at(
        "answer ios's list",
        &["answer", "ios", "1", "--body", "data/notes.json"],
    )?;
    passes("answer ios's list", &e, 2, |r| r["url"] == "/")?;
    let e = waiter.join().expect("the waiter ran")?;
    passes("a wait ios's answer wakes", &e, 2, |r| {
        r["held"] == r#"["Groceries"]"#
    })?;
    let e = at("web is where it was", &["show", "web", "title"])?;
    passes("web is where it was", &e, 3, |r| {
        r["checkpoint"] == pressed.as_str()
    })?;

    let e = at(
        "ios refuses inspect by name",
        &["inspect", "ios", "title-1"],
    )?;
    by_name("ios refuses inspect by name", &e, "ios", "`inspect`")?;
    let e = at("web inspects", &["inspect", "web", "title"])?;
    passes("web inspects", &e, 3, |r| r["file"] == "app.contract")?;
    closes(dir, &["web", "ios"])
}

fn two(app: &Path, mutation: Option<Mutation>) -> Hosts {
    let web = named(app, "web", &[], mutation);
    Hosts::default()
        .with("web", web)
        .with("ios", named(app, "ios", &["inspect"], mutation))
}

#[test]
fn the_notes_walk_on_a_named_host_passes_as_it_does_on_the_engine() {
    let scratch = Scratch::new("hwalk");
    let only_web = |app: &Path| Hosts::default().with("web", named(app, "web", &[], None));
    let (app, dir) = held(&scratch, only_web, None);
    let walked = walk(&app, Some("web")).and_then(|()| {
        let name = "a host the session does not hold";
        let e = run(&app, name, &["show", "ios", "list"])?;
        by_name(name, &e, "ios", "`ios`")?;
        let e = run(&app, "the engine has not moved", &["requests"])?;
        passes("the engine has not moved", &e, 0, |r| {
            r["outstanding"] == json!([])
        })?;
        closes(&dir, &["web"])
    });
    let _ = exact_session::close(&dir);
    assert_eq!(walked, Ok(()));
}

/// A host that does not state it refuses `set-token` takes the edit, so the walk's branch
/// for a refusal by name is not what passed it.
#[test]
fn a_host_that_takes_set_token_applies_it_and_keeps_its_state() {
    let scratch = Scratch::new("htoken");
    let only_web = |app: &Path| Hosts::default().with("web", named(app, "web", &[], None));
    let (app, dir) = held(&scratch, only_web, None);
    let opened = run(&app, "open", &["open", "web", "/"]);
    let words = ["set-token", "web", "note.ink", "--value", "#b91c1c"];
    let e = opened.and_then(|_| run(&app, "set-token web", &words));
    let _ = exact_session::close(&dir);
    let e = e.unwrap();
    assert_eq!(
        (&e["verdict"], &e["result"]["applied"]),
        (&json!("pass"), &json!("kept")),
        "{e}"
    );
}

#[test]
fn two_hosts_in_one_session_keep_apart_and_close_with_it() {
    let scratch = Scratch::new("htwo");
    let (app, dir) = held(&scratch, |app| two(app, None), None);
    let result = apart(&app, &dir);
    let _ = exact_session::close(&dir);
    assert_eq!(result, Ok(()));
}

#[test]
fn a_replay_that_does_not_reach_the_same_url_is_refused_as_not_reproduced() {
    let scratch = Scratch::new("hdrift");
    let drifts =
        |app: &Path| Hosts::default().with("web", named(app, "web", &[], Some(Mutation::Drifts)));
    let (app, dir) = held(&scratch, drifts, None);
    let opened = run(&app, "open", &["open", "web", "/"]).unwrap();
    let e = run(&app, "reopen", &["reopen", "web", &checkpoint(&opened)]).unwrap();
    let _ = exact_session::close(&dir);
    assert_eq!(e["findings"][0]["id"], "session.not-reproduced", "{e}");
    let message = e["findings"][0]["message"].as_str().unwrap();
    assert!(message.contains("?drifted"), "{message}");
}

/// The step at which `apart`, with `seed`'s carrier and `mutation`'s hosts, goes wrong.
fn seeded_apart(name: &str, seed: Option<Seed>, mutation: Option<Mutation>) -> Option<String> {
    let scratch = Scratch::new(name);
    let (app, dir) = held(&scratch, |app| two(app, mutation), seed);
    let result = apart(&app, &dir);
    let _ = exact_session::close(&dir);
    result.err().map(|(step, _)| step)
}

#[test]
fn seeded_a_verb_aimed_at_one_host_that_reaches_another() {
    let step = seeded_apart("hreach", Some(Seed::ReachesAnother), None);
    assert_eq!(step.as_deref(), Some("open ios /"));
}

#[test]
fn seeded_a_journal_shared_between_hosts() {
    let step = seeded_apart("hshare", Some(Seed::SharesJournal), None);
    assert_eq!(step.as_deref(), Some("open ios /"));
}

#[test]
fn seeded_a_wait_that_reads_the_engine_when_a_host_was_named() {
    let step = seeded_apart("hengine", Some(Seed::WaitsOnEngine), None);
    assert_eq!(step.as_deref(), Some("a wait on ios that misses"));
}

#[test]
fn seeded_a_closed_host_that_still_answers() {
    let step = seeded_apart("hclosed", None, Some(Mutation::AnswersAfterClose));
    assert_eq!(step.as_deref(), Some("closing the session closes `web`"));
}

/// The step at which the walk on a named `web`, with `seed`'s carrier, goes wrong.
fn seeded_walk(name: &str, seed: Seed) -> Option<String> {
    let scratch = Scratch::new(name);
    let only_web = |app: &Path| Hosts::default().with("web", named(app, "web", &[], None));
    let (app, dir) = held(&scratch, only_web, Some(seed));
    let walked = walk(&app, Some("web"));
    let _ = exact_session::close(&dir);
    walked.err().map(|(step, _)| step)
}

#[test]
fn seeded_a_host_token_edit_that_leaves_the_checkpoint_where_it_was() {
    let step = seeded_walk("hedit", Seed::EditKeepsCheckpoint);
    let moves = "set the token on the host: its checkpoint moves";
    assert_eq!(step.as_deref(), Some(moves));
}

#[test]
fn seeded_a_host_token_edit_made_on_the_engine() {
    let step = seeded_walk("hengedit", Seed::EditsTheEngine);
    let moves = "set the token on the host: its checkpoint moves";
    assert_eq!(step.as_deref(), Some(moves));
}

#[test]
fn seeded_a_reopen_that_replays_without_relaunching() {
    let scratch = Scratch::new("hkeeps");
    let keeps = |app: &Path| {
        let web = named(app, "web", &[], Some(Mutation::KeepsOnRelaunch));
        Hosts::default().with("web", web)
    };
    let (app, dir) = held(&scratch, keeps, None);
    let walked = walk(&app, Some("web"));
    let _ = exact_session::close(&dir);
    assert_eq!(
        walked.err().map(|(step, _)| step).as_deref(),
        Some("reopen")
    );
}
