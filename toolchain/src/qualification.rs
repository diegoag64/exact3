use super::{refusal, Result};
use exact_toolchain::release::{read, QUALIFICATION_LIMIT};
use serde::Deserialize;
use std::{collections::BTreeSet, path::Path};

#[derive(Deserialize)]
#[serde(untagged)]
enum Evidence {
    Gate {
        #[serde(rename = "gate")]
        _gate: serde::de::IgnoredAny,
    },
    Hourly(Box<Hourly>),
}

// Admission reads the fields of the hourly lane's revision record that attest completion.
#[derive(Deserialize)]
struct Hourly {
    schema: u32,
    revision: String,
    tree: String,
    host_os: String,
    host_arch: String,
    status: String,
    not_started: Vec<String>,
    passed: bool,
    passed_count: usize,
    failed_count: usize,
    skipped_count: usize,
    awaited_count: usize,
    refused_count: usize,
    commands: Vec<Command>,
    record_sha256: Option<String>,
}

#[derive(Deserialize)]
struct Command {
    command: String,
    units: Vec<String>,
    status: String,
    exit_code: Option<i32>,
    execution: String,
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Hourly {
    fn complete(&self) -> bool {
        let mut units = BTreeSet::new();
        self.passed
            && self.status == "complete"
            && self.not_started.is_empty()
            && [
                self.failed_count,
                self.skipped_count,
                self.awaited_count,
                self.refused_count,
            ] == [0; 4]
            && self.passed_count == self.commands.len()
            && self.commands.iter().all(|row| {
                !row.command.is_empty()
                    && row.status == "passed"
                    && (row.exit_code == Some(0)
                        || row.exit_code.is_none() && row.execution == "artifacts")
                    && row
                        .units
                        .iter()
                        .all(|unit| !unit.is_empty() && units.insert(unit))
            })
            && !units.is_empty()
    }
}

pub(super) struct Qualification {
    pub(super) tree: String,
    pub(super) record_sha256: String,
}

pub(super) fn qualify(root: &Path, file: &Path, commit: &str) -> Result<Qualification> {
    let fail = |code, fix| refusal(code, format!("{commit}: {fix}"));
    let unqualified = || {
        fail(
            "toolchain.unqualified",
            "supply the complete passing hourly revision record",
        )
    };
    let bytes = read(
        &root.join(file),
        QUALIFICATION_LIMIT,
        "qualification",
        "toolchain.unqualified",
    )
    .map_err(|_| unqualified())?;
    let record = serde_json::from_slice(&bytes).map_err(|_| unqualified())?;
    let Evidence::Hourly(row) = record else {
        return Err(fail(
            "toolchain.qualification-gate-only",
            "supply the hourly revision record; the blocking gate alone cannot qualify a release",
        ));
    };
    for (valid, code, fix) in [
        (
            row.schema == 1,
            "toolchain.qualification-schema",
            "supply hourly record schema 1",
        ),
        (
            row.revision == commit && hex(&row.tree, 40),
            "toolchain.qualification-revision",
            "supply the hourly record for the requested revision and its tree",
        ),
        (
            row.host_os == std::env::consts::OS && row.host_arch == std::env::consts::ARCH,
            "toolchain.qualification-host",
            "supply the record from the signer's hourly platform",
        ),
    ] {
        if !valid {
            return Err(fail(code, fix));
        }
    }
    if !row.complete() {
        return Err(unqualified());
    }
    let record_sha256 = row
        .record_sha256
        .filter(|digest| hex(digest, 64))
        .ok_or_else(|| {
            fail(
                "toolchain.qualification-record",
                "use hourly evidence that records the pack's record_sha256",
            )
        })?;
    Ok(Qualification {
        tree: row.tree,
        record_sha256,
    })
}
