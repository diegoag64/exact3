//! Acceptance B: the built `exact`, one process per operation as a person runs it, through
//! the notes slice: the list, a note, a typed edit, a failed save answered by hand, Back,
//! an inspection, and a reopen of an earlier checkpoint. Each envelope's verdict,
//! checkpoint and result fields are checked, and each envelope against its verb's schema.
//! The session's seeds run the same walk and are refused at a named step.
mod support;

use serde_json::{json, Value};
use std::path::Path;
use support::{exact, Scratch, Seed};

/// The step that went wrong first, and what it saw.
type Wrong = (String, String);

fn run(app: &Path, name: &str, words: &[&str]) -> Result<Value, Wrong> {
    exact(app, words).map_err(|e| (name.to_string(), e))
}

/// A passing envelope whose checkpoint holds `turns` turns and whose result `ok` accepts;
/// returns the checkpoint.
fn passes(name: &str, e: &Value, turns: u64, ok: impl Fn(&Value) -> bool) -> Result<String, Wrong> {
    let checkpoint = e["result"]["checkpoint"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let counted = exact_session::api::parse_checkpoint(&checkpoint).map(|c| c.0);
    let fine = e["verdict"] == "pass" && counted == Some(turns) && ok(&e["result"]);
    fine.then_some(checkpoint)
        .ok_or_else(|| (name.into(), e.to_string()))
}

/// A refused envelope with the finding `id`, whose result is the checkpoint the session
/// stands at, of `turns` turns.
fn refused(name: &str, e: &Value, id: &str, turns: u64) -> Result<(), Wrong> {
    let checkpoint = e["result"]["checkpoint"].as_str().unwrap_or_default();
    let counted = exact_session::api::parse_checkpoint(checkpoint).map(|c| c.0);
    let fine = e["verdict"] != "pass" && e["findings"][0]["id"] == id && counted == Some(turns);
    fine.then_some(())
        .ok_or_else(|| (name.into(), e.to_string()))
}

/// Each released or outstanding request as (ticket, method, url).
fn asked(list: &Value) -> Vec<(u64, String, String)> {
    let items = list.as_array().cloned().unwrap_or_default();
    let one = |r: Value| {
        (
            r["ticket"].as_u64().unwrap_or(0),
            r["method"].as_str().unwrap_or("").into(),
            r["url"].as_str().unwrap_or("").into(),
        )
    };
    items.into_iter().map(one).collect()
}

fn req(ticket: u64, method: &str, url: &str) -> (u64, String, String) {
    (ticket, method.into(), format!("https://notes.example{url}"))
}

fn walk(app: &Path) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| run(app, name, words);
    let e = at("open /", &["open", "/"])?;
    passes("open /", &e, 1, |r| {
        r["url"] == "/" && asked(&r["released"]) == [req(1, "GET", "/notes")]
    })?;
    let e = at("requests", &["requests"])?;
    passes("requests", &e, 1, |r| {
        asked(&r["outstanding"]) == [req(1, "GET", "/notes")]
    })?;
    let e = at(
        "answer the list",
        &["answer", "1", "--body", "data/notes.json"],
    )?;
    passes("answer the list", &e, 2, |r| {
        r["released"] == json!([]) && r["url"] == "/"
    })?;
    let e = at("show the list", &["show", "list"])?;
    passes("show the list", &e, 2, |r| {
        r["texts"] == json!(["Groceries", "Ideas"])
    })?;

    let e = at("press a row", &["press", "row-2"])?;
    let pressed = passes("press a row", &e, 3, |r| {
        r["url"] == "/notes/2" && asked(&r["released"]) == [req(2, "GET", "/notes/2")]
    })?;
    let title_then = at("the title then", &["show", "title"])?["result"]["texts"].clone();
    let asked_then = asked(&at("the requests then", &["requests"])?["result"]["outstanding"]);
    let e = at(
        "answer the note",
        &["answer", "2", "--body", "data/note-2.json"],
    )?;
    passes("answer the note", &e, 4, |_| true)?;
    let e = at("show the note", &["show", "title"])?;
    passes("show the note", &e, 4, |r| r["texts"] == json!(["Ideas"]))?;

    let e = at(
        "type a title",
        &["type", "title", "--text", "Ideas, sorted"],
    )?;
    passes("type a title", &e, 5, |r| r["released"] == json!([]))?;
    let e = at("show the typed title", &["show", "title"])?;
    passes("show the typed title", &e, 5, |r| {
        r["texts"] == json!(["Ideas, sorted"])
    })?;
    let e = at("press save", &["press", "save"])?;
    let saved = passes("press save", &e, 6, |r| {
        let body = r["released"][0]["body"] == r#"{"id":"2","title":"Ideas, sorted"}"#;
        body && asked(&r["released"]) == [req(3, "PATCH", "/notes/2")]
    })?;
    let e = at("requests after the save", &["requests"])?;
    passes("requests after the save", &e, 6, |r| {
        asked(&r["outstanding"]) == [req(3, "PATCH", "/notes/2")]
    })?;

    let error = "The note couldn't be saved.";
    let e = at(
        "a wait that misses",
        &["wait", "error", "--shows", error, "--within", "50"],
    )?;
    refused("a wait that misses", &e, "session.wait-missed", 6)?;
    let waiter = {
        let app = app.to_path_buf();
        std::thread::spawn(move || {
            run(
                &app,
                "a wait the failure satisfies",
                &["wait", "error", "--shows", error, "--within", "20000"],
            )
        })
    };
    let e = at("the save fails", &["answer", "3", "--failed", "offline"])?;
    passes("the save fails", &e, 7, |r| {
        asked(&r["released"]) == [req(4, "GET", "/notes")]
    })?;
    let e = waiter.join().expect("the waiter ran")?;
    passes("a wait the failure satisfies", &e, 7, |r| {
        r["held"] == json!(format!("[{error:?}]"))
    })?;
    let e = at("show the error", &["show", "error"])?;
    passes("show the error", &e, 7, |r| r["texts"] == json!([error]))?;
    let e = at("the draft is kept", &["show", "title"])?;
    passes("the draft is kept", &e, 7, |r| {
        r["texts"] == json!(["Ideas, sorted"])
    })?;

    let e = at("back", &["back"])?;
    passes("back", &e, 8, |r| {
        r["url"] == "/" && r["cancelled"] == json!([])
    })?;
    let e = at("inspect a title", &["inspect", "title-1"])?;
    passes("inspect a title", &e, 8, |r| {
        let tokens = json!([{ "property": "text_color", "token": "note.ink" }]);
        r["file"] == "app.contract"
            && r["text"] == r#"text n.title color="note.ink" testId=`title-${n.id}`"#
            && r["tokens"] == tokens
    })?;

    let e = at("reopen", &["reopen", &pressed])?;
    passes("reopen", &e, 3, |r| {
        r["checkpoint"] == pressed && r["url"] == "/notes/2"
    })?;
    let e = at("the title as it was", &["show", "title"])?;
    passes("the title as it was", &e, 3, |r| r["texts"] == title_then)?;
    let e = at("the requests as they were", &["requests"])?;
    passes("the requests as they were", &e, 3, |r| {
        asked(&r["outstanding"]) == asked_then
    })?;
    let e = at("a later checkpoint is gone", &["reopen", &saved])?;
    refused(
        "a later checkpoint is gone",
        &e,
        "session.unknown-checkpoint",
        3,
    )?;
    let e = at("a URL no route matches", &["open", "/nowhere"])?;
    passes("a URL no route matches", &e, 4, |r| r["url"] == "/nowhere")?;
    let e = at("the not-found page", &["show", "not-found"])?;
    passes("the not-found page", &e, 4, |r| {
        r["texts"] == json!(["Page not found", "There is no page at /nowhere.", "Home"])
    })?;
    let e = at("Back from not-found", &["back"])?;
    passes("Back from not-found", &e, 5, |r| r["url"] == "/notes/2")?;
    Ok(())
}

