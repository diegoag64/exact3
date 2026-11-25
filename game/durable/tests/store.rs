#[cfg(debug_assertions)]
use exact_game_durable::Seeded;
use exact_game_durable::{valid_name, FaultStore, Refusal, Step, Store};

const OLD: &[u8] = b"the previous whole blob";
const NEW: &[u8] = b"a completely different replacement";

fn old() -> FaultStore {
    let mut store = FaultStore::default();
    store.put("save", OLD).unwrap();
    store
}

#[test]
fn names_and_refusals_state_the_fix() {
    for row in include_str!("names.txt").lines() {
        let (allowed, name) = row.split_once('\t').unwrap();
        let name = name.replace("\\n", "\n");
        assert_eq!(valid_name(&name).is_ok(), allowed == "yes", "{name:?}");
    }
    assert!(Refusal::Unavailable.to_string().contains("fix:"));
    let quota = Refusal::Quota { size: 8193 }.to_string();
    assert!(quota.contains("8193-byte") && quota.contains("fix:"));
}

#[test]
fn store_codes_do_not_use_the_scenes_block() {
    let codes = [
        Refusal::Name,
        Refusal::Unavailable,
        Refusal::Quota { size: 1 },
        Refusal::Fault,
    ]
    .map(|refusal| refusal.code());
    assert_eq!(codes, ["E0740", "E0741", "E0742", "E0743"]);
}

#[test]
fn a_native_replacement_is_whole_or_absent_at_every_stop() {
    for step in [
        Step::TemporaryWrite,
        Step::FileFlush,
        Step::Rename,
        Step::DirectoryFlush,
    ] {
        let mut store = old().stopping(step);
        assert_eq!(store.put("save", NEW), Err(Refusal::Fault), "{step:?}");
        let read = store.reopen().get("save").unwrap().unwrap();
        assert!(read == OLD || read == NEW, "{step:?}: {read:?}");
    }
    let mut store = old();
    store.put("save", NEW).unwrap();
    assert_eq!(store.reopen().get("save").unwrap(), Some(NEW.to_vec()));
}

#[test]
fn a_page_transaction_becomes_visible_only_at_completion() {
    let mut store = old().stopping(Step::TransactionComplete);
    assert_eq!(store.put_page("save", NEW), Err(Refusal::Fault));
    assert_eq!(store.reopen().get("save").unwrap(), Some(OLD.to_vec()));
    let mut store = old();
    store.put_page("save", NEW).unwrap();
    assert_eq!(store.reopen().get("save").unwrap(), Some(NEW.to_vec()));
}

#[test]
fn done_means_the_last_durability_step_completed() {
    let mut store = old().stopping(Step::DirectoryFlush);
    assert_eq!(store.put("save", NEW), Err(Refusal::Fault));
    assert_eq!(store.reopen().get("save").unwrap(), Some(OLD.to_vec()));
}

#[test]
fn listing_and_drop_use_the_same_name_rules() {
    let mut store = FaultStore::default();
    store.put("z", b"z").unwrap();
    store.put("a", b"a").unwrap();
    assert_eq!(store.names().unwrap(), ["a", "z"]);
    store.drop("a").unwrap();
    assert_eq!(store.get("a").unwrap(), None);
    assert_eq!(store.drop("../a"), Err(Refusal::Name));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_writing_a_blob_in_place_is_refused() {
    let mut store = old().seeded(Seeded::WriteInPlace).stopping(Step::FileFlush);
    assert_eq!(store.put("save", NEW), Err(Refusal::Fault));
    let mixed = store.reopen().get("save").unwrap().unwrap();
    assert!(
        mixed != OLD && mixed != NEW,
        "the acceptance check refused {mixed:?}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_reporting_done_at_the_write_is_refused() {
    let mut store = old().seeded(Seeded::DoneAtWrite).stopping(Step::FileFlush);
    assert!(
        store.put("save", NEW).is_ok(),
        "the seed did not report done early"
    );
    assert_eq!(store.reopen().get("save").unwrap(), Some(OLD.to_vec()));
}
