//! The same four operation rows on an app copy, using structured CLI answers.
use super::{aimed, run, Wrong};
use serde_json::{json, Value};
use std::path::Path;

pub struct App {
    pub token_target: &'static str,
    pub target: &'static str,
    pub token: &'static str,
    pub declaration: &'static str,
    pub inner: &'static str,
}
pub const FEED: App = App {
    target: "catalogue",
    token_target: "count",
    token: "feed.ink",
    declaration: "column gap=8",
    inner: "        \"Feed catalogue\"",
};
pub const NOTES: App = App {
    target: "not-found",
    token_target: "not-found-title",
    token: "note.ink",
    declaration: "column navigationKey=`${e.id}` position=\"absolute\" inset=0 gap=8 testId=\"not-found\"",
    inner: "          column navigationKey=`${e.id}` position=\"absolute\" inset=0 gap=8 testId=\"not-found\"",
};

/// Add the editing surface to a copy: the measured fixture keeps its publication.
pub fn feed(app: &Path, original: &Path) {
    exact_session::copy_app(original, app).unwrap();
    let path = app.join("app.contract");
    let source = std::fs::read_to_string(&path).unwrap();
    let anchor = "    column\n";
    assert_eq!(
        source.matches(anchor).count(),
        1,
        "the fixture's walk anchor"
    );
    let (head, body) = source.split_once(anchor).unwrap();
    let nested = body
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();
    let header = "    column\n      column gap=8 testId=\"catalogue\" aria-label=[\n        \"Feed catalogue\"\n      ].join(\"\")\n";
    let surface = format!("{head}{header}{nested}");
    assert_eq!(
        surface
            .matches("text `${feed.length}` testId=\"count\"")
            .count(),
        1
    );
    let surface = surface.replace(
        "text `${feed.length}` testId=\"count\"",
        "text `${feed.length}` color=\"feed.ink\" testId=\"count\"",
    );
    std::fs::write(path, surface).unwrap();
    std::fs::write(
        app.join("app.forma"),
        "forma feed\n\ntheme\n  feed.ink = #1d4ed8  scheme=fixed\n",
    )
    .unwrap();
}

pub fn notes(app: &Path) {
    let path = app.join("app.contract");
    let text = std::fs::read_to_string(&path).unwrap();
    let anchor = "h1 \"Page not found\"";
    assert_eq!(text.matches(anchor).count(), 1);
    std::fs::write(
        path,
        text.replace(anchor, "h1 \"Page not found\" color=\"note.ink\""),
    )
    .unwrap();
}

fn require(name: &str, yes: bool, seen: &Value) -> Result<(), Wrong> {
    yes.then_some(())
        .ok_or_else(|| (name.into(), seen.to_string()))
}

