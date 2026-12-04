//! Narrow build-time resolution and C++17 bridge compilation for Thin Hermes
//! (`libhermesvmlean_a` + `libjsi` + `libboost_context`, built with
//! `HERMESVM_EXCEPTION_ON_OOM=ON`, `HERMES_ENABLE_INTL=OFF`, and the cumulative
//! external-memory cap patch in `patches/external-memory-cap.patch`; LLP 1198 D5).

use std::env;
use std::path::{Path, PathBuf};

const DEFAULT_RELEASE_DIR: &str = "6badada76-exact-cap1";
const ARCHIVES: [&str; 3] = ["libhermesvmlean_a.a", "libjsi.a", "libboost_context.a"];

pub(crate) struct ResolvedLayout {
    pub include_dir: PathBuf,
    pub hermesc: PathBuf,
    pub lib_dir: PathBuf,
}

fn main() {
    println!("cargo:rerun-if-env-changed=EXACT_HERMES_THIN_DIR");
    println!("cargo:rerun-if-env-changed=EXACT_HERMES_PROFILE");
    println!("cargo:rerun-if-changed=cpp/bridge.h");
    println!("cargo:rerun-if-changed=cpp/bridge.cc");
    println!("cargo:rerun-if-changed=patches/external-memory-cap.patch");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    let profile = env::var("EXACT_HERMES_PROFILE").unwrap_or_else(|_| "os-nointl".into());
    let explicit_dir = env::var("EXACT_HERMES_THIN_DIR").ok();
    let home = env::var("HOME").or_else(|_| env::var("USERPROFILE")).ok();

    let layout = resolve_layout(
        &target_os,
        &target_arch,
        &target_abi,
        &profile,
        explicit_dir.as_deref(),
        home.as_deref(),
    )
    .unwrap_or_else(|msg| panic!("exact-hermes-sys: {msg}"));

    let variant_hermesc = layout.lib_dir.join("hermesc");
    println!("cargo:rerun-if-changed={}", variant_hermesc.display());
    if layout.hermesc != variant_hermesc {
        println!("cargo:rerun-if-changed={}", layout.hermesc.display());
    }
    for archive in ARCHIVES {
        println!(
            "cargo:rerun-if-changed={}",
            layout.lib_dir.join(archive).display()
        );
    }

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .file("cpp/bridge.cc")
        .include("cpp")
        .include(&layout.include_dir)
        // Must match the Release/MinSizeRel NDEBUG ABI of libhermesvmlean_a.a.
        .define("NDEBUG", None)
        .flag_if_supported("-fexceptions")
        .flag_if_supported("-Wno-unused-parameter");
    if env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some() {
        build.define("EXACT_HERMES_DEVELOPMENT", None);
        if env::var_os("CARGO_FEATURE_WIRE_TEST").is_some() {
            build.define("EXACT_HERMES_WIRE_TEST", None);
        }
    }
    if target_os == "macos" || target_os == "ios" {
        build.flag("-stdlib=libc++");
    }
    build.compile("exact_hermes_bridge");

    println!(
        "cargo:rustc-link-search=native={}",
        layout.lib_dir.display()
    );
    println!("cargo:rustc-link-lib=static=hermesvmlean_a");
    println!("cargo:rustc-link-lib=static=jsi");
    println!("cargo:rustc-link-lib=static=boost_context");
    if target_os == "macos" || target_os == "ios" {
        println!("cargo:rustc-link-lib=c++");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Foundation");
    } else if target_os == "linux" {
        println!("cargo:rustc-link-lib=stdc++");
        println!("cargo:rustc-link-lib=icui18n");
        println!("cargo:rustc-link-lib=icuuc");
    }

    println!(
        "cargo:rustc-env=EXACT_HERMES_HERMESC_PATH={}",
        layout.hermesc.display()
    );
    println!("cargo:rustc-env=EXACT_HERMES_PROFILE={profile}");
    println!(
        "cargo:rustc-env=EXACT_HERMES_LIB_DIR={}",
        layout.lib_dir.display()
    );
    println!("cargo:hermesc_path={}", layout.hermesc.display());
}

pub(crate) fn target_tag(target_os: &str, target_arch: &str, target_abi: &str) -> String {
    let os_tag = if target_os == "ios" && target_abi == "sim" {
        "ios-sim"
    } else {
        target_os
    };
    let arch_tag = if target_os != "linux" && target_arch == "aarch64" {
        "arm64"
    } else {
        target_arch
    };
    format!("{os_tag}-{arch_tag}")
}

pub(crate) fn build_hint(target_tag: &str, profile: &str) -> String {
    if matches!(
        target_tag,
        "linux-x86_64" | "linux-aarch64" | "macos-arm64" | "ios-arm64" | "ios-sim-arm64"
    ) {
        format!(
            "build it with: tools/hermes-thin/build.sh --target {target_tag} --profile {profile}"
        )
    } else {
        "set EXACT_HERMES_THIN_DIR or build with patches/external-memory-cap.patch".into()
    }
}

pub(crate) fn resolve_layout(
    target_os: &str,
    target_arch: &str,
    target_abi: &str,
    profile: &str,
    explicit_dir: Option<&str>,
    home: Option<&str>,
) -> Result<ResolvedLayout, String> {
    let tag = target_tag(target_os, target_arch, target_abi);
    let hint = build_hint(&tag, profile);
    let root = resolve_root(explicit_dir, home, &hint)?;
    let include_dir = root.join("include");
    let primary_lib = root.join(format!("{tag}-{profile}"));
    let lib_dir = if !primary_lib.is_dir() && target_os == "linux" && target_arch == "aarch64" {
        let legacy = root.join(format!("linux-arm64-{profile}"));
        if legacy.is_dir() {
            legacy
        } else {
            primary_lib
        }
    } else {
        primary_lib
    };
    if !include_dir.is_dir() {
        return Err(format!(
            "missing include directory {}; {hint}",
            include_dir.display()
        ));
    }
    let variant_hermesc = lib_dir.join("hermesc");
    let shared_hermesc = root.join("bin").join("hermesc");
    let hermesc = if variant_hermesc.is_file() {
        variant_hermesc
    } else if shared_hermesc.is_file() {
        shared_hermesc
    } else {
        return Err(format!(
            "missing hermesc binary {} (or {}); {hint}",
            variant_hermesc.display(),
            shared_hermesc.display()
        ));
    };
    for archive in ARCHIVES {
        if !lib_dir.join(archive).is_file() {
            return Err(format!(
                "missing {archive} in {}; {hint}",
                lib_dir.display()
            ));
        }
    }
    Ok(ResolvedLayout {
        include_dir,
        hermesc,
        lib_dir,
    })
}

fn resolve_root(
    explicit_dir: Option<&str>,
    home: Option<&str>,
    hint: &str,
) -> Result<PathBuf, String> {
    if let Some(explicit) = explicit_dir {
        let p = PathBuf::from(explicit);
        return if p.is_dir() {
            Ok(p)
        } else {
            Err(format!(
                "EXACT_HERMES_THIN_DIR does not exist: {}; {hint}",
                p.display()
            ))
        };
    }
    let home = home.ok_or_else(|| "neither EXACT_HERMES_THIN_DIR nor HOME is set".to_string())?;
    let candidate = Path::new(home)
        .join(".cache/exact/hermes-thin")
        .join(DEFAULT_RELEASE_DIR);
    if candidate.is_dir() {
        return Ok(candidate);
    }
    Err(format!(
        "patched Thin Hermes cache not found at {}; {hint} (or set EXACT_HERMES_THIN_DIR)",
        candidate.display()
    ))
}
