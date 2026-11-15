use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

#[path = "receipt_schema.rs"]
mod receipt_schema;

pub(crate) const RELEASE_TAG: &str = "hermes-vanilla-d412d3bd8512-v6";
const DEFAULT_RELEASE_BASE_URL: &str = "https://github.com/expo/ibex/releases/download";
pub(crate) const CACHE_ARCHIVE: &str = ".hermes-lean-sys-bundle.tar.gz";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BundlePin {
    pub target: &'static str,
    pub asset: &'static str,
    pub sha256: &'static str,
}

// @ref LLP 0057.000 — this table is the trust root for
// the compiler/VM identity shared by the bindings and the owning runtime.
// These are the authenticated immutable v6 release digests. Keep this tag and
// complete table together until a successor release is published and every
// archive attestation is verified; scripts/update-hermes-lean-sys-pins.mjs
// performs that single transition.
pub(crate) const PINNED_BUNDLES: &[BundlePin] = &[
    BundlePin {
        target: "aarch64-apple-darwin",
        asset: "hermes-vanilla-aarch64-apple-darwin.tar.gz",
        sha256: "e6db264a7531461dae40aecda87163db7e5470ca58036885683c4914d2d2c5db",
    },
    BundlePin {
        target: "x86_64-apple-darwin",
        asset: "hermes-vanilla-x86_64-apple-darwin.tar.gz",
        sha256: "1b20955cfc8eb40dfe53473f45a863aa126fa88bbe8676eae444a78d629475e0",
    },
    BundlePin {
        target: "aarch64-apple-ios",
        asset: "hermes-vanilla-aarch64-apple-ios.tar.gz",
        sha256: "472c2c0e2489c6f6b84b051571b14ce73328ca09edf56ca01409d26204e568bf",
    },
    BundlePin {
        target: "aarch64-apple-ios-sim",
        asset: "hermes-vanilla-universal-apple-ios-simulator.tar.gz",
        sha256: "38552a30f15da5cff57839ba606f2319ebb1552372d3170badf7016dbc599b65",
    },
    BundlePin {
        target: "x86_64-apple-ios",
        asset: "hermes-vanilla-universal-apple-ios-simulator.tar.gz",
        sha256: "38552a30f15da5cff57839ba606f2319ebb1552372d3170badf7016dbc599b65",
    },
    BundlePin {
        target: "aarch64-apple-tvos",
        asset: "hermes-vanilla-aarch64-apple-tvos.tar.gz",
        sha256: "21096358ebd6c899396a233558d3529cb5a3bc72722393382c95a3efdb62077d",
    },
    BundlePin {
        target: "aarch64-apple-tvos-sim",
        asset: "hermes-vanilla-aarch64-apple-tvos-simulator.tar.gz",
        sha256: "80b0044cf5ff2b1db484eede6e00aeb70dc6def6087fd65d437d4cc625fe1319",
    },
    BundlePin {
        target: "x86_64-unknown-linux-gnu",
        asset: "hermes-vanilla-x86_64-unknown-linux-gnu.tar.gz",
        sha256: "44cf949d369b2e5386d114a47b9cee7ce3da469037626e55cb357bd0515c0e5a",
    },
    BundlePin {
        target: "aarch64-unknown-linux-gnu",
        asset: "hermes-vanilla-aarch64-unknown-linux-gnu.tar.gz",
        sha256: "0ba28748512bb5d437952cb4037cd85e235a982ba16d0c2cb9cf0d7330b72e05",
    },
    BundlePin {
        target: "aarch64-linux-android",
        asset: "hermes-vanilla-aarch64-linux-android.tar.gz",
        sha256: "7f6995e31dee7dd75aebf270c6af73a581f233399fce5aaee49d179d7248a9d6",
    },
    BundlePin {
        target: "x86_64-pc-windows-msvc",
        asset: "hermes-vanilla-x86_64-pc-windows-msvc.tar.gz",
        sha256: "a16901a5fef798e9cc6fd7a2da0f76a27da2632d1dfdd476efa2f8eef4cd1217",
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InstallOrigin {
    Override,
    Repository,
    Bundle,
}

#[derive(Debug)]
struct InstallLayout {
    root: PathBuf,
    include_dir: PathBuf,
    lib_root: PathBuf,
    vm_archive: PathBuf,
    lean_vm_archive: PathBuf,
    icu_i18n_archive: Option<PathBuf>,
    icu_uc_archive: Option<PathBuf>,
    icu_data_archive: Option<PathBuf>,
    icu_en_data_archive: Option<PathBuf>,
    icu_full_data_archive: Option<PathBuf>,
    icu_trimmed_filter: Option<PathBuf>,
    icu_en_filter: Option<PathBuf>,
    origin: InstallOrigin,
    requires_receipt: bool,
    target: String,
}

#[derive(Debug)]
pub(crate) struct EngineInstall {
    pub root: PathBuf,
    pub include_dir: PathBuf,
    pub lib_root: PathBuf,
    pub vm_archive: PathBuf,
    pub lean_vm_archive: Option<PathBuf>,
    pub icu_i18n_archive: Option<PathBuf>,
    pub icu_uc_archive: Option<PathBuf>,
    pub icu_data_archive: Option<PathBuf>,
    pub icu_en_data_archive: Option<PathBuf>,
    pub icu_full_data_archive: Option<PathBuf>,
    pub icu_trimmed_filter: Option<PathBuf>,
    pub icu_en_filter: Option<PathBuf>,
    pub hermesc: PathBuf,
    pub authenticated_archive_digests: BTreeMap<PathBuf, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LinkArchive {
    pub library: String,
    pub source: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PreparedLinkArchive {
    pub library: String,
    /// The receipt-authenticated bundle input. R-e continues to name this
    /// archive and its receipt digest even when rustc links a thin derivative.
    pub source: PathBuf,
    /// The path placed on rustc's native-library search path. Apple Simulator
    /// closures place every member in one freshly populated content-addressed
    /// directory, whether the member was copied or thinned.
    pub linked: PathBuf,
    /// Digest captured while copying `source` through its one open handle.
    /// Present for Apple Simulator closures.
    pub source_digest: Option<String>,
    /// Digest of `linked` when it is an OUT_DIR derivative of `source`.
    pub derivative_digest: Option<String>,
}

/// Keep the receipt's VM → ICU → platform-runtime order, swapping only the
/// selected ICU data tier. Static archives remain bundled in Rust rlibs so
/// an Apple staticlib also carries them to Xcode.
pub(crate) fn native_link_lines(
    target_os: &str,
    target_vendor: &str,
    archives: &[PreparedLinkArchive],
    icu: Option<(&Path, &str)>,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut search_paths = Vec::new();
    for archive in archives {
        let parent = archive
            .linked
            .parent()
            .expect("native archive has a parent");
        if !search_paths.contains(&parent) {
            search_paths.push(parent);
            lines.push(format!("rustc-link-search=native={}", parent.display()));
        }
    }
    for archive in archives {
        lines.push(format!("rustc-link-lib=static={}", archive.library));
    }
    if let Some((root, data)) = icu {
        if !search_paths.contains(&root) {
            lines.push(format!("rustc-link-search=native={}", root.display()));
        }
        for library in ["icui18n", "icuuc", data] {
            lines.push(format!("rustc-link-lib=static={library}"));
        }
    }
    if !archives.is_empty() {
        let libraries: &[&str] = if target_vendor == "apple" {
            &["c++", "framework=CoreFoundation", "framework=Foundation"]
        } else if target_os == "android" {
            &["c++_static", "c++abi", "log", "dl", "m"]
        } else if target_os == "windows" {
            &["icuuc", "icuin", "dbghelp", "version", "psapi", "winmm"]
        } else {
            &["static=tinfo", "stdc++", "dl", "pthread", "m"]
        };
        lines.extend(
            libraries
                .iter()
                .map(|library| format!("rustc-link-lib={library}")),
        );
    }
    lines
}

#[derive(Debug)]
#[allow(dead_code)]
pub(crate) struct ValidatedHostBundle {
    pub root: PathBuf,
    pub hermesc: PathBuf,
    pub bytecode_version: String,
}

pub(crate) fn watched_inputs(install: &EngineInstall, target: &str) -> Vec<PathBuf> {
    let windows = target.ends_with("-pc-windows-msvc");
    let mut paths = BTreeSet::from([
        install.root.clone(),
        install.include_dir.clone(),
        install.vm_archive.clone(),
        install.hermesc.clone(),
        install.root.join("hermes-input-receipt.json"),
        install.root.join(CACHE_ARCHIVE),
    ]);
    if let Some(lean_vm_archive) = &install.lean_vm_archive {
        paths.insert(lean_vm_archive.clone());
    }
    for archive in if windows {
        ["jsi.lib", "boost_context.lib"]
    } else {
        ["libjsi.a", "libboost_context.a"]
    } {
        paths.insert(install.lib_root.join(archive));
    }
    for path in [
        &install.icu_i18n_archive,
        &install.icu_uc_archive,
        &install.icu_data_archive,
        &install.icu_en_data_archive,
        &install.icu_full_data_archive,
        &install.icu_trimmed_filter,
        &install.icu_en_filter,
    ]
    .into_iter()
    .flatten()
    {
        paths.insert(path.clone());
    }
    if target.ends_with("-unknown-linux-gnu") {
        paths.insert(install.lib_root.join("libtinfo.a"));
    }
    paths.into_iter().collect()
}

/// The inputs to name in `cargo:rerun-if-changed`. Cargo treats a watched path
/// that doesn't exist as permanently stale, which would rerun this script (and
/// rehash the engine) on every build of a layout that lacks, say, the retained
/// cache archive. The root is always watched, and Cargo scans a watched
/// directory recursively, so a file created later still triggers a rerun.
pub(crate) fn rerun_paths(install: &EngineInstall, target: &str) -> Vec<PathBuf> {
    watched_inputs(install, target)
        .into_iter()
        .filter(|path| *path == install.root || path.exists())
        .collect()
}

#[derive(Debug)]
pub(crate) struct DownloadOptions {
    pub cache_root: PathBuf,
    pub release_base_url: String,
    pub offline: bool,
    pub installer_manifest: PathBuf,
}

#[derive(Deserialize)]
struct Receipt {
    engine: ReceiptEngine,
    #[serde(default)]
    compiler: Option<ReceiptCompiler>,
    #[serde(default)]
    bytecode: Option<ReceiptBytecode>,
}

#[derive(Deserialize)]
struct ReceiptEngine {
    binary: String,
    #[serde(rename = "binaryDigest")]
    binary_digest: String,
}

#[derive(Deserialize)]
struct ReceiptCompiler {
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Deserialize)]
struct ReceiptBytecode {
    version: serde_json::Value,
}

struct ReceiptClaims {
    engine_binary: String,
    engine_digest: String,
    compiler_digest: Option<String>,
    bytecode_version: Option<String>,
    archive_digests: Option<BTreeMap<String, String>>,
    icu: Option<receipt_schema::CanonicalIcuReceipt>,
}

/// The per-target install override's name: `HERMES_LEAN_SYS_DIR_` and the
/// Rust target with `-` and `.` as `_`.
pub(crate) fn target_override_variable(target: &str) -> String {
    format!("HERMES_LEAN_SYS_DIR_{}", target.replace(['-', '.'], "_"))
}

pub(crate) fn pin_for_target(target: &str) -> Result<&'static BundlePin, String> {
    PINNED_BUNDLES
       .iter()
       .find(|pin| pin.target == target)
       .ok_or_else(|| {
            format!(
                "unsupported Hermes target {target}; set {} (or HERMES_LEAN_SYS_DIR) to a complete local install",
                target_override_variable(target)
            )
        })
}

pub(crate) fn parse_pin_sha256(value: &str) -> Result<String, String> {
    if value.starts_with("TODO_I3_V4_SHA256_") {
        return Err(format!(
            "the Hermes bundle digest pin {value} is awaiting publication; set HERMES_LEAN_SYS_DIR to a complete local install"
        ));
    }
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!(
            "invalid pinned Hermes archive SHA-256 {value:?}; expected 64 hexadecimal digits"
        ));
    }
    Ok(value.to_ascii_lowercase())
}

