use exact_explore::Failure;
use exact_explore_runner::{
    HostPolicy, Prepared, known_findings, replay_checked, search_checked_detailed, shrink_checked,
};
use exact_model::fixtures::Fixture;
use exact_model::{Answer, Command, DoorSubject, Model, PressMode, Schedule};
use serde_json::{Value, json};
use std::{process::ExitCode, time::Instant};

fn failure(f: Failure) -> Value {
    json!({"law":format!("{:?}", f.law), "detail":f.detail, "seed":f.schedule.seed, "schedule":f.schedule.to_text()})
}

fn known() -> Result<Value, String> {
    let rows = known_findings()?;
    let mut results = vec![];
    let mut pass = true;
    let runner_count = rows
        .iter()
        .filter(|r| r.class == exact_explore_runner::FindingClass::Runner)
        .count();
    let hazard_count = rows.len() - runner_count;
    for row in rows {
        let schedule = row.schedule;
        let prepared = Prepared::compile(Fixture::from_id(schedule.scenario)?)?.with_host(row.host);
        let found = replay_checked(&prepared, &schedule).map_err(|e| e.to_string())?;
        let control_passes = replay_checked(&prepared, &row.control)
            .map_err(|e| e.to_string())?
            .is_none();
        let discarding_host_passes =
            replay_checked(&prepared.clone().with_host(HostPolicy::Discard), &schedule)
                .map_err(|e| e.to_string())?
                .is_none();
        let matches = (row.class != exact_explore_runner::FindingClass::InterfaceHazard
            || discarding_host_passes)
            && control_passes
            && found
                .as_ref()
                .is_some_and(|f| format!("{:?}", f.law) == row.law);
        pass &= matches;
        results.push(json!({"name":row.name, "class":row.class.as_str(), "host":row.host.as_str(), "discarding_host_passes":discarding_host_passes, "reproduced":matches, "control_passes":control_passes, "evidence":row.evidence, "finding":found.map(failure)}));
    }
    Ok(
        json!({"verdict":if pass {"pass"} else {"fail"}, "scope":"classified-runner-findings-and-interface-hazards", "classes":{"runner":runner_count,"interface-hazard":hazard_count}, "findings":results}),
    )
}

fn validate_schedule(schedule: &Schedule) -> Result<(), String> {
    const BOUND: u64 = 1 << 52;
    let app = Fixture::from_id(schedule.scenario)?;
    let mut witness = Model::new(app, 100, PressMode::Posted);
    for command in &schedule.commands {
        if let Command::Deliver { completion, .. } | Command::ForeignDelivery { completion, .. } =
            command
            && (completion.sequence > BOUND
                || matches!(completion.answer, Answer::Value(v) if v.unsigned_abs() > BOUND))
        {
            return Err("Replay exceeds the exact numeric fixture domain; use values and sequences within 2^52 or replay with exact-explore's model.".into());
        }
        witness.step(command.clone());
        if witness
            .observe()
            .state
            .values()
            .any(|v| v.unsigned_abs() > BOUND)
        {
            return Err("Replay exceeds the exact numeric fixture domain; reduce accumulated values below 2^52 or replay with exact-explore's model.".into());
        }
    }
    Ok(())
}

fn run(args: Vec<String>) -> Result<Value, String> {
    let started = Instant::now();
    let mut args = args;
    let explicit_host = args.iter().any(|arg| arg == "--host");
    let host = if let Some(index) = args.iter().position(|arg| arg == "--host") {
        let host = HostPolicy::parse(
            args.get(index + 1)
                .ok_or("Supply --host discard or keep.")?,
        )?;
        args.drain(index..=index + 1);
        host
    } else {
        HostPolicy::Discard
    };
    let result = match args.first().map(String::as_str) {
        Some("run") => {
            let (mut bound, mut steps, mut seed) = (2, 80, 4660);
            let mut index = 1;
            while index < args.len() {
                let value = args
                    .get(index + 1)
                    .ok_or("Supply a decimal option value.")?;
                match args[index].as_str() {
                    "--bound" => {
                        bound = value
                            .parse()
                            .map_err(|_| "Use a bounded decimal --bound.")?
                    }
                    "--steps" => {
                        steps = value
                            .parse()
                            .map_err(|_| "Use a bounded decimal --steps.")?
                    }
                    "--seed" => {
                        seed = value.parse().map_err(|_| "Use a bounded decimal --seed.")?
                    }
                    _ => return Err("Use run [--bound N --seed N --steps N].".into()),
                }
                index += 2;
            }
            let (mut states, mut transitions, mut pass) = (0, 0, true);
            let mut results = vec![];
            for app in Fixture::ALL {
                let prepared = Prepared::compile(app)?.with_host(host);
                let result = search_checked_detailed(&prepared, app, bound, seed, steps);
                let (ex, random, unavailable) = (result.exhaustive, result.seeded, result.unavailable);
                pass &= result.root_findings.is_empty();
                pass &= ex.failure.is_none() && random.failure.is_none();
                states += ex.states + random.states;
                transitions += ex.transitions + random.transitions;
                results.push(json!({"app":format!("{app:?}"), "scenario":app as u16, "cannot_take": unavailable.iter().map(|r| json!({"transition":r.transition,"lacks":r.lacks})).collect::<Vec<_>>(),
                    "root_findings":result.root_findings.into_iter().map(failure).collect::<Vec<_>>(),
                    "exhaustive":{"empty_reason":result.empty_reason,"states":ex.states,"transitions":ex.transitions,"bound_reached":ex.bound,"finding":ex.failure.map(failure)},
                    "seeded":{"states":random.states,"transitions":random.transitions,"finding":random.failure.map(failure)}}));
            }
            json!({"verdict":if pass {"pass"} else {"fail"},"scope":"finite-fixture-history-domains-until-first-edge-failure", "host":host.as_str(), "bound_requested":bound,"seed":seed,"steps_requested":steps,"states":states,"transitions":transitions,"apps":results})
        }
        Some("replay") if args.len() == 2 => {
            let text = std::fs::read_to_string(&args[1])
                .map_err(|e| format!("Read a UTF-8 schedule: {e}"))?;
            let schedule = Schedule::from_text(&text)?;
            validate_schedule(&schedule)?;
            let prepared = Prepared::compile(Fixture::from_id(schedule.scenario)?)?.with_host(host);
            match replay_checked(&prepared, &schedule) {
                Err(reason) => {
                    json!({"verdict":"cannot-take", "transition":reason.transition, "lacks":reason.lacks})
                }
                Ok(Some(f)) => {
                    json!({"verdict":"fail", "finding":failure(shrink_checked(&prepared, f))})
                }
                Ok(None) => {
                    json!({"verdict":"pass", "scope":"recorded-schedule", "transitions":schedule.commands.len()})
                }
            }
        }
        Some("known") if args.len() == 1 && !explicit_host => known()?,
        _ => return Err("Use run [--bound N --seed N --steps N --host discard|keep], replay <file> [--host discard|keep], or known.".into()),
    };
    let mut result = result;
    result["wall_ms"] = json!(started.elapsed().as_secs_f64() * 1000.0);
    Ok(result)
}

fn main() -> ExitCode {
    let (value, code) = match run(std::env::args().skip(1).collect()) {
        Ok(value) => {
            let code = if value["verdict"] == "cannot-take" {
                2
            } else {
                u8::from(value["verdict"] != "pass")
            };
            (value, code)
        }
        Err(fix) => (json!({"verdict":"error","fix":fix}), 2),
    };
    println!("{value}");
    ExitCode::from(code)
}
