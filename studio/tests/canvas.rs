//! Where the web emitter stops on the canvas, and what the canvas it builds weighs (LLP 1172.020
//! E10; LLP 1177.010 W1, W2).
//!
//! `apps/studio/whole.contract` is the canvas as it should be written. The ladder builds it,
//! expects the emitter's first refusal, makes the cut that refusal asks for, and builds again,
//! until the source builds; what builds below every rung is `apps/studio/app.contract`. Each
//! rung is awaited: one the emitter now builds fails the check, naming the lines of
//! `whole.contract` to move into `app.contract`. A probe holds a feature that a rung's cut hides
//! and that builds today. The built canvas's release page is held to its row in
//! `web/ratchets/studio.toml`.
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A rung: what the canvas claims, the refusal that stops it, and the cut that steps past it.
/// The emitter gives one code to every refusal of a feature it cannot build, so a rung names
/// that code and a term the refusal's message carries, never its whole wording.
#[derive(Clone, Copy)]
struct Rung {
    claim: &'static str,
    code: &'static str,
    term: &'static str,
    cut: &'static [(&'static str, &'static str)],
}

/// The emitter's code for a feature it does not build.
const STATIC: &str = "web.static-required";

const LADDER: &[Rung] = &[];

/// A refusal retained to exercise the ladder even when the whole canvas builds.
const TIMER: Rung = Rung {
    claim: "a timer with a wait policy",
    code: STATIC,
    term: "wait",
    cut: &[("after(250, reread, wait=frame)", "after(250, reread)")],
};

/// A source being cut, and for each of its lines the line of the original it came from.
#[derive(Clone)]
struct Cut {
    text: String,
    origin: Vec<usize>,
}

impl Cut {
    fn new(text: String) -> Cut {
        let origin = (1..=text.split('\n').count()).collect();
        Cut { text, origin }
    }

    /// The rung's cuts made, and the original lines they touched; or what the rung must change.
    fn cut(&self, rung: &Rung) -> Result<(Cut, Vec<usize>), String> {
        let (mut next, mut touched) = (self.clone(), vec![]);
        for (from, to) in rung.cut {
            let hits: Vec<_> = next.text.match_indices(from).map(|(at, _)| at).collect();
            let [at] = hits.as_slice() else {
                return Err(format!(
                    "`{}`: its cut finds {} matches for {from:?}: restore its single anchor in whole.contract",
                    rung.claim, hits.len()
                ));
            };
            let at = *at;
            let first = next.text[..at].matches('\n').count();
            let (spans, makes) = (from.matches('\n').count(), to.matches('\n').count());
            let last = first + spans - usize::from(from.ends_with('\n'));
            touched.extend(&next.origin[first..=last.max(first)]);
            let kept = next.origin[first];
            next.origin
                .splice(first..=first + spans, std::iter::repeat_n(kept, makes + 1));
            next.text.replace_range(at..at + from.len(), to);
        }
        touched.sort_unstable();
        touched.dedup();
        Ok((next, touched))
    }
}

/// Lines as `line a` or `lines a–b, c`.
fn spans(lines: &[usize]) -> String {
    let mut out: Vec<(usize, usize)> = vec![];
    for &l in lines {
        match out.last_mut() {
            Some((_, b)) if *b + 1 == l => *b = l,
            _ => out.push((l, l)),
        }
    }
    let span = |&(a, b): &(usize, usize)| {
        if a == b {
            a.to_string()
        } else {
            format!("{a}–{b}")
        }
    };
    let one = matches!(out[..], [(a, b)] if a == b);
    format!(
        "line{} {}",
        if one { "" } else { "s" },
        out.iter().map(span).collect::<Vec<_>>().join(", ")
    )
}

/// A refusal's code and message.
#[derive(Debug, PartialEq)]
struct Refusal {
    code: String,
    message: String,
}

impl Refusal {
    fn of(&self, rung: &Rung) -> bool {
        self.code == rung.code && self.message.contains(rung.term)
    }
}

/// The release build of `source` as an app beside the canvas's manifest: its first refusal,
/// or its page.
fn build(source: &str) -> Result<String, Refusal> {
    static BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = BUILDS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("exact-canvas-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::copy(
        repo().join("apps/studio/app.json"),
        dir.join("app/app.json"),
    )
    .unwrap();
    std::fs::write(dir.join("app/app.contract"), source).unwrap();
    let options = exact_static_web::Build {
        app: dir.join("app"),
        out: dir.join("site"),
        development: false,
        fragment: None,
    };
    let built = exact_static_web::build(&options);
    let page = std::fs::read_to_string(dir.join("site/index.html"));
    let _ = std::fs::remove_dir_all(&dir);
    match built.findings.first() {
        Some(d) => Err(Refusal {
            code: d.id.clone(),
            message: d.message.clone(),
        }),
        None => Ok(page.unwrap()),
    }
}

