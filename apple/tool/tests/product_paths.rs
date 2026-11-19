#[path = "hourly/mod.rs"]
mod hourly;
use exact_apple_tool::{
    build::{self, Options, Product},
    root, Result,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

fn files(base: &Path, dir: &Path, result: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(base, &path, result);
        } else {
            result.insert(
                path.strip_prefix(base).unwrap().display().to_string(),
                format!("{:x}", Sha256::digest(fs::read(path).unwrap())),
            );
        }
    }
}
fn compare(left: &serde_json::Value, right: &serde_json::Value) -> Vec<String> {
    let mut errors = vec![];
    for app in ["hello", "notes"] {
        let a = &left[app]["files"];
        let b = &right[app]["files"];
        for key in a
            .as_object()
            .unwrap()
            .keys()
            .chain(b.as_object().unwrap().keys())
        {
            if a[key] != b[key] {
                errors.push(format!("{app}/{key}: {} != {}", a[key], b[key]));
            }
        }
    }
    errors.sort();
    errors.dedup();
    errors
}
#[test]
fn changed_bundle_byte_is_refused() {
    let original = serde_json::json!({"hello":{"files":{"Hello":"a","hello.plan":"b"}},"notes":{"files":{"Hello":"c"}}});
    assert!(compare(&original, &original).is_empty());
    for file in ["Hello", "hello.plan"] {
        let mut seed = original.clone();
        seed["hello"]["files"][file] = "changed-byte".into();
        assert_eq!(compare(&original, &seed).len(), 1);
    }
}
#[test]
#[ignore = "builds the real device catalogues and captures complete unsigned bundles"]
fn capture_device_products() -> Result<()> {
    let Some(destination) = std::env::var_os("EXACT_PATH_PRODUCTS") else {
        return Ok(());
    };
    let started = Instant::now();
    // The second checkout builds its own archives regardless of the caller's cache.
    build::prebuild(false)?;
    eprintln!("second checkout catalogue: {:?}", started.elapsed());
    let started = Instant::now();
    write_device_products(Path::new(&destination))?;
    eprintln!(
        "second checkout links and bundle hashes: {:?}",
        started.elapsed()
    );
    Ok(())
}

