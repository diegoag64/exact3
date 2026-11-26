use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const AWAITED: &[(&str, &str, usize)] = &[
    ("apple/images/src/lib.rs", "drain", 1),
    ("apple/images/src/lib.rs", "post_native", 1),
    ("apple/images/src/lib.rs", "post_pending", 1),
    ("apple/images/src/lib.rs", "reserve_input", 2),
    ("apple/images/src/lib.rs", "run_next", 2),
    ("apple/images/tests/scroll/check.rs", "check_full_queue", 2),
    (
        "apple/images/tests/scroll/check.rs",
        "companion_edit_refuses_a_full_engine_queue_at_post",
        1,
    ),
    ("apple/images/tests/scroll/check.rs", "queued_input", 1),
    (
        "apple/images/tests/scroll/check.rs",
        "stale_press_with_a_full_queue",
        2,
    ),
];

const COVERAGE: &[(&str, &str, usize)] = &[
    (
        "explore-engine/tests/ordering/reader.rs",
        "sync_keeps_stamps_and_the_legacy_append_gets_its_own",
        1,
    ),
    (
        "engine/api/tests/completions/dialogs/shipped/host.rs",
        "park",
        1,
    ),
    (
        "engine/interim/src/input_identity_tests.rs",
        "return_before_wake",
        1,
    ),
    ("explore-engine/tests/ordering/engine.rs", "observe", 1),
    (
        "explore-engine/tests/ordering/engine.rs",
        "reply_and_retirement",
        1,
    ),
    (
        "engine/interim/src/input_identity_tests.rs",
        "legacy_accessor_refuses_replacement_of_a_captured_press",
        1,
    ),
    (
        "engine/interim/src/input_identity_tests.rs",
        "untouched_return",
        1,
    ),
    (
        "engine/interim/src/posted_sequence_tests.rs",
        "replace_legacy",
        1,
    ),
    (
        "engine/interim/src/input_identity_tests.rs",
        "legacy_posted_ordinary_read_keeps_arrivals",
        1,
    ),
    (
        "engine/interim/src/input_identity_tests.rs",
        "legacy_posted_length_change_restamps_awaiting_image_carriers",
        3,
    ),
    (
        "engine/interim/src/input_identity_tests.rs",
        "legacy_drain_trace",
        2,
    ),
    (
        "engine/interim/src/input_privacy_tests.rs",
        "legacy_posted_refuses_a_secure_edit_without_changing_it",
        1,
    ),
    (
        "engine/interim/src/input_privacy_tests.rs",
        "legacy_accessor_refuses_replacing_a_captured_press_with_password_text",
        1,
    ),
    ("engine/interim/src/input_privacy_held_tests.rs", "run", 3),
    (
        "engine/interim/src/input_privacy_held_tests.rs",
        "a_legacy_edit_is_classified_before_a_new_publication",
        1,
    ),
    (
        "engine/interim/src/input_privacy_sequence_tests.rs",
        "legacy_deque_before_dispatch",
        2,
    ),
    (
        "engine/interim/src/input_privacy_sequence_tests.rs",
        "read_only_legacy_borrow",
        3,
    ),
    (
        "engine/interim/src/input_privacy_sequence_tests.rs",
        "d_fieldless_ordinary_queue_never_reads_stamp_entries",
        1,
    ),
];

#[test]
fn every_legacy_posted_caller_is_awaited() {
    assert!(
        !AWAITED.is_empty(),
        "remove the legacy posted method and this check"
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let uses = Command::new("git")
        .current_dir(&root)
        .args([
            "grep",
            "-l",
            "-E",
            r"([.]|::)[[:space:]]*posted[[:space:]]*[(]",
            "--",
            "*.rs",
        ])
        .output()
        .unwrap();
    assert!(matches!(uses.status.code(), Some(0 | 1)));
    let paths = std::str::from_utf8(&uses.stdout).unwrap();
    let mut actual = BTreeMap::new();
    for file in paths.lines() {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        let mut caller = "";
        for line in source.lines() {
            let line = line.trim();
            if let Some((_, tail)) = line.split_once("fn ") {
                if let Some(name) = tail
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                {
                    if !name.is_empty() {
                        caller = name;
                    }
                }
            }
            let calls = [".posted", "::posted"]
                .into_iter()
                .flat_map(|access| {
                    line.match_indices(access)
                        .map(move |(i, _)| i + access.len())
                })
                .filter(|&end| line[end..].trim_start().starts_with('('))
                .count();
            if calls != 0 {
                *actual
                    .entry((file.to_owned(), caller.to_owned()))
                    .or_insert(0) += calls;
            }
        }
    }
    let expected = AWAITED
        .iter()
        .chain(COVERAGE)
        .map(|&(file, function, count)| ((file.to_owned(), function.to_owned()), count))
        .collect();
    assert_eq!(
        actual, expected,
        "move new callers to the typed queue; remove this compatibility method when the awaited list empties"
    );
}
