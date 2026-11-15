use exact_loop::checks::{check, default_deny, CheckOptions};
use exact_loop::hourly::hourly;
use exact_loop::queue::{submit, SubmitOptions};
use exact_loop::{gate, GateOptions};
use std::path::PathBuf;
use std::time::Duration;

const USAGE: &str = "usage: gate [--all] [--base REF] [--budget-ms N] [--build-budget-ms N] | gate check [--range A..B] [--summary] | queue submit BRANCH --message TEXT | hourly";

fn execute() -> Result<(serde_json::Value, bool), String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut operation = args.next().ok_or(USAGE)?;
    if operation == "gate" && args.peek().is_some_and(|a| a == "check") {
        args.next();
        operation = "check".into();
    }
    let branch = if operation == "queue" {
        if args.next().as_deref() != Some("submit") {
            return Err(USAGE.into());
        }
        Some(args.next().ok_or("submit needs a branch")?)
    } else {
        None
    };
    if !matches!(operation.as_str(), "gate" | "check" | "queue" | "hourly") {
        return Err(USAGE.into());
    }
    let current = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut options = GateOptions {
        root: current.clone(),
        base: "main".into(),
        cache: std::env::var_os("EXACT3_GATE_CACHE").map(PathBuf::from).unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".cache/exact3/gate")
        }),
        build_budget: Duration::from_secs(1200),
        budget: Duration::from_secs(30),
        deny: default_deny(),
        all: false,
        remeasure: None,
    };
    let mut range = None;
    let mut message = None;
    let mut owner = branch.as_ref().and_then(|b| b.strip_prefix("lane/")).map(str::to_string);
    let mut owner_override = None;
    let mut summary = false;
    while let Some(arg) = args.next() {
        match (operation.as_str(), arg.as_str()) {
            ("check", "--summary") => {
                summary = true;
                continue;
            }
            ("gate", "--all") => {
                options.all = true;
                continue;
            }
            _ => {}
        }
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match (operation.as_str(), arg.as_str()) {
            (_, "--root") => options.root = value.into(),
            (_, "--cache") => options.cache = current.join(value),
            ("gate" | "check" | "queue", "--deny") => options.deny = Some(current.join(value)),
            ("gate", "--base") => options.base = value,
            ("gate", "--remeasure") => options.remeasure = Some(value),
            ("gate", "--budget-ms" | "--build-budget-ms") => {
                let ms = value
                    .parse::<u64>()
                    .map_err(|_| format!("{arg} requires a positive integer"))?;
                if ms == 0 || ms > 3_600_000 {
                    return Err(format!("{arg} must be within 1..3600000"));
                }
                if arg == "--build-budget-ms" {
                    options.build_budget = Duration::from_millis(ms);
                } else {
                    options.budget = Duration::from_millis(ms);
                }
            }
            ("check", "--range") => range = Some(value),
            ("queue", "--message") => message = Some(value),
            ("queue", "--message-file") => {
                message = Some(std::fs::read_to_string(value).map_err(|e| e.to_string())?)
            }
            ("queue", "--owner") => owner = Some(value),
            ("queue", "--owner-override") => owner_override = Some(value),
            _ => return Err(format!("unknown option {arg} for {operation}; {USAGE}")),
        }
    }
    match operation.as_str() {
        "gate" => {
            let result = gate(&options);
            Ok((serde_json::to_value(&result).unwrap(), result.passed))
        }
        "check" => {
            let result = check(&CheckOptions { root: options.root, range, deny: options.deny })?;
            let passed = result.passed;
            let mut value = serde_json::to_value(result).unwrap();
            if summary {
                value.as_object_mut().unwrap().remove("findings");
            }
            Ok((value, passed))
        }
        "queue" => {
            let result = submit(&SubmitOptions {
                root: options.root,
                branch: branch.unwrap(),
                message: message.ok_or("submit needs --message or --message-file")?,
                owner: owner.ok_or("submit needs --owner or a lane/<owner> branch")?,
                owner_override,
                cache: options.cache,
                deny: options.deny,
            });
            if result.landed.is_some() {
                eprintln!(
                    "landed: {} ms, {} units run, {} units reused",
                    result.wall_ms, result.cost.units_run, result.cost.units_reused
                );
            }
            Ok((serde_json::to_value(&result).unwrap(), result.passed))
        }
        "hourly" => {
            let (record, path) = hourly(&options.root, &options.cache)?;
            let mut value = serde_json::to_value(&record).unwrap();
            value["path"] = path.to_string_lossy().into();
            Ok((value, record.passed))
        }
        _ => unreachable!(),
    }
}

fn main() {
    let (value, passed) = execute().unwrap_or_else(|reason| {
        (
            serde_json::json!({"schema": 1, "passed": false,
                "failures": [{"unit": "operation", "command": "scripts/gate", "reason": format!("check-failed: {reason}")}]}),
            false,
        )
    });
    println!("{value}");
    if !passed {
        std::process::exit(1);
    }
}
