#[path = "ratchet_inputs/record.rs"]
mod record;
#[path = "ratchet_inputs/record_json.rs"]
mod record_json;
#[path = "ratchet_inputs/record_tests.rs"]
mod record_tests;
#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::{
    build::{self, Options},
    ratchets, root, Result,
};
use std::fs;

const DEVICE_PRODUCTS: &[&str] = &[
    "hello",
    "reference",
    "notes",
    "images",
    "list",
    "navigation",
];

const BYTE_BUILD_LOCK: &str = "byte-build.lock";

enum NotesBuild {
    Contended,
    BeforeBuild,
    Linked,
    BeforeRead,
    Read,
}

fn lock_byte_builds(name: &str, observe: &dyn Fn(NotesBuild)) -> Result<fs::File> {
    // The carrier byte checks also write the device Hello and Notes products.
    let directory = root().join("target/skelios");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(name))
        .map_err(|error| error.to_string())?;
    let lock_error = |error| format!("claim Apple byte product directories: {error}");
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            observe(NotesBuild::Contended);
            file.lock().map_err(lock_error)?;
        }
        Err(fs::TryLockError::Error(error)) => return Err(lock_error(error).into()),
    }
    Ok(file)
}

#[test]
#[ignore = "overlaps two real device Notes builders"]
fn a_competing_notes_build_cannot_enter_an_owned_product_directory() -> Result<()> {
    // The seeded builders share the real products only with each other.
    let _products = lock_byte_builds(BYTE_BUILD_LOCK, &|_| {})?;
    check_notes_overlap(false, false)?;
    for (owner, contender) in [(true, false), (false, true)] {
        let error = check_notes_overlap(owner, contender)
            .unwrap_err()
            .to_string();
        assert!(error.contains(NOTES_OVERLAP), "{error}");
        eprintln!("owner lock removed={owner}, contender lock removed={contender}: {error}");
    }
    Ok(())
}

const NOTES_PROBE_LOCK: &str = "byte-build-overlap.lock";
const NOTES_OVERLAP: &str = "the contender entered the Notes build before the owner's last read";

fn check_notes_overlap(unlocked_owner: bool, unlocked_contender: bool) -> Result<()> {
    use std::{
        cell::Cell,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
    };

    let (ready, wait_for_owner) = mpsc::channel();
    let (advance, wait_for_contender) = mpsc::channel();
    let owner_read = AtomicBool::new(false);
    let entered_before_read = Cell::new(false);
    let overlap = Cell::new(false);
    let contention = Cell::new(false);
    thread::scope(|scope| -> Result<()> {
        let read = &owner_read;
        let owner = scope.spawn(move || {
            check_field_submit_product(
                NOTES_PROBE_LOCK,
                &|stage| match stage {
                    NotesBuild::BeforeRead => {
                        ready.send(()).unwrap();
                        let _ = wait_for_contender.recv();
                    }
                    NotesBuild::Read => read.store(true, Ordering::Release),
                    _ => {}
                },
                unlocked_owner,
            )
        });
        let contender = wait_for_owner.recv().map(|()| {
            check_device_products(
                NOTES_PROBE_LOCK,
                Some(&|stage| match stage {
                    NotesBuild::Contended => {
                        contention.set(true);
                        advance.send(()).unwrap();
                    }
                    NotesBuild::BeforeBuild => {
                        entered_before_read.set(!owner_read.load(Ordering::Acquire));
                    }
                    NotesBuild::Linked if entered_before_read.get() => {
                        overlap.set(true);
                        advance.send(()).unwrap();
                    }
                    _ => {}
                }),
                unlocked_contender,
            )
        });
        drop(advance);
        owner.join().unwrap()?;
        contender.map_err(|_| "the owner never reached its last Notes read")?
    })?;
    if overlap.get() {
        return Err(NOTES_OVERLAP.into());
    }
    assert!(
        owner_read.load(Ordering::Acquire),
        "the owner never read the Notes map"
    );
    assert!(
        contention.get(),
        "the contender never waited on the owner's product lock"
    );
    Ok(())
}

