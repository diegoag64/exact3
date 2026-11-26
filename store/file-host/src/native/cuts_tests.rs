use super::*;
use exact_store_api::Operation;
use exact_store_faults::{NativeCut, NativeOp};
use exact_store_reader::{read_native, Outcome};
use std::os::unix::fs::MetadataExt;

struct Base {
    dir: PathBuf,
    selector: Vec<u8>,
    files: Vec<(PathBuf, u64, Vec<u8>)>,
}
impl Base {
    fn take(dir: PathBuf) -> Self {
        let selector = fs::read(dir.parent().unwrap().join("selector")).unwrap();
        let files = fs::read_dir(&dir)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.path(),
                    e.metadata().unwrap().ino(),
                    fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        Self {
            dir,
            selector,
            files,
        }
    }
    fn model(&self) -> NativeCut {
        let mut m = NativeCut::default();
        for (path, id, b) in &self.files {
            m.existing(path.clone(), *id, b.clone());
        }
        m
    }
    fn check(
        &self,
        m: &NativeCut,
        range: std::ops::RangeInclusive<usize>,
        restart: bool,
    ) -> Result<usize, &'static str> {
        let mut count = 0;
        let mut error = None;
        m.images(&self.dir, |image| {
            if error.is_some() {
                return;
            }
            count += 1;
            let Outcome::Store(s) = read_native(7, &self.selector, &image) else {
                error = Some("published root names unavailable bytes");
                return;
            };
            let n = s.last_commit as usize;
            if !range.contains(&n) {
                error = Some("reply preceded its log barrier");
                return;
            }
            let expected = (1..=n)
                .map(|i| (vec![i as u8], vec![i as u8; 50]))
                .collect::<Vec<_>>();
            if s.rows != expected {
                error = Some("recovered rows are not the submitted prefix");
                return;
            }
            if restart {
                let root = tempfile::tempdir().unwrap();
                let active = root.path().join(self.dir.file_name().unwrap());
                fs::create_dir(&active).unwrap();
                fs::write(root.path().join("selector"), &self.selector).unwrap();
                for (name, b) in image {
                    fs::write(active.join(name), b).unwrap();
                }
                let h = NativeDirectory::new(7, Default::default())
                    .open(root.path(), 1)
                    .expect("writer restarts from the surviving root");
                let mut actual = Vec::new();
                let all = Range {
                    lo: exact_store_api::Bound::Unbounded,
                    hi: exact_store_api::Bound::Unbounded,
                    limit: usize::MAX,
                    reverse: false,
                };
                h.range(all, &mut |k, v| {
                    actual.push((k.to_vec(), v.to_vec()));
                    true
                })
                .unwrap();
                assert_eq!(
                    actual, expected,
                    "writer and reader recovered different prefixes"
                );
                let files = Base::take(active)
                    .files
                    .into_iter()
                    .map(|(path, _, bytes)| {
                        (
                            path.file_name().unwrap().to_str().unwrap().to_owned(),
                            bytes,
                        )
                    })
                    .collect();
                let outcome = read_native(7, &self.selector, &files);
                assert!(matches!(outcome, Outcome::Store(s) if s.last_commit as usize == n));
            }
        });
        error.map_or(Ok(count), Err)
    }
}
fn events(store: &Handle) -> Vec<NativeOp> {
    let Disk::Two(v) = &store.disk else {
        unreachable!()
    };
    std::mem::take(&mut v.borrow_mut().names.events)
}
fn put(h: &mut Handle, n: u8, mode: Durability) {
    h.commit(
        &Batch::new([Operation::Put(vec![n], vec![n; 50])]).unwrap(),
        mode,
    )
    .unwrap();
}
fn schedule(
    base: &Base,
    ops: &[NativeOp],
    before: std::ops::RangeInclusive<usize>,
    floor: usize,
    restart: bool,
) -> Result<usize, &'static str> {
    let mut m = base.model();
    let mut images = 0;
    for op in ops {
        // A failed sync may leave any of the partial states before the successful barrier.
        images += base.check(&m, before.clone(), restart)?;
        m.step(op);
    }
    images += base.check(&m, floor..=*before.end(), restart)?;
    Ok(images)
}

