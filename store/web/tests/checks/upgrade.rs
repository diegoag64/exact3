//! LLP 1172.026.004 §7, check 7: files written by format 1 open in this build.
use super::churn::Volume;
use super::upgrade_fixture::{self as fixture, Files as Image, Rows as Wanted, IMAGES};
use super::*;
use exact_store_api::{Bound, Operation};

/// The epoch of the writer that wrote the fixture.
const EPOCH: Epoch = 3;

const OPEN: &str = "this build does not open the fixture";
const RANGE: &str = "a range over the fixture reads other rows";
const POINT: &str = "a point read of the fixture differs from its rows";
const COMMIT: &str = "the opened fixture refused a commit";
const MAINTAIN: &str = "maintenance over the fixture failed";
const MAINTAINED: &str = "maintenance over the fixture changed its rows";

fn directory(volume: &Volume, defect: Defect) -> WebDirectory<Volume> {
    WebDirectory {
        defect,
        ..WebDirectory::new(volume.clone())
    }
}

fn all(store: &WebStore<Volume>) -> Result<Wanted, Refusal> {
    let mut rows = Vec::new();
    store.range(ALL, &mut |key, value| {
        rows.push((key.to_vec(), value.to_vec()));
        true
    })?;
    Ok(rows)
}

/// The range, then `get` and one `get_many` of every key and of a key just below and
/// just above each, asked from the highest key down.
fn reads(store: &WebStore<Volume>, rows: &Wanted) -> Result<(), &'static str> {
    if all(store).as_ref() != Ok(rows) {
        return Err(RANGE);
    }
    let mut keys = Vec::new();
    for (key, _) in rows.iter().rev() {
        let (mut below, mut above) = (key.clone(), key.clone());
        *below.last_mut().unwrap() -= 1;
        above.push(0);
        keys.extend([above, key.clone(), below]);
    }
    let value = |key: &Vec<u8>| {
        rows.iter()
            .find(|row| row.0 == *key)
            .map(|row| row.1.clone())
    };
    let wanted: Vec<_> = keys.iter().map(value).collect();
    assert_eq!(wanted.iter().flatten().count(), rows.len());
    for (key, wanted) in keys.iter().zip(&wanted) {
        if store.get(key).as_ref() != Ok(wanted) {
            return Err(POINT);
        }
    }
    let asked: Vec<_> = keys.iter().map(Vec::as_slice).collect();
    if store.get_many(&asked) != Ok(wanted) {
        return Err(POINT);
    }
    Ok(())
}

fn settle(store: &mut WebStore<Volume>, volume: &Volume) -> Result<(), Refusal> {
    loop {
        volume.serve(store);
        if !store.maintain()? {
            volume.serve(store);
            return Ok(());
        }
    }
}

/// Opens a copy, reads it, commits one more row and reads again after a reopen by the
/// next writer. On a second copy maintenance runs to idle and the rows hold.
fn opens(image: &Image, rows: &Wanted, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let volume = Volume::from_files(image.clone());
    let build = directory(&volume, defect);
    let mut store = build.open(dir, EPOCH).map_err(|_| OPEN)?;
    reads(&store, rows)?;
    let more = (b"zebra".to_vec(), vec![0x7a; 9]);
    let batch = Batch::new([Operation::Put(more.0.clone(), more.1.clone())]).unwrap();
    store
        .commit(&batch, Durability::Strict)
        .map_err(|_| COMMIT)?;
    drop(store);
    let mut longer = rows.clone();
    longer.push(more);
    reads(&build.open(dir, EPOCH + 1).map_err(|_| OPEN)?, &longer)?;

    let volume = Volume::from_files(image.clone());
    let build = directory(&volume, defect);
    let mut store = build.open(dir, EPOCH).map_err(|_| OPEN)?;
    settle(&mut store, &volume).map_err(|_| MAINTAIN)?;
    assert!(store.state.frozen.is_none() && !store.owes_work());
    reads(&store, rows).map_err(|_| MAINTAINED)?;
    drop(store);
    reads(&build.open(dir, EPOCH).map_err(|_| OPEN)?, rows).map_err(|_| MAINTAINED)
}