pub fn walk(
    app: &Path,
    host: Option<&str>,
    spec: &App,
    mut call: impl FnMut(&str, &[&str]) -> Result<Value, Wrong>,
) -> Result<usize, Wrong> {
    let mut count = 0;
    let mut at = |name: &str, words: &[&str]| {
        count += 1;
        let e = call(name, &aimed(host, words))?;
        if name != "lookup no node" {
            require(name, e["verdict"] == "pass", &e)?;
        }
        Ok::<Value, Wrong>(e)
    };
    let url = if spec.token == "note.ink" {
        "/nowhere"
    } else {
        "/"
    };
    at("open the entry", &["open", url])?;
    let source_path = app.join("app.contract");
    let source = std::fs::read_to_string(&source_path).unwrap();
    let design = std::fs::read(app.join("app.forma")).unwrap();
    let e = at("inspect origins", &["inspect", spec.token_target])?;
    let r = &e["result"];
    let styles = r["styles"].as_array().cloned().unwrap_or_default();
    let token = styles.iter().find(|s| s["property"] == "text_color");
    require(
        "inspect origins",
        token.is_some_and(|s| {
            s["value"] == "#1d4ed8ff"
                && s["origin"]["kind"] == "token"
                && s["origin"]["name"] == spec.token
                && s["origin"]["place"]["file"] == "app.forma"
        }),
        &e,
    )?;
    let e = at("inspect literal", &["inspect", spec.target])?;
    let r = &e["result"];
    require(
        "inspect literal",
        r["styles"].as_array().into_iter().flatten().any(|s| {
            s["property"] == "row_gap" && s["value"] == "8px" && s["origin"]["kind"] == "literal"
        }),
        &e,
    )?;
    require(
        "inspect declaration",
        r["file"] == "app.contract"
            && r["text"]
                .as_str()
                .is_some_and(|s| s.starts_with(spec.declaration)),
        &e,
    )?;
    let start = source.find(spec.declaration).unwrap();
    let inner = source.find(spec.inner).unwrap();
    let line = source[..inner].bytes().filter(|b| *b == b'\n').count() + 1;
    let col = spec.inner.len() - spec.inner.trim_start().len() + 1;
    let place = format!("app.contract:{line}:{col}");
    let e = at("lookup inner line", &["provenance", &place])?;
    let nodes = e["result"]["nodes"].as_array().cloned().unwrap_or_default();
    require(
        "lookup inner line",
        !nodes.is_empty()
            && nodes.iter().all(|n| {
                n["place"]["start"] == start
                    && n["place"]["end"].as_u64().unwrap_or(0) > inner as u64
            }),
        &e,
    )?;
    let e = at("lookup node", &["provenance", spec.target])?;
    require("lookup node", e["result"]["nodes"] == json!(nodes), &e)?;
    // Refusals use the same table row, but are not accepted by `at`.
    let e = at("lookup no node", &["provenance", "app.contract:1:1"])?;
    require(
        "lookup no node",
        e["verdict"] != "pass" && e["findings"][0]["id"] == "session.no-target",
        &e,
    )?;
    let style = |property| {
        [
            "style",
            if property == "text_color" {
                spec.token_target
            } else {
                spec.target
            },
            "--property",
            property,
        ]
    };
    let e = at(
        "set token",
        &["set-token", spec.token, "--value", "#b91c1c"],
    )?;
    let token_at = e["result"]["checkpoint"].as_str().unwrap().to_owned();
    let e = at("token shown", &style("text_color"))?;
    require("token shown", e["result"]["value"] == "#b91c1cff", &e)?;
    at("reopen token", &["reopen", &token_at])?;
    let e = at("token kept on reopen", &style("text_color"))?;
    require(
        "token kept on reopen",
        e["result"]["value"] == "#b91c1cff",
        &e,
    )?;
    at(
        "restore token",
        &["set-token", spec.token, "--value", "#1d4ed8"],
    )?;
    require(
        "token file restored",
        std::fs::read(app.join("app.forma")).unwrap() == design,
        &json!(null),
    )?;
    let e = at(
        "set typed style",
        &[
            "set-style",
            spec.target,
            "--property",
            "gap",
            "--value",
            "16",
        ],
    )?;
    let typed_at = e["result"]["checkpoint"].as_str().unwrap().to_owned();
    let old_line = source
        .lines()
        .find(|s| s.contains(&format!("testId=\"{}\"", spec.target)))
        .unwrap();
    let new_line = old_line.replace("gap=8", "gap=16");
    let edited = source.replacen(old_line, &new_line, 1);
    require(
        "typed source diff",
        std::fs::read_to_string(&source_path).unwrap() == edited
            && e["result"]["diff"] == json!([format!("-{old_line}"), format!("+{new_line}")]),
        &e,
    )?;
    let e = at("typed style shown", &style("row_gap"))?;
    require("typed style shown", e["result"]["value"] == "16px", &e)?;
    at("reopen typed style", &["reopen", &typed_at])?;
    let e = at("typed style replayed", &style("row_gap"))?;
    require(
        "typed style replayed",
        e["result"]["value"] == "16px" && std::fs::read_to_string(&source_path).unwrap() == edited,
        &e,
    )?;
    at(
        "restore typed style",
        &[
            "set-style",
            spec.target,
            "--property",
            "gap",
            "--value",
            "8",
        ],
    )?;
    require(
        "source restored",
        std::fs::read_to_string(source_path).unwrap() == source,
        &json!(null),
    )?;
    Ok(count)
}

pub fn run_walk(app: &Path, host: Option<&str>, spec: &App) -> Result<usize, Wrong> {
    walk(app, host, spec, |name, words| run(app, name, words))
}
