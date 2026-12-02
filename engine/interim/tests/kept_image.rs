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

/// A launch reads the host's clock once: with readings that advance 3 ms each (5 ms, then 8 ms),
/// a refused image's boot and the boot that replaces it both start at the first reading, so the
/// timer is due 10 ms after it, as after a launch with no image.
#[test]
fn a_refused_image_launch_reads_the_clock_once() {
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
        let reading = std::rc::Rc::new(std::cell::Cell::new(5.));
        let read = reading.clone();
        let advancing = Box::new(move || read.replace(read.get() + 3.));
        assert_eq!(e.live_clock(advancing), Verdict::Accepted);
        e.open_kept("/", image).unwrap();
        let fell_back = (e.journal_lines().iter()).any(|l| l.contains("opened without its kept"));
        let due = e.deadline().map(|d| d.at_ms);
        (due, fell_back, reading.get())
    };
    let (fresh, refused) = (launch(&[]), launch(&image));
    assert_eq!(fresh, (Some(15.), false, 8.), "one reading at 5 ms");
    assert_eq!(refused, (Some(15.), true, 8.), "one reading at 5 ms");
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

/// A source whose answer holds a field `{lists}` lists of `string` deep.
const DEEP_ANSWER: &str = r##"shape Answer
  title: string
  deep: string{lists}

source item() as shape Answer
  url "https://items.example/items"

component App
  resource answer = item() as shape Answer keep
  view
    text answer.title testId="title"
"##;

/// The key covers the answer's type at every depth the build admits: an answer whose field is
/// 33 lists deep (past the 32 a kept record's signature reads), and one at the deepest a value
/// may nest (a record holding 63 lists of `string`, 64 levels), is kept and shown at the next
/// launch.
#[test]
fn an_answer_as_deep_as_the_build_admits_is_shown_at_the_next_launch() {
    for lists in [33, 63] {
        let directory = tempfile::tempdir().unwrap();
        let contract = DEEP_ANSWER.replace("{lists}", &"[]".repeat(lists));
        let source = app(directory.path(), &contract);
        let mut a = Kept::new_kept(&source, 1).unwrap();
        a.open_kept("/", &[]).unwrap();
        present(&mut a);
        let work = a.take_work();
        assert_eq!(work.len(), 1, "{lists} lists: one request");
        let body = serde_json::json!({"title": "Kept", "deep": []});
        let landed = a.deliver(&work[0].capability, reply(body));
        assert_eq!(landed, Verdict::Accepted, "{lists} lists");
        present(&mut a);
        let image = a.take_kept();
        assert!(image.is_some(), "{lists} lists: the answer is kept");
        let shown = first_title(&source, "/", &image.unwrap());
        assert_eq!(shown, Ok(Answered::Texts(vec!["Kept".into()])), "{lists}");
    }
}

/// Every launch of `ARGUED` here sends `[1]` to a parameter `number[{max}]`.
fn bounded(directory: &Path, max: usize) -> PathBuf {
    let at = directory.join(format!("max-{max}"));
    std::fs::create_dir(&at).unwrap();
    let contract = (ARGUED.replace("{ty}", &format!("number[{max}]")))
        .replace("{arg}", "[1]")
        .replace(
            "{sent}",
            "url \"https://items.example/items\"\n  method \"POST\"\n  body json",
        );
    app(&at, &contract)
}

/// The key covers a list parameter's declared maximum: `number[2]` changed to `number[3]`
/// in the next version, the argument `[1]` in both, is another declaration, and the image
/// kept under the first shows the placeholder.
#[test]
fn a_list_parameters_maximum_changed_is_another_request() {
    let directory = tempfile::tempdir().unwrap();
    let (before, after) = (bounded(directory.path(), 2), bounded(directory.path(), 3));
    let image = kept_at(&before, "/", "Kept");
    let again = first_title(&before, "/", &image);
    assert_eq!(again, Ok(Answered::Texts(vec!["Kept".into()])), "same plan");
    let changed = first_title(&after, "/", &image);
    assert_ne!(changed, again, "the maximum changed");
}

/// A source whose answer holds a list of at most `{max}` tags.
const BOUNDED_ANSWER: &str = r##"shape Answer
  title: string
  tags: string[{max}]

source item() as shape Answer
  url "https://items.example/items"

component App
  resource answer = item() as shape Answer keep
  view
    text answer.title testId="title"
"##;

