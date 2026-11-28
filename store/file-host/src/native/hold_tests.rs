//! A holder of unpublished appends and a refused append (LLP 1172.026.004.002.003 §9, C6).
//! On this host a failed append is visible and stops the writer (O3): the session ends
//! between publications, and a reopen finds every acknowledged row. A host that answers a
//! definite `Full` at an append, as the medium's absorbed-write mode does, makes the
//! engine discard the holder: no job holds appends after the call, the file it appended to
//! is sealed with its tail dead at its physical length, and once space returns the job
//! begins again from the newest root and the value reads whole.
use super::explore_tests::Defect;
use super::*;
use exact_store_api::Operation;
use exact_store_web::native::runs::Seed;

const VALUE: usize = 2 << 20;

fn value() -> Vec<u8> {
    (0..VALUE as u32).map(|n| (n % 251) as u8).collect()
}

/// A strict commit of a 2 MiB value, one append call of its flush, then a call refused
/// for space; what the store did after it.
fn refused_append(defect: Defect, seed: Seed) -> Result<String, String> {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default()).with_seed(seed);
    host.medium.borrow_mut().defect = defect;
    let mut h = host.create(root.path(), 11, 1).unwrap();
    while h.maintain().unwrap() {}
    let batch = Batch::new([Operation::Put(b"v".to_vec(), value())]).unwrap();
    h.commit(&batch, Durability::Strict).unwrap();
    while h.layout_counts().holds == 0 {
        h.maintain().unwrap();
    }
    h.maintain().unwrap();
    host.medium.borrow_mut().free = Some(0);
    let answer = h.maintain();
    let counts = h.layout_counts();
    let tails: Vec<_> = (h.value_files().into_iter())
        .filter(|f| f.2 == 0 && f.1 >= 1 << 20)
        .collect();
    host.medium.borrow_mut().free = None;
    let seen = format!(
        "the call answered {answer:?}; holders {}, discarded {}, dead tails {tails:?}",
        counts.holds, counts.discarded
    );
    match (defect, &answer) {
        (Defect::None, Err(Refusal::HostFailure(_))) => {}
        (Defect::RunWriteAbsorbed, Err(Refusal::Full)) => {
            if counts.holds != 0 {
                return Err(format!("the holder outlived a definite Full: {seen}"));
            }
            if tails.is_empty() {
                return Err(format!("no sealed file holds the discarded tail: {seen}"));
            }
            while h.maintain().map_err(|e| format!("{seen}; then {e:?}"))? {}
            if h.get(b"v") != Ok(Some(value())) {
                return Err(format!(
                    "{seen}; the value read {:?}",
                    h.get(b"v").map(|v| v.map(|v| v.len()))
                ));
            }
        }
        _ => return Err(format!("unexpected: {seen}")),
    }
    drop(h);
    let h = host.open(root.path(), 2).unwrap();
    match h.get(b"v") {
        Ok(Some(v)) if v == value() => Ok(format!("{seen}; a reopen reads the value whole")),
        other => Err(format!(
            "{seen}; a reopen read {:?}",
            other.map(|v| v.map(|v| v.len()))
        )),
    }
}

#[test]
fn a_refused_append_ends_the_session_or_discards_the_holder() {
    println!(
        "stops: {}",
        refused_append(Defect::None, Seed::None).unwrap()
    );
    println!(
        "definite: {}",
        refused_append(Defect::RunWriteAbsorbed, Seed::None).unwrap()
    );
}

#[test]
fn seeded_holder_kept_after_a_definite_full_is_refused() {
    let refusal = refused_append(Defect::RunWriteAbsorbed, Seed::KeptAfterFull).unwrap_err();
    assert!(refusal.contains("outlived a definite Full"), "{refusal}");
    println!("seed KeptAfterFull: {refusal}");
}
