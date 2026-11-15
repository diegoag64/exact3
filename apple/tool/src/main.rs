use exact_apple_tool::{
    build::{self, Options},
    envelope, Failure, Result,
};
use exact_diag::ids;
use exact_op::Outcome;
use std::time::Instant;

const USAGE: &str =
    "exact-apple-tool <prebuild|build> <simulator|device> [development] [reference], or test simulator";

fn operation(args: &[String]) -> Result<Outcome> {
    let simulator = match args.get(1).map(String::as_str) {
        Some("simulator") => true,
        Some("device") => false,
        Some(other) => {
            return Err(Failure::usage(
                ids::CLI_UNEXPECTED_ARGUMENT,
                format!("{other} is not a target; use {USAGE}"),
            ))
        }
        None => {
            return Err(Failure::usage(
                ids::CLI_MISSING_ARGUMENT,
                format!("name a target: {USAGE}"),
            ))
        }
    };
    if let Some(option) = args
        .iter()
        .skip(2)
        .find(|s| !["development", "reference"].contains(&s.as_str()))
    {
        return Err(Failure::usage(
            ids::CLI_UNKNOWN_FLAG,
            format!("unknown Apple build option {option}; use development or reference"),
        ));
    }
    match args.first().map(String::as_str) {
        Some("prebuild") => {
            build::prebuild(simulator)?;
            Ok(Outcome::new(
                serde_json::json!({"prebuilt": true}),
                "The Rust catalogue is prebuilt.",
            ))
        }
        Some("build") => build::outcome(&build::build(Options {
            simulator,
            development: args.iter().any(|a| a == "development"),
            reference: args.iter().any(|a| a == "reference"),
        })?),
        Some("test") if simulator && args.len() == 2 => exact_apple_tool::qualify(),
        _ => Err(Failure::usage(
            ids::CLI_UNKNOWN_VERB,
            format!("unknown Apple operation; use {USAGE}"),
        )),
    }
}

fn main() {
    let started = Instant::now();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = operation(&args);
    let verb = args.first().cloned().unwrap_or_else(|| "build".into());
    let value = envelope(&verb, started, result);
    println!(
        "{}",
        serde_json::to_string(&value).expect("envelope serializes")
    );
    std::process::exit(value.exit_code);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(args: &[&str]) -> exact_diag::Class {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        operation(&args).unwrap_err().class()
    }

    #[test]
    fn a_wrong_command_is_usage() {
        use exact_diag::Class::Usage;
        assert_eq!(class(&[]), Usage);
        assert_eq!(class(&["build", "watch"]), Usage);
        assert_eq!(class(&["build", "device", "fast"]), Usage);
        assert_eq!(class(&["deploy", "device"]), Usage);
    }
}
