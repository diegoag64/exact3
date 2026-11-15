use exact_explore::*;
use exact_model::fixtures::Fixture;
use exact_model::*;
use std::process::ExitCode;

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn factory(app: Fixture) -> impl Fn(PressMode) -> Model<Fixture> {
    move |press| Model::new(app, 100, press)
}

fn number<T: std::str::FromStr>(args: &[String], index: &mut usize) -> Result<T, String> {
    *index += 1;
    args.get(*index)
        .ok_or("Missing option value; provide a decimal integer.")?
        .parse()
        .map_err(|_| "Invalid option value; provide a bounded decimal integer.".into())
}

fn model(args: &[String]) -> Result<(String, u8), String> {
    let (mut bound, mut seed, mut steps) = (3, 4660, 80);
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--bound" => bound = number(args, &mut index)?,
            "--seed" => seed = number(args, &mut index)?,
            "--steps" => steps = number(args, &mut index)?,
            _ => return Err("Unknown model option; use --bound, --seed or --steps.".into()),
        }
        index += 1;
    }
    let (mut states, mut transitions) = (0, 0);
    for app in Fixture::ALL {
        let exhaustive = exhaustive(&factory(app), app, bound);
        states += exhaustive.states;
        transitions += exhaustive.transitions;
        if let Some(f) = exhaustive.failure {
            return Ok(failed(f, states, transitions, exhaustive.bound));
        }
        let random = random(&factory(app), app, seed, steps);
        states += random.states;
        transitions += random.transitions;
        if let Some(f) = random.failure {
            return Ok(failed(f, states, transitions, bound));
        }
    }
    Ok((
        format!(
            "{{\"verdict\":\"pass\",\"scope\":\"finite-test-domains\",\"scenarios\":10,\"bound\":{bound},\"states\":{states},\"transitions\":{transitions},\"seed\":{seed},\"random_steps_per_scenario\":{steps}}}"
        ),
        0,
    ))
}

fn failed(f: Failure, states: usize, transitions: usize, bound: usize) -> (String, u8) {
    (
        format!(
            "{{\"verdict\":\"fail\",\"law\":{},\"detail\":{},\"seed\":{},\"bound_reached\":{bound},\"states\":{states},\"transitions\":{transitions},\"schedule\":{}}}",
            quote(&format!("{:?}", f.law)),
            quote(&f.detail),
            f.schedule.seed,
            quote(&f.schedule.to_text())
        ),
        1,
    )
}

fn run(args: Vec<String>) -> Result<(String, u8), String> {
    match args.first().map(String::as_str) {
        Some("model") => model(&args[1..]),
        Some("replay") if args.len() == 2 => {
            let text = std::fs::read_to_string(&args[1])
                .map_err(|e| format!("Cannot read schedule: {e}; supply a readable UTF-8 file."))?;
            let schedule = Schedule::from_text(&text)?;
            let app = Fixture::from_id(schedule.scenario)?;
            match replay(&factory(app), &schedule) {
                Some(f) => Ok(failed(
                    f,
                    0,
                    schedule.commands.len(),
                    schedule.commands.len(),
                )),
                None => Ok((
                    format!(
                        "{{\"verdict\":\"pass\",\"scope\":\"recorded-schedule\",\"seed\":{},\"transitions\":{}}}",
                        schedule.seed,
                        schedule.commands.len()
                    ),
                    0,
                )),
            }
        }
        Some("mutants") if args.len() == 1 => {
            let output = std::process::Command::new("cargo")
                .args([
                    "test",
                    "-p",
                    "exact-model",
                    "mutants_are_found_with_minimal_schedules",
                    "--",
                    "--nocapture",
                ])
                .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
                .output()
                .map_err(|e| {
                    format!("Cannot run mutant tests: {e}; install the pinned Rust toolchain.")
                })?;
            let text =
                String::from_utf8(output.stdout).map_err(|_| "Mutant test output is not UTF-8.")?;
            if !output.status.success() {
                return Err(format!(
                    "Mutant tests failed; run cargo test -p exact-model mutants_are_found_with_minimal_schedules -- --nocapture. {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            let start = text
                .find("MUTANT ")
                .ok_or("Missing mutant evidence; rerun the model test.")?;
            let end = text
                .find("MUTANTS_FOUND ")
                .ok_or("Missing mutant count; rerun the model test.")?;
            let count: usize = text[end + "MUTANTS_FOUND ".len()..]
                .lines()
                .next()
                .ok_or("Missing mutant count value.")?
                .parse()
                .map_err(|_| "Invalid mutant count; rerun the model test.")?;
            Ok((
                format!(
                    "{{\"verdict\":\"pass\",\"bound\":3,\"mutants_found\":{count},\"minimal_schedules\":{}}}",
                    quote(&text[start..end])
                ),
                0,
            ))
        }
        _ => Err("Use model [--bound N --seed N --steps N], replay <file>, or mutants.".into()),
    }
}

fn main() -> ExitCode {
    let (verdict, status) = match run(std::env::args().skip(1).collect()) {
        Ok(result) => result,
        Err(error) => (
            format!("{{\"verdict\":\"error\",\"fix\":{}}}", quote(&error)),
            2,
        ),
    };
    println!("{verdict}");
    ExitCode::from(status)
}
