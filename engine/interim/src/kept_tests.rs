//! `open_kept` answers as `open` answers (LLP 1162.000 D2): for every plan fixture the interim's
//! tests boot, with an empty image and with an image of that plan's kept names holding
//! arbitrary bytes, both boot or both refuse for the same reason. A plan that draws on a canvas
//! keeps nothing: it opens as `open` does whatever the image holds.
use super::*;
use exact_engine_api::KeptAnswers;

type Kept = Interim<KeptDeclared>;

/// A drawing plan with a declared resource that says `keep`, and its text-only twin, whose
/// request is the same and so whose kept image the drawing plan is handed.
#[cfg(exact_canvas_draw)]
const DRAWN: &str = r##"shape Count
  n: number

source count() as shape Count
  url "https://notes.example/count"

component App
  resource r = count() as shape Count keep
  view
    column
      text `${r.n}` testId="n"
      canvas surface=rectangle(2) width=20 height=10
"##;

/// The plans the interim's tests boot, by the path they boot from.
fn fixtures() -> Vec<(String, Compiled)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths: Vec<PathBuf> = ["notes", "hello", "apple-list", "web-fixture"]
        .iter()
        .map(|app| root.join("../../apps").join(app).join("app.contract"))
        .collect();
    paths.push(root.join("../api/tests/completions/drawing.contract"));
    let mut listed: Vec<PathBuf> = std::fs::read_dir(root.join("tests/fixtures"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "contract"))
        .collect();
    listed.sort();
    paths.extend(listed);
    let mut out: Vec<(String, Compiled)> = (paths.iter())
        .filter_map(|path| {
            let name = path
                .strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string();
            Compiled::new(path).ok().map(|app| (name, app))
        })
        .collect();
    #[cfg(exact_canvas_draw)]
    out.push(("drawn keep".into(), compiled(DRAWN)));
    out
}

#[cfg(any(exact_canvas_draw, debug_assertions))]
fn compiled(source: &str) -> Compiled {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("app.contract");
    std::fs::write(&path, source).unwrap();
    Compiled::new(&path).unwrap()
}

/// A fresh session over `app`, through the drawing engine when the plan draws on a canvas.
enum Session {
    Plain(Kept),
    #[cfg(exact_canvas_draw)]
    Drawn(Drawing<KeptDeclared>),
}

impl Session {
    fn new(app: &Compiled) -> Session {
        let plain = Kept::compiled_with_source(app, 7).unwrap();
        #[cfg(exact_canvas_draw)]
        if requires_draws(&plain.plan, &["rectangle"]) {
            let core = Calling::<KeptDeclared>::compiled(app, 7).unwrap();
            let incarnation = DrawSession::new(7).advance();
            return Session::Drawn(Drawing::new(core, incarnation, &["rectangle"], 2.).unwrap());
        }
        Session::Plain(plain)
    }

    fn core(&mut self) -> &mut Kept {
        match self {
            Session::Plain(engine) => engine,
            #[cfg(exact_canvas_draw)]
            Session::Drawn(engine) => engine,
        }
    }

    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        match self {
            Session::Plain(engine) => engine.open(url),
            #[cfg(exact_canvas_draw)]
            Session::Drawn(engine) => engine.open(url),
        }
    }
}

type OpenKept = fn(&mut Kept, &str, &[u8]) -> Result<String, Refusal>;

fn answer(result: Result<String, Refusal>) -> String {
    match result {
        Ok(url) => format!("opened {url}"),
        Err(r) => format!("refused {:?}: {} (fix: {})", r.reason, r.detail, r.fix),
    }
}

