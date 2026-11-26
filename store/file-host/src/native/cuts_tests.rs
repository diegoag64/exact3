use super::*;
use exact_store_api::Operation;
use exact_store_faults::{NativeCut, NativeOp};
use exact_store_reader::{read_native, Outcome};
use std::{collections::BTreeSet, os::unix::fs::MetadataExt};

struct Base {
    root: PathBuf,
    files: Vec<(PathBuf, u64, Vec<u8>)>,
    folders: Vec<PathBuf>,
    owner: Option<Vec<u8>>,
}
/// The selector and the store directory it names, from a cut's image of the partition.
fn selected(image: &BTreeMap<String, Vec<u8>>) -> Option<(Vec<u8>, BTreeMap<String, Vec<u8>>)> {
    let selector = image.get("selector")?.clone();
    let dir = exact_store_reader::native_directory(7, &selector)? + "/";
    let files = image
        .iter()
        .filter_map(|(p, b)| Some((p.strip_prefix(&dir)?.to_owned(), b.clone())))
        .collect();
    Some((selector, files))
}
impl Base {
    fn take(root: PathBuf) -> Self {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        let mut dirs = vec![root.clone()];
        while let Some(dir) = dirs.pop() {
            for e in fs::read_dir(&dir).unwrap() {
                let e = e.unwrap();
                if e.file_type().unwrap().is_dir() {
                    folders.push(e.path());
                    dirs.push(e.path());
                } else {
                    let ino = e.metadata().unwrap().ino();
                    files.push((e.path(), ino, fs::read(e.path()).unwrap()));
                }
            }
        }
        Self {
            root,
            files,
            folders,
            owner: None,
        }
    }
    fn model(&self) -> NativeCut {
        let mut m = NativeCut::default();
        if let Some(owner) = &self.owner {
            m.previous_owner(owner.clone());
        }
        for folder in &self.folders {
            m.folder(folder.clone());
        }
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
        seen: &mut BTreeSet<u64>,
    ) -> Result<usize, &'static str> {
        let mut count = 0;
        let mut error = None;
        m.images(&self.root, |image| {
            if error.is_some() {
                return;
            }
            count += 1;
            // An image already judged under the same promise needs no second restart.
            let restart = restart && seen.insert(digest(&image));
            let Some((selector, files)) = selected(&image) else {
                error = Some("the selector was lost");
                return;
            };
            let Outcome::Store(s) = read_native(7, &selector, &files) else {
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
                for (name, b) in &image {
                    let path = root.path().join(name);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    if name.ends_with('/') {
                        fs::create_dir_all(path).unwrap();
                    } else {
                        fs::write(path, b).unwrap();
                    }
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
                drop(h);
                let after = Base::take(root.path().to_owned());
                let image = after
                    .files
                    .into_iter()
                    .map(|(path, _, bytes)| {
                        let name = path.strip_prefix(root.path()).unwrap();
                        (name.to_str().unwrap().to_owned(), bytes)
                    })
                    .collect();
                let (selector, files) = selected(&image).unwrap();
                let outcome = read_native(7, &selector, &files);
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
    v.borrow().names.events.take()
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
    let (mut images, mut seen) = (0, BTreeSet::new());
    for op in ops {
        // A failed sync may leave any of the partial states before the successful barrier.
        images += base.check(&m, before.clone(), restart, &mut seen)?;
        m.step(op);
    }
    images += base.check(&m, floor..=*before.end(), restart, &mut seen)?;
    Ok(images)
}

#[test]
fn cut_preserves_promised_prefix() {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let dir = host.active(root.path()).unwrap();
    let base = Base::take(root.path().to_owned());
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
    let second = Base::take(root.path().to_owned());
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
    let base = Base::take(root.path().to_owned());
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
    pub(super) fn note(&mut self, op: NativeOp) -> io::Result<()> {
        let kind = self.fail.borrow_mut().as_mut().and_then(|f| f(&op));
        self.events.borrow_mut().push(op);
        if let Some(kind) = kind {
            *self.fail.borrow_mut() = None;
            return Err(io::Error::new(kind, "uncertain native sync"));
        }
        Ok(())
    }
    pub(super) fn inject(&self, f: impl FnMut(&NativeOp) -> Option<io::ErrorKind> + 'static) {
        *self.fail.borrow_mut() = Some(Box::new(f));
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
    v.borrow_mut()
        .names
        .inject(|op| matches!(op, NativeOp::Sync(_)).then_some(io::ErrorKind::Other));
    let batch = Batch::new([Operation::Put(vec![2], vec![2; 50])]).unwrap();
    let err = h.commit(&batch, Durability::Strict).unwrap_err();
    assert!(matches!(&err,Refusal::HostFailure(msg) if msg.contains("uncertain native sync")));
    let again = h.commit(&batch, Durability::Strict);
    assert!(matches!(again, Err(Refusal::HostFailure(_))), "{again:?}");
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

fn digest(image: &BTreeMap<String, Vec<u8>>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    image.hash(&mut h);
    h.finish()
}

/// A cut partition opens with what its selector names, or has no selector and creation resumes.
fn after_cut(image: &BTreeMap<String, Vec<u8>>, kept: Option<u128>) -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    for (name, b) in image {
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if name.ends_with('/') {
            fs::create_dir_all(path).unwrap();
        } else {
            fs::write(path, b).unwrap();
        }
    }
    let host = NativeDirectory::new(7, Default::default());
    let Some((selector, files)) = selected(image) else {
        if host.open(root.path(), 2).is_ok() {
            return Err("a partition without a selector opened".into());
        }
        let mut h = host
            .create(root.path(), 13, 1)
            .map_err(|e| format!("creation cannot resume: {e:?}"))?;
        put(&mut h, 1, Durability::Strict);
        return Ok(());
    };
    let commits = u64::from(Some(read_selector(&selector).unwrap().incarnation) == kept);
    match read_native(7, &selector, &files) {
        Outcome::Store(s) if s.last_commit == commits => {}
        other => return Err(format!("the reader found {other:?}")),
    }
    let h = host
        .open(root.path(), 2)
        .map_err(|e| format!("the writer refused: {e:?}"))?;
    if h.get(&[1]).unwrap().is_some() != (commits == 1) {
        return Err("the writer and reader disagree".into());
    }
    Ok(())
}

#[test]
fn creation_and_destroy_cuts_open_or_resume() {
    let mut failures = Vec::new();
    let mut explored = Vec::new();
    for destroy in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(7, Default::default());
        if destroy {
            let mut h = host.create(root.path(), 11, 1).unwrap();
            put(&mut h, 1, Durability::Strict);
        }
        let base = Base::take(root.path().to_owned());
        host.events.take();
        if destroy {
            host.destroy(root.path()).unwrap();
        } else {
            drop(host.create(root.path(), 11, 1).unwrap());
        }
        let ops = host.events.take();
        let mut m = base.model();
        let (mut images, mut seen) = (0, BTreeSet::new());
        for op in ops.iter().map(Some).chain([None]) {
            m.images(root.path(), |image| {
                images += 1;
                if !seen.insert(digest(&image)) {
                    return;
                }
                if let Err(e) = after_cut(&image, destroy.then_some(11)) {
                    failures.push(format!("destroy {destroy}, before {op:?}: {e}"));
                }
            });
            if let Some(op) = op {
                m.step(op);
            }
        }
        explored.push(images);
    }
    failures.dedup_by(|a, b| a.split(": ").last() == b.split(": ").last());
    println!(
        "creation cuts {}, destroy cuts {}",
        explored[0], explored[1]
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Units a log allocates may hold an earlier version's bytes until its own writes land.
#[test]
fn an_earlier_logs_bytes_in_new_units_never_return() {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(7, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    put(&mut h, 1, Durability::Strict);
    // A relaxed commit holds no promise; a cut may leave part of it.
    let lost = Batch::new([Operation::Put(vec![2], vec![9; 50])]).unwrap();
    h.commit(&lost, Durability::Relaxed).unwrap();
    drop(h);
    let active = host.active(root.path()).unwrap();
    let logs = |dir: &Path| {
        let mut l = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with('l'))
            .collect::<Vec<_>>();
        l.sort();
        l
    };
    let [log] = &logs(&active)[..] else {
        panic!("one log")
    };
    let earlier = fs::read(log).unwrap();
    let second = 3 * UNIT;
    assert_eq!(&earlier[second..second + 8], b"ExGroup2");
    let torn = second as u64 + 40;
    fs::OpenOptions::new()
        .write(true)
        .open(log)
        .unwrap()
        .set_len(torn)
        .unwrap();
    // Reopen repairs the torn tail into a new version of the log.
    let mut h = host.open(root.path(), 2).unwrap();
    assert_ne!(
        logs(&active),
        [log.clone()],
        "the repair kept the torn version"
    );
    let mut base = Base::take(root.path().to_owned());
    base.owner = Some(earlier);
    host.events.take();
    put(&mut h, 2, Durability::Strict);
    let ops = host.events.take();
    let images = schedule(&base, &ops, 1..=2, 2, false).unwrap();
    println!("{images} cuts over an earlier version's units kept only submitted rows");
}
