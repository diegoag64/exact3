use exact_js_ts_build::{build_with_default_tools, BuildMode, BuildRequest};
use serde::Deserialize;
use std::io;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Request {
    app_dir: PathBuf,
    contract_dts: String,
    sources: Vec<String>,
    dep_root: Option<PathBuf>,
    dev: bool,
    skip_typecheck: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let request: Request = serde_json::from_reader(io::stdin().lock())?;
    if request.skip_typecheck && !request.dev {
        return Err("skipping type checking requires a development build".into());
    }
    let mode = if request.dev {
        BuildMode::Development {
            skip_typecheck: request.skip_typecheck,
        }
    } else {
        BuildMode::Release
    };
    let result = build_with_default_tools(&BuildRequest {
        app_dir: &request.app_dir,
        entry_file: "app.ts",
        contract_dts: &request.contract_dts,
        expected_sources: &request.sources,
        dep_root: request.dep_root.as_deref(),
        grants: Default::default(),
        mode,
    });
    let result = result
        .as_ref()
        .map(|built| [&*built.bundle_mjs, built.manifest_json.as_str()]);
    serde_json::to_writer(io::stdout().lock(), &result)?;
    Ok(())
}
