//! A qualified origin product links a session archive of its own.

use super::*;

pub(super) const RESOURCE: &str = "origin.plan";
const ARCHIVE: &str = "exact_apple_origin";
const PACKAGE: &str = "exact-apple-origin";
pub(super) const START: &str = "_exact_apple_origin_start";

/// Link the Notebook origin product for SDK qualification and size recording.
#[doc(hidden)]
pub fn build(options: Options) -> Result<Product> {
    if options.reference || options.development {
        return Err("origin qualification requires the release host".into());
    }
    let source = root().join("apps/notebook/app.contract");
    app_product_at(
        options,
        ("notebook", &source),
        true,
        false,
        None,
        BuildAction::LinkOrigin,
        None,
    )
}

pub(super) fn archive(out: &Path, target: &str, catalogue: &str, piece: &str) -> Result<PathBuf> {
    if (catalogue, piece) != ("rust", "shown") {
        return Err(format!(
            "origin qualification needs the shown Rust archive, but this plan selects {catalogue}/{piece}"
        )
        .into());
    }
    let directory = archive_directory(out);
    let directory = directory
        .to_str()
        .ok_or("the origin output path is not UTF-8")?;
    let mut args = rust_archive_in(target, directory, PACKAGE);
    args.push("--message-format=json-render-diagnostics".into());
    core_product::artifact_archive(&run("cargo", &args)?, ARCHIVE)
        .ok_or_else(|| "Cargo reported no origin archive".into())
}

pub(super) fn link(args: &mut Vec<String>, bundle: &Path, origin: &origin::Origin) -> Result<()> {
    args.extend(strings(&["-Xlinker", "-u", "-Xlinker", START]));
    fs::write(bundle.join(RESOURCE), &origin.envelope).map_err(|error| error.to_string().into())
}

pub(super) fn unmounted(header: &mut String, swift: &mut String) {
    *header += "void *exact_origin_unmounted_session(void);\n";
    *swift += "func createAppSession(_ b: UnsafePointer<UInt8>?, _ n: Int, _ id: UInt64, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool = true) -> UnsafeMutableRawPointer? { exact_origin_unmounted_session() }\n";
}

pub(super) fn archive_directory(out: &Path) -> PathBuf {
    out.join("rust-origin")
}
