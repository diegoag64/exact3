//! Narrow build-time resolution and C++17 bridge compilation for Thin Hermes
//! (`libhermesvmlean_a` + `libjsi` + `libboost_context`, built with
//! `HERMESVM_EXCEPTION_ON_OOM=ON`, `HERMES_ENABLE_INTL=OFF`, and the cumulative
//! external-memory cap patch in `patches/external-memory-cap.patch`; LLP 1198 D5).

use std::env;
use std::path::{Path, PathBuf};

const DEFAULT_RELEASE_DIR: &str = "6badada76-exact-cap1";

fn main() {
    println!("cargo:rerun-if-env-changed=EXACT_HERMES_THIN_DIR");
    println!("cargo:rerun-if-env-changed=EXACT_HERMES_PROFILE");
    println!("cargo:rerun-if-changed=cpp/bridge.h");
    println!("cargo:rerun-if-changed=cpp/bridge.cc");
    println!("cargo:rerun-if-changed=patches/external-memory-cap.patch");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let arch_tag = if target_arch == "aarch64" {
        "arm64"
    } else {
        target_arch.as_str()
    };
    let profile = env::var("EXACT_HERMES_PROFILE").unwrap_or_else(|_| "os-nointl".into());

    let root = resolve_thin_hermes_dir().unwrap_or_else(|msg| {
        panic!("exact-hermes-sys: {msg}");
    });
    let include_dir = root.join("include");
    let hermesc = root.join("bin").join("hermesc");
    let variant_dir_name = format!("{target_os}-{arch_tag}-{profile}");
    let lib_dir = root.join(&variant_dir_name);

    assert!(
        include_dir.is_dir(),
        "exact-hermes-sys: missing include directory {}",
        include_dir.display()
    );
    assert!(
        hermesc.is_file(),
        "exact-hermes-sys: missing hermesc binary {}",
        hermesc.display()
    );
    assert!(
        lib_dir.join("libhermesvmlean_a.a").is_file(),
        "exact-hermes-sys: missing libhermesvmlean_a.a in {}",
        lib_dir.display()
    );

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .file("cpp/bridge.cc")
        .include("cpp")
        .include(&include_dir)
        // Must match the Release/MinSizeRel NDEBUG ABI of libhermesvmlean_a.a.
        .define("NDEBUG", None)
        .flag_if_supported("-fexceptions")
        .flag_if_supported("-Wno-unused-parameter");
    if target_os == "macos" || target_os == "ios" {
        build.flag("-stdlib=libc++");
    }
    build.compile("exact_hermes_bridge");

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=static=hermesvmlean_a");
    println!("cargo:rustc-link-lib=static=jsi");
    println!("cargo:rustc-link-lib=static=boost_context");
    if target_os == "macos" || target_os == "ios" {
        println!("cargo:rustc-link-lib=c++");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Foundation");
    } else if target_os == "linux" {
        println!("cargo:rustc-link-lib=stdc++");
    }

    println!(
        "cargo:rustc-env=EXACT_HERMES_HERMESC_PATH={}",
        hermesc.display()
    );
    println!("cargo:rustc-env=EXACT_HERMES_PROFILE={profile}");
    println!("cargo:rustc-env=EXACT_HERMES_LIB_DIR={}", lib_dir.display());
    println!("cargo:hermesc_path={}", hermesc.display());
}

fn resolve_thin_hermes_dir() -> Result<PathBuf, String> {
    if let Ok(explicit) = env::var("EXACT_HERMES_THIN_DIR") {
        let p = PathBuf::from(explicit);
        if p.is_dir() {
            return Ok(p);
        }
        return Err(format!(
            "EXACT_HERMES_THIN_DIR does not exist: {}",
            p.display()
        ));
    }
    let home = env::var("HOME")
        .or_else(|_| env::var("USERPROFILE"))
        .map_err(|_| "neither EXACT_HERMES_THIN_DIR nor HOME is set".to_string())?;
    let candidate = Path::new(&home)
        .join(".cache")
        .join("exact")
        .join("hermes-thin")
        .join(DEFAULT_RELEASE_DIR);
    if candidate.is_dir() {
        return Ok(candidate);
    }
    Err(format!(
        "patched Thin Hermes cache not found at {} (set EXACT_HERMES_THIN_DIR or build with patches/external-memory-cap.patch)",
        candidate.display()
    ))
}
