use super::*;
use std::os::unix::fs::PermissionsExt;

/// What an observed build prints: recorded from the observed core product in a simulator,
/// launched as `simctl launch --console` with `--launch-mark core-cold-3`.
const CONSOLE: &str = include_str!("../tests/fixtures/launch-console.txt");

fn mark(product: &str, launch: &str, start: f64, ms: f64) -> Mark {
    Mark {
        product: product.into(),
        launch: launch.into(),
        process_start: start,
        present_target: start + ms / 1000.,
        ms,
    }
}

/// A reading's launches with these times, each process starting after the last one's mark.
fn launches(ms: impl Fn(usize, Arm) -> f64) -> Vec<Launch> {
    let mut at = 1_000.;
    schedule()
        .into_iter()
        .map(|(round, arm)| {
            at += 20.;
            let asked = format!("{}-cold-{round}-a", arm.name());
            let mark = mark(arm.product(), &asked, at, ms(round, arm));
            Launch {
                round,
                arm,
                asked,
                mark,
            }
        })
        .collect()
}

/// A recorded launch's mark, as the launch asked for under `name` would carry it.
fn answering(name: &str, launch: &Launch) -> Mark {
    Mark {
        launch: name.into(),
        ..launch.mark.clone()
    }
}

fn refusal<T: std::fmt::Debug>(result: Result<T>) -> String {
    String::from(result.unwrap_err())
}

#[test]
fn a_reading_is_ten_pairs_in_alternating_order_after_one_discarded_pair() {
    let order = schedule();
    assert_eq!(order.len(), 2 * (ROUNDS + 1));
    for (round, pair) in order.chunks(2).enumerate() {
        assert!(pair.iter().all(|(of, _)| *of == round));
        assert_ne!(pair[0].1, pair[1].1);
        if round > 0 {
            assert_ne!(pair[0].1, order[2 * round - 2].1, "round {round}");
        }
    }
}

#[test]
fn a_reading_pairs_its_rounds_and_discards_the_first() {
    // Round 0 is far from every retained one, so a reading that kept it would show it.
    let ms = |round: usize, arm: Arm| match (round, arm) {
        (0, _) => 9_000.,
        (n, Arm::Core) => n as f64,
        (n, Arm::Current) => 21. - 2. * n as f64 + 100.,
    };
    let recorded = launches(ms);
    let mut made = recorded.iter();
    let reading = read(|arm, name| {
        let next = made.next().unwrap();
        assert_eq!(arm, next.arm);
        let round = format!("{}-cold-{}-", arm.name(), next.round);
        assert!(name.starts_with(&round), "{name}");
        Ok(answering(name, next))
    })
    .unwrap();
    assert_eq!(reading["core"]["medianMs"], 5.5);
    assert_eq!(reading["core"]["spreadMs"], 9.);
    assert_eq!(reading["current"]["medianMs"], 110.);
    assert_eq!(reading["current"]["spreadMs"], 18.);
    let difference: Vec<f64> = (1..=10).map(|n| 3. * n as f64 - 121.).collect();
    assert_eq!(reading["difference"]["samplesMs"], json!(difference));
    assert_eq!(reading["difference"]["medianMs"], -104.5);
    assert_eq!(reading["difference"]["spreadMs"], 27.);
    assert_eq!(reading["boundary"], BOUNDARY);
    assert!(not_slower(&reading).is_ok());
}

/// A seed: the second round's two launches are recorded as each other's round, always core
/// first, a pair is missing, or a launch's product is the other one's.
#[test]
fn rounds_paired_wrongly_are_refused() {
    let good = launches(|_, _| 100.);
    assert!(statistics(&good).is_ok());
    let seed = |edit: &dyn Fn(&mut Vec<Launch>)| {
        let mut seeded = good.clone();
        edit(&mut seeded);
        refusal(statistics(&seeded))
    };
    for (edit, says) in [
        (
            &(|all: &mut Vec<Launch>| {
                let round = all[3].round;
                all[3].round = all[4].round;
                all[4].round = round;
            }) as &dyn Fn(&mut Vec<Launch>),
            "is launch",
        ),
        (
            &|all| all.iter_mut().for_each(|l| l.arm = Arm::Core),
            "is launch",
        ),
        (&|all| all.truncate(20), "20 launches"),
        (
            &|all| {
                let current = all.iter_mut().find(|l| l.arm == Arm::Current).unwrap();
                current.mark.product = "core".into();
            },
            "the two identifiers are in the other order",
        ),
    ] {
        let said = seed(edit);
        assert!(said.contains(says), "{said}");
    }
}

