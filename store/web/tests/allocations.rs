use exact_store_api::{Batch, Durability, Epoch, Operation, Refusal, Store, StoreDirectory};
use exact_store_faults::Files;
use exact_store_files::{
    FileInventory, FileLayer, FileNumber, FileRequests, Refusal as FileRefusal,
};
use exact_store_web::{Host, Options, WebDirectory};
use std::hint::black_box;
use std::path::Path;

mod measure;
use measure::measured;

#[derive(Clone, Copy)]
enum Seed {
    None,
    IndexCopies,
    PointCopy,
    ReplayCopies,
    RefuseWrite,
    CopyBeforeRefusingWrite,
}

#[derive(Clone)]
struct TestFiles {
    disk: Files,
    seed: Seed,
}

impl Host for TestFiles {
    type Files = Self;

    fn files(&self, _: &Path) -> Result<Self, Refusal> {
        Ok(self.clone())
    }
    fn claim_writer(&self, _: &mut Self, _: Epoch) -> Result<(), Refusal> {
        Ok(())
    }
    fn busy(&self, _: &Path) -> bool {
        false
    }
    fn allowance(&self, _: &Self) -> Option<u64> {
        None
    }
}

impl FileInventory for TestFiles {
    fn present(&self) -> Vec<FileNumber> {
        self.disk.present()
    }
}

impl FileLayer for TestFiles {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        self.disk.len(file)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        self.disk.read(file, at, out)?;
        match self.seed {
            Seed::IndexCopies if file > 2 && out.len() > 4096 && out.len() % 54 == 4 => {
                for entry in out.chunks(54) {
                    black_box(entry.to_vec());
                }
            }
            Seed::PointCopy if file > 2 && at == 16 && out.len() > 32 => {
                black_box(out.to_vec());
            }
            Seed::ReplayCopies if file == 2 && at > 0 => {
                for record in out.chunks(1024) {
                    black_box(record.to_vec());
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), FileRefusal> {
        if file == 2 && at >= 4096 && bytes.len() > 4096 {
            if matches!(self.seed, Seed::CopyBeforeRefusingWrite) {
                black_box(bytes.to_vec());
            }
            if matches!(self.seed, Seed::RefuseWrite | Seed::CopyBeforeRefusingWrite) {
                return Err(FileRefusal::NoSpace);
            }
        }
        self.disk.write(file, at, bytes)
    }
    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.disk.truncate(file, length)
    }
    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.disk.flush(file)
    }
}

fn key(number: u32) -> [u8; 40] {
    let mut key = [0; 40];
    key[..4].copy_from_slice(&number.to_be_bytes());
    key
}

fn empty(seed: Seed) -> TestFiles {
    let files = TestFiles {
        disk: Files::default(),
        seed,
    };
    for number in 0..3 {
        files.disk.create(number).unwrap();
    }
    files
}

fn fixture(rows: u32) -> TestFiles {
    let files = empty(Seed::None);
    let directory = WebDirectory::with_options(
        files.clone(),
        Options {
            backpressure_bytes: 256 << 20,
            ..Options::default()
        },
    )
    .unwrap();
    let mut store = directory.open(Path::new(""), 1).unwrap();
    for first in (0..rows).step_by(1000) {
        let edits = (first..rows.min(first + 1000))
            .map(|number| Operation::Put(key(number * 2).to_vec(), vec![42; 300]));
        store
            .commit(&Batch::new(edits).unwrap(), Durability::Relaxed)
            .unwrap();
    }
    let large = Operation::Put(key(rows * 2).to_vec(), vec![99; 8192]);
    store
        .commit(&Batch::new([large]).unwrap(), Durability::Strict)
        .unwrap();
    loop {
        for &number in store.needed() {
            if !files.disk.present().contains(&number) {
                files.disk.create(number).unwrap();
            }
        }
        let more = store.maintain().unwrap();
        for &number in store.finished() {
            if files.disk.present().contains(&number) {
                files.disk.remove(number).unwrap();
            }
        }
        if !more {
            break;
        }
    }
    assert!(
        !files.disk.present().contains(&2),
        "lookup must reach a published run"
    );
    directory.close(store).unwrap();
    files
}

const OPEN: &str = "opening a settled run allocated more than twelve times";
const GET: &str = "point lookup allocated more than its returned value";

