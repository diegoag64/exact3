use crate::tests::receipts::{all, fixture};
use crate::{hourly, process};

#[test]
fn hourly_executes_even_when_every_blocking_receipt_exists() {
    let repo = fixture(false);
    all(&repo);
    let before = repo.receipts();
    let mut commands = Vec::new();
    let (record, _) =
        hourly::hourly_with(repo.directory.path(), repo.cache.path(), |root, command, _| {
            assert_eq!(root, repo.directory.path().canonicalize().unwrap());
            commands.push(command.to_string());
            Ok(process::Output {
                success: true,
                timed_out: false,
                code: Some(0),
                log: String::new(),
                elapsed_ms: 1,
                cpu_ms: 1,
            })
        })
        .unwrap();
    assert!(record.passed, "{record:?}");
    assert!(commands.iter().any(|c| c == "test -s leaf/src/lib.rs"));
    assert!(commands.iter().any(|c| c == "test -s app/src/lib.rs"));
    assert_eq!(repo.receipts(), before);
}
