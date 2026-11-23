use exact_session_host::{
    Answered, Completion, Host, Record, ScrollMotion, ScrollPosition, Through, Verdict,
};
use std::fs;
use std::path::Path;
use std::time::Instant;

const SOURCE: &str = include_str!("nested_paging/placements.contract");
const MANIFEST: &str = include_str!("../../../apple/tool/tests/nested_paging/app.json");

#[test]
fn the_placement_fixture_compiles() {
    let plan = contract::compile(SOURCE).unwrap();
    assert_eq!(plan.routes.iter().filter(|route| route.tab).count(), 2);
}

#[test]
#[ignore = "leases an iOS simulator and exercises a named paged list's placement"]
fn the_late_paging_target_in_columns_push_and_tabs() {
    let out = exact_apple_tool::root().join(format!(
        "target/nested-paging-placements-{}",
        std::process::id()
    ));
    let app = out.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("app.contract"), SOURCE).unwrap();
    fs::write(app.join("app.json"), MANIFEST).unwrap();
    let mut failures = Vec::new();
    for (name, path, input, resize) in [
        ("two columns", "/records", None, false),
        ("pushed entry", "/", Some("open-records"), false),
        ("second tab", "/", Some("tab-more"), false),
        ("resized sibling", "/records", None, true),
    ] {
        let dir = out.join(name.replace(' ', "-"));
        if let Err(error) = run(&app, &dir, path, input, resize) {
            failures.push(format!("{name}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn send(host: &mut impl Host, record: Record) -> Result<Answered, String> {
    host.send(record)
        .result
        .map_err(|error| format!("{error:?}"))
}

fn texts(host: &mut impl Host, id: &str) -> Result<Vec<String>, String> {
    match send(host, Record::Texts(id.into()))? {
        Answered::Texts(texts) => Ok(texts),
        other => Err(format!("expected texts for {id}, received {other:?}")),
    }
}

fn scroll(host: &mut impl Host, motion: ScrollMotion) -> Result<ScrollPosition, String> {
    match send(
        host,
        Record::Scroll {
            test_id: "records".into(),
            motion,
        },
    )? {
        Answered::Scrolled {
            position,
            through: Through::Platform,
        } => Ok(position),
        other => Err(format!("expected a UIKit offset, received {other:?}")),
    }
}

fn reply_page(host: &mut impl Host, page: usize, body: &str) -> Result<(), String> {
    let Answered::Requests(work) = send(host, Record::Requests)? else {
        return Err("the host did not answer its requests".into());
    };
    let [request] = work.as_slice() else {
        return Err(format!("expected just page {page}, got {work:?}"));
    };
    if !request.url.ends_with(&format!("/batches/{page}")) {
        return Err(format!("expected page {page}, received {}", request.url));
    }
    let answer = send(
        host,
        Record::Reply {
            capability: request.capability.clone(),
            reply: Completion::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec(),
            },
        },
    )?;
    if !matches!(answer, Answered::Replied(Verdict::Accepted)) {
        return Err(format!("page {page} did not settle: {answer:?}"));
    }
    Ok(())
}

fn run(
    app: &Path,
    out: &Path,
    path: &str,
    input: Option<&str>,
    resize: bool,
) -> Result<(), String> {
    let clock = Instant::now();
    let id = out.file_name().unwrap().to_str().unwrap();
    let mut host = exact_session_ios::Ios::launch(id, app, out)?;
    match send(&mut host, Record::Open(path.into()))? {
        Answered::Opened(Ok(url)) if url == path => {}
        other => return Err(format!("open {path}: {other:?}")),
    }
    if let Some(button) = input {
        send(&mut host, Record::Press(button.into()))?;
        let url = if button == "tab-more" {
            "/more"
        } else {
            "/records"
        };
        if !matches!(send(&mut host, Record::Url)?, Answered::Url(shown) if shown == url) {
            return Err(format!("{button} must present {url}"));
        }
    }
    if texts(&mut host, "waiting")? != ["Waiting for records"]
        || !texts(&mut host, "records")?.is_empty()
    {
        return Err("the named list must mount after the first reply".into());
    }
    reply_page(
        &mut host,
        1,
        r#"{"records":[{"key":1,"title":"Record A"},{"key":2,"title":"Record B"}],"done":false}"#,
    )?;
    if texts(&mut host, "records")? != ["Record A"] {
        return Err("the initial row is absent from the mounted list".into());
    }
    if resize {
        let before = scroll(&mut host, ScrollMotion::By(250.0))?;
        send(&mut host, Record::Press("resize-summary".into()))?;
        let after = scroll(&mut host, ScrollMotion::By(0.0))?;
        eprintln!("{id}: sibling resized at {before:?} -> {after:?}");
        if texts(&mut host, "resize-summary")? != ["Tall summary"]
            || (before.offset - 250.0).abs() > 0.5
            || (after.offset - before.offset).abs() > 0.5
            || (after.maximum - before.maximum - 60.0).abs() > 0.5
        {
            return Err("the summary did not resize beside the scrolled list".into());
        }
    }
    for (page, title) in [(2, "Record C"), (3, "Record D"), (4, "Record E")] {
        let end = scroll(&mut host, ScrollMotion::End)?;
        if (end.offset - end.maximum).abs() > 0.5 {
            return Err(format!("the native position before page {page} is {end:?}"));
        }
        let body = serde_json::json!({"records":[{"key":page+1,"title":title}], "done":page == 4});
        reply_page(&mut host, page, &body.to_string())?;
        eprintln!("{id}: page {page} requested once at {end:?}");
        // Drive just into the appended row, leaving room for the following end.
        let appended = scroll(&mut host, ScrollMotion::By(500.0))?;
        let visible = texts(&mut host, "records")?;
        if appended.offset <= end.offset || !visible.iter().any(|row| row == title) {
            return Err(format!(
                "page {page} did not present {title}: {appended:?}, {visible:?}"
            ));
        }
    }
    let end = scroll(&mut host, ScrollMotion::End)?;
    let still = scroll(&mut host, ScrollMotion::By(0.0))?;
    let work = send(&mut host, Record::Requests)?;
    let visible = texts(&mut host, "records")?;
    if (end.offset - end.maximum).abs() > 0.5
        || still != end
        || !matches!(&work, Answered::Requests(work) if work.is_empty())
        || visible != ["Record E"]
    {
        return Err(format!(
            "last end {end:?}, repeated {still:?}, work {work:?}, rows {visible:?}"
        ));
    }
    eprintln!(
        "{id}: last end {end:?}, zero requests, {visible:?}, {} ms",
        clock.elapsed().as_millis()
    );
    send(&mut host, Record::Close)?;
    Ok(())
}
