//! The phone's launch command as a person runs it, on no phone: the whole of what each run
//! prints, with a stand-in for `xcrun` in its place. Nothing printed names the phone or
//! repeats an argument.
#![cfg(target_os = "macos")]
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

const PHONE: &str = "0000FFFF-000000000000FFFF";
const NAME: &str = "a phone of mine";
const CORE: &str = "org.example.core";
const SEED: &str = "org.example.seed";
const GOOD: [&str; 5] = ["launch", "device", "core", CORE, SEED];
const USAGE: &str =
    "the core pair's command on a phone is launch device core <core-identifier> <core-seed-identifier>";
const REFUSED: &str = "the phone refused the launch, or the app ended before its mark; unlock the phone, check the cable and that both products are installed";
const FAILED: &str =
    "a launch ended with an error after its mark, so its round is refused; run the reading again";

/// A directory of one test's, removed with it.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let place =
            std::env::temp_dir().join(format!("exact-launch-{name}-{}", std::process::id()));
        fs::create_dir_all(&place).unwrap();
        Self(place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What the stand-in does in place of a launch, told the launch's number `n`, the product it
/// was asked for as `product` and the launch's name as `launch`. `mark` prints a mark of the
/// two, 20 s after the last launch's.
const STAND_IN: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
n=$(($(cat count 2>/dev/null || echo 0) + 1)); echo $n > count
case "$9" in *.core) product=core;; *) product=core-seed;; esac
launch="${12}"
ms=100
mark() {
  start=$((1000 + 20 * n))
  echo "exact-launch-mark {\"launch\":\"$launch\",\"launchProxyMs\":$ms,\"presentTargetUnix\":$start.$ms,\"processStartUnix\":$start,\"product\":\"$product\"}"
}
echo "$*" >> asked
"#;

