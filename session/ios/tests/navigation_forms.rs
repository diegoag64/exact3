use exact_apple_tool::{root, Result};
#[path = "../../../apple/tool/tests/navigation_forms/journey.rs"]
mod journey;
#[path = "../../../apple/tool/tests/navigation_forms/products.rs"]
mod products;

#[test]
#[ignore = "stamps and links both simulator publications"]
fn navigation_forms_publications() -> Result<()> {
    let source = root().join("apps/navigation-forms");
    let out = root().join("target/skelios/navigation-forms-publications");
    let products::Products {
        development,
        release,
    } = products::build_both(&source, &out);
    let failures: Vec<_> = [
        ("development", development.map(|p| p.bundle.clone())),
        ("release", release.map(|p| p.bundle)),
    ]
    .into_iter()
    .filter_map(|(name, result)| match result {
        Ok(bundle) => {
            eprintln!("{name} built {}", bundle.display());
            None
        }
        Err(error) => Some(format!("{name}: {error}")),
    })
    .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[path = "support/navigation_forms.rs"]
mod conformance;
#[path = "support/witness.rs"]
mod witnesses;

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn create() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("exact-forms-{}", std::process::id()));
        std::fs::create_dir(&path).map_err(|error| format!("create test directory: {error}"))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn navigation_forms_host_conforms() -> Result<()> {
    const OVERRIDE: &str = "EXACT_TEST_BOOTED_SIMULATOR";
    const ABSENT_DEVICE: &str = "00000000-0000-0000-0000-000000000000";
    if std::env::var(OVERRIDE).as_deref() != Ok(ABSENT_DEVICE) {
        let child = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .args([
                "--ignored",
                "--exact",
                "navigation_forms_host_conforms",
                "--nocapture",
            ])
            .env(OVERRIDE, ABSENT_DEVICE)
            .output()
            .map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&child.stdout);
        print!("{stdout}");
        eprint!("{}", String::from_utf8_lossy(&child.stderr));
        if child.status.success() && stdout.contains("1 passed; 0 failed;") {
            return Ok(());
        }
        return Err(format!(
            "isolated journey with a missing override exited {}",
            child.status
        )
        .into());
    }

    use exact_session_host::{Answered, Host, Record};
    use exact_session_ios::IsolatedSimulator;

    let scratch = Scratch::create()?;
    let source = root().join("apps/navigation-forms");
    let session = "navigation-forms";
    let development_id =
        "org.exact.skeleton.com.exact.navigation-forms.development.navigation-forms";
    let device = IsolatedSimulator::create(&scratch.0, session, &source, development_id)?;
    let seed_dir = scratch.0.join("seed-source");
    let seed = products::seeded_source(&source, &seed_dir);
    let seed_source = || {
        seed.as_ref()
            .map(|()| seed_dir.as_path())
            .map_err(|error| error.to_string())
    };
    check_publications(
        device,
        |device| {
            let product = products::build_release(&source)?;
            journey::install(device.id(), &product.bundle)?;
            let seed = seed_source()
                .map_err(exact_apple_tool::Failure::from)
                .and_then(products::seeded_release)
                .map(|product| (product.identifier, product.bundle));
            observe(
                device.id(),
                "release",
                &product.identifier,
                seed,
                &scratch.0,
            )
        },
        |device| {
            let start = std::time::Instant::now();
            let mut host = device.launch(session, &source, &scratch.0)?;
            let conformance = conformance::check(
                &mut host,
                &source,
                &scratch.0.join("reference"),
                &scratch.0.join(session),
            );
            let duration = start.elapsed().as_secs_f64();
            eprintln!("Navigation and Forms conformance: {duration:.3} s, {conformance:?}");
            let device = host.device_id().ok_or("resident has no simulator")?;
            let seed = seed_source()
                .map_err(exact_apple_tool::Failure::from)
                .and_then(|path| {
                    products::seeded_development(path, &scratch.0.join("seed-stamped"))
                })
                .map(|product| (product.identifier.clone(), product.bundle.clone()));
            let journey = observe(device, "development", development_id, seed, &scratch.0);
            let close = host
                .send(Record::Close)
                .result
                .map_err(|e| e.message.clone())
                .and_then(|answer| match answer {
                    Answered::Closed => Ok(()),
                    other => Err(format!("close: {other:?}")),
                });
            report([
                ("conformance", conformance.map_err(Into::into)),
                ("outside journey", journey),
                ("close", close.map_err(Into::into)),
            ])
        },
    )
}

fn observe(
    device: &str,
    name: &str,
    identifier: &str,
    seed: Result<(String, std::path::PathBuf)>,
    out: &std::path::Path,
) -> Result<()> {
    let seed = seed.and_then(|(identifier, bundle)| {
        journey::install(device, &bundle)?;
        Ok(identifier)
    });
    let seed_name = format!("seed-{name}");
    let mut profiles = vec![(name, identifier)];
    if let Ok(identifier) = &seed {
        profiles.push((&seed_name, identifier));
    }
    let journey = journey::check(device, &profiles, &out.join(format!("observer-{name}")));
    report([
        ("outside journey", journey),
        ("seed publication", seed.map(drop)),
    ])
}

fn check_publications<D>(
    device: D,
    release: impl FnOnce(&D) -> Result<()>,
    development: impl FnOnce(D) -> Result<()>,
) -> Result<()> {
    let release = release(&device);
    let development = development(device);
    report([("release", release), ("development", development)])
}

fn report<const N: usize>(checks: [(&str, Result<()>); N]) -> Result<()> {
    let mut failures = Vec::new();
    for (name, result) in checks {
        match result {
            Ok(()) => eprintln!("{name}: passed"),
            Err(error) => {
                let failure = format!("{name}: {error}");
                eprintln!("{failure}");
                failures.push(failure);
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[test]
fn a_refused_publication_leaves_the_other_observable() {
    use std::cell::Cell;

    for refused in ["development", "release"] {
        let attempts = [Cell::new(0), Cell::new(0)];
        let observe = |name, attempt: &Cell<usize>| {
            attempt.set(attempt.get() + 1);
            if name == refused {
                Err(format!("{name} launch refused").into())
            } else {
                Ok(())
            }
        };
        let result = check_publications(
            (),
            |_| observe("release", &attempts[1]),
            |_| observe("development", &attempts[0]),
        );
        assert_eq!(attempts.map(Cell::into_inner), [1, 1], "{refused}");
        assert!(result.unwrap_err().to_string().contains(refused));
    }
}