#[test]
fn device_byte_acceptance_refuses_one_extra_byte() -> Result<()> {
    let limits: toml::Value = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    let ledgers: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    let mut evidence = serde_json::json!({});
    for name in ["hello", "reference", "notes"] {
        let (executable, bundle) = if name == "notes" {
            (
                exact_apple_tool::ledger::executable_bytes(&ledgers[name]),
                ledgers[name].values().sum(),
            )
        } else {
            (
                limits["device"][name]["executable_bytes"]
                    .as_integer()
                    .unwrap() as u64,
                limits["device"][name]["bundle_bytes"].as_integer().unwrap() as u64,
            )
        };
        let mut ledger = ledgers[name].clone();
        let residual = exact_apple_tool::ledger::UNOWNED;
        let code = exact_apple_tool::ledger::executable_bytes(&ledger) - ledger[residual];
        ledger.insert(residual.into(), executable.checked_sub(code).unwrap());
        ledger.retain(|key, _| !key.starts_with("resource:"));
        ledger.insert("resource:fixture".into(), bundle - executable);
        evidence[name] = serde_json::json!({
            "executable_bytes": executable,
            "bundle_bytes": bundle,
            "ledger": ledger,
        });
    }
    ratchets::check(&mut evidence)?;
    for app in ["hello", "notes"] {
        for (group, &size) in &ledgers[app] {
            if group == exact_apple_tool::ledger::UNOWNED || group.starts_with("resource:") {
                continue;
            }
            let mut seed = evidence.clone();
            seed[app]["ledger"][group] = (size + 1).into();
            let residual = &mut seed[app]["ledger"][exact_apple_tool::ledger::UNOWNED];
            *residual = (residual.as_u64().unwrap() - 1).into();
            let error = ratchets::check(&mut seed).unwrap_err().to_string();
            assert!(error.contains(&format!(
                "{app} {group}: recorded {size}, measured {}, difference +1 bytes exceeds its code ceiling",
                size + 1
            )), "{error}");
        }
        for field in ["executable_bytes", "bundle_bytes"] {
            let mut seed = evidence.clone();
            seed[app][field] = (seed[app][field].as_u64().unwrap() + 1).into();
            let resource = seed[app]["ledger"]["resource:fixture"].as_u64().unwrap();
            let resource = if field == "executable_bytes" {
                let residual = &mut seed[app]["ledger"][exact_apple_tool::ledger::UNOWNED];
                *residual = (residual.as_u64().unwrap() + 1).into();
                resource - 1
            } else {
                resource + 1
            };
            seed[app]["ledger"]["resource:fixture"] = resource.into();
            let error = ratchets::check(&mut seed).unwrap_err().to_string();
            assert!(error.contains(&format!("device.{app}.{field}")), "{error}");
            assert!(
                error.contains("difference +1 bytes exceeds its ceiling"),
                "{error}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "links the current device products and checks their measured bytes"]
fn current_device_products_stay_within_their_ceilings() -> Result<()> {
    check_device_products(BYTE_BUILD_LOCK, None, false)
}

fn check_device_products(
    lock: &str,
    probe: Option<&dyn Fn(NotesBuild)>,
    unlocked: bool,
) -> Result<()> {
    let observe = probe.unwrap_or(&|_| {});
    let _builds = (!unlocked)
        .then(|| lock_byte_builds(lock, observe))
        .transpose()?;
    let recording = if probe.is_none() {
        record::Mode::read(DEVICE_PRODUCTS)?
            .map(|mode| record::Batch::open(&root(), mode, Some(record::DEVICE_LIMITS)))
            .transpose()?
    } else {
        None
    };
    let rows = record_json::Records::open(&root())?;
    let records: serde_json::Value =
        serde_json::from_str(rows.original()).map_err(|error| error.to_string())?;
    let mut evidence = serde_json::json!({});
    for (name, reference) in [("hello", false), ("reference", true)] {
        let product = build::build(Options {
            reference,
            simulator: false,
            development: false,
        })?;
        evidence[name] = serde_json::to_value(product).unwrap();
    }
    for (name, app) in [
        ("notes", "notes"),
        ("images", "apple-images"),
        ("list", "apple-list"),
        ("navigation", "apple-navigation"),
    ] {
        if name == "notes" {
            observe(NotesBuild::BeforeBuild);
        }
        evidence[name] = serde_json::to_value(build::build_app(
            Options {
                reference: false,
                simulator: false,
                development: false,
            },
            app,
        )?)
        .unwrap();
        if name == "notes" && probe.is_some() {
            observe(NotesBuild::Linked);
            return Ok(());
        }
    }
    let control = device_control()?;
    let mut main_ledgers = std::collections::BTreeMap::new();
    let mut paired_failures = Vec::new();
    let mut failures = Vec::new();
    let recorded: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    for &app in DEVICE_PRODUCTS {
        let product: build::Product = serde_json::from_value(evidence[app].clone()).unwrap();
        match product_link_map(&product) {
            Ok(map) => {
                match identity::require_no_turn_record_readers(app, &map) {
                    Ok(()) => eprintln!("{app}: device release link map has no turn-record reader"),
                    Err(error) => paired_failures.push(error),
                }
                if let Err(error) = check_collection_window(app, &product, &map) {
                    paired_failures.push(error.to_string());
                }
            }
            Err(error) => paired_failures.push(format!("{app}: {error}")),
        }
        if app == "reference" {
            continue;
        }
        let swift = product.ledger.get("swift:ExactHello").copied().unwrap_or(0);
        let comparison = recorded
            .get(app)
            .and_then(|ledger| ledger.get("swift:ExactHello"))
            .map(|&was| {
                format!(
                    ", recorded {was}, difference {:+} bytes",
                    swift as i64 - was as i64
                )
            })
            .unwrap_or_default();
        eprintln!(
            "{app}: executable {} bytes, bundle {} bytes, Swift {swift} bytes{comparison}",
            product.executable_bytes, product.bundle_bytes
        );
        let bytes = std::fs::read(&product.executable).map_err(|error| error.to_string())?;
        match compare_recorded_product(app, &product, &bytes, &records[app], control.as_ref()) {
            Ok(Some(ledger)) => {
                main_ledgers.insert(app.to_string(), ledger);
            }
            Ok(None) => {}
            Err(error) => paired_failures.push(error.to_string()),
        }
        if let Err(error) = identity::check_stored(app, &bytes, &records[app]) {
            failures.push(error);
        }
    }
    if let Err(error) = development_turn_record_control() {
        paired_failures.push(error.to_string());
    }
    if let Err(error) = unchanged_native_tab_bundle() {
        paired_failures.push(error.to_string());
    }
    if let Err(error) = ratchets::check_against(&mut evidence, &main_ledgers) {
        failures.push(error.to_string());
    }
    std::fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
    std::fs::write(
        root().join("target/lane/device-ratchets.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    finish_device_checks(paired_failures, failures, recording, |batch| {
        record_device_products(batch, rows, &evidence)
    })
}

fn product_link_map(product: &build::Product) -> Result<Vec<u8>> {
    let directory = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    let path = directory.join("link.map");
    fs::read(&path)
        .map_err(|error| format!("read {}: {error}; rebuild the product", path.display()).into())
}

fn check_collection_window(app: &str, product: &build::Product, map: &[u8]) -> Result<()> {
    // The native reference product has neither a generated registry nor a plan.
    let (selects_lists, has_list) = if app == "reference" {
        (false, false)
    } else {
        let directory = product
            .bundle
            .parent()
            .ok_or("product has no build directory")?;
        let path = directory.join("Links.swift");
        let registry = fs::read_to_string(&path)
            .map_err(|error| format!("read {}: {error}; rebuild the product", path.display()))?;
        let selects_lists = registry
            .lines()
            .any(|line| line.trim() == "exact_links_lists(links)");
        let bytes = fs::read(product.bundle.join("hello.plan"))
            .map_err(|error| format!("{app}: read bundled plan: {error}"))?;
        let plan = exact_plan::Plan::decode(&bytes)
            .map_err(|error| format!("{app}: decode bundled plan: {error}"))?;
        (selects_lists, exact_apple_tool::selection::reports(&plan))
    };
    let windows =
        identity::collection_window_symbols(map).map_err(|error| format!("{app}: {error}"))?;
    eprintln!(
        "{app}: selects lists entry {selects_lists}, plan has List node {has_list}, {} live collection window symbols",
        windows.len()
    );
    let checked = identity::require_collection_window_selection(app, selects_lists, &windows);
    // A product named under [collection_window] in the awaited table is known to fail this
    // check. Its row must leave the table in the change that makes it pass.
    let table: toml::Value = toml::from_str(include_str!("../../awaited.toml"))
        .map_err(|error| format!("read apple/awaited.toml: {error}"))?;
    let awaited = table
        .get("collection_window")
        .and_then(|rows| rows.get(app))
        .is_some();
    match (checked, awaited) {
        (Err(error), true) => {
            eprintln!("{app}: awaited: {error}");
            Ok(())
        }
        (Ok(()), true) => Err(format!(
            "{app}: the collection window check passes; remove its row from [collection_window] in apple/awaited.toml"
        )
        .into()),
        (checked, false) => Ok(checked?),
    }
}

fn development_turn_record_control() -> Result<()> {
    let control = build::build_app(
        Options {
            simulator: false,
            development: true,
            reference: false,
        },
        "notes",
    )?;
    let readers = identity::turn_record_readers(&product_link_map(&control)?)?;
    if !readers.contains(&"_exact_clock_shown_drive") {
        return Err("Notes development link map lacks _exact_clock_shown_drive; restore the turn-record reader control".into());
    }
    eprintln!(
        "notes: device development link map retains {}",
        readers.join(", ")
    );
    Ok(())
}

#[test]
#[ignore = "links a device product with one authored field submit handler"]
fn a_single_field_product_links_its_submit_receiver() -> Result<()> {
    check_field_submit_product(BYTE_BUILD_LOCK, &|_| {}, false)
}

fn check_field_submit_product(
    lock: &str,
    observe: &dyn Fn(NotesBuild),
    unlocked: bool,
) -> Result<()> {
    let _builds = (!unlocked)
        .then(|| lock_byte_builds(lock, observe))
        .transpose()?;
    let source = root().join("target/field-submit-product/app.contract");
    std::fs::create_dir_all(source.parent().unwrap()).map_err(|error| error.to_string())?;
    std::fs::write(&source, include_str!("fields/field_submit.contract"))
        .map_err(|error| error.to_string())?;
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let product = build::build_app_from(options, "field-submit", &source)?;
    let directory = product.bundle.parent().unwrap();
    let symbols = std::fs::read_to_string(directory.join("symbols.txt"))
        .map_err(|error| error.to_string())?;
    for symbol in [
        "_exact_clock_shown_install_field_submit",
        "_exact_clock_shown_submit",
    ] {
        assert!(
            symbols
                .lines()
                .any(|line| line.contains(" T ") && line.ends_with(symbol)),
            "the single-field product must link {symbol}"
        );
    }
    let map = std::fs::read(directory.join("link.map")).map_err(|error| error.to_string())?;
    let notes = build::build_app(options, "notes")?;
    observe(NotesBuild::BeforeRead);
    let notes_map = std::fs::read(notes.bundle.parent().unwrap().join("link.map"))
        .map_err(|error| error.to_string())?;
    observe(NotesBuild::Read);
    let has_return_delegate = |map: &[u8]| {
        String::from_utf8_lossy(map).lines().any(|line| {
            line.starts_with("0x") && line.contains("SessionViewC21textFieldShouldReturn")
        })
    };
    assert!(
        has_return_delegate(&map),
        "the Submit product must link the UIKit delegate"
    );
    assert!(
        !has_return_delegate(&notes_map),
        "Notes must omit the UIKit Return delegate"
    );
    let (text, _) = ratchets::navigation_linked_sections(&map)?;
    eprintln!(
        "field-submit: executable {} bytes, linked text {text} bytes",
        product.executable_bytes
    );
    Ok(())
}

fn finish_device_checks<T>(
    paired_failures: Vec<String>,
    mut failures: Vec<String>,
    recording: Option<T>,
    record: impl FnOnce(T) -> Result<()>,
) -> Result<()> {
    if let Some(mode) = recording {
        if !paired_failures.is_empty() {
            failures.push("recording refused until the paired device checks pass".into());
        } else if let Err(error) = record(mode) {
            failures.push(error.to_string());
        }
    }
    failures.extend(paired_failures);
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn record_device_products(
    mut batch: record::Batch,
    mut rows: record_json::Records,
    evidence: &serde_json::Value,
) -> Result<()> {
    for &name in DEVICE_PRODUCTS {
        let product: build::Product = serde_json::from_value(evidence[name].clone())
            .map_err(|error| format!("read the measured {name} product: {error}"))?;
        if name == "reference" {
            batch.product(name, &product, Vec::new())?;
            continue;
        }
        rows.product(&mut batch, name, &product, identity::measure(&product)?)?;
    }
    batch.finish(Some(rows.finish()?))
}

fn unchanged_native_tab_bundle() -> Result<()> {
    use std::{collections::BTreeMap, fs, path::Path};
    let Some(path) = std::env::var_os("EXACT_IMAGE_MAIN_PRODUCTS") else {
        return Ok(());
    };
    let control: serde_json::Value =
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let Some(control) = control["scene-tabs-control"]["bundle"].as_str() else {
        return Ok(());
    };
    let source = root().join("target/scene-admission/two-tabs");
    fs::create_dir_all(&source).map_err(|e| e.to_string())?;
    fs::write(
        source.join("app.json"),
        include_str!("scene_admission/app.json"),
    )
    .map_err(|e| e.to_string())?;
    let contract = source.join("app.contract");
    fs::write(&contract, include_str!("scene_admission/two-tabs.contract"))
        .map_err(|e| e.to_string())?;
    let product = build::build_app_from(
        Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "scene-tabs-control",
        &contract,
    )?;
    fn files(
        root: &Path,
        dir: &Path,
        result: &mut BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                files(root, &path, result)?;
            } else {
                result.insert(path.strip_prefix(root).unwrap().to_owned(), fs::read(path)?);
            }
        }
        Ok(())
    }
    let control = Path::new(control);
    let (mut main, mut lane) = (BTreeMap::new(), BTreeMap::new());
    files(control, control, &mut main).map_err(|e| e.to_string())?;
    files(&product.bundle, &product.bundle, &mut lane).map_err(|e| e.to_string())?;
    let changed: std::collections::BTreeSet<_> = main
        .keys()
        .chain(lane.keys())
        .filter(|key| main.get(*key) != lane.get(*key))
        .collect();
    if !changed.is_empty() {
        return Err(format!("two-tab bundle differs from current main at {changed:?}").into());
    }
    eprintln!(
        "two-tab app: all {} bundle files are byte-identical to current main",
        lane.len()
    );
    Ok(())
}

#[test]
#[ignore = "the gate row prepares optimized host products before running this check"]
fn hello_links_no_scroll_clock_collection_or_timer() {
    catalogue::check();
    let product = tools::tool(
        &root(),
        "input-check",
        &[
            "-p",
            "exact-apple-tool",
            "--release",
            "--examples",
            "--config",
            "apple/tool/release.toml",
        ],
    );
    let output = std::process::Command::new(product).output().unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "prepared input check failed: {log}"
    );
    assert_eq!(
        log.matches("unconditional image roots refused:").count(),
        1,
        "the prepared check must run exactly once: {log}"
    );
}

fn device_control() -> Result<Option<serde_json::Value>> {
    std::env::var_os("EXACT_IMAGE_MAIN_PRODUCTS")
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|error| error.to_string())?
        .map(|text| serde_json::from_str(&text).map_err(|error| error.to_string().into()))
        .transpose()
}

fn compare_recorded_product(
    app: &str,
    product: &build::Product,
    bytes: &[u8],
    recorded: &serde_json::Value,
    control: Option<&serde_json::Value>,
) -> Result<Option<exact_apple_tool::ledger::Ledger>> {
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path};
    let digest = identity::digest(bytes)?;
    let product_map = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?
        .join("link.map");
    let baseline = control.and_then(|products| products.get(app));
    let mut control_ledger = None;
    if let Some(baseline) = baseline {
        let recorded_bytes = baseline["executable_bytes"]
            .as_u64()
            .ok_or_else(|| format!("{app} control needs executable_bytes"))?;
        let control_digest = baseline["content_sha256"]
            .as_str()
            .ok_or_else(|| format!("{app} control needs content_sha256"))?;
        eprintln!(
            "{app}: content sha256 {digest}, control {control_digest}; raw sha256 {:x}",
            Sha256::digest(bytes)
        );
        let reference_path = |field| {
            baseline[field]
                .as_str()
                .map(Path::new)
                .ok_or_else(|| format!("{app} device capture needs {field}; rebuild the control"))
        };
        let executable = reference_path("executable")?;
        let link_map = reference_path("link_map")?;
        for (reference, candidate) in [
            (executable, product.executable.as_path()),
            (link_map, product_map.as_path()),
        ] {
            let canonical = |path: &Path| {
                fs::canonicalize(path).map_err(|error| format!("read {path:?}: {error}"))
            };
            if canonical(reference)? == canonical(candidate)? {
                return Err(format!("{app}: control and candidate share {reference:?}; build them into separate directories").into());
            }
        }
        let reference_bytes = fs::read(executable).map_err(|error| error.to_string())?;
        if reference_bytes.len() as u64 != recorded_bytes
            || identity::digest(&reference_bytes)? != control_digest
        {
            return Err(format!(
                "{app}: control executable differs from its capture; rebuild current main"
            )
            .into());
        }
        let control = identity::Artifact {
            executable,
            link_map,
        };
        let built = identity::Artifact {
            executable: &product.executable,
            link_map: &product_map,
        };
        if app == "navigation" {
            let (before, after, changes) = identity::text_growth(control, built)?;
            eprintln!("navigation: linked text {before} -> {after} bytes");
            for change in changes {
                eprintln!("navigation: {change}");
            }
        } else if !recorded_payload_matches(recorded, control_digest, &digest) {
            let accepted = identity::compare(control, built)
                .map_err(|error| format!("{app} changes unused-feature release payload:\n{error}\nInspect the changed sections and select optional link units by use."))?;
            eprintln!("{app}: {accepted} (LC_UUID excluded)");
            let map = fs::read(link_map).map_err(|error| error.to_string())?;
            control_ledger = Some(exact_apple_tool::ledger::of_link_map(&map, recorded_bytes)?);
        } else {
            eprintln!("{app}: matches the recorded control and product digests (LC_UUID excluded)");
        }
    } else {
        // A moved line changes the digest and no size, so only a control can judge a difference.
        eprintln!(
            "{app}: content sha256 {digest}, stored {}; no control to judge a difference",
            recorded["content_sha256"]
        );
    }
    Ok(control_ledger)
}

