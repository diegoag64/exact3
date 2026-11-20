//! Select the optional Rust evaluator only for a plan that calls app data.
use super::rust_plan::Refusal;
use exact_diag::{Applicability, Class, Diagnostic, Fix, Id, Severity};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn protocol(error: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        "web.rust-bake-protocol",
        format!("Evaluator exchange failed: {error}"),
    )
}

fn invoke(
    plan: &exact_plan::Plan,
    app: &Path,
    package: &str,
) -> Result<(exact_plan::Plan, String), Refusal> {
    let executable = std::env::var_os("EXACT_WEB_BAKE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|path| path.with_file_name("exact-web-bake"))
        })
        .ok_or_else(|| protocol("no executable directory"))?;
    let mut child = Command::new(executable).arg("plan").arg(app).arg(package)
        .stdin(Stdio::piped()).stdout(Stdio::piped())
        .spawn().map_err(|error| Refusal::new(
            "web.rust-bake-tool", format!("Cannot start exact-web-bake ({error}). Run cargo build --release -p exact-web-bake")
        ))?;
    let sent = child.stdin.take().expect("piped").write_all(&plan.encode());
    let output = child.wait_with_output().map_err(protocol)?;
    let mut response = output.stdout.splitn(2, |byte| *byte == b'\n');
    let line = response.next().expect("split includes the leading field");
    let bytes = response
        .next()
        .ok_or_else(|| protocol("missing response line"))?;
    if !output.status.success() {
        let refusal: Refusal = serde_json::from_slice(line).map_err(protocol)?;
        return Err(refusal);
    }
    sent.map_err(protocol)?;
    let digest: String = serde_json::from_slice(line).map_err(protocol)?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(protocol("invalid artifact digest"));
    }
    let plan = exact_plan::Plan::decode(bytes).map_err(protocol)?;
    Ok((plan, digest))
}

fn report(
    error: Refusal,
    name: &str,
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
) -> Box<Diagnostic> {
    let source = error.source.as_deref().unwrap_or(name);
    let at = plan
        .resources
        .iter()
        .find(|row| plan.str(row.source) == source)
        .map_or(source, |row| plan.str(row.name));
    let mut d = Diagnostic::new(
        Id {
            name: "web.rust-bake",
            class: Class::Finding,
            severity: Severity::Error,
            title: "Rust publication evaluation refused",
        },
        format!("App source {source}: {}", error.detail),
    )
    .lost("No site is published.");
    d.id = error.id;
    d.doc = "web/README.md#refusals".into();
    d.range = crate::provenance::declared(map, at, app).ok().flatten();
    d.fixes.push(if d.id == "web.rust-bake-tool" {
        Fix::command(
            "Build exact-web-bake beside exact",
            Applicability::None,
            ["cargo", "build", "--release", "-p", "exact-web-bake"],
        )
    } else {
        Fix::command(
            "Use a checked value-only source with fixed publication arguments, then rebuild",
            Applicability::None,
            [
                "exact",
                "--static-web",
                "build",
                "<app>",
                "--out",
                "<directory>",
            ],
        )
    });
    Box::new(d)
}

pub(super) fn specialize(
    compiled: &mut exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
    name: &str,
    package: &str,
) -> Result<String, Box<Diagnostic>> {
    let (plan, digest) =
        invoke(compiled, app, package).map_err(|error| report(error, name, compiled, map, app))?;
    *compiled = plan;
    Ok(digest)
}