/// What the fixture must hold for the check to mean what it says.
fn census(name: &str, image: &Image, rows: &Wanted) {
    let generation = |slot| u64::from_le_bytes(image[&slot][16..24].try_into().unwrap());
    assert_ne!(generation(0), generation(1), "two generations");
    let volume = Volume::from_files(image.clone());
    let store = directory(&volume, Defect::None)
        .open(Path::new(""), EPOCH)
        .unwrap();
    let run = store.runs.last().unwrap();
    let blocks = run.blocks(&mut *store.files.borrow_mut()).len();
    assert!(blocks >= 3, "a run of several blocks");
    let merging = name == "merging";
    let deletes: Vec<_> = store.runs.iter().map(|run| run.deletes).collect();
    if merging {
        assert!(
            deletes.len() == 3 && deletes[0] * deletes[1] > 0 && deletes[2] == 0,
            "three runs: {deletes:?}"
        );
    } else {
        assert_eq!(deletes, [0], "one run");
    }
    let in_run = |key: &[u8]| store.rows.get(key).is_none() && store.frozen.get(key).is_none();
    let large = |row: &&(Vec<u8>, Vec<u8>)| row.1.len() > crate::run::BLOCK_BYTES;
    assert!(
        rows.iter().filter(large).any(|row| in_run(&row.0)),
        "an entry above a block"
    );
    assert!(store.state.frozen.is_some(), "a frozen log and a live log");
    fn all(rows: &Rows) -> crate::rows::Edits<'_> {
        rows.range(Bound::Unbounded, Bound::Unbounded)
    }
    let crossing = |rows: &Rows| {
        all(rows)
            .filter_map(|(_, value)| value)
            .any(|value| value.len() > format::UNIT as usize)
    };
    assert!(crossing(&store.frozen), "a record that crosses a unit");
    let deleted = |rows: &Rows| all(rows).any(|(_, value)| value.is_none());
    assert!(
        merging || (deleted(&store.frozen) && deleted(&store.rows)),
        "deletes of keys the run holds"
    );
    // The replacement run of an unfinished rewrite is an unnamed file with a run's header.
    let replacement = store
        .finished()
        .iter()
        .any(|file| image[file].get(10) == Some(&3));
    assert_eq!(replacement, name != "frozen", "{name}");
}

#[test]
fn format_1_fixture_opens_reads_commits_and_maintains() {
    let rows = fixture::rows();
    let mut bytes = fixture::render(&rows).len();
    for name in IMAGES {
        let image = fixture::files(name);
        bytes += image.values().map(Vec::len).sum::<usize>();
        census(name, &image, &rows);
        assert_eq!(opens(&image, &rows, Defect::None), Ok(()), "{name}");
        println!(
            "format 1 fixture {name}: {} files, {} rows",
            image.len(),
            rows.len()
        );
    }
    assert!(bytes < 96 * 1024, "the fixture is {bytes} bytes");
    println!("format 1 fixture: {bytes} bytes in all");
}

#[test]
fn seeded_builds_do_not_read_the_fixture() {
    let rows = fixture::rows();
    for (defect, reason) in [
        (Defect::DropLastEdit, RANGE),
        (Defect::SkipFrozen, POINT),
        (Defect::KeepDeleted, MAINTAINED),
    ] {
        for name in IMAGES {
            // The flush that image resumes takes the newest of its three runs, which
            // holds no key its frozen log deletes, so that seed changes nothing there.
            let spared = name == "merging" && defect == Defect::KeepDeleted;
            let wanted = if spared { Ok(()) } else { Err(reason) };
            assert_eq!(
                opens(&fixture::files(name), &rows, defect),
                wanted,
                "{name}"
            );
        }
        println!("{reason}");
    }
}

fn put(key: &str, byte: u8, count: usize) -> Operation {
    Operation::Put(key.as_bytes().to_vec(), vec![byte; count])
}

fn delete(key: &str) -> Operation {
    Operation::Delete(key.as_bytes().to_vec())
}

