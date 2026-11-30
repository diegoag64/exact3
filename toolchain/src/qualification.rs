use super::{refusal, Result};
use exact_toolchain::digest;
use exact_toolchain::local::{directory, read_confined, read_confined_optional};
use exact_toolchain::release::{observe, QUALIFICATION_LIMIT};
use rustix::fs::CWD;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const REQUIREMENTS_FILE: &str = "required-qualification.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
enum ExecutionKind {
    #[serde(rename = "artifacts")]
    Artifacts,
    #[serde(rename = "declared-build")]
    DeclaredBuild,
    #[serde(rename = "undeclared")]
    Undeclared,
    #[serde(rename = "shell")]
    Shell,
    #[serde(rename = "previous-cargo")]
    PreviousCargo,
}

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
    execution: ExecutionKind,
    #[serde(default)]
    artifact_sha256: Option<String>,
    #[serde(default)]
    capability_scope: String,
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// One required `(unit, host_os, host_arch, capability_scope)` leg so an
/// unrelated platform cannot satisfy another platform's missing unit (LLP 1194 D1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequiredLeg {
    pub(super) unit: String,
    pub(super) host_os: String,
    pub(super) host_arch: String,
    #[serde(default)]
    pub(super) capability_scope: String,
}

/// Independent manifest of required qualification legs and additional platform
/// record files read confined from the qualifications directory (LLP 1194 D1).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequiredQualification {
    pub(super) required: BTreeSet<RequiredLeg>,
    #[serde(default)]
    pub(super) extra_records: Vec<PathBuf>,
}

/// Rejects any JSON object containing duplicate keys at any nesting level so
/// `"passed": false, "passed": true` cannot silently pass serde deserialization.
fn reject_duplicate_json_keys(bytes: &[u8]) -> std::result::Result<(), ()> {
    struct UniqueKeys;
    impl<'de> serde::de::DeserializeSeed<'de> for UniqueKeys {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> std::result::Result<(), D::Error> {
            struct Visitor;
            impl<'de> serde::de::Visitor<'de> for Visitor {
                type Value = ();
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("JSON value with unique object keys")
                }
                fn visit_bool<E>(self, _: bool) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_i64<E>(self, _: i64) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_u64<E>(self, _: u64) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_f64<E>(self, _: f64) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_str<E>(self, _: &str) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_unit<E>(self) -> std::result::Result<(), E> {
                    Ok(())
                }
                fn visit_seq<A: serde::de::SeqAccess<'de>>(
                    self,
                    mut seq: A,
                ) -> std::result::Result<(), A::Error> {
                    while seq.next_element_seed(UniqueKeys)?.is_some() {}
                    Ok(())
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> std::result::Result<(), A::Error> {
                    let mut seen = BTreeSet::new();
                    while let Some(key) = map.next_key::<String>()? {
                        if !seen.insert(key) {
                            return Err(serde::de::Error::custom("duplicate JSON key"));
                        }
                        map.next_value_seed(UniqueKeys)?;
                    }
                    Ok(())
                }
            }
            deserializer.deserialize_any(Visitor)
        }
    }
    let mut de = serde_json::Deserializer::from_slice(bytes);
    serde::de::DeserializeSeed::deserialize(UniqueKeys, &mut de).map_err(|_| ())?;
    de.end().map_err(|_| ())
}