/// The promise, over every fixture and URL: what `open_kept` answers with an empty image and
/// with one of the plan's kept names holding arbitrary bytes, against what `open` answers.
/// Each disagreement is listed; `Ok` holds how many launches booted and how many refused.
fn answers_as_open(open_kept: OpenKept) -> Result<(usize, usize), Vec<String>> {
    let (mut failures, mut booted, mut refused) = (Vec::new(), 0, 0);
    for (name, app) in fixtures() {
        let names = exact_runner::kept_image_names(&Session::new(&app).core().plan);
        let arbitrary: Vec<(&str, &[u8])> = (names.iter())
            .map(|n| (n.as_str(), &b"\x00\xffnot an answer"[..]))
            .collect();
        let image = encode(arbitrary.into_iter());
        for url in ["/", "/notes/1", "/missing"] {
            let wanted = Session::new(&app).open(url);
            match &wanted {
                Ok(_) => booted += 1,
                Err(_) => refused += 1,
            }
            let wanted = answer(wanted);
            for (held, image) in [("empty", &[][..]), ("arbitrary", &image)] {
                let mut session = Session::new(&app);
                let got = answer(open_kept(session.core(), url, image));
                if got != wanted {
                    failures.push(format!(
                        "{name} at {url}, {held} image: open_kept {got}, open {wanted}"
                    ));
                }
            }
        }
    }
    failures
        .is_empty()
        .then_some((booted, refused))
        .ok_or(failures)
}

#[test]
fn open_kept_answers_as_open_for_every_fixture() {
    let (booted, refused) = answers_as_open(|e, url, image| e.open_kept(url, image)).unwrap();
    println!(
        "{} fixtures: {booted} launches booted, {refused} refused",
        fixtures().len()
    );
    // Every fixture boots at `/`; the routed ones refuse `/missing`.
    assert!(booted >= 15, "{booted} launches booted");
    assert!(refused >= 10, "{refused} launches refused");
}

/// Seed: the refusal a drawing plan's kept boot gave, put back; the check refuses it by name.
#[cfg(exact_canvas_draw)]
#[test]
fn the_check_refuses_a_kept_boot_that_refuses_a_drawing_plan() {
    let refused = answers_as_open(|e, url, image| {
        if e.draw_surfaces.is_some() {
            return Err(Refusal {
                reason: Reason::Table,
                detail: "a plan that draws on a canvas boots no kept image in this slice".into(),
                fix: "call open",
            });
        }
        e.open_kept(url, image)
    })
    .unwrap_err();
    assert!(
        refused
            .iter()
            .any(|f| f.starts_with("drawn keep at /, arbitrary")),
        "{refused:?}"
    );
    assert!(
        refused
            .iter()
            .any(|f| f.starts_with("drawn keep at /, empty")),
        "{refused:?}"
    );
}

#[cfg(exact_canvas_draw)]
mod drawn {
    use super::*;

    const COUNT: &str = "https://notes.example/count";

