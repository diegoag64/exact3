//! Vector data is baked before linking; only a reached SVG selects either archive.
use super::*;
pub(super) fn prebuild(simulator: bool) -> Result<Vec<PathBuf>> {
    let target = catalogue::target(simulator);
    let mut archives = Vec::new();
    for (suffix, extra) in [
        ("", ""),
        ("-typography", ",'--cfg','exact_typography'"),
        (
            "-native",
            ",'--cfg','exact_typography','--cfg','exact_native'",
        ),
        (
            "-admission",
            ",'--cfg','exact_typography','--cfg','exact_native','--cfg','exact_scene_admission'",
        ),
    ] {
        for images in [false, true] {
            let directory = format!(
                "target/skelios/rust-vectors{suffix}{}",
                if images { "-images" } else { "" }
            );
            let combined = if images {
                ",'--cfg','exact_vector_images'"
            } else {
                ""
            };
            let flags = format!("build.rustflags=['--cfg','exact_vectors'{extra}{combined}]");
            let mut args = strings(&[
                "rustc",
                "--locked",
                "-p",
                "exact-apple-vectors",
                "--release",
                "--lib",
                "--target",
                target,
                "--crate-type",
                "staticlib",
                "--target-dir",
                &directory,
                "--config",
                "apple/tool/release.toml",
                "--config",
                &flags,
            ]);
            archives.push(catalogue::compile(&args)?);
            args[3] = "exact-apple-image-reports".into();
            archives.push(catalogue::compile(&args)?);
        }
    }
    Ok(archives)
}
pub(super) fn swift(
    out: &Path,
    sdk: &str,
    triple: &str,
    development: bool,
    cache: &Path,
) -> Result<PathBuf> {
    let archive = out.join("libExactVectors.a");
    let mut args = strings(&[
        "swiftc",
        "-parse-as-library",
        "-Osize",
        "-whole-module-optimization",
        "-swift-version",
        "5",
        "-module-name",
        "ExactVectors",
        "-sdk",
        sdk,
        "-target",
        triple,
        "-emit-library",
        "-static",
        "-emit-module",
        "-emit-module-path",
    ]);
    args.push(out.join("ExactVectors.swiftmodule").display().to_string());
    if development {
        args.extend(strings(&["-D", "VECTOR_SEEDS"]));
    } else {
        args.extend(strings(&["-Xfrontend", "-disable-reflection-metadata"]));
    }
    source_paths(&mut args, out, sdk);
    args.extend(["VectorRecord", "VectorView"].map(|n| {
        root()
            .join(format!("apple/vectors/swift/{n}.swift"))
            .display()
            .to_string()
    }));
    args.extend(["-o".into(), archive.display().to_string()]);
    run_swift(&args, cache)?;
    Ok(archive)
}
