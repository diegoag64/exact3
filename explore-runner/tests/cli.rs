use serde_json::Value;
use std::process::Command;

fn run(arguments: &[&str], status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_exact-explore-runner"))
        .args(arguments)
        .output()
        .expect("run explorer command");
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout.iter().filter(|b| **b == b'\n').count(), 1);
    serde_json::from_slice(&output.stdout).expect("one JSON verdict")
}

#[test]
fn known_command_returns_a_successful_verdict_for_all_expected_failures() {
    let result = run(&["known"], 0);
    assert_eq!(result["verdict"], "pass");
    assert_eq!(
        result["findings"].as_array().unwrap().len(),
        exact_explore_runner::known_findings().unwrap().len()
    );
}

#[test]
fn replay_checks_a_real_schedule_and_names_invalid_input_fixes() {
    let directory =
        std::env::temp_dir().join(format!("exact-explore-runner-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("case.schedule");
    let known = exact_explore_runner::known_findings().unwrap().remove(0);
    std::fs::write(&file, known.schedule.to_text()).unwrap();
    let result = run(
        &[
            "replay",
            file.to_str().unwrap(),
            "--host",
            known.host.as_str(),
        ],
        1,
    );
    assert_eq!(result["finding"]["law"], known.law);
    let large = known
        .schedule
        .to_text()
        .replace("value 1", "value 9223372036854775807");
    std::fs::write(&file, large).unwrap();
    assert_eq!(
        run(&["replay", file.to_str().unwrap()], 2)["verdict"],
        "error"
    );
    let model = exact_model::fixtures::Fixture::Durable.model();
    let checkpoint = exact_model::Schedule {
        scenario: 6,
        seed: 0,
        commands: vec![exact_model::Command::RestoreFrom(Box::new(
            model.into_durable(),
        ))],
    };
    std::fs::write(&file, checkpoint.to_text()).unwrap();
    assert_eq!(
        run(&["replay", file.to_str().unwrap()], 2)["verdict"],
        "cannot-take"
    );
    for transition in ["suspend", "resume", "life 0 HiddenPaused"] {
        std::fs::write(&file, format!("exact-schedule 2 1 0\n{transition}\n")).unwrap();
        let result = run(&["replay", file.to_str().unwrap()], 2);
        assert_eq!(result["verdict"], "cannot-take");
        assert_eq!(result["transition"], transition);
        assert!(result["lacks"].is_string());
    }
    std::fs::write(&file, "exact-schedule 900\n").unwrap();
    let result = run(&["replay", file.to_str().unwrap()], 2);
    assert_eq!(result["verdict"], "error");
    assert!(result["fix"].is_string());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn run_prints_search_counts_and_usage_errors_are_json() {
    let result = run(&["run", "--bound", "1", "--steps", "0"], 1);
    assert_eq!(result["verdict"], "fail");
    assert_eq!(result["apps"].as_array().unwrap().len(), 10);
    assert!(result["transitions"].as_u64().unwrap() > 0);
    assert_eq!(run(&["run", "--bound", "invalid"], 2)["verdict"], "error");
    assert_eq!(run(&["unknown"], 2)["verdict"], "error");
}
