//! The native bootstrap verifies a pin before executing its toolchain.
use exact_toolchain::*;
use std::{path::Path, process::Command};
fn run() -> Result<i32> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string())
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| Refusal {
            code: "toolchain.argument-encoding",
            reason: "use UTF-8 bootstrap arguments".into(),
        })?;
    if args.first().is_some_and(|s| s == "pack") && args.len() == 7 {
        let component: Component =
            serde_json::from_str(&format!("\"{}\"", args[5])).map_err(|e| Refusal {
                code: "toolchain.usage",
                reason: e.to_string(),
            })?;
        let parts =
            serde_json::from_str(&std::fs::read_to_string(&args[6]).map_err(|e| Refusal {
                code: "toolchain.io",
                reason: e.to_string(),
            })?)
            .map_err(|e| Refusal {
                code: "toolchain.manifest-mismatch",
                reason: e.to_string(),
            })?;
        let packed = pack_component(
            &Pack {
                directory: args[1].clone().into(),
                commit: args[2].clone(),
                target: args[3].clone(),
                origin: args[4].clone().into(),
            },
            component,
            parts,
        )?;
        println!("{}", serde_json::to_string(&packed).unwrap());
        return Ok(0);
    }
    let verify_requested = args.get(3).is_some_and(|s| s == "--verify");
    let split = if verify_requested { 4 } else { 3 };
    if args.len() <= split + 1 || args[split] != "--" {
        return Err(Refusal {
            code: "toolchain.usage",
            reason: "use APP ORIGIN CACHE -- ARGS or pack DIRECTORY COMMIT TARGET ORIGIN".into(),
        });
    }
    // The app is resolved once and run from there; the separation is given its spelling, so
    // one that passes through the origin is refused.
    let spelt = Path::new(&args[0]);
    let app = spelt.canonicalize().map_err(|e| Refusal {
        code: "toolchain.io",
        reason: e.to_string(),
    })?;
    let origin = if local::located(&args[1]) {
        args[1].clone()
    } else {
        std::path::absolute(&args[1])
            .map_err(|e| Refusal {
                code: "toolchain.io",
                reason: e.to_string(),
            })?
            .into_os_string()
            .into_string()
            .map_err(|_| Refusal {
                code: "toolchain.argument-encoding",
                reason: "use a UTF-8 origin path".into(),
            })?
    };
    if args[split + 1] == "update" {
        let check = match &args[split + 2..] {
            [] => false,
            [flag] if flag == "--check" => true,
            _ => {
                return Err(Refusal {
                    code: "toolchain.usage",
                    reason: "use APP ORIGIN CACHE -- update [--check]".into(),
                })
            }
        };
        println!(
            "{}",
            update_in_cache(spelt, Path::new(&origin), Path::new(&args[2]), check)?.text()
        );
        return Ok(0);
    }
    let f = Fetch {
        hash: pin(&app)?,
        origin,
        cache: std::path::absolute(&args[2]).map_err(|e| Refusal {
            code: "toolchain.cache-invalid",
            reason: e.to_string(),
        })?,
        target: TARGET.into(),
    };
    // Under `--verify` the one call compares the bytes, whatever the marker says.
    let admitted = if verify_requested { verify } else { install };
    let installed = admitted(&f, spelt)?;
    // The directories that were checked are the ones run from: the cache is named from
    // here on by the resolved path the entry was found or installed under.
    let directory = installed.directory;
    let f = Fetch {
        cache: directory.parent().expect("an entry is in its cache").into(),
        ..f
    };
    eprintln!("toolchain: fetched_bytes={}", installed.fetched_bytes);
    if installed.fetched_bytes == 0 && !local::located(&f.origin) {
        eprintln!("toolchain: using cached pin sha256:{}", f.hash);
    }
    let original_path = std::env::var_os("PATH").unwrap_or_default();
    let core = manifest(&directory)?;
    if core.component != Component::Core {
        return Err(Refusal {
            code: "toolchain.manifest-mismatch",
            reason: "app.json must pin a core archive".into(),
        });
    }
    if verify_requested {
        for part in core.parts.values() {
            if f.cache
                .join(&part.sha256)
                .try_exists()
                .map_err(|e| Refusal {
                    code: "toolchain.io",
                    reason: e.to_string(),
                })?
            {
                let part = Fetch {
                    hash: part.sha256.clone(),
                    ..f.clone()
                };
                verify_part(&part, spelt)?;
            }
        }
    }
    let part_bins: Vec<_> = part_directories(&f, &core)
        .values()
        .map(|p| p.join("bin"))
        .collect();
    let paths = std::iter::once(directory.join("bin"))
        .chain(part_bins)
        .chain(std::env::split_paths(&original_path));
    let path = std::env::join_paths(paths).map_err(|e| Refusal {
        code: "toolchain.io",
        reason: e.to_string(),
    })?;
    use std::os::unix::process::CommandExt;
    let e = Command::new(directory.join("bin/exact"))
        .args(&args[split + 1..])
        .env("EXACT_TOOLCHAIN_APP", &app)
        .current_dir(app)
        .env("PATH", path)
        .env("EXACT_TOOLCHAIN_ROOT", &directory)
        .env("EXACT_TOOLCHAIN_CACHE", &f.cache)
        .env("EXACT_TOOLCHAIN_ORIGIN", &f.origin)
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
