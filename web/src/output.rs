use crate::diagnostic::{refusal, IO};
use crate::projection::{escape, Page};
use exact_diag::Diagnostic;
use exact_op::{Artifact, Outcome};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

pub(crate) const COVERING_CSS: &str = "[inert]{visibility:hidden}";
pub(crate) const DOCUMENT_END: &str = "</body></html>";

pub(crate) fn covering_script_if(needed: bool) -> String {
    if !needed {
        return String::new();
    }
    format!("document.head.insertAdjacentHTML('beforeend','<style>{COVERING_CSS}</style>');")
}

pub(crate) fn open_document(
    title: &str,
    lang: &str,
    page: &Page,
    styles: (&str, &str),
    viewport: &str,
) -> String {
    let (order, css) = styles;
    let mode = crate::window_mode::attribute(&page.root_mode);
    let title = page.head.title.as_deref().unwrap_or(title);
    let description = if let Some(text) = &page.head.description {
        let text = escape(text);
        format!(r#"<meta name="description" content="{text}">"#)
    } else {
        String::new()
    };
    let launch = &page.request_head.html;
    let (markup, scripts) = if launch.is_empty() {
        (page.html.as_str(), "")
    } else {
        // Projection appends these two fields after the rendered markup.
        page.html
            .split_at(page.html.len() - page.shape_data.len() - page.activation.len())
    };
    format!("<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"viewport\" content=\"width=device-width,initial-scale=1{viewport}\"><link rel=\"icon\" href=\"data:,\">{order}<style>{css}body{{margin:0;font:1rem system-ui,sans-serif}}</style>{description}{}</head><body{mode}>{markup}{launch}{scripts}", escape(lang), escape(title), page.scheme_head)
}

#[cfg(test)]
pub(crate) fn publish(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_recorded(out, files, None)
}

pub(crate) fn publish_recorded(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    receipt: Option<crate::build_record::Receipt>,
) -> Result<Outcome, Box<Diagnostic>> {
    if out.exists() {
        return Err(refusal(
            IO,
            "Output already exists; a build cannot erase unrelated files",
            "Choose a new output destination",
        )
        .into());
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| {
        refusal(
            IO,
            format!("Cannot create output parent: {e}"),
            "Choose a writable output parent directory",
        )
    })?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| {
            refusal(
                IO,
                format!("Cannot timestamp staging directory: {e}"),
                "Set the system clock to a time after the Unix epoch",
            )
        })?
        .as_nanos();
    let stage = parent.join(format!(".exact-site-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&stage).map_err(|e| {
        refusal(
            IO,
            format!("Cannot create staging directory: {e}"),
            "Choose a writable output parent and retry with a new staging path",
        )
    })?;
    let result: Result<Outcome, Box<Diagnostic>> = (|| {
        let mut artifacts = Vec::new();
        let mut measured = Vec::new();
        for (name, bytes) in &files {
            let brotli = brotli_bytes(bytes)?;
            let path = stage.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| {
                refusal(
                    IO,
                    format!("Cannot create artifact directory: {e}"),
                    "Restore write access to the output parent and retry",
                )
            })?;
            std::fs::write(&path, bytes).map_err(|e| {
                refusal(
                    IO,
                    format!("Cannot write artifact: {e}"),
                    "Restore output write access and free disk space, then retry",
                )
            })?;
            let revision = format!("{:x}", Sha256::digest(bytes));
            artifacts.push(Artifact {
                path: out.join(name).to_string_lossy().into_owned(),
                revision,
                bytes: bytes.len() as u64,
            });
            measured.push(json!({"file":name, "raw":bytes.len(), "brotli":brotli}));
        }
        let mut receipt = receipt.map(|r| r.stage(out, &stage)).transpose()?;
        std::fs::rename(&stage, out).map_err(|e| {
            refusal(
                IO,
                format!("Cannot publish staging directory: {e}"),
                "Choose a new output destination in a writable parent and retry",
            )
        })?;
        if let Some(receipt) = &mut receipt {
            receipt.disable_cleanup(true);
        }
        let mut outcome = Outcome::new(
            json!({"files":measured}),
            format!("Built {} files", files.len()),
        );
        outcome.artifacts = artifacts;
        Ok(outcome)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    result
}

// Count the encoded stream without retaining a second copy of the artifact.
fn brotli_bytes(bytes: &[u8]) -> Result<usize, Box<Diagnostic>> {
    let encoder = brotlic::BrotliEncoderOptions::new()
        .quality(brotlic::Quality::best())
        .window_size(brotlic::WindowSize::new(22).expect("22 is a valid Brotli window"))
        .build()
        .map_err(|e| {
            refusal(
                IO,
                format!("Cannot configure Brotli: {e}"),
                "Use Brotli quality 11 and window 22",
            )
        })?;
    let mut encoder = brotlic::CompressorReader::with_encoder(encoder, bytes);
    std::io::copy(&mut encoder, &mut std::io::sink())
        .map(|count| count as usize)
        .map_err(|e| {
            refusal(
                IO,
                format!("Cannot measure Brotli output: {e}"),
                "Retry the build with readable artifact bytes",
            )
            .into()
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn hello_and_notes_build_without_a_runtime_on_path() {
        const CHILD: &str = "EXACT_BROTLI_NO_RUNTIME_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let empty = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "output::tests::hello_and_notes_build_without_a_runtime_on_path",
                    "--nocapture",
                ])
                .env("PATH", empty.path())
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        assert_eq!(
            std::process::Command::new("bun")
                .status()
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        for app in ["hello", "notes"] {
            let temp = tempfile::tempdir().unwrap();
            let result = crate::build(&crate::Build {
                app: root.join("apps").join(app),
                out: temp.path().join("site"),
                development: false,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
            let files = result.result["files"].as_array().unwrap();
            assert_eq!(files.len(), if app == "hello" { 2 } else { 4 });
            for file in files {
                assert!(file["brotli"].as_u64().unwrap() > 0, "{app}: {file}");
            }
        }
    }
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod list_maximum_tests;
