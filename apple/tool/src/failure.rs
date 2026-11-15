//! A failure keeps its class from where it is found to the envelope (LLP 1172.025 A4): usage
//! exits 2, the environment 3, findings 1 and an internal defect 4.
use exact_diag::{ids, Applicability, Class, Diagnostic, Fix, Id, Severity};
use exact_op::Outcome;
use std::fmt;

/// A named qualification check failed: the built app, not the tool, is wrong. Pending a row in
/// the diagnostic table.
pub const CHECK_FAILED: Id = Id {
    name: "apple.check-failed",
    class: Class::Finding,
    severity: Severity::Error,
    title: "An Apple qualification check failed",
};

/// The machine lacks the SDK, a simulator runtime, or a tool that starts. Pending a row in the
/// diagnostic table.
pub const ENVIRONMENT: Id = Id {
    name: "apple.environment",
    class: Class::Environment,
    severity: Severity::Error,
    title: "The Apple SDK, a simulator runtime or a tool is unavailable",
};

#[derive(Debug)]
pub enum Failure {
    /// The operation was asked wrongly; the id is the CLI's usage row that fits.
    Usage(Id, String),
    /// The machine lacks what the operation needs.
    Environment(String),
    /// The operation ran and what it checked failed.
    Findings(Vec<Diagnostic>),
    /// A defect in the tool or in the sources it builds.
    Internal(String),
}

pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn usage(id: Id, message: impl Into<String>) -> Self {
        Failure::Usage(id, message.into())
    }

    pub fn environment(message: impl Into<String>) -> Self {
        Failure::Environment(message.into())
    }

    /// One failed check, with the command that reruns it.
    pub fn finding(message: impl Into<String>, rerun: &[&str]) -> Self {
        Failure::Findings(vec![check_failed(message, rerun)])
    }

    pub fn class(&self) -> Class {
        match self {
            Failure::Usage(..) => Class::Usage,
            Failure::Environment(_) => Class::Environment,
            Failure::Findings(_) => Class::Finding,
            Failure::Internal(_) => Class::Internal,
        }
    }

    /// The refused outcome, its records in this failure's class.
    pub fn outcome(self) -> Outcome {
        let argv: Vec<String> = std::env::args().collect();
        let record = |id: Id, message: String, lost: &str, fix: &str| {
            vec![Diagnostic::new(id, message).lost(lost).fix(Fix::command(
                fix,
                Applicability::None,
                argv.clone(),
            ))]
        };
        Outcome::refused(match self {
            Failure::Usage(id, message) => record(
                id,
                message,
                "Nothing ran.",
                "Correct the command and run it again",
            ),
            Failure::Environment(message) => record(
                ENVIRONMENT,
                message,
                "The operation could not run on this machine.",
                "Install what the message names and run the operation again",
            ),
            Failure::Findings(findings) => findings,
            Failure::Internal(message) => record(
                ids::CLI_INTERNAL,
                message,
                "The operation stopped on a defect in the tool or its sources.",
                "Report the defect with this command and its envelope",
            ),
        })
    }
}

/// A finding for a check that ran and failed.
pub fn check_failed(message: impl Into<String>, rerun: &[&str]) -> Diagnostic {
    Diagnostic::new(CHECK_FAILED, message)
        .lost("This check does not qualify.")
        .fix(Fix::command(
            "Repair what the check names and rerun it",
            Applicability::None,
            rerun.iter().copied(),
        ))
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Usage(_, m) | Failure::Environment(m) | Failure::Internal(m) => f.write_str(m),
            Failure::Findings(findings) => {
                let messages: Vec<_> = findings.iter().map(|d| d.message.as_str()).collect();
                f.write_str(&messages.join("; "))
            }
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure::Internal(message)
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Failure::Internal(message.into())
    }
}

impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        failure.to_string()
    }
}

#[cfg(test)]
mod tests {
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
}