fn recorded_payload_matches(recorded: &serde_json::Value, control: &str, product: &str) -> bool {
    recorded["control_content_sha256"] == control && recorded["content_sha256"] == product
}

#[test]
fn a_recorded_device_difference_requires_both_digests() {
    let recorded =
        serde_json::json!({"control_content_sha256": "control", "content_sha256": "known"});
    assert!(recorded_payload_matches(&recorded, "control", "known"));
    assert!(!recorded_payload_matches(&recorded, "control", "knoWn"));
    assert!(!recorded_payload_matches(&recorded, "controL", "known"));
}

mod identity {
    include!("ratchet_inputs/identity.rs");

    #[cfg(target_os = "macos")]
    mod tests {
        include!("ratchet_inputs/identity_tests.rs");
    }
}

/// Only the input and image catalogues provide the captured scroll and timer entries.
const INPUT_ENTRIES: [&str; 6] = [
    "_exact_clock_shown_create_inputs",
    "_exact_clock_shown_create_styled_inputs",
    "_exact_clock_shown_scrolled",
    "_exact_clock_shown_live_clock",
    "_exact_clock_shown_deadline",
    "_exact_clock_shown_wake",
];

fn archive_symbols(archive: &std::path::Path) -> String {
    let output = std::process::Command::new("xcrun")
        .args(["llvm-nm", "-AjCU"])
        .arg(archive)
        .output()
        .expect("read symbols from the prebuilt catalogue");
    // SDK readers can refuse compiler builtins in newer bitcode. The native object must
    // still provide the link registry.
    String::from_utf8(output.stdout).unwrap()
}

