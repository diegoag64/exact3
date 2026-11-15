use crate::diagnostic::{refusal, IO};
use exact_diag::Diagnostic;
use exact_op::{Artifact, Outcome};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub(crate) fn publish(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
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
        std::fs::rename(&stage, out).map_err(|e| {
            refusal(
                IO,
                format!("Cannot publish staging directory: {e}"),
                "Choose a new output destination in a writable parent and retry",
            )
        })?;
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

// Compression is a build-time tool call; the emitter links no compressor (P9).
fn brotli_bytes(bytes: &[u8]) -> Result<usize, Box<Diagnostic>> {
    let mut child = Command::new("bun").args(["-e",
        "import{brotliCompressSync,constants}from'node:zlib';const b=await Bun.stdin.arrayBuffer();process.stdout.write(String(brotliCompressSync(Buffer.from(b),{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length))"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|e| refusal(IO, format!("Cannot start Bun for Brotli measurement: {e}"),
            "Install Bun and ensure its executable is on PATH"))?;
    let writing = child.stdin.take().unwrap().write_all(bytes);
    let output = child.wait_with_output().map_err(|e| {
        refusal(
            IO,
            format!("Cannot collect Brotli measurement: {e}"),
            "Restore Bun process access and retry the measurement",
        )
    })?;
    writing.map_err(|e| {
        refusal(
            IO,
            format!("Cannot send input to Bun: {e}"),
            "Ensure Bun can read standard input and retry the measurement",
        )
    })?;
    if !output.status.success() {
        return Err(refusal(
            IO,
            format!(
                "Brotli measurement failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
            "Use a Bun installation with node:zlib Brotli support and retry",
        )
        .into());
    }
    String::from_utf8(output.stdout)
        .map_err(|e| {
            refusal(
                IO,
                format!("Invalid Brotli measurement text: {e}"),
                "Use Bun with UTF-8 standard output and retry",
            )
        })?
        .parse()
        .map_err(|e| {
            refusal(
                IO,
                format!("Invalid Brotli byte count: {e}"),
                "Use Bun with node:zlib Brotli support and numeric standard output",
            )
            .into()
        })
}