fn source(file: &str) -> String {
    std::fs::read_to_string(repo().join("apps/studio").join(file)).unwrap()
}

/// What to do about each rung that did not refuse as recorded, climbing `rungs` from `start`;
/// and the source below them.
fn climb(start: String, rungs: &[Rung]) -> (Vec<String>, String) {
    let (mut at, mut wrong, mut unnamed) = (Cut::new(start), vec![], None);
    for (k, rung) in rungs.iter().enumerate() {
        let (below, lines) = match at.cut(rung) {
            Ok(cut) => cut,
            Err(e) => {
                wrong.push(e);
                continue;
            }
        };
        match build(&at.text) {
            Err(r) if r.of(rung) || unnamed.as_ref() == Some(&r) => {}
            // The emitter reaches a later rung, or builds: this rung's feature builds.
            Err(r) if !rungs[k + 1..].iter().any(|later| r.of(later)) => {
                if Err(&r) == build(&below.text).as_ref() {
                    wrong.push(format!(
                        "`{}: {}` is refused before `{}` and no rung names it: add a rung for it here",
                        r.code, r.message, rung.claim
                    ));
                    unnamed = Some(r);
                } else {
                    wrong.push(format!(
                        "`{}` is refused `{}: {}`: name that code and a term of its message in this rung",
                        rung.claim, r.code, r.message
                    ));
                }
            }
            _ => wrong.push(format!(
                "the emitter now builds `{}`: move whole.contract {} into app.contract and delete this rung",
                rung.claim,
                spans(&lines)
            )),
        }
        at = below;
    }
    (wrong, at.text)
}

/// A source's lines that are neither comments nor blank.
fn code(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"))
        .collect()
}

/// Where `app` departs from the canvas below every rung.
fn departs(floor: &str, app: &str) -> Option<String> {
    let (floor, app) = (code(floor), code(app));
    let at = floor
        .iter()
        .zip(&app)
        .position(|(f, a)| f != a)
        .unwrap_or(floor.len().min(app.len()));
    (floor.len() != app.len() || at < floor.len()).then(|| {
        format!(
            "app.contract is not whole.contract below every rung: at its code line {}, {:?} where the cut canvas has {:?}; make them equal",
            at + 1,
            app.get(at).unwrap_or(&"(end)"),
            floor.get(at).unwrap_or(&"(end)")
        )
    })
}