/// Runs the command and returns its exit code, its envelope and its lines.
fn run(args: &[&str], phone: Option<&str>, body: &str) -> (i32, Value, String) {
    let place = Place::new(&format!("{:x}", fingerprint(&(args, phone, body))));
    let xcrun = place.0.join("xcrun");
    fs::write(&xcrun, format!("{STAND_IN}{body}\n")).unwrap();
    fs::set_permissions(&xcrun, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_exact-apple-tool"));
    command
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", place.0.display()))
        .env_remove("EXACT_PHONE");
    if let Some(phone) = phone {
        command.env("EXACT_PHONE", phone);
    }
    let output = command.output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    for held in [PHONE, NAME] {
        assert!(!stdout.contains(held) && !stderr.contains(held), "{args:?}");
    }
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let mut envelope: Value = serde_json::from_str(&stdout).unwrap();
    assert!(envelope["receipt"]["elapsed_ms"].take().is_u64());
    (output.status.code().unwrap(), envelope, stderr)
}

fn fingerprint(of: &impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

fn template(verb: &str) -> Vec<&str> {
    let mut words = vec!["cargo", "run", "--quiet", "-p", "exact-apple-tool", "--"];
    words.extend([verb, "device", "core"]);
    words.extend(match verb {
        "stage" => &["<directory>"][..],
        _ => &["<core-identifier>", "<core-seed-identifier>"],
    });
    words
}

/// The whole envelope of a refusal of `verb`.
fn refusal(verb: &str, class: &str, id: &str, message: &str) -> Value {
    let (code, lost, fix) = match class {
        "usage" => (2, "Nothing ran.", "Correct the command and run it again"),
        "environment" => (
            3,
            "The operation could not run on this machine.",
            "Install what the message names and run the operation again",
        ),
        _ => (
            4,
            "The operation stopped on a defect in the tool or its sources.",
            "Report the defect with this command and its envelope",
        ),
    };
    let argv = template(verb);
    json!({
        "envelope": 1, "verb": verb, "verdict": class, "exit_code": code, "result": null,
        "findings": [{"id": id, "class": class, "severity": "error", "message": message,
            "range": null, "lost": lost, "expected": null, "actual": null, "related": [],
            "host_fact": null, "consequences": [], "doc": format!("diag/REFERENCE.md#{id}"),
            "fixes": [{"title": fix, "applicability": "none",
                "action": {"kind": "command", "argv": argv}}]}],
        "next": [{"argv": argv, "why": fix, "applicability": "none"}],
        "artifacts": [],
        "receipt": {"tool": "exact-apple-tool", "version": env!("CARGO_PKG_VERSION"),
            "argv": argv, "input": {"host": "ios"}, "elapsed_ms": null},
    })
}

/// A phone's name typed in any position, too few arguments or too many, one identifier for
/// both products, a path in an identifier's place, and no phone named or one named by its
/// name: the whole output of each is its template's.
#[test]
fn a_refused_command_prints_its_template_and_no_argument() {
    const MISSING: &str = "cli.missing-argument";
    const UNEXPECTED: &str = "cli.unexpected-argument";
    const PAIR: &str =
        "the two products are two bundle identifiers; name the core's, then the core-seed's";
    const UNNAMED: &str =
        "EXACT_PHONE names no phone; set it to the phone's identifier, and not to its name or serial";
    for (args, id, message) in [
        (&["launch"][..], MISSING, USAGE),
        (&["launch", NAME, "core"], MISSING, USAGE),
        (&["launch", PHONE, "core", CORE, SEED], UNEXPECTED, USAGE),
        (&["launch", NAME, "core", CORE, SEED], UNEXPECTED, USAGE),
        (&["launch", "device", NAME, CORE, SEED], UNEXPECTED, USAGE),
        (&[NAME, "launch", "device", "core", CORE], UNEXPECTED, USAGE),
        (
            &["launch", "device", "core", CORE, SEED, NAME],
            UNEXPECTED,
            USAGE,
        ),
        (&["launch", "device", "core", CORE, NAME], UNEXPECTED, PAIR),
        (&["launch", "device", "core", PHONE, SEED], UNEXPECTED, PAIR),
        (&["launch", "device", "core", CORE, CORE], UNEXPECTED, PAIR),
        (
            &["launch", "device", "core", "/a/path.app", SEED],
            UNEXPECTED,
            PAIR,
        ),
    ] {
        let expected = refusal("launch", "usage", id, message);
        assert_eq!(
            run(args, Some(PHONE), "exit 9"),
            (2, expected, String::new()),
            "{args:?}"
        );
    }
    for phone in [None, Some(NAME), Some("")] {
        let expected = refusal("launch", "environment", "apple.environment", UNNAMED);
        assert_eq!(
            run(&GOOD, phone, "exit 9"),
            (3, expected, String::new()),
            "{phone:?}"
        );
    }
}

/// Every refusal of a launch the phone was asked for. Each stand-in refuses the third launch
/// as named and answers the others well; what it says of the phone is printed nowhere.
#[test]
fn a_refused_launch_prints_one_refusal_and_nothing_the_phone_said() {
    for (third, message) in [
        ("echo \"$6 'a phone of mine' is locked\" >&2; exit 1", REFUSED),
        ("exit 0", REFUSED),
        ("mark; exit 5", FAILED),
        (
            "mark | cut -c1-60",
            "the console cut a launch mark; run the reading again",
        ),
        (
            "launch=core-cold-1; mark",
            "the console carried the mark of another launch; run the reading again",
        ),
        (
            "mark | tr -d '\\n'",
            "the console cut a launch mark; run the reading again",
        ),
        (
            "mark; launch=core-cold-1; mark",
            "the console carried the mark of another launch; run the reading again",
        ),
        (
            "mark; mark >&2",
            "the console carried more than one launch mark; run the reading again",
        ),
        (
            "product='a phone of mine'; mark",
            "core of round 1 reported a product that is not its own; the two identifiers are in the other order, or one is not a product of the pair",
        ),
        (
            "mark | sed s/launchProxyMs/launchProxy/",
            "the launch mark has no launchProxyMs",
        ),
        (
            "mark | sed 's/Ms\":100/Ms\":101/'",
            "the launch mark's difference is not its two times'",
        ),
        (
            "n=1; mark",
            "core of round 1 is not process-cold: its process began before the last launch's mark; run the reading again",
        ),
    ] {
        let body = format!("if [ $n = 3 ]; then {third}\nelse mark; fi");
        let (code, envelope, lines) = run(&GOOD, Some(PHONE), &body);
        let (class, id, exit) = match message.contains("launch mark's") || message.contains("has no") {
            true => ("internal", "cli.internal", 4),
            false => ("environment", "apple.environment", 3),
        };
        let expected = refusal("launch", class, id, message);
        assert_eq!((code, envelope, lines), (exit, expected, String::new()), "{third}");
    }
}

/// A console recorded in one reading and played to the next, products, order and times all
/// as the schedule has them.
#[test]
fn a_recorded_console_is_no_reading() {
    let recording = Place::new("recording");
    let file = recording.0.join("console");
    let keep = format!("mark | tee -a '{}'", file.display());
    assert_eq!(run(&GOOD, Some(PHONE), &keep).0, 0);
    let play = format!("sed -n ${{n}}p '{}'", file.display());
    let (code, envelope, _) = run(&GOOD, Some(PHONE), &play);
    let expected = refusal(
        "launch",
        "environment",
        "apple.environment",
        "the console carried the mark of another launch; run the reading again",
    );
    assert_eq!((code, envelope), (3, expected));
}

/// What the timings make of the reading's result, in the words a person reads.
fn judged(slower: bool, body: &str) -> (Value, Vec<String>) {
    let (code, mut envelope, lines) = run(&GOOD, Some(PHONE), body);
    assert_eq!(code, i32::from(slower), "{envelope:#}");
    let load = envelope["result"]["hostLoadAverage"].take();
    assert_eq!(load.as_array().unwrap().len(), 3);
    let said = envelope["result"]["lines"].take();
    let said: Vec<String> = serde_json::from_value(said).unwrap();
    assert_eq!(lines, said.join("\n") + "\n");
    assert!(said[0].starts_with("host load average "), "{}", said[0]);
    (envelope, said[1..].to_vec())
}

/// A whole good run, and a slow one, whose rerun is the command with its two placeholders.
#[test]
fn a_reading_prints_its_rounds_and_a_slow_one_the_command_that_parses() {
    let slow = "[ $product = core ] && ms=150";
    for slower in [false, true] {
        let body = format!("{}\nmark", if slower { slow } else { "" });
        let (envelope, said) = judged(slower, &body);
        let core = if slower { 150. } else { 100. };
        let difference = core - 100.;
        let mut expected: Vec<String> = (1..=10)
            .map(|n| format!("round {n}: core {core:.3} ms, core-seed 100.000 ms, difference {difference:.3} ms"))
            .collect();
        expected.push(format!("core: median {core:.3} ms, spread 0.000 ms"));
        expected.push("core-seed: median 100.000 ms, spread 0.000 ms".into());
        expected.push(format!(
            "paired difference, core minus core-seed: median {difference:.3} ms, spread 0.000 ms"
        ));
        let judgement = match slower {
            false => "the core launches no later than the pairs scatter",
            true => "the core launches 50 ms later at the median of pairs spread 0 ms",
        };
        expected.push(judgement.into());
        assert_eq!(said, expected);
        let argv = template("launch");
        assert_eq!(envelope["receipt"]["argv"], json!(argv));
        let findings = envelope["findings"].as_array().unwrap();
        assert_eq!(findings.len(), usize::from(slower));
        if slower {
            assert_eq!(findings[0]["message"], judgement);
            assert_eq!(envelope["next"][0]["argv"], json!(argv));
            // With its placeholders filled in, the line is a command that runs.
            let rerun: Vec<&str> = argv[6..]
                .iter()
                .map(|word| match *word {
                    "<core-identifier>" => CORE,
                    "<core-seed-identifier>" => SEED,
                    word => word,
                })
                .collect();
            assert_eq!(run(&rerun, Some(PHONE), "mark").0, 0);
        } else {
            assert_eq!(envelope["next"], json!([]));
        }
    }
}

/// Staging in a place it may not: refused by its template before anything is built.
#[test]
fn a_refused_staging_prints_its_template_and_no_argument() {
    let place = Place::new("staging");
    let inside = place.0.join("Hello.app/new");
    fs::create_dir_all(inside.parent().unwrap()).unwrap();
    fs::write(place.0.join("held"), "").unwrap();
    let text = |path: &Path| path.to_str().unwrap().to_owned();
    const FORM: &str = "the core pair's command on a phone is stage device core <directory>";
    let outside = "name an empty or new directory outside every application bundle";
    for (args, id, message) in [
        (
            &["stage", "device", "core"][..],
            "cli.missing-argument",
            FORM.to_owned(),
        ),
        (
            &["stage", NAME, "core", "out"],
            "cli.unexpected-argument",
            FORM.to_owned(),
        ),
        (
            &["stage", "device", "core", &text(&inside)],
            "cli.unexpected-argument",
            format!("the staging directory is inside an application bundle; {outside}"),
        ),
        (
            &["stage", "device", "core", &text(&place.0)],
            "cli.unexpected-argument",
            format!("the staging directory holds something; {outside}"),
        ),
    ] {
        let expected = refusal("stage", "usage", id, &message);
        assert_eq!(
            run(args, None, "exit 9"),
            (2, expected, String::new()),
            "{args:?}"
        );
    }
    assert_eq!(fs::read_dir(inside.parent().unwrap()).unwrap().count(), 0);
}

/// The observed build's own report, run on this machine: a mark is one whole line and ends
/// the app well; a refused, an empty and an unapplied first revision, and one whose text is
/// in no window, has no area or is not inside the window, print none and end it with an
/// error. Each seed drops one of those rules.
#[test]
fn a_session_that_presented_nothing_reports_no_mark() {
    let place = Place::new("report");
    let source =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../swift/LaunchMark.swift"))
            .unwrap();
    let main = r#"
import CoreGraphics
import Foundation
// What the report reads of UIKit, doubled for a machine with no window.
class UIView {
  var bounds = CGRect.zero, origin = CGPoint.zero
  var window: UIWindow?
  func convert(_ rect: CGRect, to view: UIView?) -> CGRect {
    rect.offsetBy(dx: origin.x, dy: origin.y)
  }
}
final class UIWindow: UIView {}
final class UILabel: UIView { var text: String? }
// What it reads of the host.
struct Header { var revision: UInt64 = 0 }
struct Snapshot { var header = Header() }
final class Session {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var failure: String?
}
final class ScreenController {
  var sessions: [Session] = []
  var observer: FrameObserver?
}
final class FrameObserver {
  weak var controller: ScreenController?
  var proxy: [String: Any] = [:]
  init(controller: ScreenController) { self.controller = controller }
  func start() {}
}
func argument(_ name: String) -> String? { nil }
let window = UIWindow()
window.bounds = CGRect(x: 0, y: 0, width: 402, height: 874)
func label(_ text: String, _ frame: CGRect = CGRect(x: 0, y: 62, width: 402, height: 21))
  -> UILabel
{
  let label = UILabel()
  label.text = text
  label.origin = frame.origin
  label.bounds = CGRect(origin: .zero, size: frame.size)
  label.window = window
  return label
}
let hello = label("Hello world"), detached = label("Hello world")
detached.window = nil
func at(_ x: Double, _ y: Double, _ width: Double, _ height: Double) -> [UIView] {
  [label("Hello world", CGRect(x: x, y: y, width: width, height: height))]
}
let cases: [String: (UInt64, [UIView], Bool)] = [
  "good": (1, [label(""), hello], false), "refused": (1, [hello], true),
  "empty": (1, [label("")], false), "bare": (1, [UIView()], false),
  "unapplied": (0, [hello], false), "detached": (1, [label(""), detached], false),
  "narrow": (1, at(0, 62, 0, 21), false), "flat": (1, at(0, 62, 402, 0), false),
  "outside": (1, at(0, 900, 402, 21), false), "cut-off": (1, at(0, 860, 402, 21), false),
]
let (revision, views, refused) = cases[CommandLine.arguments[1]]!
let presents = LaunchMark.presents(revision: revision, views: views, refused: refused)
exit(LaunchMark.report(presents ? ["launch": "core-cold-3/a"] : nil, on: .standardOutput))
"#;
    const CASES: [&str; 10] = [
        "good",
        "refused",
        "empty",
        "bare",
        "unapplied",
        "detached",
        "narrow",
        "flat",
        "outside",
        "cut-off",
    ];
    let reports = |name: &str, source: &str| -> Vec<(&'static str, i32, String)> {
        let of = place.0.join(name);
        fs::create_dir_all(&of).unwrap();
        let doubled = source.replace("import UIKit", "import CoreGraphics\nimport Foundation");
        fs::write(of.join("LaunchMark.swift"), doubled).unwrap();
        fs::write(of.join("main.swift"), main).unwrap();
        let built = Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "swiftc",
                "main.swift",
                "LaunchMark.swift",
                "-o",
                "report",
            ])
            .current_dir(&of)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        CASES
            .map(|case| {
                let ran = Command::new(of.join("report")).arg(case).output().unwrap();
                let said = String::from_utf8(ran.stdout).unwrap();
                (case, ran.status.code().unwrap(), said)
            })
            .into()
    };
    let expected: Vec<_> = CASES
        .map(|case| match case {
            "good" => (
                case,
                0,
                "exact-launch-mark {\"launch\":\"core-cold-3/a\"}\n".to_owned(),
            ),
            _ => (case, 1, String::new()),
        })
        .into();
    assert_eq!(reports("as-written", &source), expected);
    for (name, rule, seed) in [
        ("unapplied", "revision > 0 && ", ""),
        ("refused", "!refused && ", ""),
        ("empty", ", !text.isEmpty", ""),
        ("bare", " && views.contains(where: shows)", ""),
        (
            "detached",
            "let window = label.window",
            "let window = label.window ?? hello.window",
        ),
        ("area", "!frame.isEmpty && ", ""),
        ("outside", " && window.bounds.contains(frame)", ""),
        (
            "status",
            "guard let mark else { return EXIT_FAILURE }",
            "guard let mark else { return EXIT_SUCCESS }",
        ),
        ("line", " + Data(\"\\n\".utf8)", ""),
    ] {
        assert!(source.contains(rule), "{rule}");
        let seeded = reports(name, &source.replace(rule, seed));
        assert_ne!(seeded, expected, "{name}");
    }
}
