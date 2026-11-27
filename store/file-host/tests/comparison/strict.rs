//! Strict edit offers measured apart from service, on the two current stores.

use super::{
    values::{EditKind, Row},
    workload::{copy_files, dispatch},
};
use std::path::Path;

const KINDS: [EditKind; 3] = [EditKind::Stamp, EditKind::Whole, EditKind::Resize];

fn offers(root: &Path, base: &Path, shape: &str, backend: &str, kind: EditKind) -> u64 {
    let path = tempfile::tempdir_in(root).unwrap();
    copy_files(base, path.path());
    dispatch("write-strict", backend, shape, 0, path.path(), kind)
        .unwrap()
        .offer
        .write_bytes
}

fn sql_law(stamp: u64, whole: u64) -> Result<(), String> {
    if stamp == 0 || whole < 2 * stamp {
        return Err(format!(
            "SQLite whole offer must write at least twice stamp: {whole} B vs {stamp} B"
        ));
    }
    Ok(())
}

fn check_values() {
    for (mixed, id) in [(false, 7), (true, 250), (true, 251)] {
        for stamp in [None, Some(0x1234_5678)] {
            let plain = Row::new(mixed, id);
            let row = stamp.map_or(plain, |stamp| plain.stamped_fill(stamp));
            let original = row.value(None, EditKind::Stamp);
            let stamped = row.value(Some(1), EditKind::Stamp);
            let tail = original.len() - 4;
            assert_eq!(stamped[..tail], original[..tail]);
            assert_eq!(stamped[tail..], 1_u32.to_be_bytes());
            for kind in [EditKind::Whole, EditKind::Resize] {
                for before in [None, Some(1), Some(127), Some(255), Some(u32::MAX - 1)] {
                    let a = row.value(before, kind);
                    let after = Some(before.unwrap_or(0) + 1);
                    let b = row.value(after, kind);
                    assert!(a.iter().zip(&b).all(|(a, b)| a != b), "{kind} row {id}");
                    assert_eq!(a.len() > 4096, b.len() > 4096);
                    assert_eq!(b[0], row.first(after, kind));
                    match kind {
                        EditKind::Stamp => unreachable!(),
                        EditKind::Whole => assert_eq!(a.len(), b.len()),
                        EditKind::Resize => assert!((1..=16).contains(&a.len().abs_diff(b.len()))),
                    }
                }
            }
        }
    }
}

pub(super) fn run() {
    check_values();
    let root = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    for shape in ["mixed-3000", "mixed"] {
        for backend in ["sqlite", "native"] {
            let base = tempfile::tempdir_in(root.path()).unwrap();
            dispatch("fill", backend, shape, 0, base.path(), EditKind::Stamp);
            let read = |kind| offers(root.path(), base.path(), shape, backend, kind);
            let counts = KINDS.map(read);
            let [stamp, whole, _resize] = counts;
            if backend == "sqlite" {
                if let Err(reason) = sql_law(stamp, whole) {
                    failures.push(format!("{shape}: {reason}"));
                }
                if shape == "mixed-3000" {
                    // Seed: use the same value maker with the edit choice fixed to stamp.
                    let ignore_kind = |_| read(EditKind::Stamp);
                    let seeded_whole = ignore_kind(EditKind::Whole);
                    assert_eq!(seeded_whole, stamp);
                    println!(
                        "SEED refused: {}",
                        sql_law(stamp, seeded_whole).unwrap_err()
                    );
                }
            } else {
                let lo = *counts.iter().min().unwrap();
                let hi = *counts.iter().max().unwrap();
                if lo == 0 || 100 * (hi - lo) > lo {
                    failures.push(format!(
                        "{shape} native offers differ by more than one percent: {counts:?}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
