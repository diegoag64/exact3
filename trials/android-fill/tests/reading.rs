use serde_json::Value;
use std::process::Command;

#[test]
fn all_uses_one_viewport_and_one_fill_for_every_apply_target() {
    let output = Command::new(env!("CARGO_BIN_EXE_android-fill"))
        .args(["--mode", "all", "--warm", "2", "--steps", "3"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rows: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let fill_summary = rows.iter().find(|row| row["kind"] == "summary").unwrap();
    let apply_summaries: Vec<_> = rows
        .iter()
        .filter(|row| row["kind"] == "apply_summary")
        .collect();
    assert_eq!(apply_summaries.len(), 3);
    for apply in apply_summaries {
        assert_eq!(apply["capture_viewport"], fill_summary["viewport"]);
    }

    let fill_steps: Vec<_> = rows.iter().filter(|row| row["kind"] == "step").collect();
    assert_eq!(fill_steps.len(), 3);
    let apply_steps: Vec<_> = rows
        .iter()
        .filter(|row| row["kind"] == "apply_step")
        .collect();
    assert_eq!(apply_steps.len(), 9);
    for apply in apply_steps {
        let fill = fill_steps[apply["step"].as_u64().unwrap() as usize];
        assert_eq!(apply["rows_created"], fill["rows_created"]);
        assert_eq!(apply["rows_destroyed"], fill["rows_destroyed"]);
        assert_eq!(apply["captured_revision"], fill["revision"]);
    }
    for fill in fill_steps {
        assert!(fill["revision"].is_u64());
        let work = &fill["last_instance_update"];
        assert!(work["nodes_visited"].is_u64());
        assert!(work["bindings_evaluated"].is_u64());
        assert!(work["rows_reused"].as_u64().unwrap() > 0);
    }
}