/// The key covers the answer's list maxima: `string[2]` changed to `string[3]` in the next
/// version is another declaration, though the kept answer fits both.
#[test]
fn an_answer_lists_maximum_changed_is_another_request() {
    let directory = tempfile::tempdir().unwrap();
    let version = |max: usize| {
        let at = directory.path().join(format!("max-{max}"));
        std::fs::create_dir(&at).unwrap();
        app(&at, &BOUNDED_ANSWER.replace("{max}", &max.to_string()))
    };
    let (before, after) = (version(2), version(3));
    let body = serde_json::json!({"title": "Kept", "tags": ["a"]});
    let image = kept(&before, "https://items.example/items", body);
    let again = first_title(&before, "/", &image);
    assert_eq!(again, Ok(Answered::Texts(vec!["Kept".into()])), "same plan");
    let changed = first_title(&after, "/", &image);
    assert_ne!(changed, again, "the maximum changed");
}

/// A request with no parameters, answering a record of one `string`.
const PINNED: &str = r##"shape Answer
  title: string

source item() as shape Answer
  url "https://items.example/items"

component App
  resource answer = item() as shape Answer keep
  view
    text answer.title testId="title"
"##;

/// SHA-256 (FIPS 180-4), the test's own: a dependency here would change what the interim's
/// example products link.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = (w[i - 16].wrapping_add(s0))
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let [a, b, c, d, e, f, g, hh] = v;
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = (hh.wrapping_add(s1).wrapping_add(ch))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            v = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
        }
        for (x, y) in h.iter_mut().zip(v) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (bytes, word) in out.chunks_mut(4).zip(h) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `key` is the lowercase hex SHA-256 of `canonical`, and why not.
fn digest_of(key: &str, canonical: &[u8]) -> Result<(), String> {
    let digest = hex(&sha256(canonical));
    let form = key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    match (form, key == digest) {
        (true, true) => Ok(()),
        (false, _) => Err(format!("{key} is not 64 lowercase hex characters")),
        (true, false) => Err(format!("{key} is not the digest {digest}")),
    }
}

/// The canonical bytes of `PINNED`'s request, as the key's digest reads them: the source's
/// declaration as lowered, the answer's type print (the record, then its `string` field) and
/// no argument.
fn pinned_request(source: &Path) -> Vec<u8> {
    use exact_plan::Value;
    let plan = contract::compile_path(source).unwrap();
    let row = &plan.resources[0];
    let fetch = plan.fetch_named("item").unwrap();
    let text = |s| Value::str(plan.str(s));
    let pairs = |range| {
        let parts = plan.fetch_parts(range);
        Value::list(
            parts
                .flat_map(|(n, v)| [Value::str(n), Value::str(v)])
                .collect(),
        )
    };
    let answer = plan.type_(row.ty);
    let title = plan.field(answer.fields.iter().next().unwrap());
    let string = plan.type_(title.ty);
    let kind = |t: &exact_plan::TypesRow| Value::Number(t.kind as u8 as f64);
    let (no_list, no_element, n) = (Value::Number(0.), Value::Bool(false), Value::Number);
    let types = vec![
        kind(answer),
        Value::str("Answer"),
        no_list.clone(),
        no_element.clone(),
        n(1.),
        Value::str("title"),
        kind(string),
        Value::str(plan.str(string.name)),
        no_list,
        no_element,
        n(0.),
    ];
    let declaration = Value::list(vec![
        text(row.source),
        text(fetch.method),
        text(fetch.url),
        text(fetch.origin),
        pairs(fetch.params),
        pairs(fetch.headers),
        text(fetch.body),
        text(fetch.document),
        text(fetch.pointer),
        Value::list(types),
        Value::list(vec![]),
    ]);
    let mut w = exact_plan::bytes::Writer::default();
    declaration.encode(&mut w);
    w.into_vec()
}

/// The key a kept entry is stored under is the lowercase hex SHA-256 of the request's
/// canonical bytes, so the image holds no argument; hex of the bytes themselves is refused.
#[test]
fn a_stored_key_is_the_hex_digest_of_the_request() {
    let directory = tempfile::tempdir().unwrap();
    let source = app(directory.path(), PINNED);
    let image = kept_at(&source, "/", "Kept");
    let stored = entries(&image);
    assert_eq!(stored.len(), 1);
    let mut r = exact_plan::bytes::Reader::new(&stored[0].1);
    let exact_plan::Value::List(key) = exact_plan::Value::decode(&mut r).unwrap() else {
        panic!("an entry begins with its key");
    };
    assert_eq!(key.len(), 1, "one key");
    let key = key[0].as_str().unwrap();
    // The digest is FIPS 180-4's on its examples.
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(hex(&sha256(b"abc")), abc);
    let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    let digest = "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
    assert_eq!(hex(&sha256(long)), digest);
    let canonical = pinned_request(&source);
    assert_eq!(digest_of(key, &canonical), Ok(()));
    // Seed: the canonical bytes hex-encoded without hashing.
    let refused = digest_of(&hex(&canonical), &canonical).unwrap_err();
    assert!(refused.contains("is not 64 lowercase hex"), "{refused}");
}

