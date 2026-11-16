//! The notes walk through the built `exact`, one process per verb, on the session's engine
//! or aimed at a host the session holds: the list, Back cancelling a detail request, the
//! cached list, a note, a typed edit, a failed save and a successful one answered by hand,
//! Back, an inspection, a token set and restored across reopens (on the engine, or on a
//! host, whose edit writes the design file once, unless the host states it refuses
//! `set-token`), and a reopen of an earlier checkpoint. Around each token edit the colour a
//! node presents is read with `exact style`; [`close`] then ends the session.
// Each carrier's walk uses the steps its hosts reach.
#![allow(dead_code)]
use super::exact;
use serde_json::{json, Value};
use std::path::Path;

/// The colours `title-1` presents: the design's `note.ink`, and the value the walk sets.
const INK: &str = "#1d4ed8ff";
const EDITED: &str = "#b91c1cff";

/// The step that went wrong first, and what it saw.
pub type Wrong = (String, String);

/// `exact <verb> [host] <rest>`: the words with `host` after the verb.
pub fn aimed<'w>(host: Option<&'w str>, words: &[&'w str]) -> Vec<&'w str> {
    let (verb, rest) = words.split_first().expect("a verb");
    let host = host.into_iter();
    std::iter::once(*verb)
        .chain(host)
        .chain(rest.iter().copied())
        .collect()
}

pub fn run(app: &Path, name: &str, words: &[&str]) -> Result<Value, Wrong> {
    exact(app, words).map_err(|e| (name.to_string(), e))
}

/// A passing envelope whose checkpoint holds `turns` turns and whose result `ok` accepts;
/// returns the checkpoint.
pub fn passes(
    name: &str,
    e: &Value,
    turns: u64,
    ok: impl Fn(&Value) -> bool,
) -> Result<String, Wrong> {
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
pub fn refused(name: &str, e: &Value, id: &str, turns: u64) -> Result<(), Wrong> {
    let checkpoint = e["result"]["checkpoint"].as_str().unwrap_or_default();
    let counted = exact_session::api::parse_checkpoint(checkpoint).map(|c| c.0);
    let fine = e["verdict"] != "pass" && e["findings"][0]["id"] == id && counted == Some(turns);
    fine.then_some(())
        .ok_or_else(|| (name.into(), e.to_string()))
}

/// Each released or outstanding request as (ticket, method, url).
pub fn asked(list: &Value) -> Vec<(u64, String, String)> {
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

pub fn req(ticket: u64, method: &str, url: &str) -> (u64, String, String) {
    (ticket, method.into(), format!("https://notes.example{url}"))
}

pub fn walk(app: &Path, host: Option<&str>) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| run(app, name, &aimed(host, words));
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

    let e = at("press a row to cancel", &["press", "row-2"])?;
    passes("press a row to cancel", &e, 3, |r| {
        asked(&r["released"]) == [req(2, "GET", "/notes/2")]
    })?;
    let e = at("Back cancels the detail request", &["back"])?;
    passes("Back cancels the detail request", &e, 4, |r| {
        r["url"] == "/" && r["cancelled"] == json!([2])
    })?;
    let e = at("nothing outstanding after Back", &["requests"])?;
    passes("nothing outstanding after Back", &e, 4, |r| {
        r["outstanding"] == json!([])
    })?;
    let e = at("open / : the cached list", &["open", "/"])?;
    passes("open / : the cached list", &e, 5, |r| {
        r["url"] == "/" && r["released"] == json!([])
    })?;
    let e = at("the cached list shows", &["show", "list"])?;
    passes("the cached list shows", &e, 5, |r| {
        r["texts"] == json!(["Groceries", "Ideas"])
    })?;

    let e = at("press a row", &["press", "row-2"])?;
    let pressed = passes("press a row", &e, 6, |r| {
        r["url"] == "/notes/2" && asked(&r["released"]) == [req(3, "GET", "/notes/2")]
    })?;
    let title_then = at("the title then", &["show", "title"])?["result"]["texts"].clone();
    let asked_then = asked(&at("the requests then", &["requests"])?["result"]["outstanding"]);
    let e = at(
        "answer the note",
        &["answer", "3", "--body", "data/note-2.json"],
    )?;
    passes("answer the note", &e, 7, |_| true)?;
    let e = at("show the note", &["show", "title"])?;
    passes("show the note", &e, 7, |r| r["texts"] == json!(["Ideas"]))?;

    let e = at(
        "type a title",
        &["type", "title", "--text", "Ideas, sorted"],
    )?;
    passes("type a title", &e, 8, |r| r["released"] == json!([]))?;
    let e = at("show the typed title", &["show", "title"])?;
    passes("show the typed title", &e, 8, |r| {
        r["texts"] == json!(["Ideas, sorted"])
    })?;
    let body = r#"{"id":"2","title":"Ideas, sorted"}"#;
    let e = at("press save", &["press", "save"])?;
    let saved = passes("press save", &e, 9, |r| {
        r["released"][0]["body"] == body && asked(&r["released"]) == [req(4, "PATCH", "/notes/2")]
    })?;
    let e = at("requests after the save", &["requests"])?;
    passes("requests after the save", &e, 9, |r| {
        asked(&r["outstanding"]) == [req(4, "PATCH", "/notes/2")]
    })?;

    let error = "The note couldn't be saved.";
    let e = at(
        "a wait that misses",
        &["wait", "error", "--shows", error, "--within", "50"],
    )?;
    refused("a wait that misses", &e, "session.wait-missed", 9)?;
    let waiter = {
        let app = app.to_path_buf();
        let words = ["wait", "error", "--shows", error, "--within", "20000"];
        let words: Vec<String> = aimed(host, &words).iter().map(|w| w.to_string()).collect();
        std::thread::spawn(move || {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            run(&app, "a wait the failure satisfies", &words)
        })
    };
    let e = at("the save fails", &["answer", "4", "--failed", "offline"])?;
    passes("the save fails", &e, 10, |r| {
        asked(&r["released"]) == [req(5, "GET", "/notes")]
    })?;
    let e = waiter.join().expect("the waiter ran")?;
    passes("a wait the failure satisfies", &e, 10, |r| {
        r["held"] == json!(format!("[{error:?}]"))
    })?;
    let e = at("show the error", &["show", "error"])?;
    passes("show the error", &e, 10, |r| r["texts"] == json!([error]))?;
    let e = at("the draft is kept", &["show", "title"])?;
    passes("the draft is kept", &e, 10, |r| {
        r["texts"] == json!(["Ideas, sorted"])
    })?;

    let e = at("save again", &["press", "save"])?;
    passes("save again", &e, 11, |r| {
        r["released"][0]["body"] == body && asked(&r["released"]) == [req(6, "PATCH", "/notes/2")]
    })?;
    let e = at(
        "the save lands",
        &["answer", "6", "--body", "data/note-2-saved.json"],
    )?;
    passes("the save lands", &e, 12, |r| {
        asked(&r["released"]) == [req(7, "GET", "/notes")] && r["cancelled"] == json!([5])
    })?;
    let e = at("the error is gone", &["show", "error"])?;
    refused("the error is gone", &e, "session.no-target", 12)?;
    let e = at("the list asked again", &["requests"])?;
    passes("the list asked again", &e, 12, |r| {
        asked(&r["outstanding"]) == [req(7, "GET", "/notes")]
    })?;

    let e = at("back", &["back"])?;
    passes("back", &e, 13, |r| {
        r["url"] == "/" && r["cancelled"] == json!([])
    })?;
    let e = at("inspect a title", &["inspect", "title-1"])?;
    let before = passes("inspect a title", &e, 13, |r| {
        let tokens = json!([{ "property": "text_color", "token": "note.ink" }]);
        r["file"] == "app.contract"
            && r["text"] == r#"text n.title color="note.ink" testId=`title-${n.id}`"#
            && r["tokens"] == tokens
    })?;
    match host {
        None => tokens(app, &before)?,
        Some(host) => host_tokens(app, host, &before)?,
    }

    let e = at("reopen", &["reopen", &pressed])?;
    passes("reopen", &e, 6, |r| {
        r["checkpoint"] == pressed && r["url"] == "/notes/2"
    })?;
    let e = at("the title as it was", &["show", "title"])?;
    passes("the title as it was", &e, 6, |r| r["texts"] == title_then)?;
    let e = at("the requests as they were", &["requests"])?;
    passes("the requests as they were", &e, 6, |r| {
        asked(&r["outstanding"]) == asked_then
    })?;
    let e = at("a later checkpoint is gone", &["reopen", &saved])?;
    refused(
        "a later checkpoint is gone",
        &e,
        "session.unknown-checkpoint",
        6,
    )?;
    let e = at("a URL no route matches", &["open", "/nowhere"])?;
    passes("a URL no route matches", &e, 7, |r| r["url"] == "/nowhere")?;
    let e = at("the not-found page", &["show", "not-found"])?;
    passes("the not-found page", &e, 7, |r| {
        r["texts"] == json!(["Page not found", "There is no page at /nowhere.", "Home"])
    })?;
    let e = at("Back from not-found", &["back"])?;
    passes("Back from not-found", &e, 8, |r| r["url"] == "/notes/2")?;
    Ok(())
}

/// A token edit a host refused by name, as one that states it refuses `set-token` does:
/// the file and the host's checkpoint stay where they were.
fn refused_by_name(e: &Value, host: &str, before: &str, kept: bool) -> bool {
    let finding = &e["findings"][0];
    e["verdict"] != "pass"
        && finding["id"] == "cli.host-unsupported"
        && finding["host_fact"]["host"] == host
        && e["result"]["checkpoint"] == before
        && kept
}

/// A token edit aimed at a host is an event of that host's journal: it moves the host's
/// checkpoint, and the host says it kept its app's state. The design file is the session's
/// and changes once per accepted edit: a reopen replays the edit to the host alone, and a
/// refused edit writes nothing. The inverse restores the file. A host that states it
/// refuses `set-token` refuses the first edit by name, and the walk goes on.
fn host_tokens(app: &Path, host: &str, before: &str) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| run(app, name, &aimed(Some(host), words));
    let design = || std::fs::read(app.join("app.forma")).unwrap_or_default();
    let file =
        |name: &str, holds: bool| holds.then_some(()).ok_or((name.into(), "app.forma".into()));
    let (opened, line) = (design(), |v| format!("  note.ink = {v}  scheme=fixed"));
    let (old, new) = (line("#1d4ed8"), line("#b91c1c"));
    let set = |name, value| at(name, &["set-token", "note.ink", "--value", value]);
    let shown = at("the list before the edit", &["show", "list"])?["result"]["texts"].clone();
    let name = "the colour before the edit";
    let e = at(name, &STYLE)?;
    if refused_by_name(&e, host, before, true) {
        let name = "set the token on the host: refused by name, as the style read was";
        let e = set(name, "#b91c1c")?;
        let refused = refused_by_name(&e, host, before, design() == opened);
        return refused.then_some(()).ok_or((name.into(), e.to_string()));
    }
    colour(name, &e, 13, before, INK)?;
    let name = "set the token on the host: its checkpoint moves";
    let e = set(name, "#b91c1c")?;
    let after = passes(name, &e, 14, |r| {
        r["checkpoint"] != before
            && r["applied"] == "kept"
            && r["diff"] == json!([format!("-{old}"), format!("+{new}")])
    })?;
    let edited = design();
    file("the host's edit is in the file", edited != opened)?;
    let e = at("the list as it was", &["show", "list"])?;
    passes("the list as it was", &e, 14, |r| r["texts"] == shown)?;
    let name = "the colour after the edit";
    colour(name, &at(name, &STYLE)?, 14, &after, EDITED)?;
    let name = "an unknown token on the host";
    let words = ["set-token", host, "note.nowhere", "--value", "#000000"];
    let e = run(app, name, &words)?;
    refused(name, &e, "session.refused", 14)?;
    let kept = e["result"]["checkpoint"] == after;
    kept.then_some(())
        .ok_or((name.to_string(), e.to_string()))?;
    file("a refused edit writes nothing", design() == edited)?;
    let name = "a refused edit leaves the colour";
    colour(name, &at(name, &STYLE)?, 14, &after, EDITED)?;
    let e = set("set it back on the host", "#1d4ed8")?;
    let back = passes("set it back on the host", &e, 15, |r| {
        r["diff"] == json!([format!("-{new}"), format!("+{old}")])
    })?;
    let name = "the colour set back";
    colour(name, &at(name, &STYLE)?, 15, &back, INK)?;
    file(
        "set it back on the host: the file restored",
        design() == opened,
    )?;
    let e = at("reopen the host after the first edit", &["reopen", &after])?;
    passes("reopen the host after the first edit", &e, 14, |r| {
        r["checkpoint"] == after
    })?;
    let once = "the replayed edit reaches the host alone: the file is as last written";
    file(once, design() == opened)?;
    let name = "the replayed edit is presented";
    colour(name, &at(name, &STYLE)?, 14, &after, EDITED)?;
    let e = at("reopen the host before the edits", &["reopen", before])?;
    passes("reopen the host before the edits", &e, 13, |r| {
        r["checkpoint"] == before
    })?;
    let name = "reopen the host before the edits: the colour as launched";
    colour(name, &at(name, &STYLE)?, 13, before, INK)
}

/// `exact style <test-id> --property text_color` on `title-1`, after the verb's host.
const STYLE: [&str; 4] = ["style", "title-1", "--property", "text_color"];

/// A style read that presents `want` and leaves the checkpoint at `at`, of `turns` turns.
fn colour(name: &str, e: &Value, turns: u64, at: &str, want: &str) -> Result<(), Wrong> {
    passes(name, e, turns, |r| {
        r["checkpoint"] == at && r["value"] == want && r["property"] == "text_color"
    })
    .map(drop)
}

/// `exact close` ends the session: it names each host it closed, `hosts` in order, and then
/// the engine; the session's socket and directory `dir` are gone; and a verb after it is
/// refused by name with its fix.
pub fn close(app: &Path, dir: &Path, hosts: &[&str]) -> Result<(), Wrong> {
    let e = run(app, "close", &["close"])?;
    let closed: Vec<&str> = hosts.iter().copied().chain(["engine"]).collect();
    let r = &e["result"];
    let fine = e["verdict"] == "pass" && r["session"] == "closed" && r["closed"] == json!(closed);
    fine.then_some(())
        .ok_or(("close".to_string(), e.to_string()))?;
    let name = "close removes the session's socket and directory";
    let gone = !dir.exists();
    gone.then_some(())
        .ok_or((name.to_string(), dir.display().to_string()))?;
    let name = "a verb after close is refused by name";
    let e = run(app, name, &["show", "list"])?;
    let f = &e["findings"][0];
    let fix = f["fixes"][0]["action"]["argv"] == json!(["exact", "open", "/"]);
    let fine = e["verdict"] != "pass" && f["id"] == "session.not-running" && fix;
    fine.then_some(()).ok_or((name.to_string(), e.to_string()))
}

/// A token edit is an event of the checkpoint: it moves it, and a reopen rebuilds the app
/// each checkpoint names. Two edits, the second the first's inverse, restore the file.
fn tokens(app: &Path, before: &str) -> Result<(), Wrong> {
    let at = |name, words: &[&str]| run(app, name, words);
    let design = || std::fs::read(app.join("app.forma")).unwrap_or_default();
    let file =
        |name: &str, holds: bool| holds.then_some(()).ok_or((name.into(), "app.forma".into()));
    let (opened, line) = (design(), |v| format!("  note.ink = {v}  scheme=fixed"));
    let (old, new) = (line("#1d4ed8"), line("#b91c1c"));
    let set = |name, value| at(name, &["set-token", "note.ink", "--value", value]);
    let name = "the colour before the edit";
    colour(name, &at(name, &STYLE)?, 13, before, INK)?;
    let e = set("set the token: the checkpoint moves", "#b91c1c")?;
    let after = passes("set the token: the checkpoint moves", &e, 13, |r| {
        r["checkpoint"] != before && r["diff"] == json!([format!("-{old}"), format!("+{new}")])
    })?;
    let edited = design();
    file("the edit is in the file", edited != opened)?;
    let name = "the colour after the edit";
    colour(name, &at(name, &STYLE)?, 13, &after, EDITED)?;
    let e = at("reopen after the edit", &["reopen", &after])?;
    passes("reopen after the edit", &e, 13, |r| {
        r["checkpoint"] == after
    })?;
    file("reopen after the edit: the edited app", design() == edited)?;
    let name = "reopen after the edit: the edited colour";
    colour(name, &at(name, &STYLE)?, 13, &after, EDITED)?;
    let e = at("reopen before the edit", &["reopen", before])?;
    passes("reopen before the edit", &e, 13, |r| {
        r["checkpoint"] == before
    })?;
    file(
        "reopen before the edit: the app as it was",
        design() == opened,
    )?;
    let name = "reopen before the edit: the colour as it was";
    colour(name, &at(name, &STYLE)?, 13, before, INK)?;
    let e = set("set the token again", "#b91c1c")?;
    passes("set the token again", &e, 13, |r| r["checkpoint"] == after)?;
    let e = set("set it back", "#1d4ed8")?;
    let back = passes("set it back", &e, 13, |r| {
        r["checkpoint"] != after && r["diff"] == json!([format!("-{new}"), format!("+{old}")])
    })?;
    let name = "the colour set back";
    colour(name, &at(name, &STYLE)?, 13, &back, INK)?;
    file(
        "set it back: the file restored byte for byte",
        design() == opened,
    )
}