/// How the fixture is written: one writer at epoch 3, a rewrite owed after any record and
/// slices of 1,200 bytes. Returns the images and the rows they hold.
fn written() -> ([Image; 3], Wanted) {
    let volume = Volume::new();
    let options = Options {
        slice_bytes: 1_200,
        freeze_bytes: 1,
        ..Options::default()
    };
    let build = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = build.open(Path::new(""), EPOCH).unwrap();
    let commit = |store: &mut WebStore<Volume>, mode, edits: Vec<Operation>| {
        store.commit(&Batch::new(edits).unwrap(), mode).unwrap();
    };
    // The run: a small block, a block of one entry above 4,096 bytes, and a third.
    let first = vec![
        put("apple", 0x61, 100),
        put("big", 0x62, 4_200),
        put("cherry", 0x63, 100),
        put("damson", 0x64, 100),
        put("elder", 0x65, 100),
    ];
    commit(&mut store, Durability::Strict, first);
    settle(&mut store, &volume).unwrap();
    // The log that will be frozen: two relaxed records, the second crossing a unit, then
    // a strict record that deletes one key of the run and replaces another.
    commit(&mut store, Durability::Relaxed, vec![put("fig", 0x66, 50)]);
    commit(
        &mut store,
        Durability::Relaxed,
        vec![put("grape", 0x67, 4_300)],
    );
    let edits = vec![delete("cherry"), put("apple", 0x41, 120)];
    commit(&mut store, Durability::Strict, edits);
    while store.state.frozen.is_none() {
        volume.serve(&store);
        assert_eq!(store.maintain(), Ok(true));
    }
    // The live log: a strict record with a delete of a key of the run, and a relaxed one.
    let edits = vec![put("honey", 0x68, 70), delete("damson")];
    commit(&mut store, Durability::Strict, edits);
    commit(&mut store, Durability::Relaxed, vec![put("iris", 0x69, 30)]);
    let frozen = volume.bytes.borrow().clone();
    for _ in 0..3 {
        volume.serve(&store);
        assert_eq!(store.maintain(), Ok(true));
    }
    let rewrite = store.rewrite.as_ref().unwrap();
    assert!(rewrite.offset > 2_000 && rewrite.ready().is_none());
    let rewriting = volume.bytes.borrow().clone();
    let rows = all(&store).unwrap();
    // Two more runs above the one this rewrite leaves, each with a delete. The frozen log
    // and the live log then put the rows back as they were, so every layer decides a row.
    settle(&mut store, &volume).unwrap();
    for edits in [
        vec![put("kiwi", 0x6b, 40), delete("elder")],
        vec![delete("fig"), put("iris", 0x49, 10)],
    ] {
        commit(&mut store, Durability::Strict, edits);
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&mut store, &volume).unwrap();
    }
    assert_eq!(store.runs.len(), 3);
    // A job that takes the frozen log and the two newest runs, caught part written.
    let edits = vec![
        delete("kiwi"),
        put("elder", 0x65, 100),
        put("fig", 0x66, 50),
        put("grape", 0x67, 4_300),
    ];
    commit(&mut store, Durability::Strict, edits);
    assert!(store.choose_job(Chosen::Flush(2)));
    while store.state.frozen.is_none() {
        volume.serve(&store);
        assert_eq!(store.maintain(), Ok(true));
    }
    commit(&mut store, Durability::Strict, vec![put("iris", 0x69, 30)]);
    while store.rewrite.as_ref().unwrap().offset <= 2_000 {
        volume.serve(&store);
        assert_eq!(store.maintain(), Ok(true));
    }
    assert!(store.rewrite.as_ref().unwrap().ready().is_none());
    let merging = volume.bytes.borrow().clone();
    assert_eq!(all(&store).unwrap(), rows);
    ([frozen, rewriting, merging], rows)
}

/// Writes the fixture where `EXACT_STORE_WRITE_FIXTURE` is set, and otherwise only says so.
/// Regenerate with
/// `EXACT_STORE_WRITE_FIXTURE=1 cargo test -p exact-store-web --lib write_the_format_1_fixture -- --ignored`.
#[test]
#[ignore = "writes the format 1 fixture when EXACT_STORE_WRITE_FIXTURE is set"]
fn write_the_format_1_fixture() {
    let (images, rows) = written();
    if std::env::var_os("EXACT_STORE_WRITE_FIXTURE").is_none() {
        println!("the fixture is unchanged: set EXACT_STORE_WRITE_FIXTURE to write it");
        return;
    }
    let directory = fixture::directory();
    let _ = std::fs::remove_dir_all(&directory);
    for (name, image) in IMAGES.iter().zip(images) {
        std::fs::create_dir_all(directory.join(name)).unwrap();
        for (number, bytes) in image {
            assert_eq!(fixture::decode(&fixture::encode(&bytes)), bytes);
            let text = fixture::encode(&bytes);
            std::fs::write(directory.join(name).join(number.to_string()), text).unwrap();
        }
    }
    std::fs::write(directory.join("rows.txt"), fixture::render(&rows)).unwrap();
}

/// A reading, not a requirement: whether today's writer still writes the fixture's bytes.
#[test]
#[ignore = "reads whether today's writer still writes the format 1 fixture"]
fn todays_writer_against_the_format_1_fixture() {
    let (images, rows) = written();
    println!(
        "rows: {}",
        if rows == fixture::rows() {
            "same"
        } else {
            "differ"
        }
    );
    for (name, image) in IMAGES.iter().zip(images) {
        let kept = fixture::files(name);
        for number in image.keys().chain(kept.keys()).collect::<BTreeSet<_>>() {
            let reading = match (image.get(number), kept.get(number)) {
                (Some(new), Some(old)) if new == old => "same bytes".into(),
                (Some(new), Some(old)) => {
                    let at = new.iter().zip(old).position(|(a, b)| a != b);
                    format!(
                        "differs from byte {}, {} and {} bytes",
                        at.unwrap_or(new.len().min(old.len())),
                        new.len(),
                        old.len()
                    )
                }
                (Some(_), None) => "written today, absent from the fixture".into(),
                _ => String::from("in the fixture, not written today"),
            };
            println!("{name}/{number}: {reading}");
        }
    }
}
