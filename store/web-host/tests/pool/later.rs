//! A destroy through the pool reads the header of each run and log the manifest names
//! (LLP 1172.026.004.000 §6). One that a later build of format 1 wrote refuses the
//! destroy with no raw file changed, and a named file with no header does not.
use super::pool::{Seed, PIECE, UNIT};
use super::rig::Rig;
use super::{named, run_source};
use exact_store_api::Refusal;
use exact_store_faults::Files;
use exact_store_files::FileInventory;
use std::rc::Rc;

/// CRC-32C as the text computes it, over a header's first 12 bytes.
fn crc(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 * (crc & 1));
        }
    }
    !crc
}

/// A destroy over a store of a run and a log, once `edit` has changed the pool file that
/// holds the named file of kind `was` (2 a log, 3 a run). Its numbered file begins at
/// the pool file's second unit.
fn destroy(was: u8, edit: impl FnOnce(&mut Vec<u8>)) -> Result<Vec<u32>, String> {
    let mut image = run_source(Seed::Sound);
    let (files, _) = named(&image);
    let holds = |bytes: &[u8]| {
        bytes.len() >= UNIT + 16
            && files.contains(&u32::from_le_bytes(bytes[12..16].try_into().unwrap()))
            && bytes[UNIT + 10] == was
    };
    let raw = (image.iter().find(|(&raw, bytes)| raw > 1 && holds(bytes)))
        .map(|(&raw, _)| raw)
        .expect("the manifest names a run and a log");
    edit(Rc::make_mut(image.get_mut(&raw).unwrap()));
    let rig = Rig::new(Files::from_image(image), PIECE, Seed::Sound);
    let before = rig.disk.crash();
    match rig.destroy() {
        Ok(()) => Ok(rig.pool.present()),
        Err(refusal) if rig.disk.crash() != before => {
            Err(format!("a destroy refused as {refusal} changed a file"))
        }
        Err(Refusal::UnsupportedFormat { version: 1 }) => Err("refused as format 1".into()),
        Err(refusal) => Err(format!("a destroy answered {refusal}")),
    }
}

fn later(kind: u8, unit: u8) -> impl FnOnce(&mut Vec<u8>) {
    move |bytes| {
        (bytes[UNIT + 10], bytes[UNIT + 11]) = (kind, unit);
        let sum = crc(&bytes[UNIT..UNIT + 12]);
        bytes[UNIT + 12..UNIT + 16].copy_from_slice(&sum.to_le_bytes());
    }
}

#[test]
fn a_named_file_of_a_later_build_refuses_the_destroy_through_the_pool() {
    // A log of kind 2 with a tear unit of 13, and a run of kind 4.
    for (was, kind, unit) in [(2, 2, 13), (3, 4, 0)] {
        let destroyed = destroy(was, later(kind, unit));
        println!("a destroy through the pool over a named file of kind {kind} and byte 11 of {unit}: {destroyed:?}");
        assert_eq!(destroyed, Err("refused as format 1".into()));
    }
}

#[test]
fn a_named_file_with_no_header_does_not_stop_the_destroy_through_the_pool() {
    for was in [2, 3] {
        // The pool file keeps its unit, so the numbered file is held and empty; then the
        // header's checksum fails; then the header is another kind's that this build writes.
        assert_eq!(destroy(was, |bytes| bytes.truncate(UNIT)), Ok(vec![0, 1]));
        assert_eq!(destroy(was, |bytes| bytes[UNIT + 12] ^= 1), Ok(vec![0, 1]));
        assert_eq!(
            destroy(was, later(5 - was, [0, 12][usize::from(was == 3)])),
            Ok(vec![0, 1])
        );
    }
}
