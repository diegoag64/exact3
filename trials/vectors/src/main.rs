//! `vectors corpus APP [--seed sweep|relative|close]` prints the corpus's
//! records and measures; `vectors web APP OUT` publishes it for the browser;
//! `vectors bundle APP OUT` writes the records for the harness app;
//! `vectors census` counts the tree's svg sites, static and bound.

use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("corpus") if args.len() >= 2 => {
            let seed = match args.get(3).map(String::as_str) {
                None => Ok(None),
                Some("sweep") => Ok(Some(vectors_trial::lower::Seed::SweepInverted)),
                Some("relative") => Ok(Some(vectors_trial::lower::Seed::RelativeAsAbsolute)),
                Some("close") => Ok(Some(vectors_trial::lower::Seed::MissingClose)),
                Some(s) => Err(format!("unknown seed {s}; use sweep, relative or close")),
            };
            seed.and_then(|seed| vectors_trial::corpus(Path::new(&args[1]), seed))
                .map(|v| println!("{}", serde_json::to_string(&v).unwrap()))
        }
        Some("web") if args.len() == 3 => {
            let out = PathBuf::from(&args[2]);
            let env = exact_static_web::build(&exact_static_web::Build { app: args[1].clone().into(), out, development: false, fragment: None });
            let v = serde_json::to_value(&env).unwrap();
            match v["verdict"].as_str() {
                Some("pass") => Ok(()),
                _ => Err(v.to_string()),
            }
        }
        Some("bundle") if args.len() == 3 => vectors_trial::bundle(Path::new(&args[1]), Path::new(&args[2])),
        Some("census") => vectors_trial::census::run(Path::new(args.get(1).map(String::as_str).unwrap_or("apps")))
            .map(|v| println!("{}", serde_json::to_string_pretty(&v).unwrap())),
        _ => Err("usage: vectors corpus APP [--seed sweep|relative|close] | web APP OUT | bundle APP OUT | census [APPS]".into()),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