/// The Notes pair's drive (`tests/linking/kept.rs`), run here on the same engine: its check
/// reads the warm launch's first revision. A launch whose first revision shows the saved row
/// passes, and one whose first revision is the placeholder fails, though its second shows the
/// row.
#[allow(dead_code)]
mod pair {
    include!("fixtures/notes_pair.rs");
    include!("fixtures/notes_kept.rs");
    use super::{notes, reply, LIST};

    /// Why the drive refused a warm launch of `engine`, if it did.
    fn refuses(mut engine: impl ShownInputs) -> Option<String> {
        let drive = std::panic::AssertUnwindSafe(|| {
            drive(&mut engine, &mut Snapshot::default(), true);
        });
        let refused = std::panic::catch_unwind(drive).err()?;
        let why = (refused.downcast_ref::<String>().cloned())
            .or_else(|| refused.downcast_ref::<&str>().map(|s| s.to_string()));
        Some(why.unwrap_or_default())
    }

    fn titles() -> serde_json::Value {
        serde_json::json!([{"id": 1, "title": "One"}])
    }

    #[test]
    fn the_notes_pair_reads_the_first_revision() {
        let image = super::kept(&notes(), LIST, titles());
        let mut warm = Kept::new_kept(&notes(), 7).unwrap();
        warm.open_kept("/", &image).unwrap();
        assert_eq!(refuses(warm), None);
        let mut late = Late(Kept::new_kept(&notes(), 7).unwrap(), false);
        late.0.open_kept("/", &[]).unwrap();
        let why = refuses(late).expect("a placeholder first revision is refused");
        assert!(
            why.contains("the first revision shows the saved row"),
            "{why}"
        );
    }

    /// Seed: a launch whose first revision is the placeholder, and whose second, published
    /// once the first is acknowledged, shows the row: the list's reply lands then.
    struct Late(Kept, bool);

    impl Engine for Late {
        type Capability = <Kept as Engine>::Capability;
        fn info(c: &Self::Capability) -> CapabilityInfo {
            Kept::info(c)
        }
        fn post(&mut self, e: Event) -> Verdict {
            self.0.post(e)
        }
        fn run(&mut self) -> Verdict {
            self.0.run()
        }
        fn sync(&mut self, q: Question) -> Result<Answered, Verdict> {
            self.0.sync(q)
        }
        fn deliver(&mut self, c: &Self::Capability, r: Reply) -> Verdict {
            self.0.deliver(c, r)
        }
        fn take_work(&mut self) -> Vec<Work<Self::Capability>> {
            self.0.take_work()
        }
        fn take_cancelled(&mut self) -> Vec<Ticket> {
            self.0.take_cancelled()
        }
        fn resize(&mut self, v: Viewport) -> Verdict {
            self.0.resize(v)
        }
        fn acknowledge(&mut self, a: Acknowledgement) -> Verdict {
            let acknowledged = self.0.acknowledge(a);
            if !std::mem::replace(&mut self.1, true) {
                let work = self.0.take_work();
                let list = work.iter().find(|w| w.url == LIST).expect("asked");
                let landed = self.0.deliver(&list.capability, reply(titles()));
                assert_eq!(landed, Verdict::Accepted);
            }
            acknowledged
        }
        fn refuse(&mut self, a: Acknowledgement) -> Verdict {
            self.0.refuse(a)
        }
        fn take_revision(&mut self) -> Result<Option<Revision>, String> {
            self.0.take_revision()
        }
        fn open(&mut self, url: &str) -> Result<String, Refusal> {
            self.0.open(url)
        }
        fn url(&self) -> String {
            self.0.url()
        }
        fn turns(&self, from: u64) -> Vec<Turn> {
            self.0.turns(from)
        }
    }

    impl ShownInputs for Late {
        fn shown_identity(&mut self) -> ShownIdentity {
            self.0.shown_identity()
        }
        fn post_shown(
            &mut self,
            identity: ShownIdentity,
            revision: u64,
            generation: u32,
            input: impl Into<ShownInput>,
        ) -> Verdict {
            self.0.post_shown(identity, revision, generation, input)
        }
    }
}
