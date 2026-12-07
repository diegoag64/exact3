//! The daily tier: nonblocking rows it runs instead of the hourly loop, and nothing else.
use super::{commands_in, hourly_on, Command, Pruning, Tier, Timings, WORKSPACE};
use crate::tests::Repo;
use crate::units::{Platform, Units};

const ROWS: &str = r#"
---
check = "touch target/ran-hourly"
gate = false
platform = "linux"
paths = ["leaf"]
---
check = "touch target/ran-daily"
gate = false
daily = true
platform = "linux"
paths = ["leaf"]
---
check = "cargo test --offline -p leaf --lib"
gate = false
daily = true
paths = ["leaf"]
"#;

#[test]
fn a_blocking_daily_unit_is_refused() {
    let repo = Repo::new();
    let row = "---\ncheck = \"cargo test -p leaf\"\ngate = GATE\nbudget_ms = 1000\npackage = \"leaf\"\ndaily = true\n";
    repo.write_units(&row.replace("GATE", "true"));
    let refusal = Units::load(repo.directory.path(), None).err().unwrap();
    assert_eq!(
        refusal,
        "row-000: a blocking unit may not be daily; drop daily or declare gate = false"
    );
    repo.write_units(&row.replace("GATE", "false"));
    let units = Units::load(repo.directory.path(), None).unwrap();
    assert!(units.units.iter().any(|u| u.id == "row-000" && u.daily));
}

/// A tier's commands are exactly its units on the host, with the workspace commands hourly.
fn selects_its_rows(
    units: &Units,
    platform: Platform,
    tier: Tier,
    commands: &[Command],
) -> Result<(), String> {
    let mut expected: Vec<_> = units
        .units
        .iter()
        .filter(|u| u.hourly_host() == platform && tier.runs(Some(u)))
        .map(|u| u.id.as_str())
        .collect();
    let mut selected: Vec<_> =
        commands.iter().flat_map(|c| c.units.iter().map(String::as_str)).collect();
    expected.sort_unstable();
    selected.sort_unstable();
    let workspace = commands.iter().filter(|c| c.units.is_empty()).count();
    let workspace_due =
        if platform == Platform::Macos && tier != Tier::Daily { WORKSPACE.len() } else { 0 };
    if selected != expected || workspace != workspace_due {
        return Err(format!(
            "{tier:?} on {platform:?} selected {selected:?} and {workspace} workspace commands; expected {expected:?} and {workspace_due}"
        ));
    }
    Ok(())
}

#[test]
fn each_tier_selects_its_rows_and_a_selection_ignoring_the_tier_is_refused() {
    let repo = Repo::new();
    repo.write_units(ROWS);
    let units = Units::load(repo.directory.path(), None).unwrap();
    for platform in [Platform::Linux, Platform::Macos] {
        for tier in [Tier::Hourly, Tier::Daily, Tier::All] {
            let commands = commands_in(&units, platform, tier);
            selects_its_rows(&units, platform, tier, &commands).unwrap();
        }
        // The seed ignores --tier: every tier gets every row.
        let ignored = commands_in(&units, platform, Tier::All);
        for tier in [Tier::Hourly, Tier::Daily] {
            assert!(selects_its_rows(&units, platform, tier, &ignored).is_err(), "{tier:?}");
        }
    }
    let daily = commands_in(&units, Platform::Linux, Tier::Daily);
    assert_eq!(
        daily.iter().map(|c| c.command.as_str()).collect::<Vec<_>>(),
        ["touch target/ran-daily"]
    );
}

#[cfg(unix)]
#[test]
fn a_run_takes_only_its_tier_and_records_it() {
    let repo = Repo::new();
    repo.write_units(ROWS);
    repo.commit();
    let root = repo.directory.path();
    let run = |tier, only: &[String]| {
        hourly_on(root, repo.cache.path(), Platform::Linux, Pruning::Skip, 0, (tier, only), |_| {
            Ok(Timings::default())
        })
    };
    for (tier, ran, directory) in [
        (Tier::Hourly, &["ran-hourly"][..], "hourly"),
        (Tier::Daily, &["ran-daily"][..], "daily"),
        (Tier::All, &["ran-hourly", "ran-daily"][..], "all-tiers"),
    ] {
        for marker in ["ran-hourly", "ran-daily"] {
            let _ = std::fs::remove_file(root.join("target").join(marker));
        }
        let (record, path) = run(tier, &[]).unwrap().unwrap();
        assert!(record.passed, "{record:?}");
        assert_eq!(record.tier, tier);
        assert_eq!(record.commands.len(), ran.len(), "{:?}", record.commands);
        assert!(path.starts_with(repo.cache.path().join(directory)), "{path:?}");
        for marker in ["ran-hourly", "ran-daily"] {
            let ran_here = root.join("target").join(marker).exists();
            assert_eq!(ran_here, ran.contains(&marker), "{tier:?} {marker}");
        }
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["tier"], tier.name());
    }
    let refusal = run(Tier::Hourly, &["row-001".into()]).unwrap_err();
    assert!(refusal.contains("row-001: daily unit (use --tier daily or --tier all)"), "{refusal}");
    let (subset, path) = run(Tier::Daily, &["row-001".into()]).unwrap().unwrap();
    assert_eq!(subset.subset.unwrap().flags, ["--only", "row-001", "--tier", "daily"]);
    assert!(path.starts_with(repo.cache.path().join("daily-subset")), "{path:?}");
}

