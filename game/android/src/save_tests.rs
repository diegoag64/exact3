use super::*;
use std::cell::Cell;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use std::sync::mpsc;
use std::time::Instant;

fn scratch(label: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("exact-android-save-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

struct CountingRead<R> {
    inner: R,
    bytes: Rc<Cell<usize>>,
}

impl<R: Read> Read for CountingRead<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes.set(self.bytes.get() + n);
        Ok(n)
    }
}

/// Cost law of a write: it reads at most `HEADER_LEN` bytes from the published
/// save before publishing, whatever the save's size. `read` reads the header
/// through a counting `Read`; the result is the bytes actually read from the
/// file before each of four writes of `size`.
fn bytes_read_before_publication(
    label: &str,
    size: usize,
    read: impl Fn(CountingRead<fs::File>) -> io::Result<Vec<u8>>,
) -> Result<Vec<usize>, Vec<usize>> {
    let dir = scratch(&format!("{label}-{size}"));
    let mut writer = AtomicSaveWriter::open(&dir, "drift").unwrap();
    let started = Instant::now();
    let mut counts = Vec::new();
    for seq in 1..=4 {
        let count = Rc::new(Cell::new(0));
        let seq = SaveSeq { mount_id: 1, seq };
        let bytes = vec![seq.seq as u8; size];
        let counted = |file| {
            read(CountingRead {
                inner: file,
                bytes: Rc::clone(&count),
            })
        };
        writer.write_reading(seq, &bytes, None, counted).unwrap();
        assert_eq!(writer.read_latest(), Some(bytes));
        counts.push(count.get());
    }
    println!(
        "save of {size} bytes: {counts:?} bytes read in {:?}",
        started.elapsed()
    );
    fs::remove_dir_all(&dir).unwrap();
    // The first write finds no published save.
    if counts == [0, HEADER_LEN, HEADER_LEN, HEADER_LEN] {
        Ok(counts)
    } else {
        Err(counts)
    }
}

#[test]
fn a_write_reads_only_the_published_header_at_saves_eightfold_apart() {
    for size in [4096, 32768] {
        bytes_read_before_publication("header", size, read_header).unwrap();
    }
}

#[test]
fn seeded_reading_the_whole_published_save_is_refused() {
    let whole = |mut reader: CountingRead<fs::File>| {
        let mut all = Vec::new();
        reader.read_to_end(&mut all)?;
        all.truncate(HEADER_LEN);
        Ok(all)
    };
    for size in [4096, 32768] {
        let excess = HEADER_LEN + size;
        assert_eq!(
            bytes_read_before_publication("whole", size, whole),
            Err(vec![0, excess, excess, excess])
        );
    }
}

/// Whether a thread of this process waits for the `flock` on `path`:
/// `/proc/locks` marks a blocked request `->`.
#[cfg(target_os = "linux")]
fn waits_for_lock(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let inode = format!(":{} ", fs::metadata(path).unwrap().ino());
    let pid = format!(" {} ", std::process::id());
    fs::read_to_string("/proc/locks")
        .unwrap()
        .lines()
        .any(|line| line.contains("-> FLOCK") && line.contains(&pid) && line.contains(&inode))
}

#[cfg(target_os = "linux")]
type Write = fn(&mut AtomicSaveWriter, SaveSeq, &[u8]) -> Result<(), Refusal>;

/// Mount 2's writer holds `2:1` and offers `2:2` while another process holds
/// the game's lock. Once the writer is seen waiting for the lock, that
/// process publishes mount 3's save and releases the lock. `write` is the
/// writer's publication.
#[cfg(target_os = "linux")]
fn stale_writer_under_contention(label: &str, write: Write) -> Result<(), String> {
    let dir = scratch(label);
    let mut waiting = AtomicSaveWriter::open(&dir, "drift").unwrap();
    let first = SaveSeq {
        mount_id: 2,
        seq: 1,
    };
    waiting.write_envelope(first, b"mount-2", None).unwrap();
    let other = AtomicSaveWriter::open(&dir, "drift").unwrap();
    let lock = other.lock().unwrap();
    let (done, finished) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        let late = SaveSeq {
            mount_id: 2,
            seq: 2,
        };
        done.send(write(&mut waiting, late, b"mount-2-late"))
            .unwrap();
    });
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    let outcome = loop {
        if waits_for_lock(&dir.join("drift.lock")) {
            other
                .publish(
                    SaveSeq {
                        mount_id: 3,
                        seq: 1,
                    },
                    b"mount-3",
                )
                .unwrap();
            drop(lock);
            break match finished.recv().unwrap() {
                Ok(()) => Err("the stale save was published over mount 3's".to_string()),
                Err(_) if other.read_latest().as_deref() == Some(b"mount-3") => Ok(()),
                Err(refusal) => Err(format!("mount 3's save was lost: {refusal:?}")),
            };
        }
        if finished.try_recv().is_ok() {
            break Err("the writer did not wait for the game's lock".into());
        }
        assert!(Instant::now() < deadline, "neither waited nor finished");
        std::thread::yield_now();
    };
    writer.join().unwrap();
    fs::remove_dir_all(&dir).unwrap();
    outcome
}

