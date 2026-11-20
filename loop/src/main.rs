use exact_loop::checks::{check, default_deny, CheckOptions};
use exact_loop::hourly::{hourly_with_pruning, Pruning};
use exact_loop::queue::{self, SubmitOptions};
use exact_loop::{gate_report, GateOptions};
use std::path::PathBuf;
use std::time::Duration;

const USAGE: &str = "usage: gate [--all] [--base REF] [--budget-ms N] [--build-budget-ms N] | gate selections [--margin-ms N] | gate measure ROW... [--check] | gate check [--range A..B] [--summary] | exact-loop locks | queue check BRANCH [--message-file FILE] [--admission] | queue submit BRANCH --message-file FILE | hourly [--no-prune | --prune-only]";

fn execute() -> Result<serde_json::Value, String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut operation = args.next().ok_or(USAGE)?;
    if operation == "locks" && args.peek().is_none() {
        return exact_loop::lockfiles::check(&std::env::current_dir().map_err(|e| e.to_string())?);
    }
    if operation == "hourly" && args.peek().is_some_and(|arg| arg == "refresh-apple-trace") {
        args.next();
        return exact_loop::hourly::refresh_apple_trace(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            &args.collect::<Vec<_>>(),
        );
    }
    if operation == "gate"
        && args.peek().is_some_and(|a| a == "check" || a == "measure" || a == "selections")
    {
        operation = args.next().unwrap();
    }
    if operation == "selections" {
        let margin = match args.next().as_deref() {
            None => None,
            Some("--margin-ms") => Some(
                args.next()
                    .ok_or("--margin-ms needs a value")?
                    .parse()
                    .map_err(|_| "--margin-ms needs an integer")?,
            ),
            _ => return Err("selections [--margin-ms N]".into()),
        };
        if args.next().is_some() {
            return Err("selections [--margin-ms N]".into());
        }
        return exact_loop::measure::selections(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            margin,
        );
    }
    if operation == "measure" {
        let args: Vec<_> = args.collect();
        let ids: Vec<_> = args.iter().filter(|a| a.as_str() != "--check").cloned().collect();
        return exact_loop::measure::measure(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            &ids,
            args.iter().any(|a| a == "--check"),
        );
    }
    let (branch, dry) = if operation == "queue" {
        let dry = match args.next().as_deref() {
            Some("check") => true,
            Some("submit") => false,
            _ => return Err(USAGE.into()),
        };
        (Some(args.next().ok_or("queue needs a branch")?), dry)
    } else {
        (None, false)
    };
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
        build_files: exact_loop::BUILD_FILES,
    };
    let mut range = None;
    let mut message = None;
    let mut owner = branch.as_ref().and_then(|b| b.strip_prefix("lane/")).map(str::to_string);
    let mut owner_override = None;
    let mut summary = false;
    let mut admission = false;
    let mut pruning = Pruning::BeforeRun;
    while let Some(arg) = args.next() {
        if operation == "hourly" && matches!(arg.as_str(), "--no-prune" | "--prune-only") {
            if pruning != Pruning::BeforeRun {
                return Err("hourly accepts one of --no-prune and --prune-only".into());
            }
            pruning = if arg == "--no-prune" { Pruning::Skip } else { Pruning::Only };
            continue;
        }
        if arg == "--admission" {
            if !dry {
                return Err("--admission requires queue check".into());
            }
            admission = true;
            continue;
        }
        if matches!((operation.as_str(), arg.as_str()), ("check", "--summary") | ("gate", "--all"))
        {
            summary |= arg == "--summary";
            options.all |= arg == "--all";
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match (operation.as_str(), arg.as_str()) {
            (_, "--root") => options.root = value.into(),
            (_, "--cache") => options.cache = current.join(value),
            ("queue", "--deny") => options.deny = Some(value.into()),
            ("gate" | "check", "--deny") => options.deny = Some(current.join(value)),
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
        "gate" => Ok(serde_json::to_value(gate_report(&options)).unwrap()),
        "check" => {
            let result = check(&CheckOptions { root: options.root, range, deny: options.deny })?;
            let mut value = serde_json::to_value(result).unwrap();
            if summary {
                value.as_object_mut().unwrap().remove("findings");
            }
            Ok(value)
        }
        "queue" => {
            let use_tip_message = dry && message.is_none();
            let options = SubmitOptions {
                root: options.root,
                branch: branch.unwrap(),
                message: message.unwrap_or_default(),
                owner: owner.unwrap_or_default(),
                owner_override,
                cache: options.cache,
                deny: options.deny,
            };
            let result = if admission {
                queue::check_admission(&options, use_tip_message)
            } else if dry {
                queue::check(&options, use_tip_message)
            } else {
                queue::submit(&options)
            };
            for miss in result.budget_misses.iter().filter(|miss| miss.stale_declaration()) {
                let Ok(unit) = shlex::try_quote(&miss.unit) else { continue };
                eprintln!(
                    "{} used {} ms processor time (declared {} ms). Run scripts/gate measure {unit}",
                    miss.unit, miss.observed_ms, miss.measured_ms
                );
            }
            if result.landed.is_some() {
                eprintln!(
                    "landed: {} ms, {} units run, {} units reused, {} budget misses",
                    result.wall_ms,
                    result.cost.units_run,
                    result.cost.units_reused,
                    result.budget_misses.len()
                );
            }
            Ok(serde_json::to_value(&result).unwrap())
        }
        "hourly" => {
            let Some((record, path)) = hourly_with_pruning(&options.root, &options.cache, pruning)?
            else {
                if pruning == Pruning::Only {
                    return Ok(serde_json::Value::Null);
                }
                return Ok("hourly: no commands are due on Linux".into());
            };
            let mut value = serde_json::to_value(&record).unwrap();
            value["path"] = path.to_string_lossy().into();
            Ok(value)
        }
        _ => Err(USAGE.into()),
    }
}

fn main() {
    let value = execute().unwrap_or_else(|reason| {
        let command = if std::env::args().nth(1).as_deref() == Some("hourly") {
            "scripts/hourly"
        } else {
            "scripts/gate"
        };
        serde_json::json!({"schema": 1, "passed": false,
            "failures": [{"unit": "operation", "command": command, "reason": format!("check-failed: {reason}")}]})
    });
    if value.is_null() {
        return;
    }
    if let Some(message) = value.as_str() {
        println!("{message}");
        return;
    }
    println!("{value}");
    if let Some(path) = value["record"].as_str().or_else(|| value["gate"]["record"].as_str()) {
        eprintln!("failed qualification record: {path}");
    }
    if value["passed"] != true {
        std::process::exit(1);
    }
}