#[test]
fn a_prebuilt_cache_is_read_only_in_its_publisher_tier() {
    let repo = Repo::new();
    let rows = |publisher: bool, reader: bool| {
        format!(
            r#"
---
check = "cargo test -p leaf"
gate = false
paths = ["leaf"]
exclusive = ["cache:fixture"]
publishes = "cache:fixture"
daily = {publisher}
---
check = "cargo test -p leaf -- read_fixture"
gate = false
paths = ["leaf"]
prebuilt = ["cache:fixture"]
daily = {reader}
"#
        )
    };
    let refusal = |from: &str, to: &str| {
        format!("row-001: prebuilt cache cache:fixture is published by row-000 in the {from} tier but read in the {to} tier; declare both rows in one tier")
    };
    for (publisher, reader, expected) in [
        (true, false, Some(refusal("daily", "hourly"))),
        (false, true, Some(refusal("hourly", "daily"))),
        (false, false, None),
        (true, true, None),
    ] {
        repo.write_units(&rows(publisher, reader));
        let loaded = Units::load(repo.directory.path(), None).map(|_| ());
        assert_eq!(loaded.err(), expected, "publisher daily {publisher}, reader daily {reader}");
    }
}

#[cfg(unix)]
#[test]
fn a_record_advertises_its_own_tier_apple_traces_and_a_refresh_finds_a_daily_row() {
    use super::apple_trace;
    let repo = Repo::new();
    let mac = "---\ncheck = \"true # mac hourly\"\ngate = false\npaths = [\"leaf\"]\n";
    repo.write_units(&format!("{ROWS}{mac}"));
    let trace = |id: &str| serde_json::json!({ "id": id, "command": "true", "provisional": true, "writes": [] });
    let traces = serde_json::to_string(&[trace("row-002"), trace("row-003")]).unwrap();
    repo.write(apple_trace::FILE, &traces);
    repo.commit();
    let root = repo.directory.path();
    for (tier, expected) in [
        (Tier::Hourly, &["row-003"][..]),
        (Tier::Daily, &["row-002"][..]),
        (Tier::All, &["row-002", "row-003"][..]),
    ] {
        let rows = (tier, &[][..]);
        let (record, _) =
            hourly_on(root, repo.cache.path(), Platform::Linux, Pruning::Skip, 0, rows, |_| {
                Ok(Timings::default())
            })
            .unwrap()
            .unwrap();
        assert_eq!(record.provisional_apple_traces, expected, "{tier:?}");
    }
    let units = Units::load(root, None).unwrap();
    // The seed ignores the tier, so an hourly record would advertise the daily row's trace.
    let (ignored, _) = apple_trace::coverage(root, &units, |_| true).unwrap();
    assert_ne!(ignored, ["row-003"]);
    let daily = ["row-002".to_string()];
    let mut every = commands_in(&units, Platform::Macos, Tier::All);
    let requested = apple_trace::request(&units, &mut every, &daily).unwrap();
    assert_eq!(every[requested[0]].units, daily);
    assert_eq!(every[requested[0]].apple_trace_request.as_deref(), Some("row-002"));
    // The seed looks only among hourly commands, as the refresh did before.
    let mut hourly = commands_in(&units, Platform::Macos, Tier::Hourly);
    let refusal = apple_trace::request(&units, &mut hourly, &daily).unwrap_err();
    assert_eq!(refusal, "row-002: name an existing macOS hourly unit");
}

#[test]
fn a_daily_macos_row_never_joins_a_built_in_workspace_command() {
    let repo = Repo::new();
    let command = WORKSPACE[2];
    repo.write_units(&format!(
        "---\ncheck = \"{command}\"\ngate = false\ndaily = true\npaths = [\"leaf\"]\n"
    ));
    let units = Units::load(repo.directory.path(), None).unwrap();
    let entries = |tier| {
        commands_in(&units, Platform::Macos, tier)
            .into_iter()
            .filter(|c| c.command == command)
            .map(|c| c.units)
            .collect::<Vec<_>>()
    };
    assert_eq!(entries(Tier::Hourly), vec![Vec::<String>::new()]);
    assert_eq!(entries(Tier::Daily), vec![vec!["row-000".to_string()]]);
    assert_eq!(entries(Tier::All), vec![Vec::<String>::new(), vec!["row-000".to_string()]]);
    assert!(selects_its_rows(
        &units,
        Platform::Macos,
        Tier::All,
        &commands_in(&units, Platform::Macos, Tier::All)
    )
    .is_ok());
}
