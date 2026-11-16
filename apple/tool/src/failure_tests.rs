use super::*;
use exact_op::{Envelope, Receipt};

fn exit(failure: Failure) -> (i32, String) {
    let envelope = Envelope::new(
        Some("test"),
        failure.outcome(),
        Receipt {
            tool: "test".into(),
            version: "0".into(),
            argv: Vec::new(),
            input: serde_json::Value::Null,
            elapsed_ms: 0,
        },
        false,
    );
    (envelope.exit_code, envelope.findings[0].id.clone())
}

#[test]
fn each_class_reaches_the_envelope_with_its_exit_code() {
    assert_eq!(
        exit(Failure::finding("label has no ink", &["cargo", "test"])),
        (1, "apple.check-failed".into())
    );
    assert_eq!(
        exit(Failure::usage(ids::CLI_UNKNOWN_FLAG, "unknown option")),
        (2, "cli.unknown-flag".into())
    );
    assert_eq!(
        exit(Failure::environment("no iOS runtime")),
        (3, "apple.environment".into())
    );
    assert_eq!(
        exit(Failure::from("unreadable product")),
        (4, "cli.internal".into())
    );
}