#[test]
fn cut_preserves_promised_prefix() {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let dir = host.active(root.path()).unwrap();
    let base = Base::take(dir.clone());
    events(&h);
    put(&mut h, 1, Durability::Relaxed);
    put(&mut h, 2, Durability::Strict);
    let ops = events(&h);
    let count = schedule(&base, &ops, 0..=2, 2, true).unwrap();
    let barrier = ops
        .iter()
        .position(|op| matches!(op, NativeOp::Sync(_)))
        .expect("a strict log barrier");
    let early = &ops[..barrier];
    assert_eq!(
        schedule(&base, early, 0..=2, 2, false),
        Err("reply preceded its log barrier")
    );
    let second = Base::take(dir.clone());
    put(&mut h, 3, Durability::Relaxed);
    put(&mut h, 4, Durability::Strict);
    let later = schedule(&second, &events(&h), 2..=4, 4, true).unwrap();
    println!("{later} cuts of a second group retained the first strict reply");
    drop(h);
    // A post-barrier tear of one copy forces a replacement on open.
    let log = fs::read_dir(&dir)
        .unwrap()
        .map(Result::unwrap)
        .find(|e| e.file_name().to_string_lossy().starts_with('l'))
        .unwrap()
        .path();
    let mut bytes = fs::read(&log).unwrap();
    let last = bytes.windows(50).rposition(|w| w == [4; 50]).unwrap();
    bytes[last] ^= 1;
    fs::write(&log, bytes).unwrap();
    let base = Base::take(dir.clone());
    let h = host.open(root.path(), 1).unwrap();
    let repair = events(&h);
    let restarts = schedule(&base, &repair, 4..=4, 4, true).unwrap();
    let slots = fs::metadata(dir.join("0")).unwrap().ino();
    let root_write = repair
        .iter()
        .position(|e| matches!(e,NativeOp::Write(id,at,_) if *id==slots && *at<2*UNIT))
        .unwrap();
    let mut premature = repair.clone();
    let publish = premature.remove(root_write);
    premature.insert(0, publish);
    let mut retire = repair.clone();
    let drop_at = retire
        .iter()
        .position(|e| matches!(e,NativeOp::Unlink(p) if *p==log))
        .unwrap();
    let unlink = retire.remove(drop_at);
    retire.insert(root_write, unlink);
    let no_dirs = repair
        .iter()
        .filter(|op| !matches!(op, NativeOp::Directory(_)))
        .cloned()
        .collect::<Vec<_>>();
    for (name, seed) in [
        ("root before durable files", premature),
        ("retired file before root sync", retire),
        ("host never syncs a directory", no_dirs),
    ] {
        let failure = schedule(&base, &seed, 4..=4, 4, false).unwrap_err();
        assert_eq!(failure, "published root names unavailable bytes", "{name}");
        println!("{name}: {failure}");
    }
    println!("reply before barrier: reply preceded its log barrier; {count} commit cuts, {restarts} restarted recovery cuts");
}

impl Names {
    pub(super) fn check_sync(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.fail_sync) {
            Err(io::Error::other("uncertain native sync"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn failed_barrier_fences_writes_until_a_fresh_log_is_published() {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    put(&mut h, 1, Durability::Strict);
    let Disk::Two(v) = &h.disk else {
        unreachable!()
    };
    v.borrow_mut().names.fail_sync = true;
    let batch = Batch::new([Operation::Put(vec![2], vec![2; 50])]).unwrap();
    let err = h.commit(&batch, Durability::Strict).unwrap_err();
    assert!(matches!(&err,Refusal::HostFailure(msg) if msg.contains("uncertain native sync")));
    assert_eq!(h.commit(&batch, Durability::Strict), Err(err));
    drop(h);
    let active = host.active(root.path()).unwrap();
    let live = || {
        fs::read_dir(&active)
            .unwrap()
            .map(Result::unwrap)
            .find(|e| e.file_name().to_string_lossy().starts_with('l'))
            .unwrap()
            .path()
    };
    let old = live();
    let mut recovered = host.open(root.path(), 1).unwrap();
    assert_ne!(old, live());
    assert_eq!(recovered.get(&[1]).unwrap(), Some(vec![1; 50]));
    put(&mut recovered, 3, Durability::Strict);
}

#[test]
fn flush_publication_pays_for_its_new_and_retired_names() {
    for size in [8, 64] {
        let dir = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(
            7,
            Options {
                freeze_bytes: 1,
                ..Default::default()
            },
        );
        let mut h = host.create(dir.path(), 11, 1).unwrap();
        let batch = Batch::new((0..size).map(|n| Operation::Put(vec![n], vec![5; 8]))).unwrap();
        h.commit(&batch, Durability::Strict).unwrap();
        events(&h);
        let t = std::time::Instant::now();
        while h.maintain().unwrap() {}
        let ops = events(&h);
        let mut syncs = 0;
        let mut directories = 0;
        let mut retired = 0;
        let mut renamed = 0;
        for e in ops {
            match e {
                NativeOp::Sync(_) => syncs += 1,
                NativeOp::Directory(_) => directories += 1,
                NativeOp::Unlink(_) => retired += 1,
                NativeOp::Rename(..) => renamed += 1,
                _ => {}
            }
        }
        // Freeze publishes a log and manifest. Flush publishes a run and manifest.
        // Each publication also syncs one root, then retires its old manifest.
        // The flush retires the frozen log as well.
        assert_eq!(
            (syncs, renamed, directories, retired),
            (6, 4, 7, 3),
            "freeze and flush barriers"
        );
        println!("freeze and flush {size} entries: {syncs} file syncs, {renamed} renames, {directories} directory syncs, {retired} unlinks in {:?}",t.elapsed());
    }
}