/// A seed: a launch that reports a process which was already running.
#[test]
fn a_warm_launch_taken_for_a_cold_one_is_refused() {
    let good = launches(|_, _| 100.);
    let mut made = good.iter();
    let said = refusal(read(|_, name| {
        let next = made.next().unwrap();
        // Round 1's second launch answers from the process round 0 started.
        let from = if next.round == 1 && next.arm == good[3].arm {
            good.iter().find(|l| l.arm == next.arm).unwrap()
        } else {
            next
        };
        Ok(answering(name, from))
    }));
    assert!(said.contains("not process-cold"), "{said}");
    let mut warm = good.clone();
    warm[9].mark.process_start = warm[8].mark.present_target - 0.001;
    assert!(refusal(statistics(&warm)).contains("not process-cold"));
}

/// A seed: a whole reading's marks, replayed to another reading, as a recorded console would.
/// Products, order and times are all the schedule's.
#[test]
fn a_replayed_reading_is_refused() {
    let recorded = launches(|_, _| 100.);
    let mut first = recorded.iter();
    let mut played = Vec::new();
    read(|_, name| {
        played.push(answering(name, first.next().unwrap()));
        Ok(played.last().unwrap().clone())
    })
    .unwrap();
    let mut replay = played.iter();
    let said = refusal(read(|_, name| {
        let mark = replay.next().unwrap().clone();
        assert_ne!(mark.launch, name, "two readings asked under one name");
        Ok(mark)
    }));
    assert!(said.contains("the mark of another launch"), "{said}");
    let mut seeded = recorded.clone();
    seeded[7].mark.launch = seeded[6].asked.clone();
    assert!(refusal(statistics(&seeded)).contains("the mark of another launch"));
}

#[test]
fn a_core_slower_than_the_pairs_scatter_is_refused() {
    let reading = |median: f64| json!({"difference": {"medianMs": median, "spreadMs": 40.}});
    assert!(not_slower(&reading(-16.)).is_ok());
    assert!(not_slower(&reading(41.)).is_err());
}

#[test]
fn the_mark_is_read_from_the_recorded_console() {
    let found: Vec<Mark> = CONSOLE
        .split_inclusive('\n')
        .filter_map(|line| mark_in(line, "core-cold-3"))
        .map(|mark| mark.unwrap())
        .collect();
    assert_eq!(found.len(), 1, "{CONSOLE}");
    assert_eq!(found[0].product, "core");
    assert!(found[0].ms > 0. && found[0].process_start > 1.7e9);
    // The console's other lines are no mark, and a mark of another launch is none of this.
    assert!(mark_in("a line of the console", "core-cold-3").is_none());
    let line = CONSOLE.split_inclusive('\n').find(|l| l.contains(MARK));
    let line = line.unwrap();
    let said = refusal(mark_in(line, "core-cold-4").unwrap());
    assert!(said.contains("another launch"), "{said}");
    // A prefixed or carriage-returned line still reads; one cut anywhere refuses, its
    // newline alone included.
    let whole = line.trim_end();
    assert!(mark_in(&format!("prefix {whole}\r\n"), "core-cold-3")
        .unwrap()
        .is_ok());
    for cut in [&whole[..whole.len() - 5], whole] {
        let said = refusal(mark_in(cut, "core-cold-3").unwrap());
        assert!(said.contains("cut a launch mark"), "{said}");
    }
    // A mark that disagrees with itself is no reading.
    let seeded = line.replace("\"launchProxyMs\":", "\"launchProxyMs\":9");
    assert!(mark_in(&seeded, "core-cold-3").unwrap().is_err());
}

/// A stand-in for `xcrun` on no phone: it answers as the console did, and records what it
/// was asked.
struct Console(PathBuf);