fn law(rows: u32, mut files: TestFiles, seed: Seed) -> Result<usize, &'static str> {
    files.seed = seed;
    let directory = WebDirectory::new(files);
    let (store, open, open_time) = measured(0, || directory.open(Path::new(""), 1).unwrap());
    let mut points = Vec::new();
    for (number, wanted) in [
        (0, Some((42, 300))),
        (1, None),
        (rows * 2, Some((99, 8192))),
        (rows * 2 + 1, None),
    ] {
        let (answer, allocation, time) = measured(0, || store.get(&key(number)).unwrap());
        assert_eq!(answer, wanted.map(|(byte, size)| vec![byte; size]));
        points.push((allocation.calls, usize::from(wanted.is_some()), time));
    }
    let opening = open.calls;
    println!(
        "{rows} rows: open {opening} allocations (net {} B) {open_time:?}, get cases {points:?}",
        open.bytes
    );
    if opening > 12 {
        return Err(OPEN);
    }
    if points.iter().any(|&(got, want, _)| got != want) {
        return Err(GET);
    }
    Ok(opening)
}

#[test]
fn opened_index_and_point_allocations_are_bounded() {
    let [small, large] = [1000, 8000].map(|rows| {
        let files = fixture(rows);
        let allocations = law(rows, files.clone(), Seed::None).unwrap();
        assert_eq!(law(rows, files.clone(), Seed::IndexCopies), Err(OPEN));
        assert_eq!(law(rows, files, Seed::PointCopy), Err(GET));
        allocations
    });
    assert_eq!(small, large);
}

const ENCODE: &str = "spanning commit allocated more than one framed record buffer";
const REPLAY: &str = "replay allocated for a repeated record body or overwritten key";

fn encode_law(length: usize, seed: Seed) -> Result<(), &'static str> {
    let files = empty(seed);
    let directory = WebDirectory::new(files.clone());
    let dir = Path::new("");
    let mut store = directory.open(dir, 1).unwrap();
    let batch = Batch::new([Operation::Put(vec![1], vec![41; length])]).unwrap();
    let before = files.disk.crash().resolve("-").unwrap();
    let (result, allocation, time) = measured(4096, || store.commit(&batch, Durability::Strict));
    let count = allocation.calls;
    println!("{length} B spanning append: {count} large allocations, {time:?}");
    match seed {
        Seed::None => {
            result.unwrap();
            directory.close(store).unwrap();
            store = directory.open(dir, 1).unwrap();
            assert_eq!(store.get(&[1]), Ok(Some(vec![41; length])));
        }
        _ => {
            assert!(matches!(result, Err(Refusal::HostFailure(_))));
            assert_eq!(files.disk.crash().resolve("-").unwrap(), before);
            assert_eq!(store.get(&[1]), Ok(None));
        }
    }
    if !matches!(seed, Seed::None) && count != 1 {
        return Err(ENCODE);
    }
    Ok(())
}

fn replay_law(records: usize, seed: Seed) -> Result<usize, &'static str> {
    let files = empty(seed);
    let directory = WebDirectory::new(files);
    let dir = Path::new("");
    let mut store = directory.open(dir, 1).unwrap();
    let key = vec![3; 1024];
    let batch = Batch::new([Operation::Put(key.clone(), Vec::new())]).unwrap();
    for _ in 0..records {
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    directory.close(store).unwrap();
    let (store, allocation, time) = measured(0, || directory.open(dir, 1).unwrap());
    assert_eq!(store.get(&key), Ok(Some(Vec::new())));
    let count = allocation.calls;
    println!("{records} replayed edits: {count} allocations, {time:?}");
    if count > 12 {
        return Err(REPLAY);
    }
    Ok(count)
}

#[test]
fn framed_write_and_replay_reuse_their_buffers() {
    let writes = [5_000, 40_000].map(|length| encode_law(length, Seed::RefuseWrite));
    let replay = [8, 64].map(|records| replay_law(records, Seed::None));
    assert_eq!(writes, [Ok(()), Ok(())]);
    assert_eq!(replay[0].unwrap(), replay[1].unwrap());
    for (length, records) in [(5_000, 8), (40_000, 64)] {
        encode_law(length, Seed::None).unwrap();
        assert_eq!(
            encode_law(length, Seed::CopyBeforeRefusingWrite),
            Err(ENCODE)
        );
        assert_eq!(replay_law(records, Seed::ReplayCopies), Err(REPLAY));
    }
}