/// A copy of the notes app whose session is closed when the copy is dropped.
fn copied(scratch: &Scratch) -> std::path::PathBuf {
    let app = scratch.0.join("app");
    support::copy_app(&app);
    app
}

fn close(app: &Path) {
    let _ = exact_session::close(&exact_session::default_dir(app).unwrap());
}

#[test]
fn notes_cli() {
    let scratch = Scratch::new("cli");
    let app = copied(&scratch);
    let walked = walk(&app);
    close(&app);
    assert_eq!(walked, Ok(()));
}

/// The walk with the session in this process and `seed`'s carrier where `exact` looks.
fn seeded(name: &str, seed: Seed) -> Option<String> {
    let scratch = Scratch::new(name);
    let app = copied(&scratch);
    let (real, served) = (scratch.0.join("real"), app.clone());
    let started = exact_session::start(&real, move || exact_session::interim(&served));
    assert!(matches!(started, Ok(exact_session::Started::New(_))));
    support::proxy(&exact_session::default_dir(&app).unwrap(), &real, seed);
    let walked = walk(&app);
    let _ = exact_session::close(&real);
    walked.err().map(|(step, _)| step)
}

#[test]
fn seeded_a_reply_whose_checkpoint_names_the_wrong_turn() {
    assert_eq!(
        seeded("turn", Seed::NamesTheWrongTurn).as_deref(),
        Some("open /")
    );
}

