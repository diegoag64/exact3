use exact_apple_tool::{
    build::{self, Options},
    simulator::simctl,
    Result,
};
use serde::Deserialize;
use std::fs;

#[derive(Debug, Deserialize)]
struct Reading {
    applied: bool,
    commands: usize,
    #[serde(default = "one_acknowledgement")]
    acknowledgements: usize,
    checks: usize,
    reports: Vec<usize>,
    micros: f64,
    duplicated: Option<bool>,
    back_deliveries: usize,
    guard_checks: usize,
    guard_updates: usize,
    guard_rows: usize,
    guard_stack: usize,
    guard_retained: usize,
    guard_micros: f64,
    guard_pop_ms: u32,
}

fn one_acknowledgement() -> usize {
    1 // A reading written by the selected acknowledgement records one call.
}

fn within_bound(readings: &[Reading], retained: usize) -> Result<()> {
    for row in readings {
        eprintln!("dialog commands with {retained} retained rows: {row:?}");
        if !row.applied || row.checks != row.commands || !row.micros.is_finite() {
            return Err(
                format!("dialog command work exceeds the returned commands: {row:?}").into(),
            );
        }
    }
    let changed: Vec<_> = readings.iter().filter(|row| row.commands != 0).collect();
    if changed.len() != 2 || changed.iter().any(|row| row.commands != 1) {
        return Err(format!("expected one ShowModal and one Close: {changed:?}").into());
    }
    let quiet = readings
        .iter()
        .filter(|row| row.commands == 0)
        .collect::<Vec<_>>();
    if quiet.is_empty() || quiet.iter().any(|row| !row.reports.is_empty()) {
        return Err("expected zero stack publications on the quiet revisions".into());
    }
    if changed[0].reports != [1] || changed[1].reports != [0] {
        return Err("the open stack was never reported in presentation order".into());
    }
    Ok(())
}

fn within_guard_bound(readings: &[Reading], retained: usize) -> Result<()> {
    let largest = readings.iter().map(|r| r.guard_retained).max();
    if largest != Some(retained) {
        return Err(format!("expected {retained} retained visits, saw {largest:?}").into());
    }
    for row in readings {
        eprintln!(
            "Back guards at {retained} visits: {} checks, {} updates, {} changed rows, {:.3} µs",
            row.guard_checks, row.guard_updates, row.guard_rows, row.guard_micros
        );
        if row.guard_checks > row.guard_rows || row.guard_updates > row.guard_checks {
            return Err(format!("back guards inspected retained entries: {row:?}").into());
        }
    }
    let expected_updates = 4;
    let updates = readings.iter().map(|row| row.guard_updates).sum::<usize>();
    if updates != expected_updates
        || !readings
            .iter()
            .any(|row| row.guard_rows == 0 && row.guard_checks == 0)
    {
        return Err(format!(
            "expected {expected_updates} bit changes and a quiet revision: {readings:?}"
        )
        .into());
    }
    if !readings.iter().any(|row| {
        row.guard_retained == retained
            && row.guard_rows == 1
            && row.guard_checks == 1
            && row.guard_updates == 1
            && row.guard_stack == 0
    }) {
        return Err(format!("clearing a guard reconciled its retained stack: {readings:?}").into());
    }
    let animated: Vec<_> = readings
        .iter()
        .filter(|row| row.guard_pop_ms != 0)
        .collect();
    if animated.len() != 1 {
        return Err(format!("expected one animated UIKit pop, saw {animated:?}").into());
    }
    eprintln!(
        "UIKit pop at {retained} visits: {} ms",
        animated[0].guard_pop_ms
    );
    Ok(())
}

#[test]
#[ignore = "runs ordinary dialog products on a dedicated simulator"]
fn ordinary_dialog_commands_follow_the_applied_publication() -> Result<()> {
    check_dialog_commands(false, false)
}

