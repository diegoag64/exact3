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

/// A launch whose image made the boot refuse boots again from nothing: its first revision, the
/// work it releases and its URL are a launch `open` makes at the same URL.
#[test]
fn a_refused_image_launch_publishes_what_open_publishes() {
    let directory = tempfile::tempdir().unwrap();
    let before = app(directory.path(), &SCALED.replace("{k}", "2"));
    let image = kept(
        &before,
        "https://notes.example/count",
        serde_json::json!({"n": 1}),
    );
    let after = app(directory.path(), &SCALED.replace("{k}", "1"));
    let launch = |image: Option<&[u8]>| {
        let mut e = Kept::new_kept(&after, 1).unwrap();
        let url = match image {
            Some(image) => e.open_kept("/", image).unwrap(),
            None => e.open("/").unwrap(),
        };
        let revision = e.take_revision().unwrap().expect("a first revision");
        let work: Vec<String> = (e.take_work().iter())
            .map(|w| format!("{} {}", w.method, w.url))
            .collect();
        (url, format!("{revision:?}"), work)
    };
    let (fell_back, opened) = (launch(Some(&image)), launch(None));
    assert_eq!(fell_back.2, ["GET https://notes.example/count"]);
    assert_eq!(fell_back, opened);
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

/// A GraphQL source whose variable record is the route's parameters, the one named `{field}`.
const RENAMED: &str = r##"routes nav
  home "/"
    item "/items/:{field}"

shape Answer
  title: string

source item(vars: Params) as shape Answer
  url "https://graph.example/graphql"
  graphql "query($vars: Vars!) { item(vars: $vars) { title } }"
  pointer "/data/item"

component App
  resource answer = item(top(nav).params) as shape Answer keep
  view
    text answer.title testId="title"
"##;

/// The key covers the source's parameter types: a variable record whose field is renamed in
/// the next version (same position, value, document and answer type) is sent under the new
/// name, so it is another request, and the image kept under the old name shows the placeholder.
#[test]
fn a_renamed_variable_field_is_another_request() {
    let (graph, url) = ("https://graph.example/graphql", "/items/1");
    let directory = tempfile::tempdir().unwrap();
    let version = |field: &str| {
        let at = directory.path().join(field);
        std::fs::create_dir(&at).unwrap();
        app(&at, &RENAMED.replace("{field}", field))
    };
    let (before, after) = (version("id"), version("key"));
    let mut a = Kept::new_kept(&before, 1).unwrap();
    a.open_kept(url, &[]).unwrap();
    present(&mut a);
    let work = a.take_work();
    let at = work.iter().position(|w| w.url == graph).expect("asked");
    let body = serde_json::json!({"data": {"item": {"title": "Kept"}}});
    let landed = a.deliver(&work[at].capability, reply(body));
    assert_eq!(landed, Verdict::Accepted);
    present(&mut a);
    let image = a.take_kept().expect("an image");
    let launch = |source: &Path| {
        let mut e = Kept::new_kept(source, 1).unwrap();
        e.open_kept(url, &image).unwrap();
        present(&mut e);
        let node = e.sync(Question::Find {
            test_id: "title".into(),
        });
        let Ok(Answered::Node(Some(node))) = node else {
            panic!("the title: {node:?}");
        };
        let shown = e.sync(Question::Text { node });
        let sent = e.take_work().into_iter().find(|w| w.url == graph);
        let body = sent.map(|w| String::from_utf8_lossy(&w.body).into_owned());
        (shown, body.unwrap_or_default(), e.journal_lines())
    };
    let (shown, body, _) = launch(&before);
    assert_eq!(shown, Ok(Answered::Texts(vec!["Kept".into()])), "{body}");
    let (shown, body, journal) = launch(&after);
    assert!(body.contains(r#""key":"1""#), "{body}");
    assert_ne!(shown, Ok(Answered::Texts(vec!["Kept".into()])), "{body}");
    assert!(
        (journal.iter()).any(|l| l.contains("kept for another request")),
        "{journal:?}"
    );
}

/// Open `source` at `url` with no image, land `{"title": title}` for its one request, and give
/// the image the reply left.
fn kept_at(source: &Path, url: &str, title: &str) -> Vec<u8> {
    let mut a = Kept::new_kept(source, 1).unwrap();
    a.open_kept(url, &[]).unwrap();
    present(&mut a);
    let work = a.take_work();
    assert_eq!(work.len(), 1, "one request at {url}");
    let landed = a.deliver(
        &work[0].capability,
        reply(serde_json::json!({"title": title})),
    );
    assert_eq!(landed, Verdict::Accepted, "{url}");
    present(&mut a);
    a.take_kept().expect("an image")
}

/// What the first revision of `source` launched at `url` with `image` shows as its title.
fn first_title(source: &Path, url: &str, image: &[u8]) -> Result<Answered, String> {
    let mut e = Kept::new_kept(source, 1).unwrap();
    e.open_kept(url, image).unwrap();
    present(&mut e);
    let node = e.sync(Question::Find {
        test_id: "title".into(),
    });
    let Ok(Answered::Node(Some(node))) = node else {
        return Err(format!("no title: {node:?}"));
    };
    e.sync(Question::Text { node })
        .map_err(|r| format!("{r:?}"))
}

/// A source whose one argument is `{arg}`, of type `{ty}`, sent as `{sent}` says.
const ARGUED: &str = r##"shape Answer
  title: string

source item(n: {ty}) as shape Answer
  {sent}

component App
  resource answer = item({arg}) as shape Answer keep
  view
    text answer.title testId="title"
"##;

/// The key is one string whatever the arguments hold: a request whose argument is nested 62
/// lists deep, which puts a leaf past the value decoder's depth inside a list of the request's
/// parts, is kept and shown at the next launch, as any other is.
#[test]
fn a_request_whose_argument_is_62_lists_deep_is_shown_at_the_next_launch() {
    let directory = tempfile::tempdir().unwrap();
    let deep = 62;
    let contract = (ARGUED.replace("{ty}", &format!("number{}", "[]".repeat(deep))))
        .replace(
            "{arg}",
            &format!("{}1{}", "[".repeat(deep), "]".repeat(deep)),
        )
        .replace(
            "{sent}",
            "url \"https://items.example/items\"\n  method \"POST\"\n  body json",
        );
    let source = app(directory.path(), &contract);
    let image = kept_at(&source, "/", "Kept");
    let shown = first_title(&source, "/", &image);
    assert_eq!(shown, Ok(Answered::Texts(vec!["Kept".into()])));
}

/// A route's parameter read as a number.
const SIGNED: &str = r##"routes nav
  home "/"
    item "/items/:n"

shape Answer
  title: string

source item(n: number) as shape Answer
  url "https://items.example/items/{n}"

component App
  derive n = match parseNumber(top(nav).params.n) { case some(v) => v, case none => 1 }
  resource answer = item(n) as shape Answer keep
  view
    text answer.title testId="title"
"##;

/// Requests at `-0` and `0` do not share an entry: the key is a digest of the arguments' bytes,
/// so the answer kept at one is not shown at the other.
#[test]
fn requests_at_minus_zero_and_zero_do_not_share_an_entry() {
    let directory = tempfile::tempdir().unwrap();
    let source = app(directory.path(), SIGNED);
    let image = kept_at(&source, "/items/-0", "At minus zero");
    let minus = first_title(&source, "/items/-0", &image);
    assert_eq!(minus, Ok(Answered::Texts(vec!["At minus zero".into()])));
    let zero = first_title(&source, "/items/0", &image);
    assert_ne!(zero, minus);
}
