//! What the kept image may carry into a launch (LLP 1162.000 D2): only `exact.kept.<resource>`
//! entries of this plan's resources that say `keep`, within 256 KiB an entry and 512 KiB in
//! all, read from the lengths before anything is copied. Anything else makes the whole image
//! unreadable, said in the journal. And an image never makes `open_kept` refuse a launch that
//! `open` at the same URL would open.
use exact_engine_api::*;
use exact_engine_interim::{Interim, KeptDeclared};

type Kept = Interim<KeptDeclared>;
use std::path::{Path, PathBuf};

const LIST: &str = "https://notes.example/notes";

fn app(directory: &Path, contract: &str) -> PathBuf {
    let source = directory.join("app.contract");
    std::fs::write(&source, contract).unwrap();
    source
}

fn notes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract")
}

fn reply(body: serde_json::Value) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body: serde_json::to_vec(&body).unwrap(),
    }
}

fn present(engine: &mut Kept) {
    if let Some(revision) = engine.take_revision().unwrap() {
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

/// Open `source` at `/` with an empty image, land `body` for the request to `url`, and give
/// the image the reply left.
fn kept(source: &Path, url: &str, body: serde_json::Value) -> Vec<u8> {
    let mut a = Kept::new_kept(source, 1).unwrap();
    a.open_kept("/", &[]).unwrap();
    present(&mut a);
    let work = a.take_work();
    let at = work.iter().position(|w| w.url == url).expect("asked");
    assert_eq!(
        a.deliver(&work[at].capability, reply(body)),
        Verdict::Accepted
    );
    present(&mut a);
    a.take_kept().expect("an image")
}

/// The image of `entries`, in the door's format.
fn image(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = vec![1];
    for (name, bytes) in entries {
        for part in [name.as_bytes(), bytes] {
            out.extend_from_slice(&(part.len() as u32).to_le_bytes());
            out.extend_from_slice(part);
        }
    }
    out
}

/// The entries of an image the door gave.
fn entries(image: &[u8]) -> Vec<(String, Vec<u8>)> {
    fn part(rest: &mut &[u8]) -> Vec<u8> {
        let len = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        let bytes = rest[4..4 + len].to_vec();
        *rest = &rest[4 + len..];
        bytes
    }
    let mut rest = &image[1..];
    let mut out = Vec::new();
    while !rest.is_empty() {
        let name = String::from_utf8(part(&mut rest)).unwrap();
        out.push((name, part(&mut rest)));
    }
    out
}

/// Whether a notes session opened at `/` with `image` shows a kept title in its first
/// revision, and whether its journal says the image was unreadable.
fn opened(image: &[u8]) -> (bool, bool) {
    let mut b = Kept::new_kept(&notes(), 1).unwrap();
    b.open_kept("/", image).unwrap();
    present(&mut b);
    let shown = matches!(
        b.sync(Question::Find {
            test_id: "title-1".into()
        }),
        Ok(Answered::Node(Some(_)))
    );
    let unread = (b.journal_lines().iter()).any(|l| l.contains("the kept image is unreadable"));
    (shown, unread)
}

fn notes_image() -> Vec<u8> {
    let titles = serde_json::json!([{"id": 1, "title": "Groceries"}]);
    kept(&notes(), LIST, titles)
}

/// An entry under any name but a kept resource of this plan makes the whole image unreadable:
/// a secret, a persisted state, another plan's resource, a resource without `keep`.
#[test]
fn an_image_naming_anything_but_this_plans_kept_resources_is_unreadable_whole() {
    let good = notes_image();
    assert_eq!(opened(&good), (true, false), "the image as given");
    let list = entries(&good);
    for (name, bytes) in [
        ("token", &b"Bearer old"[..]),
        ("exact.state.draft", b"\x03"),
        ("exact.kept.other", &list[0].1[..]),
        ("exact.kept.saved", &list[0].1[..]),
        ("exact.kept.list", &list[0].1[..]),
    ] {
        let mut all: Vec<(&str, &[u8])> = (list.iter())
            .map(|(n, v)| (n.as_str(), v.as_slice()))
            .collect();
        all.push((name, bytes));
        assert_eq!(opened(&image(&all)), (false, true), "{name}");
    }
}

const THREE: &str = r##"shape Note
  id: number
  title: string

source a() as shape Note[]
  url "https://notes.example/a"

source b() as shape Note[]
  url "https://notes.example/b"

source c() as shape Note[]
  url "https://notes.example/c"

component App
  resource first = a() as shape Note[] else empty() keep
  resource second = b() as shape Note[] else empty() keep
  resource third = c() as shape Note[] else empty() keep
  view
    column
      for n in first key=n.id
        text n.title testId="first"
"##;

/// Boot reads the budgets from the lengths: an entry over 256 KiB, or entries over 512 KiB
/// together, make the image unreadable, though each name is a kept resource of the plan.
#[test]
fn an_image_over_the_budgets_is_unreadable() {
    let directory = tempfile::tempdir().unwrap();
    let source = app(directory.path(), THREE);
    let title = "x".repeat(200 * 1024);
    let entry = |url| {
        let body = serde_json::json!([{"id": 1, "title": title}]);
        entries(&kept(&source, url, body)).remove(0)
    };
    let (first, second, third) = (
        entry("https://notes.example/a"),
        entry("https://notes.example/b"),
        entry("https://notes.example/c"),
    );
    let open = |entries: &[&(String, Vec<u8>)]| {
        let all: Vec<(&str, &[u8])> = (entries.iter())
            .map(|(n, v)| (n.as_str(), v.as_slice()))
            .collect();
        let mut e = Kept::new_kept(&source, 1).unwrap();
        e.open_kept("/", &image(&all)).unwrap();
        present(&mut e);
        let shown = matches!(
            e.sync(Question::Find {
                test_id: "first".into()
            }),
            Ok(Answered::Node(Some(_)))
        );
        let unread = (e.journal_lines().iter()).any(|l| l.contains("the kept image is unreadable"));
        (shown, unread)
    };
    assert_eq!(open(&[&first, &second]), (true, false), "400 KiB in all");
    assert_eq!(
        open(&[&first, &second, &third]),
        (false, true),
        "600 KiB in all"
    );
    let mut long = first.clone();
    long.1.extend(std::iter::repeat_n(0, 60 * 1024));
    assert_eq!(open(&[&long]), (false, true), "one entry over 256 KiB");
}

const SCALED: &str = r##"shape Count
  n: number

source count() as shape Count
  url "https://notes.example/count"

component App
  resource r = count() as shape Count keep
  derive scale = 1 / ({k} - r.n)
  view
    text `${scale}`
"##;

/// An entry that makes the boot refuse (a derive that divides by a kept number) opens as `open`
/// would, says so in the journal, and the next `take_kept` gives an image without it.
#[test]
fn an_entry_that_makes_the_boot_refuse_opens_as_open_would_and_is_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let before = app(directory.path(), &SCALED.replace("{k}", "2"));
    let image = kept(
        &before,
        "https://notes.example/count",
        serde_json::json!({"n": 1}),
    );
    let after = app(directory.path(), &SCALED.replace("{k}", "1"));
    let mut e = Kept::new_kept(&after, 1).unwrap();
    if let Err(refused) = e.open_kept("/", &image) {
        panic!("the image made the launch refuse: {refused:?}");
    }
    present(&mut e);
    assert!(
        (e.journal_lines().iter()).any(|l| l.contains("opened without its kept image")),
        "{:?}",
        e.journal_lines()
    );
    let next = e.take_kept().expect("an image that replaces the file");
    assert!(entries(&next).is_empty(), "{:?}", entries(&next));
    assert_eq!(e.take_kept(), None);
    let mut again = Kept::new_kept(&after, 1).unwrap();
    again.open_kept("/", &next).unwrap();
}

/// A reply marked `Cache-Control: no-store` shows, and leaves the image as it was: the source
/// reads the header as it parses the reply, and the runner keeps nothing of it.
#[test]
fn a_no_store_reply_shows_and_keeps_nothing() {
    let image = notes_image();
    for (header, kept) in [("private, No-Store", false), ("max-age=60", true)] {
        let mut b = Kept::new_kept(&notes(), 1).unwrap();
        b.open_kept("/", &image).unwrap();
        present(&mut b);
        let work = b.take_work();
        let at = work.iter().position(|w| w.url == LIST).expect("asked");
        let reply = Reply::Response {
            status: 200,
            headers: vec![
                ("content-type".into(), "application/json".into()),
                ("Cache-Control".into(), header.into()),
            ],
            body: br#"[{"id": 1, "title": "Fresh"}]"#.to_vec(),
        };
        assert_eq!(b.deliver(&work[at].capability, reply), Verdict::Accepted);
        present(&mut b);
        let node = b.sync(Question::Find {
            test_id: "title-1".into(),
        });
        let Ok(Answered::Node(Some(node))) = node else {
            panic!("{header}: the fresh row: {node:?}");
        };
        assert_eq!(
            b.sync(Question::Text { node }),
            Ok(Answered::Texts(vec!["Fresh".into()])),
            "{header}"
        );
        assert_eq!(b.take_kept().is_some(), kept, "{header}");
    }
}

/// `SCALED` with a timer, for a host that lends the clock before the launch.
const TIMED: &str = r##"shape Count
  n: number

source count() as shape Count
  url "https://notes.example/count"

component App
  resource r = count() as shape Count keep
  derive scale = 1 / ({k} - r.n)
  state count = 0
  action add
    count = count + 1
  task timer mount
    after(10, add)
  view
    text `${scale} ${count}`
"##;

/// Over the kept source with the captured clock, a clock lent before the launch reaches the
/// boot `open_kept` falls back to when the image makes it refuse: the timer is due when it is
/// due after a launch with no image, 10 ms after the lent reading.
#[test]
fn a_refused_image_keeps_the_clock_lent_before_the_launch() {
    type Timed = Interim<KeptDeclared<(), true, false>>;
    let directory = tempfile::tempdir().unwrap();
    let before = app(directory.path(), &TIMED.replace("{k}", "2"));
    let image = kept(
        &before,
        "https://notes.example/count",
        serde_json::json!({"n": 1}),
    );
    let after = app(directory.path(), &TIMED.replace("{k}", "1"));
    let launch = |image: &[u8]| {
        let mut e = Timed::new_kept(&after, 1).unwrap();
        assert_eq!(e.live_clock(Box::new(|| 5.)), Verdict::Accepted);
        e.open_kept("/", image).unwrap();
        let fell_back = (e.journal_lines().iter()).any(|l| l.contains("opened without its kept"));
        (e.deadline().map(|d| (d.at_ms, d.now_ms)), fell_back)
    };
    let (refused, fell_back) = launch(&image);
    assert!(fell_back, "the image made the boot refuse");
    assert_eq!(launch(&[]), (Some((15., 5.)), false));
    assert_eq!(refused, Some((15., 5.)));
}