#[test]
#[ignore = "runs image dialog products on a dedicated simulator"]
fn image_dialog_commands_follow_the_applied_publication() -> Result<()> {
    check_dialog_commands(true, false)
}

#[test]
#[ignore = "runs image dialog products with optional inputs on a dedicated simulator"]
fn image_dialog_commands_with_a_clock_and_scroller() -> Result<()> {
    check_dialog_commands(true, true)
}

fn check_dialog_commands(companion: bool, clock: bool) -> Result<()> {
    let scratch = super::Scratch::create()?;
    build::prebuild(true)?;
    let mut profiles = Vec::new();
    let mut witnesses = Vec::new();
    let mut fixture = include_str!("dialog_commands.contract").to_owned();
    if companion {
        fixture = super::products::replace_once(
            &fixture,
            "      text `Quiet ${quiet}`",
            "      image \"symbol:sf/star.fill\" width=8 height=8\n      text `Quiet ${quiet}`",
        )?;
    }
    if clock {
        fixture = super::products::replace_once(
            &fixture,
            "  view\n",
            "  task later when quiet == 999\n    after(1000, idleClose)\n  view\n",
        )?;
        fixture = super::products::replace_once(
            &fixture,
            "      column height=20 overflow=\"hidden\"",
            "      scroll height=20 width=\"100%\" overflow=\"hidden\"",
        )?;
    }
    let device = exact_session_ios::IsolatedSimulator::create(
        &scratch.0,
        "dialog-commands",
        &scratch.0,
        "org.exact.skeleton.dialog-commands",
    )?;
    let install = |product: &build::Product| super::journey::install(device.id(), &product.bundle);
    let documents = |product: &build::Product| {
        simctl(&[
            "get_app_container",
            device.id(),
            &product.identifier,
            "data",
        ])
        .map(|path| std::path::PathBuf::from(path).join("Documents"))
    };
    for retained in [8, 64] {
        let source = scratch.0.join(format!("retained-{retained}.contract"));
        let variant =
            super::products::replace_once(&fixture, "range(8)", &format!("range({retained})"))?;
        let variant = if retained == 64 {
            super::products::replace_once(
                &variant,
                "closedby=\"any\" role=\"alertdialog\" aria-label=\"Discard changes?\"",
                "closedby=\"closerequest\" role=\"alertdialog\" aria-label=\"Discard changes?\"\n        text \"Your draft will be cleared.\"",
            )?
        } else {
            variant
        };
        fs::write(&source, variant).map_err(|error| error.to_string())?;
        for development in [false, true] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                &format!("dialog-commands-{retained}"),
                &source,
            )?;
            install(&product)?;
            let modes: &[&str] = if development && clock {
                &["control", "walks-retained-dialog-nodes"]
            } else if development {
                &[
                    "control",
                    "presents-dialog-twice",
                    "drops-dialog-command",
                    "ignores-dialog-close",
                    "keeps-dialog-stack-private",
                    "presents-dialog-before-apply",
                    "walks-retained-dialog-nodes",
                    "wrong-base",
                ]
            } else {
                &["release"]
            };
            if development && !clock && retained == 8 {
                profiles.push(("input-holds-dialog-ack".into(), product.identifier.clone()));
                profiles.push((
                    "input-dispatches-before-dialog-ack".into(),
                    product.identifier.clone(),
                ));
                profiles.push((
                    "stack-empties-dialog-stack-at-bridge".into(),
                    product.identifier.clone(),
                ));
                let sort = "stack-sorts-dialog-stack";
                profiles.push((sort.into(), product.identifier.clone()));
                profiles.push((
                    "stack-dismisses-covered-dialog-directly".into(),
                    product.identifier.clone(),
                ));
                for mode in ["stack-control", sort] {
                    witnesses.push((retained, mode, documents(&product)?.join(mode)));
                }
            }
            for mode in modes {
                let name = format!("dialogs-{retained}-{mode}");
                if development {
                    witnesses.push((retained, *mode, documents(&product)?.join(&name)));
                }
                profiles.push((name, product.identifier.clone()));
            }
        }
    }
    if companion && !clock {
        for retained in [8, 64] {
            let anchor = "    nav = push(nav, \"/visit/1\")";
            let mut pushes = String::from("    let visits0 = nav\n");
            for n in 1..retained {
                pushes.push_str(&format!(
                    "    let visits{n} = push(visits{}, \"/visit/{n}\")\n",
                    n - 1
                ));
            }
            pushes.push_str(&format!("    nav = visits{}", retained - 1));
            let fixture = super::products::replace_once(
                include_str!("back_guards.contract"),
                anchor,
                &pushes,
            )?;
            let source = scratch.0.join(format!("back-{retained}.contract"));
            fs::write(&source, fixture).map_err(|error| error.to_string())?;
            for development in [false, true] {
                let product = build::build_app_from(
                    Options {
                        simulator: true,
                        development,
                        reference: false,
                    },
                    &format!("back-guards-{retained}"),
                    &source,
                )?;
                install(&product)?;
                let modes: &[&str] = if development {
                    &[
                        "guard-control",
                        "walks-retained-back-guards",
                        "skips-guarded-pop-animation",
                        "pops-before-back-guard",
                    ]
                } else {
                    &["release"]
                };
                for mode in modes {
                    let name = format!("back-{retained}-{mode}");
                    if development && *mode != "pops-before-back-guard" {
                        witnesses.push((retained, *mode, documents(&product)?.join(&name)));
                    }
                    if retained == 8 && *mode == "guard-control" {
                        let duplicate = format!("back-{retained}-replays-completed-back");
                        for profile in [&name, &duplicate] {
                            witnesses.push((
                                retained,
                                "back-deliveries",
                                documents(&product)?.join(format!("deliveries-{profile}")),
                            ));
                        }
                        profiles.push((duplicate, product.identifier.clone()));
                    }
                    profiles.push((name, product.identifier.clone()));
                }
            }
        }
    }
    if companion && !clock {
        for retained in [8, 64] {
            let name = format!("unselected-{retained}-development");
            let variant = scratch.0.join(&name);
            fs::create_dir(&variant).map_err(|error| error.to_string())?;
            fs::write(
                variant.join("app.json"),
                r#"{"app":{"id":"org.exact.unselected-dialog-features","name":"Unselected dialog features"}}"#,
            )
            .map_err(|error| error.to_string())?;
            let fixture = super::products::replace_once(
                include_str!("unselected_dialog_features.contract"),
                "range(8)",
                &format!("range({retained})"),
            )?;
            let source = variant.join("app.contract");
            fs::write(&source, fixture).map_err(|error| error.to_string())?;
            let product = build::build_resident_from(&name, &variant.join("stamp"), &source)?;
            super::journey::install(device.id(), &product.bundle)?;
            let directory = simctl(&[
                "get_app_container",
                device.id(),
                &product.identifier,
                "data",
            ])?;
            let documents = std::path::Path::new(&directory).join("Documents");
            let seed = format!("unselected-{retained}-seed-development");
            for (profile, mode) in [(seed, "unselected-seed"), (name, "unselected")] {
                witnesses.push((retained, mode, documents.join(&profile)));
                profiles.push((profile, product.identifier.clone()));
            }
        }
    }
    let profiles: Vec<_> = profiles
        .iter()
        .map(|(name, id)| (name.as_str(), id.as_str()))
        .collect();
    let mut failures = Vec::new();
    if let Err(error) = super::journey::check(device.id(), &profiles, &scratch.0) {
        failures.push(error.to_string());
    }
    for (retained, mode, witness) in witnesses {
        if let Err(error) = check_witness(retained, mode, &witness) {
            failures.push(format!("{mode}, {retained} retained: {error}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn check_witness(retained: usize, mode: &str, witness: &std::path::Path) -> Result<()> {
    macro_rules! require {
        ($ok:expr, $($message:tt)+) => {
            if !$ok { return Err(format!($($message)+).into()); }
        };
    }
    let contents =
        fs::read(witness).map_err(|error| format!("read UIKit dialog witness: {error}"))?;
    if mode.starts_with("stack-") {
        let stack: Vec<[f64; 3]> =
            serde_json::from_slice(&contents).map_err(|error| error.to_string())?;
        for depth in [1.0, 3.0] {
            require!(
                stack.iter().any(|row| row[0] == depth),
                "missing stack depth {depth}"
            );
        }
        let mut excess = false;
        for [depth, work, micros] in stack {
            eprintln!("Dialog stack {mode} at {depth} entries: {work} visits in {micros:.3} µs");
            excess |= work > depth;
        }
        require!(
            excess == (mode == "stack-sorts-dialog-stack"),
            "stack reporting must transfer each open dialog once, and refuse the sorting seed"
        );
        return Ok(());
    }
    let readings: Vec<_> = serde_json::from_slice(&contents).map_err(|error| error.to_string())?;
    match mode {
        "guard-control" => within_guard_bound(&readings, retained)?,
        "back-deliveries" => {
            let delivered = readings.iter().map(|row| row.back_deliveries).max();
            eprintln!("Completed Back delivery count from {witness:?}: {delivered:?}");
            require!(
                delivered == Some(1),
                "one Back interaction must deliver once"
            );
        }
        "unselected-seed" => {
            let refused = readings
                .iter()
                .any(|row| row.acknowledgements != 0 && row.guard_checks != 0);
            require!(
                refused,
                "the unselected feature work seed escaped: {readings:?}"
            );
            eprintln!("Unselected resident work refused at {retained} rows: {readings:?}");
        }
        "unselected" => {
            require!(
                readings.len() >= 2,
                "cold and changed revisions need readings"
            );
            for row in readings {
                eprintln!("Unselected resident at {retained} rows: {row:?}");
                require!(
                    (row.acknowledgements, row.guard_checks) == (0, 0),
                    "unselected dialog and guard work: {row:?}"
                );
            }
        }
        "walks-retained-back-guards" | "skips-guarded-pop-animation" => {
            let expected = if mode == "walks-retained-back-guards" {
                "back guards inspected retained entries"
            } else {
                "expected one animated UIKit pop"
            };
            let error = within_guard_bound(&readings, retained)
                .err()
                .ok_or("Back guard seed escaped")?;
            require!(error.to_string().contains(expected), "{error}");
            eprintln!("{mode} refused: {error}");
        }
        "control" => within_bound(&readings, retained)?,
        "presents-dialog-twice" => {
            require!(
                readings
                    .iter()
                    .any(|row| row.commands == 1 && row.duplicated == Some(true)),
                "the duplicate seed did not present twice: {readings:?}"
            );
        }
        "presents-dialog-before-apply" => {
            require!(
                readings.iter().any(|row| !row.applied
                    && row.commands == 1
                    && row.checks == 1
                    && row.reports.is_empty()),
                "the early seed missed the unapplied target: {readings:?}"
            );
        }
        "wrong-base" => {
            require!(
                readings
                    .iter()
                    .all(|row| row.applied && row.commands == 0 && row.reports.is_empty()),
                "a refused delta leaked dialog state: {readings:?}"
            );
        }
        "keeps-dialog-stack-private" | "walks-retained-dialog-nodes" => {
            let expected = if mode == "keeps-dialog-stack-private" {
                "the open stack was never reported"
            } else {
                "dialog command work exceeds"
            };
            let error = within_bound(&readings, retained)
                .err()
                .ok_or("dialog seed escaped")?;
            require!(error.to_string().contains(expected), "{mode}: {error}");
            eprintln!("{mode} refused: {error}");
        }
        _ => {}
    }
    Ok(())
}
