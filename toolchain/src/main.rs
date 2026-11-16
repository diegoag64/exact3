//! The native bootstrap verifies a pin before executing its toolchain.
use exact_toolchain::*;
use std::{path::PathBuf, process::Command};
fn run() -> Result<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [verb, directory, commit, target, origin] = args.as_slice() {
        if verb == "pack" {
            let packed = pack(&Pack {
                directory: directory.into(),
                commit: commit.clone(),
                target: target.clone(),
                origin: origin.into(),
            })?;
            println!("{}", serde_json::to_string(&packed).unwrap());
            return Ok(0);
        }
    }
    if args.len() < 5 || args[3] != "--" {
        return Err(Refusal {
            code: "toolchain.usage",
            reason: "use APP ORIGIN CACHE -- ARGS or pack DIRECTORY COMMIT TARGET ORIGIN".into(),
        });
    }
    let app = PathBuf::from(&args[0])
        .canonicalize()
        .map_err(|e| Refusal {
            code: "toolchain.io",
            reason: e.to_string(),
        })?;
    let f = Fetch {
        hash: pin(&app)?,
        origin: args[1].clone(),
        cache: PathBuf::from(&args[2]),
        target: TARGET.into(),
    };
    let installed = install(&f)?;
    eprintln!("toolchain: fetched_bytes={}", installed.fetched_bytes);
    let directory = installed.directory.canonicalize().map_err(|e| Refusal {
        code: "toolchain.io",
        reason: e.to_string(),
    })?;
    let original_path = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(directory.join("bin")).chain(std::env::split_paths(&original_path));
    let path = std::env::join_paths(paths).map_err(|e| Refusal {
        code: "toolchain.io",
        reason: e.to_string(),
    })?;
    use std::os::unix::process::CommandExt;
    let e = Command::new(directory.join("bin/exact"))
        .args(&args[4..])
        .current_dir(app)
        .env("PATH", path)
        .exec();
    Err(Refusal {
        code: "toolchain.execute",
        reason: e.to_string(),
    })
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(3);
        }
    }
}