pub(crate) fn download_options_from_env(manifest_dir: &Path) -> Result<DownloadOptions, String> {
    let cargo_home = match env::var_os("CARGO_HOME") {
        Some(path) if !path.is_empty() => PathBuf::from(path),
        _ => default_cargo_home()?,
    };
    let crates_dir = manifest_dir.parent().ok_or_else(|| {
        format!(
            "cannot locate the Ibex crates directory above {}",
            manifest_dir.display()
        )
    })?;
    Ok(DownloadOptions {
        cache_root: cargo_home.join("hermes-lean-sys"),
        release_base_url: env::var("HERMES_LEAN_SYS_MIRROR")
            .unwrap_or_else(|_| DEFAULT_RELEASE_BASE_URL.to_owned()),
        offline: env_truthy("CARGO_NET_OFFLINE") || env_truthy("HERMES_LEAN_SYS_OFFLINE"),
        installer_manifest: crates_dir
            .join("hermes-lean-sys-installer")
            .join("Cargo.toml"),
    })
}

pub(crate) fn installer_command(options: &DownloadOptions) -> String {
    if options.installer_manifest.is_file() {
        format!(
            "cargo run --manifest-path {:?} --",
            options.installer_manifest
        )
    } else {
        // A vendored copy of hermes-lean-sys alone has no sibling installer.
        format!(
            "hermes-lean-sys-installer (not found at {:?}; vendor crates/hermes-lean-sys-installer \
             beside hermes-lean-sys from the same Ibex revision, or run it from an Ibex checkout \
             whose hermes-lean-sys pins the same release tag and digest)",
            options.installer_manifest
        )
    }
}