#[test]
fn seeded_a_reopen_that_replays_one_event_short() {
    assert_eq!(
        seeded("short", Seed::ReopensOneShort).as_deref(),
        Some("reopen")
    );
}

#[test]
fn seeded_an_answered_request_left_outstanding() {
    let step = seeded("kept", Seed::KeepsAnswered);
    assert_eq!(step.as_deref(), Some("requests after the save"));
}

#[test]
fn seeded_a_wait_that_reports_its_condition_held_when_it_did_not() {
    let step = seeded("false", Seed::WaitsFalsely);
    assert_eq!(step.as_deref(), Some("a wait that misses"));
}

/// `exact type` posts its input and runs it in one request: a second client reading after
/// each of its replies, until the one that ran the turn, sees the title before the turn.
#[test]
fn a_read_by_another_client_does_not_run_an_input_posted_and_not_yet_run() {
    let scratch = Scratch::new("between");
    let app = copied(&scratch);
    let (real, served) = (scratch.0.join("real"), app.clone());
    let started = exact_session::start(&real, move || exact_session::interim(&served));
    assert!(matches!(started, Ok(exact_session::Started::New(_))));
    let mut direct = exact_session::client::Client::connect(&real).unwrap();
    direct.open("/notes/2").unwrap();
    let work = direct.take_work();
    let note = work
        .into_iter()
        .find(|w| w.url.ends_with("/notes/2"))
        .unwrap()
        .capability;
    let body = std::fs::read(app.join("data/note-2.json")).unwrap();
    let reply = exact_engine_api::Reply::Response {
        status: 200,
        headers: vec![],
        body,
    };
    use exact_engine_api::Engine;
    assert_eq!(
        direct.deliver(&note, reply),
        exact_engine_api::Verdict::Accepted
    );
    let memory = support::proxy(
        &exact_session::default_dir(&app).unwrap(),
        &real,
        Seed::ReadsTitle,
    );
    let typed = exact(&app, &["type", "title", "--text", "Ideas, sorted"]).unwrap();
    let read = memory.lock().unwrap().read.clone();
    let shown = run(&app, "show", &["show", "title"]).unwrap();
    let _ = exact_session::close(&real);
    assert_eq!(typed["verdict"], "pass", "{typed}");
    assert!(
        !read.is_empty() && read.iter().all(|t| t == &["Ideas"]),
        "{read:?}"
    );
    assert_eq!(shown["result"]["texts"], json!(["Ideas, sorted"]));
}