fn write_device_products(destination: &Path) -> Result<serde_json::Value> {
    let mut products = serde_json::json!({});
    for app in ["hello", "notes"] {
        let product: Product = build::build_app(
            Options {
                simulator: false,
                development: false,
                reference: false,
            },
            app,
        )?;
        fs::copy(
            &product.executable,
            destination.with_extension(format!("{app}.bin")),
        )
        .unwrap();
        let mut hashes = BTreeMap::new();
        files(&product.bundle, &product.bundle, &mut hashes);
        products[app] = serde_json::json!({"product":product,"files":hashes});
    }
    fs::write(destination, serde_json::to_vec_pretty(&products).unwrap()).unwrap();
    Ok(products)
}
fn checked(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?}: {status}");
}
fn capture(checkout: &Checkout, destination: &Path) -> serde_json::Value {
    let target = checkout.path.join("target");
    checked(
        checkout
            .command("cargo")
            .args([
                "test",
                "-p",
                "exact-apple-tool",
                "--test",
                "product_paths",
                "capture_device_products",
                "--",
                "--ignored",
                "--exact",
                "--nocapture",
            ])
            .env("EXACT_PATH_PRODUCTS", destination)
            .env_remove("EXACT_HOURLY_PRODUCTS")
            .env_remove("EXACT_HOURLY_SHARED_PRODUCTS")
            .env_remove("EXACT_HOURLY_PREBUILT")
            .env_remove("EXACT_HOURLY_PUBLISHES")
            .env_remove("EXACT_HOURLY_SWIFT_CACHE")
            .env("CARGO_TARGET_DIR", &target)
            .env("EXACT_HOURLY_PRIVATE_TARGET", &target)
            .env("EXACT_HOURLY_NATIVE_CACHE", "1")
            // Cargo shares the registry with the first build. Only the build outputs are private.
            .env("CARGO_NET_OFFLINE", "true"),
    );
    serde_json::from_slice(&fs::read(destination).unwrap()).unwrap()
}
struct Checkout {
    path: PathBuf,
    lock: fs::File,
}
impl Checkout {
    fn new(root: &Path, temp: &Path) -> io::Result<Self> {
        let temp = temp.canonicalize()?;
        if temp.starts_with(root) {
            return Err(io::Error::other(
                "set TMPDIR to a directory outside the repository",
            ));
        }
        let key = Sha256::digest(root.as_os_str().as_encoded_bytes());
        let path = temp.join(format!(
            "device-path-check-with-a-longer-worktree-name-{key:x}"
        ));
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        Self::remove_tree(&path)?;
        Ok(Self { path, lock })
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.path);
        // A surviving build child holds the lease if its test process is interrupted.
        let fd = self.lock.as_raw_fd();
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command
    }

    fn remove_tree(path: &Path) -> io::Result<()> {
        match fs::remove_dir_all(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}
impl Drop for Checkout {
    fn drop(&mut self) {
        if let Err(error) = Self::remove_tree(&self.path) {
            eprintln!("remove temporary checkout {}: {error}", self.path.display());
        }
    }
}

#[test]
fn checkout_stays_outside_the_repository_and_recovers_an_interruption() {
    let root = root();
    if let Some(temp) = std::env::var_os("EXACT_PATH_INTERRUPTED_CHECKOUT") {
        let checkout = Checkout::new(&root, Path::new(&temp)).unwrap();
        fs::create_dir(&checkout.path).unwrap();
        fs::write(checkout.path.join("unfinished"), b"checkout contents").unwrap();
        std::process::exit(0);
    }
    let error = Checkout::new(&root, &root).err().unwrap();
    assert!(error.to_string().contains("outside the repository"));
    let temp = std::env::temp_dir().join(format!("exact-path-check-seed-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let path = Checkout::new(&root, &temp).unwrap().path.clone();
    checked(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "checkout_stays_outside_the_repository_and_recovers_an_interruption",
            ])
            .env("EXACT_PATH_INTERRUPTED_CHECKOUT", &temp),
    );
    assert!(path.join("unfinished").is_file());
    assert!(!path.canonicalize().unwrap().starts_with(&root));
    let checkout = Checkout::new(&root, &temp).unwrap();
    assert!(
        !path.exists(),
        "the interrupted checkout survived reclamation"
    );
    fs::create_dir(&path).unwrap();
    drop(checkout);
    assert!(!path.exists(), "checkout survived the normal exit");
    fs::remove_dir_all(temp).unwrap();
}

#[test]
#[ignore = "hourly: builds device products in two checkout paths and compares every bundle file"]
fn device_products_ignore_checkout_path() -> Result<()> {
    let root = root();
    let reference = std::env::var("EXACT_PATH_REFERENCE").ok();
    let revision = exact_apple_tool::run(
        "git",
        &[
            "rev-parse".into(),
            "--verify".into(),
            "--end-of-options".into(),
            format!("{}^{{commit}}", reference.as_deref().unwrap_or("HEAD")),
        ],
    )?;
    let output_root = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
        .map_or_else(|| root.join("target"), std::path::PathBuf::from);
    let out = output_root.join(if reference.is_some() {
        "path-reference-products"
    } else {
        "path-products"
    });
    fs::create_dir_all(&out).unwrap();
    let started = Instant::now();
    let checkout = Checkout::new(&root, &std::env::temp_dir()).unwrap();
    checked(
        checkout
            .command("git")
            .current_dir(&root)
            .args(["clone", "--shared", "--no-checkout", "--quiet", "--"])
            .arg(&root)
            .arg(&checkout.path),
    );
    assert!(!checkout.path.canonicalize().unwrap().starts_with(&root));
    checked(
        checkout
            .command("git")
            .args(["checkout", "--quiet", "--detach", &revision]),
    );
    // Check the working tree, including an uncommitted change under review.
    if reference.is_none() {
        let patch = Command::new("git")
            .args(["diff", "--binary", &revision])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(patch.status.success());
        if !patch.stdout.is_empty() {
            let path = checkout.path.join(".git/device-path-working.patch");
            fs::write(&path, patch.stdout).unwrap();
            checked(checkout.command("git").arg("apply").arg(&path));
            fs::remove_file(path).unwrap();
        }
    }
    fs::copy(
        root.join("apple/tool/tests/product_paths.rs"),
        checkout.path.join("apple/tool/tests/product_paths.rs"),
    )
    .unwrap();
    eprintln!(
        "second checkout source preparation: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    hourly::catalogue(false)?;
    eprintln!("first checkout catalogue: {:?}", started.elapsed());
    let started = Instant::now();
    let left = write_device_products(&out.join("original.json"))?;
    eprintln!(
        "first checkout links and bundle hashes: {:?}",
        started.elapsed()
    );
    let right = capture(&checkout, &checkout.path.join("products.json"));
    let path = checkout.path.clone();
    drop(checkout);
    assert!(
        !path.try_exists().unwrap(),
        "temporary checkout survived the comparison"
    );
    for app in ["hello", "notes"] {
        eprintln!(
            "{app}: original {} longer {}",
            left[app]["files"]["Hello"], right[app]["files"]["Hello"]
        );
    }
    let errors = compare(&left, &right);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    Ok(())
}
