#[test]
#[ignore = "awaited: needs a replayable journal that already contains a build read"]
fn why_replays_a_saved_journal_containing_a_build_read() {
    // Replay an existing iOS journal containing an open, a build read and a later change,
    // then reopen to the saved checkpoint through the resident session.
    panic!(
        "awaited: replay must restore the same publication and leave the saved checkpoint intact"
    );
}
