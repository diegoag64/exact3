use super::*;
use exact_store_api::Operation;
use std::time::Instant;

#[derive(Clone, Default)]
pub(super) struct Volume {
    pub(super) bytes: Rc<RefCell<BTreeMap<FileNumber, Vec<u8>>>>,
    pub(super) counts: Rc<Cell<Calls>>,
    pub(super) read_trace: ReadCalls,
}

impl Volume {
    pub(super) fn new() -> Self {
        Self::from_files([0, 1, 2].map(|file| (file, Vec::new())).into())
    }

    pub(super) fn from_files(bytes: BTreeMap<FileNumber, Vec<u8>>) -> Self {
        Self {
            bytes: Rc::new(RefCell::new(bytes)),
            ..Self::default()
        }
    }

    fn count(&self, update: impl FnOnce(&mut Calls)) {
        let mut counts = self.counts.get();
        update(&mut counts);
        self.counts.set(counts);
    }

    pub(super) fn serve(&self, requests: &impl FileRequests) {
        let mut bytes = self.bytes.borrow_mut();
        for file in requests.finished() {
            bytes.remove(file);
        }
        for &file in requests.needed() {
            bytes.entry(file).or_default();
        }
    }
}

impl FileInventory for Volume {
    fn present(&self) -> Vec<FileNumber> {
        self.bytes.borrow().keys().copied().collect()
    }
}

impl FileLayer for Volume {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        self.count(|calls| calls.lengths += 1);
        self.bytes
            .borrow()
            .get(&file)
            .map(|data| data.len() as u64)
            .ok_or(FileRefusal::NotFound)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        if let Some(trace) = self.read_trace.borrow_mut().as_mut() {
            trace.push((file, at, out.len()));
        }
        self.count(|calls| {
            calls.reads += 1;
            calls.read_bytes += out.len() as u64;
        });
        let bytes = self.bytes.borrow();
        let data = bytes.get(&file).ok_or(FileRefusal::NotFound)?;
        let at = usize::try_from(at).map_err(|_| FileRefusal::ShortRead)?;
        let src = data
            .get(at..)
            .and_then(|tail| tail.get(..out.len()))
            .ok_or(FileRefusal::ShortRead)?;
        out.copy_from_slice(src);
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, data: &[u8]) -> Result<(), FileRefusal> {
        self.count(|calls| {
            calls.writes += 1;
            calls.written_bytes += data.len() as u64;
        });
        let mut bytes = self.bytes.borrow_mut();
        let file = bytes.get_mut(&file).ok_or(FileRefusal::NotFound)?;
        let at = usize::try_from(at).map_err(|_| FileRefusal::NoSpace)?;
        let end = at.checked_add(data.len()).ok_or(FileRefusal::NoSpace)?;
        if end > file.len() {
            file.resize(end, 0);
        }
        file[at..end].copy_from_slice(data);
        Ok(())
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.count(|calls| calls.trims += 1);
        let length = usize::try_from(length).map_err(|_| FileRefusal::NoSpace)?;
        self.bytes
            .borrow_mut()
            .get_mut(&file)
            .ok_or(FileRefusal::NotFound)?
            .resize(length, 0);
        Ok(())
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.count(|calls| calls.flushes += 1);
        self.bytes
            .borrow()
            .get(&file)
            .map(|_| ())
            .ok_or(FileRefusal::NotFound)
    }
}

impl Host for Volume {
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

fn key(row: u32, length: usize) -> Vec<u8> {
    let mut key = row.to_be_bytes().to_vec();
    key.resize(length, 0);
    key
}

fn settle(store: &mut WebStore<Volume>, volume: &Volume) {
    loop {
        volume.serve(store);
        if !store.maintain().unwrap() {
            volume.serve(store);
            return;
        }
    }
}

fn strict_churn(rows: u32, key_len: usize, value_len: usize) {
    let volume = Volume::new();
    let initial = Options {
        rewrite_floor: 0,
        backpressure_bytes: u64::MAX,
        ..Options::default()
    };
    let dir = WebDirectory::with_options(volume.clone(), initial).unwrap();
    let mut store = dir.open(Path::new(""), 1).unwrap();
    for start in (0..rows).step_by(1024) {
        let batch = Batch::new(
            (start..rows.min(start + 1024))
                .map(|row| Operation::Put(key(row, key_len), vec![41; value_len])),
        )
        .unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    settle(&mut store, &volume);
    let run_len = store.state.run.unwrap().length;
    store.options = Options::default();

    let record = (key_len + value_len + 38) as u64;
    let record_bound = store
        .options
        .rewrite_floor
        .max(run_len / store.options.rewrite_ratio.get());
    let record_rows = record_bound / record + 1;
    let extent_rows = store.options.backpressure_bytes / format::UNIT + 1;
    let cycle_rows = record_rows.min(extent_rows);
    let mut cycles = 0;
    let mut forced = 0;
    let mut extent = 0;
    volume.counts.set(Calls::default());
    let start = Instant::now();
    for row in 0..rows {
        let at = store.log.end;
        let before = volume.counts.get();
        let batch = Batch::new([Operation::Put(key(row, key_len), vec![42; value_len])]).unwrap();
        store.commit(&batch, Durability::Strict).unwrap();
        let after = volume.counts.get();
        assert_eq!(after.total() - before.total(), 6);
        assert_eq!(after.written_bytes - before.written_bytes, record);
        assert_eq!(store.log.end - at, format::UNIT);
        extent += store.log.end - at;
        if store.owes_work() {
            let prior = store.state.run;
            forced += u64::from(store.log.record_bytes <= record_bound);
            settle(&mut store, &volume);
            assert_ne!(prior, store.state.run);
            cycles += 1;
        }
    }
    let wall = start.elapsed();
    let calls = volume.counts.get();
    assert_eq!(cycles, u64::from(rows) / cycle_rows);
    assert_eq!(forced, if extent_rows < record_rows { cycles } else { 0 });
    assert_eq!(
        calls.written_bytes,
        record * u64::from(rows)
            + cycles * (run_len + format::UNIT + 2 * manifest::MAX_BYTES as u64),
    );
    assert_eq!(
        store.get(&key(0, key_len)).unwrap(),
        Some(vec![42; value_len])
    );
    assert_eq!(
        store.get(&key(rows - 1, key_len)).unwrap(),
        Some(vec![42; value_len])
    );
    // New run and log files occupy new extents. The manifest writes reuse its slots.
    let charged = extent + cycles * (run_len + format::UNIT);
    let logical = u64::from(rows) * (key_len + value_len) as u64;
    println!(
        "strict churn: {rows} rows {key_len}/{value_len} B | logical {logical} B | writes {} B ({:.3} B/B) | charged extent {charged} B ({:.3} B/B) | log extent {extent} B ({:.3} B/B) | cycles {cycles}, extent-only {forced} | {wall:?}",
        calls.written_bytes,
        calls.written_bytes as f64 / logical as f64,
        charged as f64 / logical as f64,
        extent as f64 / logical as f64,
    );
}

#[test]
fn single_strict_commit_churn() {
    for (key, value) in [(4, 16), (40, 300)] {
        strict_churn(1_000, key, value);
    }
}

#[test]
#[ignore = "large one-row strict churn on both retained shapes"]
fn hourly_single_strict_commit_churn() {
    for rows in [64_000, 512_000] {
        for (key, value) in [(4, 16), (40, 300)] {
            strict_churn(rows, key, value);
        }
    }
}