    fn reply(n: f64) -> Reply {
        Reply::Response {
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
            body: format!(r#"{{"n": {n}}}"#).into_bytes(),
        }
    }

    /// The image a session of the drawing plan's text-only twin gives once `n` lands.
    fn twin_image(n: f64) -> Vec<u8> {
        let twin = DRAWN.replace("      canvas surface=rectangle(2) width=20 height=10\n", "");
        assert_ne!(twin, DRAWN, "the canvas line is in the drawing plan");
        let mut a = Kept::compiled_with_source(&compiled(&twin), 7).unwrap();
        a.open_kept("/", &[]).unwrap();
        a.take_revision().unwrap();
        let work = a.take_work();
        let at = work.iter().position(|w| w.url == COUNT).expect("asked");
        assert_eq!(a.deliver(&work[at].capability, reply(n)), Verdict::Accepted);
        let image = a.take_kept().expect("the twin keeps its answer");
        let mut b = Kept::compiled_with_source(&compiled(&twin), 7).unwrap();
        b.open_kept("/", &image).unwrap();
        let Ok(Answered::Node(Some(node))) = b.sync(Question::Find {
            test_id: "n".into(),
        }) else {
            panic!("the twin's count");
        };
        let shown = b.sync(Question::Text { node });
        assert_eq!(
            shown,
            Ok(Answered::Texts(vec![n.to_string()])),
            "a good image"
        );
        image
    }

    fn drawing<S: Answering>() -> Drawing<S> {
        let core = Calling::<S>::compiled(&compiled(DRAWN), 7).unwrap();
        Drawing::new(core, DrawSession::new(7).advance(), &["rectangle"], 2.).unwrap()
    }

    /// The published state after the boot and after `n` lands: each canvas revision's scene and
    /// drawings, the draws due, and the shown text.
    fn published<S: Answering>(engine: &mut Drawing<S>, n: f64) -> Vec<String> {
        let mut seen = Vec::new();
        let present = |engine: &mut Drawing<S>, seen: &mut Vec<String>| {
            if let Some(p) = engine.take_canvas_revision().unwrap() {
                seen.push(format!("{:?} {:?}", p.scene, p.drawings));
                assert_eq!(
                    engine.acknowledge_canvas(&p.acknowledgement),
                    Verdict::Accepted
                );
            }
            let draws = engine.take_draws().unwrap();
            seen.push(format!(
                "{:?}",
                draws.iter().map(|d| &d.args).collect::<Vec<_>>()
            ));
            let node = engine.sync(Question::Find {
                test_id: "n".into(),
            });
            let Ok(Answered::Node(Some(node))) = node else {
                panic!("the count's text: {node:?}");
            };
            seen.push(format!("{:?}", engine.sync(Question::Text { node })));
        };
        present(engine, &mut seen);
        let work = engine.take_work();
        let at = work.iter().position(|w| w.url == COUNT).expect("asked");
        assert_eq!(
            engine.deliver(&work[at].capability, reply(n)),
            Verdict::Accepted
        );
        present(engine, &mut seen);
        seen
    }

    /// The reproduction: `open` boots the drawing plan, and `open_kept` boots it with an empty
    /// image and with a good one.
    #[test]
    fn open_kept_boots_a_drawing_plan_that_open_boots() {
        let image = twin_image(5.);
        assert_eq!(drawing::<KeptDeclared>().open("/"), Ok("/".into()));
        assert_eq!(
            drawing::<KeptDeclared>().open_kept("/", &[]),
            Ok("/".into())
        );
        assert_eq!(
            drawing::<KeptDeclared>().open_kept("/", &image),
            Ok("/".into())
        );
    }

    type Boot = fn(&mut Drawing<KeptDeclared>, &[u8]) -> Result<String, Refusal>;

    /// The check: opened by `boot` with an empty image and with a good one, the drawing plan
    /// reaches the state `open` reaches once the reply lands, its journal says once that it
    /// kept nothing when the image was not empty, and `take_kept` gives no image.
    fn keeps_nothing(boot: Boot) -> Result<(), String> {
        let image = twin_image(5.);
        let mut a = drawing::<Declared>();
        a.open("/").unwrap();
        let wanted = published(&mut a, 9.);
        for given in [&[][..], &image] {
            let mut b = drawing::<KeptDeclared>();
            boot(&mut b, given).map_err(|r| format!("{r:?}"))?;
            let at = format!("with an image of {} bytes", given.len());
            if published(&mut b, 9.) != wanted {
                return Err(format!("{at}, the published state is not open's"));
            }
            if let Some(kept) = b.take_kept() {
                return Err(format!("{at}, take_kept gave {} bytes", kept.len()));
            }
            if b.runner.as_ref().unwrap().kept_entries().count() != 0 {
                return Err(format!("{at}, the store holds a kept entry"));
            }
            let lines = (b.journal_lines().iter())
                .filter(|l| l.contains("draws on a canvas keeps nothing"))
                .count();
            if lines != usize::from(!given.is_empty()) {
                return Err(format!("{at}, {lines} journal lines"));
            }
        }
        Ok(())
    }

    #[test]
    fn a_drawing_plan_keeps_nothing_and_reaches_what_open_reaches() {
        keeps_nothing(|b, image| b.open_kept("/", image)).unwrap();
    }

    /// Seed: a boot that leaves the source keeping (as `open` does) gives an image, and the
    /// check refuses it.
    #[test]
    fn the_check_refuses_a_drawing_plan_that_keeps_its_answer() {
        let refused = keeps_nothing(|b, _| b.open("/")).unwrap_err();
        assert!(refused.contains("take_kept gave"), "{refused}");
    }
}

/// The cost law of a launch with a kept image (LLP 1177.010 W10). Workload: `n` notes in the
/// Notes image's `list` entry. Counted work, from the session the launch leaves: its turns, the
/// kernel's commits (its epoch), the kept entries seeded into the store, the store's device
/// reads and the store writes left for the host. Bound, the same at every `n`: an image the
/// boot accepts is one turn, one commit, its one entry seeded, no store read and no write; an
/// image that makes the boot refuse is two turns (the refused boot and the boot from nothing),
/// one commit of the runner that stands, no entry, no read, and one write a forgotten entry.
/// The counts are development-only, so the law is checked where they are.
#[cfg(debug_assertions)]
mod first_frame {
    use super::*;