impl Hourly {
    fn passed_legs(&self) -> Option<BTreeSet<RequiredLeg>> {
        let mut legs = BTreeSet::new();
        let ok = self.passed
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
                // Commands producing artifacts MUST carry a valid 64-hex SHA-256 digest;
                // all other closed execution kinds must exit 0 (and if carrying a digest, valid).
                let execution_ok = match row.execution {
                    ExecutionKind::Artifacts => {
                        row.exit_code.is_none()
                            && row.artifact_sha256.as_deref().is_some_and(|d| hex(d, 64))
                    }
                    ExecutionKind::DeclaredBuild
                    | ExecutionKind::Undeclared
                    | ExecutionKind::Shell
                    | ExecutionKind::PreviousCargo => {
                        row.exit_code == Some(0)
                            && row.artifact_sha256.as_deref().is_none_or(|d| hex(d, 64))
                    }
                };
                !row.command.is_empty()
                    && row.status == "passed"
                    && execution_ok
                    && row.units.iter().all(|unit| {
                        !unit.is_empty()
                            && legs.insert(RequiredLeg {
                                unit: unit.clone(),
                                host_os: self.host_os.clone(),
                                host_arch: self.host_arch.clone(),
                                capability_scope: row.capability_scope.clone(),
                            })
                    })
            })
            && !legs.is_empty();
        ok.then_some(legs)
    }
}

#[derive(Debug)]
pub(super) struct Qualification {
    pub(super) tree: String,
    pub(super) record_sha256: String,
}

/// Reads qualification evidence confined beneath `root` (component-by-component
/// `O_DIRECTORY | O_NOFOLLOW`). Release qualification is fail-closed: an
/// independently pinned digest (`EXACT_TOOLCHAIN_REQUIRED_QUALIFICATION_SHA256`,
/// compile-time pin taking precedence) and matching `required-qualification.json`
/// manifest are mandatory, enforcing every required
/// `(unit, host_os, host_arch, capability_scope)` leg through [`qualify_records`].
pub(super) fn qualify(root: &Path, file: &Path, commit: &str) -> Result<Qualification> {
    let expected_req_sha = option_env!("EXACT_TOOLCHAIN_REQUIRED_QUALIFICATION_SHA256")
        .map(str::to_string)
        .or_else(|| std::env::var("EXACT_TOOLCHAIN_REQUIRED_QUALIFICATION_SHA256").ok());
    qualify_with_expected_requirements(root, file, commit, expected_req_sha.as_deref())
}

pub(super) fn qualify_with_expected_requirements(
    root: &Path,
    file: &Path,
    commit: &str,
    expected_requirements_sha256: Option<&str>,
) -> Result<Qualification> {
    let fail = |code, fix| refusal(code, format!("{commit}: {fix}"));
    let unqualified = || {
        fail(
            "toolchain.unqualified",
            "supply the complete passing hourly revision record",
        )
    };
    let Some(expected_sha) = expected_requirements_sha256 else {
        return Err(fail(
            "toolchain.qualification-policy",
            "pin required-qualification.json via EXACT_TOOLCHAIN_REQUIRED_QUALIFICATION_SHA256",
        ));
    };
    let root_fd = directory(CWD, root).map_err(|_| unqualified())?;
    let primary = read_confined(
        &root_fd,
        file,
        QUALIFICATION_LIMIT,
        "toolchain.unqualified",
        "toolchain.unqualified",
    )
    .map_err(|_| unqualified())?;
    observe("read", "qualification", primary.len());

    // Only genuine ENOENT counts as absent; permission/symlink/IO errors refuse.
    let Some(req_bytes) = read_confined_optional(
        &root_fd,
        Path::new(REQUIREMENTS_FILE),
        QUALIFICATION_LIMIT,
        "toolchain.unqualified",
    )
    .map_err(|_| unqualified())?
    else {
        return Err(fail(
            "toolchain.qualification-missing-legs",
            "required-qualification.json is mandatory for release qualification",
        ));
    };

    if !hex(expected_sha, 64) || digest(&req_bytes) != expected_sha {
        return Err(fail(
            "toolchain.unqualified",
            "required-qualification.json digest does not match pinned policy",
        ));
    }

    if reject_duplicate_json_keys(&req_bytes).is_err() {
        return Err(fail(
            "toolchain.unqualified",
            "malformed required-qualification.json",
        ));
    }
    let requirements: RequiredQualification = serde_json::from_slice(&req_bytes).map_err(|_| {
        fail(
            "toolchain.unqualified",
            "malformed required-qualification.json",
        )
    })?;
    if requirements.required.is_empty() {
        return Err(fail(
            "toolchain.qualification-missing-units",
            "required-qualification.json must declare at least one required leg",
        ));
    }
    let mut all_records = vec![primary];
    for extra in &requirements.extra_records {
        let bytes = read_confined(
            &root_fd,
            extra,
            QUALIFICATION_LIMIT,
            "toolchain.unqualified",
            "toolchain.unqualified",
        )
        .map_err(|_| unqualified())?;
        all_records.push(bytes);
    }
    let refs: Vec<&[u8]> = all_records.iter().map(Vec::as_slice).collect();
    qualify_records(&refs, commit, &requirements, false)
}

