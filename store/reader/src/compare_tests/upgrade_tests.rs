//! LLP 1172.026.004 §7, check 7: the independent reader reads the files format 1 wrote.
use super::upgrade_fixture::{self as fixture, IMAGES};
use super::*;
use crate::Seed;

/// What each image is, by the text: its rows, the writer's epoch, the last commit, the
/// runs newest first, the frozen and the live log, and the files no manifest names.
fn fixture_store(name: &str) -> Recovered {
    let (last_commit, runs, logs, debris) = match name {
        "frozen" => (6, vec![4], vec![3, 5], vec![6]),
        "rewriting" => (6, vec![4], vec![3, 5], vec![6, 7, 8]),
        "merging" => (10, vec![10, 8, 6], vec![9, 11], vec![12, 13, 14]),
        _ => (15, vec![20, 18, 16, 8], vec![19, 21], vec![22]),
    };
    Recovered {
        rows: fixture::rows(),
        epoch: 3,
        last_commit,
        runs,
        logs,
        reserved: None,
        debris,
    }
}

#[test]
fn format_1_fixture_reads_as_its_rows_before_and_after_one_more_commit() {
    for name in IMAGES {
        let files = fixture::files(name);
        let wanted = fixture_store(name);
        assert_eq!(read(&files), Outcome::Store(wanted.clone()), "{name}");
        let image: Image = files
            .into_iter()
            .map(|(number, bytes)| (number, bytes.into()))
            .collect();
        compare(&image).unwrap_or_else(|difference| panic!("{name}: {difference:?}"));

        // The next writer commits one more row to a copy, and the reader reads it.
        let rig = Rig::new(Files::from_image(image));
        let _ = rig.prepare();
        let mut store = rig.directory().open(dir(), 4).unwrap();
        rig.remove_finished(&store);
        let more = (b"zebra".to_vec(), vec![0x7a; 9]);
        let put = Operation::Put(more.0.clone(), more.1.clone());
        write(&mut store, [put], Durability::Strict);
        drop(store);
        let Outcome::Store(after) = read(&reader_files(&rig.image())) else {
            panic!("{name}: the reader refused the fixture after a commit");
        };
        let (mut rows, last) = (wanted.rows, wanted.last_commit + 1);
        rows.push(more);
        assert_eq!(
            (after.rows, after.epoch, after.last_commit),
            (rows, 4, last)
        );
        println!("format 1 fixture {name}: the reader reads its rows, and one more");
    }
}

#[test]
fn a_changed_byte_of_the_fourth_image_is_not_read_as_its_rows() {
    let four = fixture::files("four");
    let wanted = Outcome::Store(fixture_store("four"));
    assert_eq!(read(&four), wanted);
    for (file, at) in fixture::pinned(&four) {
        let mut changed = four.clone();
        changed.get_mut(&file).unwrap()[at] ^= 1;
        assert_ne!(read(&changed), wanted, "file {file}, byte {at}");
    }
}

#[test]
fn seeded_readers_do_not_read_the_fixture() {
    let refused = [
        (Seed::OtherMagic, Outcome::NotAByteStore),
        (
            Seed::MovedLogCount,
            Outcome::CannotRecover(Rule::NoManifest),
        ),
        (Seed::SmallerBlock, Outcome::CannotRecover(Rule::RunBlock)),
    ];
    for name in IMAGES {
        let files = fixture::files(name);
        let wanted = Outcome::Store(fixture_store(name));
        for (seed, outcome) in &refused {
            assert_eq!(crate::read_seeded(&files, *seed), *outcome, "{seed:?}");
        }
        // The two generations and the record that crosses a unit each decide the rows.
        for seed in [Seed::TakesLowerGeneration, Seed::ReadsThroughContinuations] {
            assert_ne!(crate::read_seeded(&files, seed), wanted, "{seed:?}");
        }
    }
    println!("five seeded readers do not read the format 1 fixture");
}