fn input_entries(symbols: &str) -> Vec<&'static str> {
    INPUT_ENTRIES
        .into_iter()
        .filter(|entry| {
            symbols
                .lines()
                .any(|line| line.ends_with(&format!(": {entry}")))
        })
        .collect()
}

fn catalogue_runner(symbols: &str, source: &str) -> std::result::Result<(), String> {
    let mut registry = Vec::new();
    let mut runners = Vec::new();
    for (object, symbol) in symbols.lines().filter_map(|line| line.split_once(": ")) {
        if symbol == "_exact_links_create" {
            registry.push(object);
        }
        if symbol.starts_with("<exact_runner::runner::Runner<")
            && symbol.contains(">>::boot_inner::<")
            && !symbol.contains("{closure")
        {
            runners.push((object, symbol));
        }
    }
    match (registry.as_slice(), runners.as_slice()) {
        ([registry], [(object, runner)]) if registry == object && runner.contains(source) => Ok(()),
        _ => Err(format!(
            "expected one {source} runner in the link registry object, found {runners:?}"
        )),
    }
}

#[test]
#[ignore = "the gate row prepares the device catalogues before running this check"]
fn only_a_catalogue_for_lists_and_timers_exports_their_entries() {
    let archive = build::catalogue_archive(false, "rust", "session").unwrap();
    let directory = archive.ancestors().nth(4).unwrap();
    let triple = archive.ancestors().nth(2).unwrap().file_name().unwrap();
    let mut count = 0;
    let mut failures = Vec::new();
    for entry in directory.read_dir().unwrap().map(|entry| entry.unwrap()) {
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        for archive in entry
            .path()
            .join(triple)
            .join("release")
            .read_dir()
            .unwrap()
        {
            let archive = archive.unwrap().path();
            if archive.extension().is_none_or(|extension| extension != "a") {
                continue;
            }
            count += 1;
            let name = archive.file_stem().unwrap().to_str().unwrap();
            let (source, expected) = match name {
                "libexact_apple_session" | "libexact_apple_transport" => {
                    ("Declared", &INPUT_ENTRIES[..0])
                }
                "libexact_apple_shown" | "libexact_apple_images_shown" => {
                    ("CapturedInputs<false, true>", &INPUT_ENTRIES[..3])
                }
                "libexact_apple_images"
                | "libexact_apple_inputs"
                | "libexact_apple_image_reports"
                | "libexact_apple_vectors" => ("CapturedInputs<true, true>", &INPUT_ENTRIES[..]),
                _ => {
                    failures.push(format!(
                        "{}: declare the archive's expected runner and roots",
                        archive.display()
                    ));
                    continue;
                }
            };
            let symbols = archive_symbols(&archive);
            if let Err(error) = catalogue_runner(&symbols, source) {
                failures.push(format!("{}: {error}", archive.display()));
            }
            let roots = input_entries(&symbols);
            if roots != expected {
                failures.push(format!(
                    "{}: expected {expected:?}, found {roots:?}",
                    archive.display()
                ));
            }
            let seed = format!("{symbols}\nseed.o: <exact_runner::runner::Runner<ExtraRunner>>::boot_inner::<Plan>");
            if !catalogue_runner(&seed, source).is_err_and(|error| error.contains("ExtraRunner")) {
                failures.push(format!("{} accepted an extra runner", archive.display()));
            }
            if catalogue_runner(&symbols, "WrongSource").is_ok() {
                failures.push(format!("{} accepted a different source", archive.display()));
            }
        }
    }
    assert_eq!(count, 50, "{failures:#?}");
    assert!(failures.is_empty(), "{failures:#?}");
    eprintln!("{count} Apple catalogue objects each define one selected runner; refused both seeds on each");
}

#[path = "ratchet_inputs/catalogue.rs"]
mod catalogue;

#[path = "ratchet_inputs/check.rs"]
pub mod input_check;

#[path = "ratchet_inputs/requests.rs"]
mod requests;
