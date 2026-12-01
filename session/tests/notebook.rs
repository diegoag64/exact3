//! Notebook (`apps/notebook`) through the development session, on the store the session
//! opens: two notes added are listed after the session is stopped without its close (its
//! process killed once the screen says both are saved) and after an orderly close, in a
//! session started again on the same data directory; a note opened from its row is saved
//! under a new title, which the next session lists.
//!
//! The seed is the app with its add replaced by a put under one fixed key, so the second
//! note replaces the first: each leg refuses it, naming the note it lost.
mod support;

use exact_engine_api::{Answered, Event, Node, Question, Verdict};
use exact_session::api::{Answer, Op, Until};
use exact_session::client::Client;
use exact_session::Started;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use support::Scratch;

/// A bound that only ends a hung test.
const BOUND: Duration = Duration::from_secs(120);

/// The killed leg's settings, set by its parent: the app, the data and session directories.
const LEG: &str = "EXACT_NOTEBOOK_KILLED_LEG";

/// What the killed leg prints once the screen says both notes are saved.
const SAVED: &str = "notebook: both notes saved";

const ADD: &str = "    write added = notes.add(Note(title=draft))\n";

/// The seed's add: a put under one key, so each note replaces the last.
const ONE_KEY: &str = "    write added = notes.put(Note(id=\"one\", title=draft))\n";

fn notebook() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notebook")
}

/// A copy of the app at `<scratch>/app`, its add replaced by the seed's when `seeded`.
fn copied(scratch: &Scratch, seeded: bool) -> PathBuf {
    let app = scratch.0.join("app");
    exact_session::copy_app(&notebook(), &app).unwrap();
    if seeded {
        let path = app.join("app.contract");
        let source = std::fs::read_to_string(&path).unwrap();
        assert_eq!(source.matches(ADD).count(), 1, "the add's write, once");
        std::fs::write(path, source.replace(ADD, ONE_KEY)).unwrap();
    }
    app
}

/// Start the session for `app` in `dir`, its collection kept under `data`, opened and
/// showing its add button: the collection's first window is presented.
fn start(dir: &Path, app: &Path, data: &Path) -> Result<Client, String> {
    let hosts = exact_session::Hosts::default();
    let unused = Arc::new(|_: &Path| unreachable!("the app has no app source"));
    let data = Some(data.to_path_buf());
    let client = match exact_session::start_app_with_data(dir, app, hosts, unused, data)? {
        Started::New(_) => Client::connect(dir).map_err(|e| e.to_string())?,
        Started::Attached => return Err(format!("a session already answers at {}", dir.display())),
    };
    match client.call(Op::Open("/".into())) {
        Ok(Answer::Opened(_)) => {}
        other => return Err(format!("open: {other:?}")),
    }
    shown(&client, "add", "Add note")?;
    Ok(client)
}

/// Wait until the node with `test_id` shows `text`.
fn shown(client: &Client, test_id: &str, text: &str) -> Result<(), String> {
    let wait = Op::Wait {
        until: Until::Shows {
            test_id: test_id.into(),
            text: text.into(),
        },
        within_ms: BOUND.as_millis() as u64,
        host: None,
    };
    match client.call(wait) {
        Ok(Answer::Held(_)) => Ok(()),
        other => Err(format!("{test_id} shows {text:?}: {other:?}")),
    }
}

fn node(client: &Client, test_id: &str) -> Node {
    let find = Op::Sync(Question::Find {
        test_id: test_id.into(),
    });
    match client.call(find) {
        Ok(Answer::Answered(Answered::Node(Some(node)))) => node,
        other => panic!("find {test_id}: {other:?}"),
    }
}

fn input(client: &Client, event: Event) {
    let verdict = client.call(Op::Input(event));
    assert!(
        matches!(verdict, Ok(Answer::Verdict(Verdict::Accepted))),
        "{verdict:?}"
    );
}

/// Type `text` into the field `field` and press `button`, as a host does.
fn typed_then_pressed(client: &Client, field: &str, text: &str, button: &str) {
    let text = Event::Text {
        node: node(client, field),
        text: text.into(),
    };
    input(client, text);
    pressed(client, button);
}

/// Press `button`, as a host does.
fn pressed(client: &Client, button: &str) {
    let press = Event::Press {
        node: node(client, button),
    };
    input(client, press);
}

/// The screen's texts.
fn screen(client: &Client) -> Vec<String> {
    match client.call(Op::Screen) {
        Ok(Answer::Screen(Ok(screen))) => screen,
        other => panic!("the screen: {other:?}"),
    }
}