fn default_cargo_home() -> Result<PathBuf, String> {
    env::var_os("HOME")
        .filter(|path| !path.is_empty())
        .or_else(|| env::var_os("USERPROFILE").filter(|path| !path.is_empty()))
        .map(|home| PathBuf::from(home).join(".cargo"))
        .ok_or_else(|| {
            "cannot determine Cargo home; set CARGO_HOME or HERMES_LEAN_SYS_DIR".to_owned()
        })
}

fn env_truthy(name: &str) -> bool {
    env::var(name)
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

pub(crate) fn resolve_engine_directory(
    repo_root: &Path,
    target: &str,
    host: &str,
    require_lean: bool,
) -> Result<EngineInstall, String> {
    let manifest_dir = repo_root.join("crates").join("hermes-lean-sys");
    let mut validated_bundle_compiler = None;
    // A target-qualified override (`HERMES_LEAN_SYS_DIR_aarch64_linux_android`,
    // as the `cc` crate names its per-target variables) selects an install for
    // one target only, so a cross build's host instance (a build-dependency)
    // keeps its pinned bundle while the target uses a local one.
    let overridden = env::var_os(target_override_variable(target))
        .or_else(|| env::var_os("HERMES_LEAN_SYS_DIR"));
    let target_layout = if let Some(overridden) = overridden {
        install_layout(PathBuf::from(overridden), target, InstallOrigin::Override)
    } else {
        let pin = pin_for_target(target)?;
        if let Some(root) = repository_install_root(repo_root, target) {
            install_layout(root, target, InstallOrigin::Repository)
        } else {
            let options = download_options_from_env(&manifest_dir)?;
            let root = if target == host {
                let bundle = acquire_validated_host_bundle(pin, &options, target, require_lean)?;
                let root = bundle.root.clone();
                validated_bundle_compiler = Some(bundle);
                root
            } else {
                let host_pin = pin_for_target(host).map_err(|_| {
                    format!(
                        "unsupported Hermes compiler host {host}; set HERMES_LEAN_SYS_DIR cannot replace the required pinned host compiler bundle for cross compilation"
                    )
                })?;
                let host_bundle = acquire_validated_host_bundle(host_pin, &options, host, false)?;
                let root = acquire_validated_target_bundle(
                    pin,
                    &options,
                    target,
                    &host_bundle,
                    require_lean,
                )?;
                validated_bundle_compiler = Some(host_bundle);
                root
            };
            install_layout(root, target, InstallOrigin::Bundle)
        }
    };

    validate_layout(&target_layout, require_lean)?;
    let (hermesc, bytecode_version) = if let Some(bundle) = validated_bundle_compiler {
        (bundle.hermesc, bundle.bytecode_version)
    } else if target != host {
        let host_pin = pin_for_target(host).map_err(|_| {
            format!(
                "unsupported Hermes compiler host {host}; set HERMES_LEAN_SYS_DIR cannot replace the required pinned host compiler bundle for cross compilation"
            )
        })?;
        let options = download_options_from_env(&manifest_dir)?;
        let bundle = acquire_validated_host_bundle(host_pin, &options, host, false)?;
        (bundle.hermesc, bundle.bytecode_version)
    } else if target_layout.origin == InstallOrigin::Repository {
        let compiler = repository_hermesc(repo_root, host)?;
        let version = validate_compiler_bundle(&target_layout, &compiler)?;
        (compiler, version)
    } else {
        let local = compiler_in_bundle_or_install(&target_layout.root, host);
        let compiler = if local.is_file() || target_layout.origin != InstallOrigin::Override {
            local
        } else if repository_install_root(repo_root, target)
            .as_deref()
            .is_some_and(|repository_root| same_location(repository_root, &target_layout.root))
        {
            repository_hermesc(repo_root, host)?
        } else {
            local
        };
        let version = validate_compiler_bundle(&target_layout, &compiler)?;
        (compiler, version)
    };

    if !hermesc.is_file() {
        return Err(format!(
            "hermesc not found at {}; set HERMES_LEAN_SYS_DIR to a complete local install",
            hermesc.display()
        ));
    }
    let engine_digest = digest_file(&target_layout.vm_archive)?;
    validate_receipt(
        &target_layout,
        &hermesc,
        target == host,
        &engine_digest,
        &bytecode_version,
    )?;

    let lean_vm_archive = authenticated_lean_archive(&target_layout);
    let authenticated_archive_digests = authenticated_archive_digests(&target_layout)?;

    Ok(EngineInstall {
        root: target_layout.root,
        include_dir: target_layout.include_dir,
        lib_root: target_layout.lib_root,
        vm_archive: target_layout.vm_archive,
        lean_vm_archive,
        icu_i18n_archive: target_layout.icu_i18n_archive,
        icu_uc_archive: target_layout.icu_uc_archive,
        icu_data_archive: target_layout.icu_data_archive,
        icu_en_data_archive: target_layout.icu_en_data_archive,
        icu_full_data_archive: target_layout.icu_full_data_archive,
        icu_trimmed_filter: target_layout.icu_trimmed_filter,
        icu_en_filter: target_layout.icu_en_filter,
        hermesc,
        authenticated_archive_digests,
    })
}

pub(crate) fn repository_install_root(repo_root: &Path, target: &str) -> Option<PathBuf> {
    let root = if matches!(target, "aarch64-apple-darwin" | "x86_64-apple-darwin") {
        repo_root.join("ios/Frameworks-vanilla")
    } else if target == "aarch64-apple-tvos" {
        repo_root.join("tvos/Frameworks-vanilla")
    } else if target == "aarch64-apple-tvos-sim" {
        repo_root.join("tvos-simulator/Frameworks-vanilla")
    } else if target.ends_with("-pc-windows-msvc") {
        let arch = if target.starts_with("x86_64-") {
            "x64"
        } else if target.starts_with("aarch64-") {
            "arm64"
        } else {
            return None;
        };
        repo_root.join(format!("tools/hermes-vanilla/windows-{arch}"))
    } else if target.ends_with("-unknown-linux-gnu") {
        repo_root.join("linux/Frameworks-vanilla")
    } else {
        return None;
    };
    root.is_dir().then_some(root)
}

fn install_layout(root: PathBuf, target: &str, origin: InstallOrigin) -> InstallLayout {
    let bundle_layout = root.join("include").is_dir() || root.join("lib").is_dir();
    let (include_dir, lib_root) = if bundle_layout {
        (root.join("include"), root.join("lib"))
    } else {
        let lib_dir = if target.contains("-apple-") {
            "macos-static"
        } else if target.ends_with("-pc-windows-msvc") {
            "windows-static"
        } else {
            "linux-static"
        };
        (root.join("hermes-headers"), root.join(lib_dir))
    };
    let (archive, lean_archive) = if target.ends_with("-pc-windows-msvc") {
        ("hermesvm_a.lib", "hermesvmlean_a.lib")
    } else {
        ("libhermesvm_a.a", "libhermesvmlean_a.a")
    };
    let bundled_icu = target.ends_with("-unknown-linux-gnu") || target == "aarch64-linux-android";
    let intl_data = target.ends_with("-unknown-linux-gnu")
        || (target == "aarch64-linux-android"
            && read_regular_file(&root.join("hermes-input-receipt.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                .is_some_and(|document| {
                    receipt_schema::validate(&document, Some(target)).is_ok()
                        && document["build"]["flags"].as_array().is_some_and(|flags| {
                            flags
                                .iter()
                                .any(|flag| flag.as_str() == Some("-DHERMES_ENABLE_INTL=true"))
                        })
                }));
    InstallLayout {
        icu_i18n_archive: bundled_icu.then(|| lib_root.join("libicui18n.a")),
        icu_uc_archive: bundled_icu.then(|| lib_root.join("libicuuc.a")),
        icu_data_archive: bundled_icu.then(|| lib_root.join("libicudata.a")),
        icu_en_data_archive: intl_data.then(|| lib_root.join("libicudata-en.a")),
        icu_full_data_archive: intl_data.then(|| lib_root.join("libicudata-full.a")),
        icu_trimmed_filter: intl_data
            .then(|| root.join("share").join("icu").join("filters-root-en.json")),
        icu_en_filter: intl_data
            .then(|| root.join("share").join("icu").join("filters-en-intl.json")),
        root,
        include_dir,
        vm_archive: lib_root.join(archive),
        lean_vm_archive: lib_root.join(lean_archive),
        lib_root,
        origin,
        requires_receipt: bundle_layout,
        target: target.to_owned(),
    }
}

fn repository_hermesc(repo_root: &Path, host: &str) -> Result<PathBuf, String> {
    let (os, arch, suffix) = if host == "aarch64-apple-darwin" {
        ("macos", "arm64", "")
    } else if host == "x86_64-apple-darwin" {
        ("macos", "x64", "")
    } else if host == "aarch64-unknown-linux-gnu" {
        ("linux", "arm64", "")
    } else if host == "x86_64-unknown-linux-gnu" {
        ("linux", "x64", "")
    } else if host == "x86_64-pc-windows-msvc" {
        ("windows", "x64", ".exe")
    } else {
        return Err(format!(
            "unsupported Hermes compiler host {host}; set HERMES_LEAN_SYS_DIR does not change which host can execute hermesc"
        ));
    };
    Ok(repo_root
        .join("tools/hermes-vanilla")
        .join(format!("hermesc-{os}-{arch}{suffix}")))
}

fn compiler_in_bundle_or_install(root: &Path, host: &str) -> PathBuf {
    let name = if host.ends_with("-pc-windows-msvc") {
        "hermesc.exe"
    } else {
        "hermesc"
    };
    [root.join("bin").join(name), root.join(name)]
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| root.join("bin").join(name))
}

