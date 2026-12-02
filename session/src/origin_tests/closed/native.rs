//! The session's end closes the writer's store: on the native store, which the session
//! keeps its rows in, an orderly close leaves
//! nothing for the next launch to recover, so that launch leaves the log file's bytes as
//! they were. The control ends the session stopping the writer without its close: the next
//! launch recovers, and writes the log, in place or into a fresh file. The close's count of
//! work it discarded agrees with the end's counts: none of either.

use super::*;
use std::collections::BTreeMap;

/// The native store's log files under `data` (`<incarnation>/l<n>`), by path, with their
/// bytes.
fn logs(data: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let entries = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten();
    for incarnation in entries(data).filter(|e| e.path().is_dir()) {
        for file in entries(&incarnation.path()) {
            let name = file.file_name().to_string_lossy().into_owned();
            if name
                .strip_prefix('l')
                .is_some_and(|n| n.parse::<u32>().is_ok())
            {
                found.insert(file.path(), std::fs::read(file.path()).unwrap());
            }
        }
    }
    found
}

/// A session over the native store at a fresh directory adds a note and closes, with the
/// writer's close or, when `stop`, without it; a second session starts on the directory and
/// shows the note. The first session's log, its bytes before the second start and after,
/// and the logs before and after.
#[allow(clippy::type_complexity)]
fn restarted(stop: bool) -> (Vec<u8>, Vec<u8>, bool) {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().canonicalize().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("s");
    let first = served_with(&app(), &dir, &path, scratch, LONG, None);
    first.add("kept");
    first.gate.arm(|c| c.stop = stop);
    let closed = first.client.call(Op::Close);
    assert!(matches!(closed, Ok(Answer::Closed(_))), "{closed:?}");
    let discarded = first.gate.closed.lock().unwrap().clone();
    let expected = match stop {
        true => None,
        false => Some(Ok(0)),
    };
    assert_eq!(
        discarded, expected,
        "the end's counts are 0, and so is the close's"
    );
    let logs_before = logs(&path);
    let [(log, before)] = <[_; 1]>::try_from(logs_before.clone().into_iter().collect::<Vec<_>>())
        .unwrap_or_else(|logs| panic!("one log: {:?}", logs.len()));
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("s");
    let second = served_with(&app(), &dir, &path, scratch, LONG, None);
    assert_eq!(second.listed("kept"), 1, "the note was saved");
    let after = std::fs::read(&log).unwrap();
    let moved = logs(&path) != logs_before;
    drop((first, second));
    (before, after, moved)
}

#[test]
fn an_orderly_close_leaves_the_next_native_start_nothing_to_recover() {
    let (before, after, _) = restarted(false);
    assert!(
        before == after,
        "the next start wrote the log the close left: {} bytes, then {}",
        before.len(),
        after.len()
    );
}

/// The control: a session that stops its writer without the close; the next start
/// recovers, and its recovery writes a log.
#[test]
fn a_stop_without_the_close_leaves_the_next_native_start_a_recovery() {
    let (.., moved) = restarted(true);
    assert!(moved, "a stop without the close needs no recovery");
}