    /// What one launch did, counted across every boot it made: the image reads, the seeds and
    /// the store's device reads are the kept path's own counts, which the boot that replaces
    /// a refused one shares with it, so the work of a runner a refused boot discards counts.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Launch {
        turns: u64,
        commits: u64,
        images: usize,
        seeds: usize,
        reads: usize,
        writes: usize,
    }

    type Boot = fn(&mut Kept, &[u8]) -> Result<String, Refusal>;

    fn notes() -> Compiled {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        Compiled::new(&root.join("../../apps/notes/app.contract")).unwrap()
    }

    /// The image a Notes session gives once a list of `n` notes lands.
    fn image(app: &Compiled, n: usize) -> Vec<u8> {
        let mut a = Kept::compiled_with_source(app, 7).unwrap();
        a.open_kept("/", &[]).unwrap();
        let notes: Vec<String> = (1..=n)
            .map(|i| format!(r#"{{"id": {i}, "title": "Note {i}"}}"#))
            .collect();
        let reply = Reply::Response {
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
            body: format!("[{}]", notes.join(",")).into_bytes(),
        };
        let work = a.take_work();
        let list = work.iter().find(|w| w.url.ends_with("/notes")).unwrap();
        assert_eq!(a.deliver(&list.capability, reply), Verdict::Accepted);
        a.take_kept().expect("the list was kept")
    }

    fn launch(app: &Compiled, image: &[u8], boot: Boot) -> Result<Launch, String> {
        let mut e = Kept::compiled_with_source(app, 7).unwrap();
        boot(&mut e, image).map_err(|r| format!("{r:?}"))?;
        let turns = e.next_turn_index();
        let runner = e.runner.as_mut().ok_or("no runner")?;
        let counts = runner.data().counts.clone();
        Ok(Launch {
            turns,
            commits: runner.kernel().epoch(),
            images: counts.images.get(),
            seeds: counts.seeds.get(),
            reads: counts.reads.load(std::sync::atomic::Ordering::Relaxed),
            writes: runner.take_store_writes().len(),
        })
    }

    /// Each launch over its bound, by case: what it did (or why it did not open) and the bound.
    type Over = Vec<(String, Result<Launch, String>, Launch)>;

    /// Every launch against its bound, at 8 and 64 notes and with an image whose boot is
    /// refused: each excess is listed.
    fn within_bound(boot: Boot) -> Result<Vec<Launch>, Over> {
        let (app, mut seen, mut over) = (notes(), Vec::new(), Vec::new());
        let bound = Launch {
            turns: 1,
            commits: 1,
            images: 1,
            seeds: 1,
            reads: 0,
            writes: 0,
        };
        for n in [8, 64] {
            match launch(&app, &image(&app, n), boot) {
                Ok(l) if l == bound => seen.push(l),
                got => over.push((format!("{n} notes"), got, bound)),
            }
        }
        let refused = compiled(&SCALED.replace("{k}", "1"));
        let kept = compiled(&SCALED.replace("{k}", "2"));
        let mut a = Kept::compiled_with_source(&kept, 7).unwrap();
        a.open_kept("/", &[]).unwrap();
        let work = a.take_work();
        let reply = Reply::Response {
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
            body: br#"{"n": 1}"#.to_vec(),
        };
        assert_eq!(a.deliver(&work[0].capability, reply), Verdict::Accepted);
        let image = a.take_kept().unwrap();
        // The image read and the seed are the refused boot's, whose runner is discarded; the
        // boot that replaces it reads no image and writes the image's entries away.
        let bound = Launch {
            turns: 2,
            writes: 1,
            ..bound
        };
        match launch(&refused, &image, boot) {
            Ok(l) if l == bound => seen.push(l),
            got => over.push(("a refused image".into(), got, bound)),
        }
        over.is_empty().then_some(seen).ok_or(over)
    }

    /// A plan whose derive divides by a kept number: kept at `{k}` 2, it refuses at 1.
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

    /// Whether every case went over its bound by `excess` alone, which says each case's.
    fn over_by(over: &Over, excess: fn(&str, Launch) -> Launch) -> bool {
        let named: Vec<&str> = over.iter().map(|(case, ..)| case.as_str()).collect();
        named == ["8 notes", "64 notes", "a refused image"]
            && (over.iter()).all(|(case, got, bound)| got.as_ref() == Ok(&excess(case, *bound)))
    }

    #[test]
    fn a_kept_launch_commits_once_and_reads_and_writes_nothing_at_8_and_64_notes() {
        let seen = within_bound(|e, image| e.open_kept("/", image)).unwrap();
        println!("{seen:?}");
    }

    /// Seed: every launch boots a second time from nothing after the image's boot, as the
    /// refused image's fallback does. The check refuses it by one turn at each size, and the
    /// refused image's launch by one turn and the write its discarded fallback made.
    #[test]
    fn the_cost_check_refuses_a_launch_that_boots_twice() {
        let over = within_bound(|e, image| {
            e.open_kept("/", image)?;
            let again = e.runner.as_mut().unwrap().data().fallback();
            e.runner = None;
            e.boot_kept("/", again)
        })
        .unwrap_err();
        let turn = |case: &str, l: Launch| Launch {
            turns: l.turns + 1,
            writes: if case == "a refused image" {
                0
            } else {
                l.writes
            },
            ..l
        };
        assert!(over_by(&over, turn), "{over:#?}");
    }

    /// Seed: the image's boot seeds each entry twice under its name, as `open_kept` would with
    /// an image naming it twice. The store holds it once; the check refuses it by one seed in
    /// every case, the refused image's too, whose runner is discarded.
    #[test]
    fn the_cost_check_refuses_an_entry_seeded_twice() {
        let over = within_bound(|e, image| {
            let names = exact_runner::kept_image_names(&e.plan);
            let entries = decode(image, &names).unwrap();
            let twice = entries.iter().chain(&entries).cloned().collect();
            let source = KeptDeclared::holding(twice);
            let fallback = source.fallback();
            match e.boot_kept("/", source) {
                Err(_) if e.runner.is_none() => {
                    e.at.refusal = None;
                    let opened = e.boot_kept("/", fallback)?;
                    e.runner.as_mut().unwrap().forget_refused_image(&names);
                    Ok(opened)
                }
                opened => opened,
            }
        })
        .unwrap_err();
        let seed = |_: &str, l: Launch| Launch {
            seeds: l.seeds + 1,
            ..l
        };
        assert!(over_by(&over, seed), "{over:#?}");
    }

    /// Seed: the launch observes the device once more after its boot. The check refuses it
    /// by one read at each size.
    #[test]
    fn the_cost_check_refuses_a_launch_that_reads_the_device() {
        let over = within_bound(|e, image| {
            let opened = e.open_kept("/", image)?;
            e.runner.as_ref().unwrap().store().observe_external_read();
            Ok(opened)
        })
        .unwrap_err();
        let read = |_: &str, l: Launch| Launch {
            reads: l.reads + 1,
            ..l
        };
        assert!(over_by(&over, read), "{over:#?}");
    }
}
