//! Applying structured edits, all checked before any is written (P13).

use std::collections::BTreeMap;

use crate::{revision, FileEdit, Replacement};

/// A file's new content, computed and checked but not yet written.
#[derive(Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub file: String,
    pub before: String,
    pub after: String,
    pub bytes: Vec<u8>,
}

/// Why a set of edits cannot be applied.
#[derive(Debug, PartialEq, Eq)]
pub enum EditError {
    /// The file could not be read.
    Unreadable { file: String, error: String },
    /// The file has changed since the edit was computed.
    Stale {
        file: String,
        expected: String,
        actual: String,
    },
    /// A replacement's range is outside the file or splits a character.
    OutOfRange {
        file: String,
        start: usize,
        end: usize,
        len: usize,
    },
    /// Two replacements overlap, or insert different text at one place.
    Overlap {
        file: String,
        first: (usize, usize),
        second: (usize, usize),
    },
}

/// Checks every edit against the file `read` returns, and computes each
/// file's new content. Edits to one file from several fixes merge; identical
/// replacements count once. Returns every error, or nothing to write.
pub fn plan_edits<E>(
    edits: &[&FileEdit],
    mut read: impl FnMut(&str) -> Result<Vec<u8>, E>,
) -> Result<Vec<PlannedFile>, Vec<EditError>>
where
    E: std::fmt::Display,
{
    let mut by_file: BTreeMap<&str, Vec<&FileEdit>> = BTreeMap::new();
    for edit in edits {
        by_file.entry(edit.file.as_str()).or_default().push(edit);
    }
    let mut errors = Vec::new();
    let mut planned = Vec::new();
    for (file, edits) in by_file {
        let bytes = match read(file) {
            Ok(bytes) => bytes,
            Err(error) => {
                errors.push(EditError::Unreadable {
                    file: file.to_string(),
                    error: error.to_string(),
                });
                continue;
            }
        };
        match plan_file(file, &bytes, &edits) {
            Ok(file) => planned.push(file),
            Err(mut e) => errors.append(&mut e),
        }
    }
    if errors.is_empty() {
        Ok(planned)
    } else {
        Err(errors)
    }
}

/// Checks the edits to one file against its content `bytes` and computes its
/// new content. Each edit's `file` may spell the path differently; `file`
/// names it in the errors. A stale revision is the only error then reported.
pub fn plan_file(
    file: &str,
    bytes: &[u8],
    edits: &[&FileEdit],
) -> Result<PlannedFile, Vec<EditError>> {
    let actual = revision(bytes);
    if let Some(edit) = edits.iter().find(|e| e.revision != actual) {
        return Err(vec![EditError::Stale {
            file: file.to_string(),
            expected: edit.revision.clone(),
            actual,
        }]);
    }
    let after = apply_to(file, bytes, edits.iter().flat_map(|e| &e.replacements))?;
    Ok(PlannedFile {
        file: file.to_string(),
        before: actual,
        after: revision(&after),
        bytes: after,
    })
}

fn apply_to<'a>(
    file: &str,
    bytes: &[u8],
    replacements: impl Iterator<Item = &'a Replacement>,
) -> Result<Vec<u8>, Vec<EditError>> {
    let text = std::str::from_utf8(bytes).ok();
    let splits = |at: usize| text.is_some_and(|t| !t.is_char_boundary(at));
    let mut errors = Vec::new();
    let mut sorted: Vec<&Replacement> = Vec::new();
    for r in replacements {
        if r.start > r.end || r.end > bytes.len() || splits(r.start) || splits(r.end) {
            errors.push(EditError::OutOfRange {
                file: file.to_string(),
                start: r.start,
                end: r.end,
                len: bytes.len(),
            });
        } else if !sorted.contains(&r) {
            sorted.push(r);
        }
    }
    sorted.sort_by_key(|r| (r.start, r.end));
    for pair in sorted.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let same_point = a.start == a.end && b.start == b.end && a.start == b.start;
        if a.end > b.start || same_point {
            errors.push(EditError::Overlap {
                file: file.to_string(),
                first: (a.start, a.end),
                second: (b.start, b.end),
            });
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    for r in sorted {
        out.extend_from_slice(&bytes[at..r.start]);
        out.extend_from_slice(r.text.as_bytes());
        at = r.end;
    }
    out.extend_from_slice(&bytes[at..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(file: &str, content: &[u8], replacements: &[(usize, usize, &str)]) -> FileEdit {
        FileEdit {
            file: file.to_string(),
            revision: revision(content),
            replacements: replacements
                .iter()
                .map(|&(start, end, text)| Replacement {
                    start,
                    end,
                    text: text.to_string(),
                })
                .collect(),
        }
    }

    fn read(content: &'static [u8]) -> impl FnMut(&str) -> Result<Vec<u8>, String> {
        move |_| Ok(content.to_vec())
    }

    #[test]
    fn replacements_from_several_fixes_merge() {
        let src = b"let a = 1\nlet b = 2\n";
        let one = edit("f", src, &[(4, 5, "x")]);
        let two = edit("f", src, &[(14, 15, "y"), (4, 5, "x")]);
        let planned = plan_edits(&[&one, &two], read(src)).unwrap();
        assert_eq!(planned[0].bytes, b"let x = 1\nlet y = 2\n");
        assert_eq!(planned[0].after, revision(b"let x = 1\nlet y = 2\n"));
    }

    #[test]
    fn a_changed_file_is_refused() {
        let one = edit("f", b"old", &[(0, 1, "x")]);
        let errors = plan_edits(&[&one], read(b"new")).unwrap_err();
        assert!(matches!(errors[0], EditError::Stale { .. }));
    }

    #[test]
    fn overlapping_and_out_of_range_replacements_are_all_reported() {
        let src = b"abcdef";
        let one = edit("f", src, &[(0, 3, "x"), (2, 4, "y"), (5, 9, "z")]);
        let errors = plan_edits(&[&one], read(src)).unwrap_err();
        assert_eq!(errors.len(), 2, "{errors:?}");
    }

    #[test]
    fn a_range_that_splits_a_character_is_refused() {
        let src = "é".as_bytes();
        let one = edit("f", src, &[(1, 2, "e")]);
        let errors = plan_edits(&[&one], read(b"\xc3\xa9")).unwrap_err();
        assert!(matches!(errors[0], EditError::OutOfRange { .. }));
    }

    #[test]
    fn two_insertions_at_one_place_are_ambiguous() {
        let src = b"ab";
        let one = edit("f", src, &[(1, 1, "x"), (1, 1, "y")]);
        assert!(plan_edits(&[&one], read(src)).is_err());
    }

    #[test]
    fn an_unreadable_file_is_reported() {
        let one = edit("f", b"", &[]);
        let errors = plan_edits(&[&one], |_| Err::<Vec<u8>, _>("gone")).unwrap_err();
        assert_eq!(
            errors,
            vec![EditError::Unreadable {
                file: "f".into(),
                error: "gone".into()
            }]
        );
    }
}