#[cfg(target_os = "linux")]
#[test]
fn a_writer_reads_the_persisted_number_only_after_taking_the_lock() {
    let write: Write = |writer, seq, bytes| writer.write_envelope(seq, bytes, None);
    stale_writer_under_contention("locked", write).unwrap();
}

#[cfg(target_os = "linux")]
/// The writer's checks and publication, with the lock taken where `locked`
/// says: before the number is read, after it, or never.
fn publish_unless_stale(
    writer: &mut AtomicSaveWriter,
    seq: SaveSeq,
    bytes: &[u8],
    locked: Option<bool>,
) -> Result<(), Refusal> {
    let before = (locked == Some(true)).then(|| writer.lock().unwrap());
    let newest = writer.persisted(read_header)?.max(writer.last_written);
    let after = (locked == Some(false)).then(|| writer.lock().unwrap());
    if seq <= newest {
        return Err(Refusal("stale".into()));
    }
    writer.publish(seq, bytes)?;
    writer.last_written = seq;
    drop((before, after));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn seeded_writers_without_the_lock_before_the_number_are_refused() {
    let early: Write = |writer, seq, bytes| publish_unless_stale(writer, seq, bytes, Some(true));
    stale_writer_under_contention("early", early).unwrap();
    let late: Write = |writer, seq, bytes| publish_unless_stale(writer, seq, bytes, Some(false));
    assert_eq!(
        stale_writer_under_contention("late", late),
        Err("the stale save was published over mount 3's".into())
    );
    let unlocked: Write = |writer, seq, bytes| publish_unless_stale(writer, seq, bytes, None);
    assert_eq!(
        stale_writer_under_contention("unlocked", unlocked),
        Err("the writer did not wait for the game's lock".into())
    );
}

/// How a mount takes its writer and number.
type OpenMount = fn(&Path) -> (AtomicSaveWriter, u64);

fn reserved(dir: &Path) -> (AtomicSaveWriter, u64) {
    let (writer, mounted) = AtomicSaveWriter::open_mount(dir, "drift").unwrap();
    (writer, mounted.mount_id)
}

/// The number one past the published envelope's, read after the lock is let go.
fn derived_from_the_envelope(dir: &Path) -> (AtomicSaveWriter, u64) {
    let writer = AtomicSaveWriter::open(dir, "drift").unwrap();
    let mount_id = writer.last_written().mount_id + 1;
    (writer, mount_id)
}

/// Two Activities open one game's saves before either writes; the older one
/// saves, then the newer one, then the older again. The newer one's save is
/// the one kept, and the older one's late save is refused as stale.
fn overlapping_opens(label: &str, open: OpenMount) -> Result<(), String> {
    let dir = scratch(label);
    let (mut seed, _) = open(&dir);
    seed.write_envelope(
        SaveSeq {
            mount_id: 3,
            seq: 9,
        },
        b"before",
        None,
    )
    .unwrap();
    let (mut older, older_id) = open(&dir);
    let (mut newer, newer_id) = open(&dir);
    let seq = |mount_id, seq| SaveSeq { mount_id, seq };
    older
        .write_envelope(seq(older_id, 1), b"older", None)
        .map_err(|Refusal(why)| format!("the older mount's first save: {why}"))?;
    let newer_saved = newer.write_envelope(seq(newer_id, 1), b"newer", None);
    let late = older.write_envelope(seq(older_id, 2), b"older-late", None);
    let kept = AtomicSaveWriter::open(&dir, "drift").unwrap().read_latest();
    let _ = fs::remove_dir_all(&dir);
    newer_saved.map_err(|Refusal(why)| format!("the newer mount's save was refused: {why}"))?;
    if late.is_ok() {
        return Err("the older mount's late save replaced the newer one".into());
    }
    if kept.as_deref() != Some(b"newer") {
        return Err(format!("kept {:?}", kept.map(String::from_utf8)));
    }
    if older_id <= 3 || newer_id <= older_id {
        return Err(format!("mounts numbered {older_id} and {newer_id}"));
    }
    Ok(())
}

#[test]
fn overlapping_mounts_of_one_game_reserve_distinct_numbers_and_keep_the_newer_save() {
    overlapping_opens("overlap", reserved).unwrap();
}

#[test]
fn seeded_mounts_numbered_from_the_envelope_lose_the_newer_save() {
    let why = overlapping_opens("overlap-seed", derived_from_the_envelope).unwrap_err();
    assert!(
        why.contains("the newer mount's save was refused"),
        "refused for another reason: {why}"
    );
}

/// Eight threads open one game's saves at once; every mount's number differs.
#[test]
fn mounts_opened_at_once_are_numbered_apart() {
    let dir = scratch("overlap-threads");
    fs::create_dir_all(&dir).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let opens: Vec<_> = (0..8)
        .map(|_| {
            let (dir, barrier) = (dir.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                reserved(&dir).1
            })
        })
        .collect();
    let mut ids: Vec<u64> = opens.into_iter().map(|t| t.join().unwrap()).collect();
    ids.sort_unstable();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(ids, (1..=8).collect::<Vec<_>>());
}