/// Wait until the screen shows no write in flight, `pending` naming its status text; a
/// refused write's status is the error.
fn settled(client: &Client, pending: &str) -> Result<(), String> {
    let began = Instant::now();
    loop {
        let screen = screen(client);
        if let Some(refused) = screen.iter().find(|t| t.starts_with("The note couldn't")) {
            return Err(refused.clone());
        }
        if !screen.iter().any(|t| t == pending) {
            return Ok(());
        }
        if began.elapsed() > BOUND {
            return Err(format!("still {pending:?} after {BOUND:?}: {screen:?}"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The titles the list shows, in its order.
fn listed(client: &Client) -> Vec<String> {
    let node = node(client, "notes");
    match client.call(Op::Sync(Question::Text { node })) {
        Ok(Answer::Answered(Answered::Texts(texts))) => texts,
        other => panic!("the list's texts: {other:?}"),
    }
}

/// Add "first" and "second" and wait until the screen says both are saved; the titles
/// listed then.
fn added(client: &Client) -> Result<Vec<String>, String> {
    for title in ["first", "second"] {
        typed_then_pressed(client, "draft", title, "add");
    }
    settled(client, "Adding…")?;
    Ok(sorted(listed(client)))
}

/// The collection orders by the drawn key: compare titles as a set.
fn sorted(mut titles: Vec<String>) -> Vec<String> {
    titles.sort();
    titles
}

/// Start a session again on `data` and read its list; then close it.
fn listed_again(scratch: &Scratch, app: &Path, data: &Path) -> Result<Vec<String>, String> {
    let again = start(&scratch.0.join("again"), app, data)?;
    let titles = sorted(listed(&again));
    again.call(Op::Close).map_err(|e| format!("{e:?}"))?;
    Ok(titles)
}

/// Both notes, in the session that added them and in the one started after it.
fn both(during: Vec<String>, after: Vec<String>) -> Result<(), String> {
    let want = ["first", "second"];
    if during != want {
        return Err(format!("the session lists {during:?}, not both notes"));
    }
    if after != want {
        return Err(format!("the next session lists {after:?}, not both notes"));
    }
    Ok(())
}

/// The first launch, in a child process the parent kills once it prints [`SAVED`]: the
/// session's end never runs.
#[test]
#[ignore = "the first launch of the killed leg, run by its parent"]
fn killed_leg() {
    let settings =
        std::env::var(LEG).expect("run by `notes_survive_a_session_stopped_without_close`");
    let [app, data, dir]: [&str; 3] = settings.split('\n').collect::<Vec<_>>().try_into().unwrap();
    let client = start(Path::new(dir), Path::new(app), Path::new(data)).unwrap();
    let titles = added(&client).unwrap();
    println!("{SAVED}: {}", titles.join(","));
    loop {
        std::thread::park();
    }
}

/// Add two notes in a child process, kill it once its screen says both are saved, and
/// list what a session started again on the same data shows.
fn stopped_without_close(seeded: bool) -> Result<(), String> {
    let scratch = Scratch::new(&format!("notebook-kill-{}", u8::from(seeded)));
    let app = copied(&scratch, seeded);
    let data = scratch.0.join("data");
    let first = scratch.0.join("first");
    let settings = format!("{}\n{}\n{}", app.display(), data.display(), first.display());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "killed_leg", "--ignored", "--nocapture"])
        .env(LEG, settings)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let (tell, lines) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tell.send(line);
        }
    });
    let saved = loop {
        match lines.recv_timeout(BOUND) {
            Ok(line) if line.starts_with(SAVED) => break Ok(line),
            Ok(_) => {}
            Err(e) => break Err(format!("the first launch said nothing saved: {e:?}")),
        }
    };
    child.kill().unwrap();
    child.wait().unwrap();
    let saved = saved?;
    let during = (saved[SAVED.len()..].trim_start_matches(": ").split(','))
        .map(str::to_owned)
        .collect();
    both(during, listed_again(&scratch, &app, &data)?)
}

/// Add two notes, close the session in order, and list what the next session shows.
fn closed_in_order(seeded: bool) -> Result<(), String> {
    let scratch = Scratch::new(&format!("notebook-close-{}", u8::from(seeded)));
    let app = copied(&scratch, seeded);
    let data = scratch.0.join("data");
    let first = start(&scratch.0.join("first"), &app, &data)?;
    let during = added(&first)?;
    match first.call(Op::Close) {
        Ok(Answer::Closed(_)) => {}
        other => return Err(format!("the close: {other:?}")),
    }
    both(during, listed_again(&scratch, &app, &data)?)
}

#[test]
fn notes_survive_a_session_stopped_without_close() {
    assert_eq!(stopped_without_close(false), Ok(()));
}

#[test]
fn notes_survive_an_orderly_close() {
    assert_eq!(closed_in_order(false), Ok(()));
}

/// The seed: one key for every add. Each leg refuses it, naming the note it lost.
#[test]
fn an_add_that_replaces_the_last_note_is_refused() {
    let refused = "the session lists [\"second\"], not both notes";
    assert_eq!(stopped_without_close(true), Err(refused.into()));
    assert_eq!(closed_in_order(true), Err(refused.into()));
}

/// A note opened from its row is saved under the title typed into its editor; the next
/// session lists the new title, not the old.
#[test]
fn an_opened_note_is_saved_under_its_new_title() {
    let scratch = Scratch::new("notebook-edit");
    let app = copied(&scratch, false);
    let data = scratch.0.join("data");
    let first = start(&scratch.0.join("first"), &app, &data).unwrap();
    typed_then_pressed(&first, "draft", "draft title", "add");
    assert_eq!(settled(&first, "Adding…"), Ok(()));
    pressed(&first, "open-draft title");
    assert_eq!(shown(&first, "title", "draft title"), Ok(()));
    typed_then_pressed(&first, "title", "kept title", "save");
    assert_eq!(settled(&first, "Saving…"), Ok(()));
    assert_eq!(listed(&first), ["kept title"]);
    pressed(&first, "done");
    assert_eq!(shown(&first, "add", "Add note"), Ok(()));
    assert!(matches!(first.call(Op::Close), Ok(Answer::Closed(_))));
    assert_eq!(
        listed_again(&scratch, &app, &data),
        Ok(vec!["kept title".into()])
    );
}
