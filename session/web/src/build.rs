//! The receipt's publication key; source edits qualify only work the host took.
use exact_session_host::{BuildInput, BuildRecord, BuildStatus, BuildStep};

pub(super) fn key(value: &serde_json::Value) -> Result<String, String> {
    value
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(String::from)
        .ok_or_else(|| {
            "the publication has no input key; rebuild the development publication".into()
        })
}
fn step(name: &str, status: BuildStatus, inputs: Vec<BuildInput>) -> BuildStep {
    BuildStep {
        name: name.into(),
        status,
        inputs,
        reason: None,
    }
}
pub(super) fn launched(target: String, key: String) -> BuildRecord {
    BuildRecord {
        target,
        key,
        previous_key: None,
        steps: vec![step("publication", BuildStatus::Rebuilt, vec![])],
        publication: None,
    }
}
pub(super) fn edited(record: &mut BuildRecord, key: String, input: Option<BuildInput>) {
    record.previous_key = Some(std::mem::replace(&mut record.key, key));
    record.steps = vec![
        step(
            "publication",
            BuildStatus::Rebuilt,
            input.into_iter().collect(),
        ),
        step("page", BuildStatus::Reused, vec![]),
    ];
}
pub(super) fn reused(record: &mut BuildRecord) {
    record.previous_key = Some(record.key.clone());
    record.steps = vec![step("publication", BuildStatus::Reused, vec![])];
}
/// The source bytes already held by the host delimit the changed old range.
pub(super) fn changed(file: &str, before: &str, after: &str) -> Option<BuildInput> {
    if before == after {
        return None;
    }
    let mut left = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(left) || !after.is_char_boundary(left) {
        left -= 1;
    }
    let suffix = before[left..]
        .bytes()
        .rev()
        .zip(after[left..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut right = before.len() - suffix;
    while !before.is_char_boundary(right) {
        right += 1;
    }
    let position = |at: usize| {
        let text = &before[..at];
        let line = text.bytes().filter(|b| *b == b'\n').count() as u32 + 1;
        let col = text.rsplit('\n').next().unwrap().len() as u32 + 1;
        [line, col]
    };
    let [line, col] = position(left);
    let [end_line, end_col] = position(right);
    Some(BuildInput {
        file: file.into(),
        range: Some([line, col, end_line, end_col]),
    })
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