/// Unified qualification verifier across one or more hourly platform records,
/// verifying identical `(revision, tree, record_sha256)`, artifact digests,
/// and exact `(unit, host_os, host_arch, capability_scope)` leg coverage.
pub(super) fn qualify_records(
    records: &[&[u8]],
    commit: &str,
    requirements: &RequiredQualification,
    require_local_host: bool,
) -> Result<Qualification> {
    let fail = |code, fix| refusal(code, format!("{commit}: {fix}"));
    let unqualified = || {
        fail(
            "toolchain.unqualified",
            "supply the complete passing hourly revision record",
        )
    };
    if records.is_empty() {
        return Err(unqualified());
    }
    let mut covered_legs = BTreeSet::new();
    let mut shared_tree: Option<String> = None;
    let mut shared_digest: Option<String> = None;
    for bytes in records {
        if reject_duplicate_json_keys(bytes).is_err() {
            return Err(unqualified());
        }
        let parsed: Evidence = serde_json::from_slice(bytes).map_err(|_| unqualified())?;
        let Evidence::Hourly(row) = parsed else {
            return Err(fail(
                "toolchain.qualification-gate-only",
                "supply the hourly revision record; the blocking gate alone cannot qualify a release",
            ));
        };
        if row.schema != 1 {
            return Err(fail(
                "toolchain.qualification-schema",
                "supply hourly record schema 1",
            ));
        }
        if row.revision != commit || !hex(&row.tree, 40) {
            return Err(fail(
                "toolchain.qualification-revision",
                "supply the hourly record for the requested revision and its tree",
            ));
        }
        if require_local_host
            && (row.host_os != std::env::consts::OS || row.host_arch != std::env::consts::ARCH)
        {
            return Err(fail(
                "toolchain.qualification-host",
                "supply the record from the signer's hourly platform",
            ));
        }
        let Some(legs) = row.passed_legs() else {
            return Err(unqualified());
        };
        let digest = row.record_sha256.filter(|d| hex(d, 64)).ok_or_else(|| {
            fail(
                "toolchain.qualification-record",
                "use hourly evidence that records the pack's record_sha256",
            )
        })?;
        if let Some(prev) = &shared_tree {
            if prev != &row.tree {
                return Err(fail(
                    "toolchain.qualification-revision",
                    "conflicting tree digests across platform records",
                ));
            }
        } else {
            shared_tree = Some(row.tree.clone());
        }
        if let Some(prev) = &shared_digest {
            if prev != &digest {
                return Err(fail(
                    "toolchain.qualification-record",
                    "conflicting record_sha256 across platform records",
                ));
            }
        } else {
            shared_digest = Some(digest);
        }
        covered_legs.extend(legs);
    }

    let missing: Vec<String> = requirements
        .required
        .iter()
        .filter(|leg| !covered_legs.contains(*leg))
        .map(|leg| {
            if leg.capability_scope.is_empty() {
                format!("{} ({}/{})", leg.unit, leg.host_os, leg.host_arch)
            } else {
                format!(
                    "{} ({}/{}:{})",
                    leg.unit, leg.host_os, leg.host_arch, leg.capability_scope
                )
            }
        })
        .collect();
    if !missing.is_empty() {
        return Err(refusal(
            "toolchain.qualification-missing-legs",
            format!(
                "{commit}: hourly qualification omitted required legs: {}",
                missing.join(", ")
            ),
        ));
    }

    Ok(Qualification {
        tree: shared_tree.expect("non-empty records"),
        record_sha256: shared_digest.expect("non-empty records"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[allow(clippy::too_many_arguments)]
    fn sample_record(
        os: &str,
        arch: &str,
        units: &[&str],
        execution: &str,
        exit_code: Option<i32>,
        artifact_sha256: Option<&str>,
        capability_scope: &str,
        digest: Option<&str>,
    ) -> Vec<u8> {
        let units_json: Vec<String> = units.iter().map(|u| format!("\"{u}\"")).collect();
        let digest_json = digest
            .map(|d| format!("\"{d}\""))
            .unwrap_or_else(|| "null".into());
        let exit_json = exit_code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "null".into());
        let art_json = artifact_sha256
            .map(|d| format!("\"{d}\""))
            .unwrap_or_else(|| "null".into());
        format!(
            r#"{{
              "schema": 1,
              "revision": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              "tree": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
              "host_os": "{os}",
              "host_arch": "{arch}",
              "status": "complete",
              "not_started": [],
              "passed": true,
              "passed_count": 1,
              "failed_count": 0,
              "skipped_count": 0,
              "awaited_count": 0,
              "refused_count": 0,
              "commands": [{{
                "command": "cargo test",
                "units": [{}],
                "status": "passed",
                "exit_code": {exit_json},
                "execution": "{execution}",
                "artifact_sha256": {art_json},
                "capability_scope": "{capability_scope}"
              }}],
              "record_sha256": {digest_json}
            }}"#,
            units_json.join(",")
        )
        .into_bytes()
    }

    #[test]
    fn seeded_artifact_command_without_digest_and_missing_policy_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let commit = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let digest = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
        let file = PathBuf::from(format!("{commit}.json"));
        let req_bytes = format!(
            r#"{{"required":[{{"unit":"unit-a","host_os":"{}","host_arch":"{}","capability_scope":""}}]}}"#,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .into_bytes();
        let req_sha = exact_toolchain::digest(&req_bytes);

        let valid_art = sample_record(
            std::env::consts::OS,
            std::env::consts::ARCH,
            &["unit-a"],
            "artifacts",
            None,
            Some("dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"),
            "",
            Some(digest),
        );
        fs::write(dir.path().join(&file), &valid_art).unwrap();

        // Missing policy pin MUST fail closed (never fall back to unchecked local-host record).
        assert_eq!(
            qualify_with_expected_requirements(dir.path(), &file, commit, None)
                .unwrap_err()
                .code,
            "toolchain.qualification-policy"
        );
        // Pinned policy with absent required-qualification.json MUST fail closed.
        assert_eq!(
            qualify_with_expected_requirements(dir.path(), &file, commit, Some(&req_sha))
                .unwrap_err()
                .code,
            "toolchain.qualification-missing-legs"
        );

        fs::write(dir.path().join(REQUIREMENTS_FILE), &req_bytes).unwrap();
        let missing_art = sample_record(
            std::env::consts::OS,
            std::env::consts::ARCH,
            &["unit-a"],
            "artifacts",
            None,
            None,
            "",
            Some(digest),
        );
        fs::write(dir.path().join(&file), &missing_art).unwrap();
        let err = qualify_with_expected_requirements(dir.path(), &file, commit, Some(&req_sha))
            .unwrap_err();
        assert_eq!(err.code, "toolchain.unqualified");

        fs::write(dir.path().join(&file), &valid_art).unwrap();
        let ok =
            qualify_with_expected_requirements(dir.path(), &file, commit, Some(&req_sha)).unwrap();
        assert_eq!(ok.record_sha256, digest);

        // Duplicate JSON keys (`"passed": false, "passed": true`) MUST be refused!
        let dup_key = String::from_utf8(valid_art)
            .unwrap()
            .replace(r#""passed": true"#, r#""passed": false, "passed": true"#);
        fs::write(dir.path().join(&file), dup_key.as_bytes()).unwrap();
        assert_eq!(
            qualify_with_expected_requirements(dir.path(), &file, commit, Some(&req_sha))
                .unwrap_err()
                .code,
            "toolchain.unqualified"
        );
    }

    #[test]
    fn seeded_live_qualify_enforces_required_platform_unit_tuples_and_confinement() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let commit = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let digest = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
        let file = PathBuf::from(format!("{commit}.json"));

        // Manifest requires (unit-a, macos/aarch64, gpu) AND (unit-b, linux/x86_64, headless).
        let req_bytes = br#"{
              "required": [
                {"unit": "unit-a", "host_os": "macos", "host_arch": "aarch64", "capability_scope": "gpu"},
                {"unit": "unit-b", "host_os": "linux", "host_arch": "x86_64", "capability_scope": "headless"}
              ],
              "extra_records": ["linux.json"]
            }"#;
        fs::write(dir.path().join(REQUIREMENTS_FILE), req_bytes).unwrap();
        let req_sha = exact_toolchain::digest(req_bytes);

        // Putting BOTH unit-a and unit-b on macos/aarch64 MUST NOT satisfy linux/x86_64!
        let mac_both = sample_record(
            "macos",
            "aarch64",
            &["unit-a", "unit-b"],
            "shell",
            Some(0),
            None,
            "gpu",
            Some(digest),
        );
        let linux_wrong_unit = sample_record(
            "linux",
            "x86_64",
            &["unit-a"],
            "shell",
            Some(0),
            None,
            "headless",
            Some(digest),
        );
        fs::write(dir.path().join(&file), &mac_both).unwrap();
        fs::write(dir.path().join("linux.json"), &linux_wrong_unit).unwrap();
        let err = qualify_with_expected_requirements(dir.path(), &file, commit, Some(&req_sha))
            .unwrap_err();
        assert_eq!(err.code, "toolchain.qualification-missing-legs");

        // Providing the exact required (unit, platform, capability_scope) legs passes.
        let linux_right = sample_record(
            "linux",
            "x86_64",
            &["unit-b"],
            "shell",
            Some(0),
            None,
            "headless",
            Some(digest),
        );
        fs::write(dir.path().join("linux.json"), &linux_right).unwrap();
        let ok =
            qualify_with_expected_requirements(dir.path(), &file, commit, Some(&req_sha)).unwrap();
        assert_eq!(ok.record_sha256, digest);

        // Unknown execution kind is refused by closed ExecutionKind enum.
        let unknown_exec = sample_record(
            "macos",
            "aarch64",
            &["unit-a"],
            "made-up-mode",
            Some(0),
            None,
            "gpu",
            Some(digest),
        );
        fs::write(dir.path().join("unknown.json"), &unknown_exec).unwrap();
        assert_eq!(
            qualify_with_expected_requirements(
                dir.path(),
                Path::new("unknown.json"),
                commit,
                Some(&req_sha)
            )
            .unwrap_err()
            .code,
            "toolchain.unqualified"
        );

        // Pinned requirements digest refuses tampering or omission.
        assert!(qualify_with_expected_requirements(
            dir.path(),
            &file,
            commit,
            Some("0000000000000000000000000000000000000000000000000000000000000000")
        )
        .is_err());

        // Intermediate symlink escape inside qualifications dir is refused.
        fs::write(outside.path().join("escape.json"), &mac_both).unwrap();
        symlink(outside.path(), dir.path().join("sub")).unwrap();
        let err = qualify_with_expected_requirements(
            dir.path(),
            Path::new("sub/escape.json"),
            commit,
            Some(&req_sha),
        )
        .unwrap_err();
        assert_eq!(err.code, "toolchain.unqualified");
    }
}