#[test]
fn the_whole_canvas_stops_where_the_emitter_does() {
    let (mut wrong, floor) = climb(source("whole.contract"), LADDER);
    if let Err(r) = build(&floor) {
        wrong.push(format!(
            "the canvas below every rung is refused `{}: {}`: add a rung for it",
            r.code, r.message
        ));
    }
    wrong.extend(departs(&floor, &source("app.contract")));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The page's and its script's bytes, raw and Brotli at quality 11, window 22.
fn weigh(page: &str) -> Vec<(&'static str, usize)> {
    let script: String = page
        .split("<script>")
        .skip(1)
        .map(|s| s.split_once("</script>").expect("closed inline script").0)
        .collect();
    let brotli = |bytes: &str| {
        use std::io::Write;
        let mut child = std::process::Command::new("bun")
            .args(["-e", "const {brotliCompressSync,constants}=require('node:zlib');console.log(brotliCompressSync(Buffer.from(await Bun.stdin.arrayBuffer()),{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length)"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("bun on PATH");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(bytes.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        String::from_utf8(out.stdout)
            .unwrap()
            .trim()
            .parse::<usize>()
            .unwrap()
    };
    vec![
        ("raw", page.len()),
        ("brotli", brotli(page)),
        ("script", script.len()),
        ("script_brotli", brotli(&script)),
    ]
}

/// Each count over its ceiling in `web/ratchets/studio.toml`'s `[studio]` row.
fn over(counts: &[(&str, usize)]) -> Vec<String> {
    let ratchets: toml::Value =
        toml::from_str(&std::fs::read_to_string(repo().join("web/ratchets/studio.toml")).unwrap())
            .unwrap();
    let row = &ratchets["studio"];
    let ceiling = |key: &str| row[key].as_integer().expect("a [studio] ceiling") as usize;
    counts
        .iter()
        .filter(|(key, count)| *count > ceiling(key))
        .map(|(key, count)| {
            format!(
                "studio.{key} = {count} > {}: growth needs a recorded reason",
                ceiling(key)
            )
        })
        .collect()
}

#[test]
fn the_canvas_page_holds_its_byte_ceiling() {
    let page = build(&source("app.contract")).expect("the canvas builds");
    let counts = weigh(&page);
    println!("{counts:?}");
    let over = over(&counts);
    assert!(over.is_empty(), "{}", over.join("\n"));
}

#[test]
fn seeded_canvas_byte_growth_is_refused() {
    use std::fmt::Write as _;
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

    let page = build(&source("app.contract")).expect("the canvas builds");
    let (head, script) = page
        .rsplit_once("<script>")
        .expect("the canvas has an activation script");
    let mut grown = format!("{head}<script>/*");
    // A short comment can fit below a raw ceiling and compress to fewer bytes.
    let hashes = BuildHasherDefault::<DefaultHasher>::default();
    for index in 0..2048 {
        write!(grown, "{:016x}", hashes.hash_one(index)).unwrap();
    }
    grown.push_str("*/");
    grown.push_str(script);
    let refusals = over(&weigh(&grown));
    println!("{}", refusals.join("\n"));
    assert_eq!(refusals.len(), 4, "every count exceeds its ceiling");
}

/// A rung whose feature builds is refused with the lines to move, one that misnames its refusal
/// with the refusal to name, and a refusal no rung names with where to add one.
#[test]
fn seeded_rungs_that_are_lifted_or_misnamed_are_refused() {
    let heading = Rung {
        claim: "the canvas has a heading",
        code: STATIC,
        term: "a heading",
        cut: &[("      h1 \"Exact Studio\"\n", "")],
    };
    let whole = source("whole.contract");
    let line = whole
        .lines()
        .position(|l| l == "      h1 \"Exact Studio\"")
        .unwrap()
        + 1;
    let (wrong, _) = climb(whole.clone(), &[heading]);
    assert_eq!(
        wrong,
        [format!(
            "the emitter now builds `the canvas has a heading`: move whole.contract line {line} into app.contract and delete this rung"
        )]
    );
    let grid = Rung {
        claim: "the cards are a grid",
        code: STATIC,
        term: "grid_template_columns",
        cut: &[
            ("      column display=\"grid\" grid-template-columns=\"repeat(auto-fill, minmax(16rem, 1fr))\" gap=12",
             "      row flex-wrap=\"wrap\" gap=12"),
            ("          column gap=4 testId", "          column gap=4 width=\"16rem\" testId"),
        ],
    };
    let lines = Cut::new(whole.clone()).cut(&grid).unwrap().1;
    let (wrong, _) = climb(whole.clone(), &[grid]);
    assert_eq!(wrong, [format!(
        "the emitter now builds `the cards are a grid`: move whole.contract {} into app.contract and delete this rung",
        spans(&lines)
    )]);
    let waiting = whole.replacen("after(250, reread)", "after(250, reread, wait=frame)", 1);
    assert_ne!(waiting, whole, "the seed changes the canvas");
    let misnamed = Rung {
        term: "a deadline",
        ..TIMER
    };
    let (wrong, _) = climb(waiting.clone(), &[misnamed]);
    assert_eq!(wrong.len(), 1);
    assert!(
        wrong[0].starts_with("`a timer with a wait policy` is refused `web.static-required: "),
        "{wrong:?}"
    );
    let (wrong, _) = climb(waiting, &[heading]);
    assert!(wrong[0].ends_with(
        "is refused before `the canvas has a heading` and no rung names it: add a rung for it here"
    ), "{wrong:?}");
}

/// A refusal reworded around its term still holds its rung; the same words under another code
/// do not.
#[test]
fn seeded_a_reworded_refusal_holds_its_rung_and_another_code_does_not() {
    let reworded = Refusal {
        code: STATIC.into(),
        message: "A timer wait policy needs a delivery".into(),
    };
    assert!(reworded.of(&TIMER));
    let other = Refusal {
        code: "web.input-invalid".into(),
        ..reworded
    };
    assert!(!other.of(&TIMER));
}

/// A built canvas that is not the whole one below every rung is refused at its first departure.
#[test]
fn seeded_a_built_canvas_that_departs_from_the_cut_one_is_refused() {
    let (_, floor) = climb(source("whole.contract"), LADDER);
    let app = source("app.contract");
    assert_eq!(departs(&floor, &app), None);
    let seeded = app.replacen(
        " grid-template-columns=\"repeat(auto-fill, minmax(16rem, 1fr))\"",
        "",
        1,
    );
    assert_ne!(seeded, app, "the seed changes the canvas");
    let found = departs(&floor, &seeded).expect("refused");
    assert!(found.contains("grid-template-columns"), "{found}");
}

#[test]
fn seeded_absent_and_repeated_rung_anchors_are_refused() {
    for (text, hits) in [
        ("no timer", 0),
        (
            "after(250, reread, wait=frame) after(250, reread, wait=frame)",
            2,
        ),
    ] {
        let refusal = Cut::new(text.into()).cut(&TIMER).err().expect("refused");
        assert!(
            refusal.contains(&format!("finds {hits} matches")),
            "{refusal}"
        );
    }
}