impl Console {
    fn new(name: &str, body: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("exact-launch-{name}-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("console.txt"), CONSOLE).unwrap();
        let script = directory.join("xcrun");
        let text = format!(
            "#!/bin/sh\ncd '{}'\necho \"$@\" >> asked\n{body}\n",
            directory.display()
        );
        fs::write(&script, text).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        Self(directory)
    }
    fn phone(&self) -> Phone {
        Phone {
            xcrun: self.0.join("xcrun"),
            device: DEVICE.into(),
            wait: Duration::from_secs(20),
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const DEVICE: &str = "0000FFFF-000000000000FFFF";

#[test]
fn a_launch_asks_the_documented_command_and_ends_as_the_app_does() {
    // The app's last act is the command's: nothing here ended it.
    let console = Console::new(
        "good",
        "trap 'echo signalled >> asked; exit 0' TERM INT HUP\ncat console.txt\nsleep 0.5\necho ended >> asked",
    );
    let read = console
        .phone()
        .launch("org.example.core", "core-cold-3")
        .unwrap();
    assert_eq!((&*read.product, &*read.launch), ("core", "core-cold-3"));
    let asked = fs::read_to_string(console.0.join("asked")).unwrap();
    assert_eq!(
        asked,
        format!("devicectl device process launch --device {DEVICE} --terminate-existing --console org.example.core -- --launch-mark core-cold-3\nended\n")
    );
}

/// Whatever refuses a launch before its mark, the refusal is one, and it repeats nothing the
/// phone said. A mark whose launch did not end well is no sample.
#[test]
fn any_refused_launch_is_one_refusal_with_its_fix() {
    let mark = |line: &str| format!("grep exact-launch-mark console.txt | {line}");
    for (name, body, says) in [
        (
            "locked",
            "echo \"ERROR: device 0000FFFF-000000000000FFFF is locked\" >&2; exit 1".to_owned(),
            REFUSED,
        ),
        ("silent", "exit 0".into(), REFUSED),
        (
            "uninstalled",
            "echo unknown application; exit 4".into(),
            REFUSED,
        ),
        ("hung", "exec sleep 30".into(), REFUSED),
        ("failed", mark("cat; exit 3"), FAILED),
        ("killed", mark("cat; kill -9 $$"), FAILED),
        ("running", mark("cat; exec sleep 30"), UNENDED),
        (
            "cut",
            mark("cut -c1-60"),
            "the console cut a launch mark; run the reading again",
        ),
        (
            "replayed",
            mark("sed s/core-cold-3/core-cold-2/"),
            "the console carried the mark of another launch; run the reading again",
        ),
        (
            "unterminated",
            mark("tr -d '\\n'"),
            "the console cut a launch mark; run the reading again",
        ),
        (
            "followed",
            mark("sed p | sed 2s/core-cold-3/core-cold-2/"),
            "the console carried the mark of another launch; run the reading again",
        ),
        (
            "repeated",
            mark("sed p"),
            "the console carried more than one launch mark; run the reading again",
        ),
        (
            "both-streams",
            mark("tee /dev/stderr"),
            "the console carried more than one launch mark; run the reading again",
        ),
        (
            "late",
            mark("cat; sleep 1; grep exact-launch-mark console.txt | cut -c1-60 >&2"),
            "the console cut a launch mark; run the reading again",
        ),
        ("held", mark("cat; sleep 6 &"), UNENDED),
    ] {
        let console = Console::new(name, &body);
        let mut phone = console.phone();
        if ["hung", "running", "held"].contains(&name) {
            phone.wait = Duration::from_secs(2);
        }
        let failure = phone.launch("org.example.core", "core-cold-3").unwrap_err();
        assert_eq!(String::from(failure), says, "{name}");
    }
    for fix in [
        "unlock the phone",
        "check the cable",
        "both products are installed",
    ] {
        assert!(REFUSED.contains(fix));
    }
}

#[test]
fn the_phone_is_named_by_its_identifier_alone() {
    assert_eq!(identifier(Some(DEVICE.into())).unwrap(), DEVICE);
    for value in [None, Some(String::new()), Some("a phone of mine".into())] {
        let said = refusal(identifier(value));
        assert!(said.contains(PHONE) && !said.contains("of mine"), "{said}");
    }
}

#[test]
fn an_identifier_is_whole_and_of_a_phones_shape() {
    for value in [
        DEVICE,
        "00001111-00aa00bb00cc00dd",
        "12345678-1234-1234-1234-1234567890ab",
        &"ab01".repeat(10),
    ] {
        assert!(is_identifier(value), "{value}");
    }
    for value in [
        "",
        "0000FFFF",
        "0000FFFF-000000000000FFFG",
        "iPhone",
        "----",
    ] {
        assert!(!is_identifier(value), "{value}");
    }
    assert!(!is_identifier(&format!("{DEVICE} ")));
}

#[test]
fn the_result_says_the_load_the_pairs_and_the_judgement() {
    let reading = statistics(&launches(|n, arm| match arm {
        Arm::Core => 100. + n as f64,
        Arm::Current => 120.,
    }))
    .unwrap();
    let lines = lines_of([1.5, 2.25, 3.], &reading);
    assert_eq!(
        lines[0],
        "host load average 1.50 2.25 3.00 over 1, 5 and 15 minutes; a reading is meaningful on a quiet machine"
    );
    assert_eq!(
        lines[1],
        "round 1: core 101.000 ms, core-seed 120.000 ms, difference -19.000 ms"
    );
    assert_eq!(lines.len(), 1 + ROUNDS + 4);
    assert_eq!(lines[11], "core: median 105.500 ms, spread 9.000 ms");
    assert_eq!(lines[12], "core-seed: median 120.000 ms, spread 0.000 ms");
    assert_eq!(
        lines[13],
        "paired difference, core minus core-seed: median -14.500 ms, spread 9.000 ms"
    );
    assert_eq!(
        lines[14],
        "the core launches no later than the pairs scatter"
    );
}

/// A pair as the build leaves it, in `place`: an executable and an asset in each bundle.
fn built(place: &Path) -> [build::Product; 2] {
    [Arm::Core, Arm::Current].map(|arm| {
        let bundle = place.join(arm.name()).join("Hello.app");
        fs::create_dir_all(bundle.join("assets")).unwrap();
        fs::write(bundle.join("Hello"), arm.product()).unwrap();
        fs::set_permissions(bundle.join("Hello"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(bundle.join("assets/one"), "asset").unwrap();
        build::Product {
            executable: bundle.join("Hello"),
            bundle,
            identifier: format!("org.example.{}", arm.product()),
            executable_bytes: 1,
            bundle_bytes: 1,
            ledger: Default::default(),
        }
    })
}

/// A place of one test's, whose own name is the phone's: what is printed must not hold it.
fn place(name: &str) -> PathBuf {
    let of = std::env::temp_dir().join(format!("exact-{name}-{DEVICE}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&of);
    fs::create_dir_all(&of).unwrap();
    of.canonicalize().unwrap()
}

#[test]
fn a_staged_pair_is_whole_and_says_no_directory() {
    let place = place("stage");
    let pair = built(&place);
    let to = place.join("staged/here");
    let outcome = put(&to, &pair).unwrap();
    for (arm, product) in [Arm::Core, Arm::Current].iter().zip(&pair) {
        let bundle = to.join(format!("{}.app", arm.product()));
        assert_eq!(
            fs::read_to_string(bundle.join("assets/one")).unwrap(),
            "asset"
        );
        let executable = bundle.join("Hello");
        assert_eq!(fs::read_to_string(&executable).unwrap(), arm.product());
        let mode = fs::metadata(executable).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
        assert!(product.bundle.exists());
    }
    assert_eq!(
        outcome.result,
        json!({
            "core": {"bundle": "core.app", "identifier": "org.example.core"},
            "current": {"bundle": "core-seed.app", "identifier": "org.example.core-seed"},
            "lines": [
                "staged core.app as org.example.core",
                "staged core-seed.app as org.example.core-seed",
            ],
        })
    );
    assert_eq!(outcome.text, "The observed pair is staged, unsigned.");
    assert!(outcome.findings.is_empty() && outcome.artifacts.is_empty());
    let said = refusal(destination(&to));
    assert!(
        said.contains("holds something") && !said.contains(DEVICE),
        "{said}"
    );
    fs::remove_dir_all(place).unwrap();
}

/// A seed: after the directory was admitted, either bundle's name appears in it as a link to
/// a shipping bundle, a link to nothing, a directory or a file. It is refused by that name,
/// the entry is as it was, and nothing is staged beside it.
#[test]
fn a_bundle_is_created_and_never_over_an_entry() {
    let place = place("exclusive");
    let pair = built(&place);
    let shipping = place.join("Shipping.app");
    fs::create_dir_all(&shipping).unwrap();
    fs::write(shipping.join("Hello"), "shipping").unwrap();
    for name in ["core.app", "core-seed.app"] {
        for kind in ["link", "dangling", "directory", "file"] {
            let to = destination(&place.join(format!("{name}-{kind}"))).unwrap();
            fs::create_dir_all(&to).unwrap();
            let entry = to.join(name);
            match kind {
                "link" => std::os::unix::fs::symlink(&shipping, &entry).unwrap(),
                "dangling" => std::os::unix::fs::symlink(place.join("none"), &entry).unwrap(),
                "directory" => fs::create_dir(&entry).unwrap(),
                _ => fs::write(&entry, "held").unwrap(),
            }
            let said = refusal(put(&to, &pair).map(|_| ()));
            assert_eq!(
                said,
                format!("the staging directory holds {name}; name an empty or new directory outside every application bundle"),
                "{kind}"
            );
            assert_eq!(fs::read_dir(&to).unwrap().count(), 1, "{name} {kind}");
            assert!(!place.join("none").exists());
            match kind {
                "directory" => assert_eq!(fs::read_dir(&entry).unwrap().count(), 0),
                "file" => assert_eq!(fs::read_to_string(&entry).unwrap(), "held"),
                _ => assert!(entry.is_symlink()),
            }
            assert_eq!(fs::read_dir(&shipping).unwrap().count(), 1);
            let held = fs::read_to_string(shipping.join("Hello")).unwrap();
            assert_eq!(held, "shipping");
        }
    }
    fs::remove_dir_all(place).unwrap();
}

/// A seed: a directory in a bundle, by its path, through a link to the bundle or to one of
/// its own directories, below directories not made yet, or by `..`; and a bundle by another
/// name. Each is refused before anything is built or copied.
#[test]
fn nothing_is_staged_inside_an_application_bundle() {
    let directory = std::env::temp_dir().join(format!("exact-inside-{}", std::process::id()));
    let bundle = directory.join("Hello.app");
    fs::create_dir_all(bundle.join("assets")).unwrap();
    fs::create_dir_all(directory.join("renamed")).unwrap();
    fs::write(directory.join("renamed/Info.plist"), "").unwrap();
    let link = |to: &str, at: &str| {
        std::os::unix::fs::symlink(directory.join(to), directory.join(at)).unwrap();
    };
    link("Hello.app", "bundle");
    link("Hello.app/assets", "assets");
    link("Hello.app/new", "dangling");
    for inside in [
        "Hello.app",
        "Hello.app/new",
        "Hello.app/new/deeper",
        "Other.APP/new",
        "bundle/new",
        "assets",
        "assets/new/deeper",
        "renamed/new",
        "renamed/../Hello.app/new",
        "dangling",
        "dangling/new",
        "new/../Hello.app/new",
    ] {
        let said = refusal(destination(&directory.join(inside)));
        assert!(
            said.contains("inside an application bundle") || said.contains("does not resolve"),
            "{inside}: {said}"
        );
        assert!(!said.contains(inside), "{said}");
    }
    assert_eq!(fs::read_dir(&bundle).unwrap().count(), 1);
    assert_eq!(fs::read_dir(bundle.join("assets")).unwrap().count(), 0);
    let resolved = directory.canonicalize().unwrap();
    link("renamed/..", "outside");
    assert_eq!(
        destination(&directory.join("outside/new/one")).unwrap(),
        resolved.join("new/one")
    );
    fs::remove_dir_all(directory).unwrap();
}
