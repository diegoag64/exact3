use super::*;

pub(super) fn check_wake_pair(record: &Value, findings: &mut Vec<String>) {
    let before = &record["walk"][0];
    let after = &record["walk"][1];
    let revision = before["clockRevision"].as_u64();
    let wakes = after["clockWakes"]
        .as_u64()
        .zip(before["clockWakes"].as_u64())
        .and_then(|(after, before)| after.checked_sub(before));
    for (holds, failure) in [
        (
            shown_label(before, "Model: hello"),
            "the initial label is missing",
        ),
        (
            shown_label(after, "Model: CANCEL"),
            "the second wake did not change the label",
        ),
        (
            wakes == Some(2),
            "the deadlines must fire in separate wakes",
        ),
        (
            revision.is_some() && before["quietWakeRevision"].as_u64() == revision,
            "the first wake must not publish",
        ),
        (
            after["clockRevision"]
                .as_u64()
                .is_some_and(|after| Some(after) != revision),
            "the second wake must publish",
        ),
    ] {
        if !holds {
            findings.push(format!("{failure}: {record}"));
        }
    }
    eprintln!(
        "quiet wake at {} ms, settled label at {} ms",
        before["quietWakeMilliseconds"], after["milliseconds"]
    );
}