fn same_location(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn validate_layout(layout: &InstallLayout, require_lean: bool) -> Result<(), String> {
    let mut required = vec![
        ("Hermes headers", &layout.include_dir, true),
        ("Hermes library directory", &layout.lib_root, true),
        ("Hermes VM archive", &layout.vm_archive, false),
    ];
    if require_lean {
        required.push(("lean Hermes VM archive", &layout.lean_vm_archive, false));
    }
    for (label, path) in [
        ("ICU i18n code archive", &layout.icu_i18n_archive),
        ("ICU Unicode code archive", &layout.icu_uc_archive),
        ("base ICU data archive", &layout.icu_data_archive),
        ("English-Intl ICU data archive", &layout.icu_en_data_archive),
        ("full ICU data archive", &layout.icu_full_data_archive),
        ("base ICU data filter", &layout.icu_trimmed_filter),
        ("English-Intl ICU data filter", &layout.icu_en_filter),
    ] {
        if let Some(path) = path {
            required.push((label, path, false));
        }
    }
    for (label, path, want_dir) in required {
        let exists = if want_dir {
            path.is_dir()
        } else {
            path.is_file()
        };
        if !exists {
            return Err(format!(
                "{label} not found at {}; set HERMES_LEAN_SYS_DIR to a complete local install{} or populate the pinned bundle cache",
                path.display(),
                if require_lean && label == "lean Hermes VM archive" {
                    " containing the lean archive"
                } else {
                    ""
                },
            ));
        }
    }
    Ok(())
}

fn validate_compiler_bundle(layout: &InstallLayout, compiler: &Path) -> Result<String, String> {
    if !compiler.is_file() {
        return Err(format!("hermesc not found at {}", compiler.display()));
    }
    authenticate_compiler(layout, compiler)?;
    let engine_digest = digest_file(&layout.vm_archive)?;
    let bytecode_version = hermesc_bytecode_version(compiler)?;
    validate_receipt(layout, compiler, true, &engine_digest, &bytecode_version)?;
    Ok(bytecode_version)
}

/// Apply the same layout, compiler, receipt, and archive checks that the build
/// resolver applies to a native bundle, without consulting repository layouts.
/// Both the build resolver and explicit installer use this while a downloaded
/// bundle is still staged, before `acquire_bundle` publishes its cache entry.
#[allow(dead_code)]
pub(crate) fn validate_host_bundle(
    root: PathBuf,
    target: &str,
    require_lean: bool,
) -> Result<ValidatedHostBundle, String> {
    let layout = install_layout(root, target, InstallOrigin::Bundle);
    validate_layout(&layout, require_lean)?;
    let hermesc = compiler_in_bundle_or_install(&layout.root, target);
    let bytecode_version = validate_compiler_bundle(&layout, &hermesc)?;
    Ok(ValidatedHostBundle {
        root: layout.root,
        hermesc,
        bytecode_version,
    })
}

/// Apply the build resolver's target-side checks using the already
/// authenticated host compiler identity and HBC version. Cross bundles carry
/// their own compiler, but Cargo never executes it on the host and therefore
/// does not require it to have the host compiler's independently built digest.
#[allow(dead_code)]
pub(crate) fn validate_target_bundle(
    root: PathBuf,
    target: &str,
    host: &ValidatedHostBundle,
    require_lean: bool,
) -> Result<(), String> {
    let layout = install_layout(root, target, InstallOrigin::Bundle);
    validate_layout(&layout, require_lean)?;
    let engine_digest = digest_file(&layout.vm_archive)?;
    validate_receipt(
        &layout,
        &host.hermesc,
        false,
        &engine_digest,
        &host.bytecode_version,
    )?;
    validate_bundle_files(&layout)
}

// Publication admits the whole bundle, including files this build will not link.
// Intl selection must not decide which receipt claims are checked here.
fn validate_bundle_files(layout: &InstallLayout) -> Result<(), String> {
    let path = layout.root.join("hermes-input-receipt.json");
    let bytes = read_regular_file(&path)?;
    let document: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
    let receipt = receipt_schema::validate(
        &document,
        Some(receipt_schema::bundle_target_for_rust_target(
            &layout.target,
        )),
    )?;
    let verify = |relative: &str, expected: &str| -> Result<(), String> {
        let file = safe_relative_path(&layout.root, Path::new(relative))?;
        let actual = digest_file(&file)?;
        if actual != expected {
            return Err(format!(
                "{} records {} digest {}, but the bundled file has {}",
                path.display(),
                relative,
                expected,
                actual
            ));
        }
        Ok(())
    };
    for name in ["archives", "headers"] {
        for entry in document[name].as_array().expect("validated manifest") {
            verify(
                entry["path"].as_str().expect("validated path"),
                entry["digest"].as_str().expect("validated digest"),
            )?;
        }
    }
    if let Some(binary) = document["compiler"]["binary"].as_str() {
        verify(binary, &receipt.compiler_digest)?;
    }
    if let Some(icu) = &receipt.icu {
        verify(&icu.trimmed_filter_path, &icu.trimmed_filter_digest)?;
        verify(&icu.en_filter_path, &icu.en_filter_digest)?;
    }
    if layout.target == "aarch64-linux-android" {
        for name in [
            "libjsi.a",
            "libboost_context.a",
            "libicui18n.a",
            "libicuuc.a",
            "libicudata.a",
        ] {
            let relative = relative_install_path(&layout.root, &layout.lib_root.join(name))?;
            if !receipt.archive_digests().contains_key(&relative) {
                return Err(format!(
                    "{} does not bind required Android archive {}",
                    path.display(),
                    relative
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn acquire_validated_host_bundle(
    pin: &BundlePin,
    options: &DownloadOptions,
    target: &str,
    require_lean: bool,
) -> Result<ValidatedHostBundle, String> {
    let bytecode_version = RefCell::new(None);
    let root = acquire_bundle(pin, options, |candidate| {
        let bundle = validate_host_bundle(candidate.to_path_buf(), target, require_lean)?;
        *bytecode_version.borrow_mut() = Some(bundle.bytecode_version);
        Ok(())
    })?;
    let bytecode_version = bytecode_version
        .into_inner()
        .expect("successful admission ran the host bundle validator");
    let layout = install_layout(root, target, InstallOrigin::Bundle);
    let hermesc = compiler_in_bundle_or_install(&layout.root, target);
    Ok(ValidatedHostBundle {
        root: layout.root,
        hermesc,
        bytecode_version,
    })
}

pub(crate) fn acquire_validated_target_bundle(
    pin: &BundlePin,
    options: &DownloadOptions,
    target: &str,
    host: &ValidatedHostBundle,
    require_lean: bool,
) -> Result<PathBuf, String> {
    acquire_bundle(pin, options, |candidate| {
        validate_target_bundle(candidate.to_path_buf(), target, host, require_lean)
    })
}

include!("build_support/receipt.rs");

pub(crate) fn digest_file(path: &Path) -> Result<String, String> {
    let mut file = open_regular_file(path)?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut DigestWriter(&mut digest))
        .map_err(|error| format!("cannot hash {}: {error}", path.display()))?;
    Ok(format!("sha256-{:x}", digest.finalize()))
}

include!("build_support/simulator.rs");

pub(crate) fn hermesc_bytecode_version(hermesc: &Path) -> Result<String, String> {
    let output = std::process::Command::new(hermesc)
        .arg("-version")
        .output()
        .map_err(|error| format!("cannot run {}: {error}", hermesc.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} -version failed with {}",
            hermesc.display(),
            output.status
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    text.lines()
        .find_map(|line| line.trim().strip_prefix("HBC bytecode version:"))
        .map(str::trim)
        .filter(|version| !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "{} did not report an HBC bytecode version",
                hermesc.display()
            )
        })
}

include!("build_support/acquire.rs");
