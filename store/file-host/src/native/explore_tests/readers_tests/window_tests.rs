//! The reader in another process uses the root its head names during recovery, flush
//! publication and replacement (LLP 1172.026.004.002 §4).
use super::super::*;
use super::judge_tests::{independent, synced, Seed};

const FIXTURE: &str = include_str!("recovery-window.txt");

/// An image as text: each file's name after `@`, then its bytes as hexadecimal tokens, a
/// repeated byte as `<byte>x<count>`.
pub(super) fn encode(image: &Image) -> String {
    let mut out = String::new();
    for (name, b) in image.iter().filter(|(n, _)| !n.ends_with('/')) {
        out += &format!("@{name}\n");
        let (mut i, mut tokens) = (0, Vec::new());
        while i < b.len() {
            let run = b[i..].iter().take_while(|&&x| x == b[i]).count();
            tokens.push(match run {
                1 => format!("{:02x}", b[i]),
                _ => format!("{:02x}x{run}", b[i]),
            });
            i += run;
        }
        for line in tokens.chunks(16) {
            out += &line.join(" ");
            out.push('\n');
        }
    }
    out
}

pub(crate) fn decode(text: &str) -> Image {
    let mut image = Image::new();
    for part in text.split('@').filter(|p| !p.is_empty()) {
        let (name, body) = part.split_once('\n').unwrap();
        let mut b = Vec::new();
        for token in body.split_whitespace() {
            let (byte, run) = token.split_once('x').unwrap_or((token, "1"));
            let byte = u8::from_str_radix(byte, 16).unwrap();
            b.extend(std::iter::repeat_n(byte, run.parse().unwrap()));
        }
        image.insert(name.to_owned(), b);
    }
    image
}

/// Two strict commits, a torn tail, and an open whose recovery stops after its root's sync, at
/// the write of that root's first head: the partition as the kill leaves it.
fn window() -> Image {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(PARTITION, Default::default()).with_draws(0x5eed);
    let mut h = host.create(root.path(), 11, 1).unwrap();
    for n in 1..=2 {
        h.commit(&put(&[n], 50), Durability::Strict).unwrap();
    }
    drop(h);
    crate::native::opens_tests::dirty_tail(root.path(), &host);
    let slots = fs::metadata(host.active(root.path()).unwrap().join("0"))
        .unwrap()
        .ino();
    let mut rooted = false;
    *host.fault.borrow_mut() = Some(Box::new(move |op| match op {
        NativeOp::Write(id, at, _) if *id == slots && *at < 3 * UNIT => {
            rooted = true;
            None
        }
        NativeOp::Write(id, _, _) if *id == slots && rooted => Some(io::ErrorKind::Other),
        _ => None,
    }));
    assert!(
        host.open(root.path(), 1).is_err(),
        "the open stops at its first head"
    );
    let image = Tree::take(root.path()).image();
    image
        .into_iter()
        .filter(|(n, _)| !n.ends_with('/'))
        .collect()
}

/// The image is the fixture's, byte for byte; `READERS_WRITE_FIXTURE` writes it again.
#[test]
fn the_recovery_window_image_is_the_fixture() {
    let image = window();
    if std::env::var_os("READERS_WRITE_FIXTURE").is_some() {
        let path = "src/native/explore_tests/readers_tests/recovery-window.txt";
        fs::write(path, encode(&image)).unwrap();
    }
    assert!(
        decode(FIXTURE) == image,
        "the recovery window's image changed"
    );
}

/// What the three readers return on `image` under `seed`, checked against `commit`, the
/// commit the newest valid head names: the reader in another process returns exactly it,
/// the independent reader and the writer every commit the image holds, `whole`.
fn answers(image: &Image, seed: Seed, commit: u64, whole: u64, name: &str) -> Result<(), String> {
    let offline = independent(image).unwrap();
    let written = writer(image, 1).0.unwrap();
    assert_eq!(
        offline.1, whole,
        "the independent reader holds every commit"
    );
    assert_eq!(
        written, offline.0,
        "the writer holds what the independent reader does"
    );
    let read = synced(image, seed);
    println!(
        "{name}: reader in another process {:?}; independent reader commit {}; writer {} rows",
        read.as_ref().map(|r| r.1),
        offline.1,
        written.len()
    );
    match read {
        Ok((rows, c)) if c == commit && offline.0.len() >= rows.len() => Ok(()),
        other => Err(format!(
            "{name}: the reader in another process answered {:?}, not commit {commit}, the \
             one its head names",
            other.map(|r| r.1)
        )),
    }
}

/// In the recovery's window the reader reads under the anchor's head and returns commit 2,
/// both acknowledged strict commits; the seeded newest-root pairing reads the recovered
/// log, which no head names, to its header and returns commit 0.
#[test]
fn in_a_recoverys_window_a_reader_in_another_process_reads_under_its_heads_root() {
    let image = decode(FIXTURE);
    assert_eq!(answers(&image, Seed::None, 2, 2, "recovery window"), Ok(()));
    let seeded = answers(&image, Seed::NewestRoot, 2, 2, "recovery window");
    assert_eq!(
        seeded,
        Err(
            "recovery window: the reader in another process answered Ok(0), not commit 2, \
             the one its head names"
                .into()
        ),
        "the seeded pairing is refused by name"
    );
}

/// After a flush's slot root becomes durable and before its first head, the reader
/// under the earlier head still sees only the strict row.
#[test]
fn over_a_flushs_root_a_reader_in_another_process_reads_the_older_head() {
    let root = tempfile::tempdir().unwrap();
    let host = super::layout_host();
    let mut h = host.create(root.path(), 11, 1).unwrap();
    h.commit(&put(&[1], 50), Durability::Strict).unwrap();
    h.commit(&put(&[2], 50), Durability::Relaxed).unwrap();
    fail_at_head(&host, root.path(), |_| true);
    maintain_to_head_failure(&mut h);
    drop(h);
    let image = Tree::take(root.path()).image();
    assert_eq!(answers(&image, Seed::None, 1, 2, "flush window"), Ok(()));
    let seeded = answers(&image, Seed::NewestRoot, 1, 2, "flush window").unwrap_err();
    println!("seed NewestRoot: {seeded}");
}

/// Lets the selected root's barrier complete and fails its first head write.
fn fail_at_head(host: &NativeDirectory, dir: &Path, select: impl Fn(&[u8]) -> bool + 'static) {
    let slots = fs::metadata(host.active(dir).unwrap().join("0"))
        .unwrap()
        .ino();
    let mut rooted = false;
    *host.fault.borrow_mut() = Some(Box::new(move |op| match op {
        NativeOp::Write(id, at, root) if *id == slots && *at < 3 * UNIT => {
            rooted = select(root);
            None
        }
        NativeOp::Write(id, _, _) if *id == slots && rooted => Some(io::ErrorKind::Other),
        _ => None,
    }));
}

fn maintain_to_head_failure(h: &mut Handle) {
    loop {
        match h.maintain() {
            Ok(true) => {}
            Err(Refusal::HostFailure(cause)) if cause.contains("native write") => break,
            other => panic!("expected a failed head write, got {other:?}"),
        }
    }
}

/// A replacement whose old file barrier covered a relaxed row beyond its previous head
/// and whose first head did not land. Its certifying head uses the frozen file's end.
#[test]
pub(super) fn a_certification_names_its_frozen_log_to_its_chains_end() {
    use super::super::format_tests::{before_replacement, replacement_host};
    let host = replacement_host();
    let root = tempfile::tempdir().unwrap();
    let (mut h, acknowledged, tail) = before_replacement(&host, root.path());
    let old = h.witnesses().live;
    h.commit(&tail, Durability::Relaxed).unwrap();
    fail_at_head(&host, root.path(), move |root| {
        exact_store_web::native::read_root(root)
            .is_some_and(|slot| slot.files[0] == old && slot.files[1] != old)
    });
    maintain_to_head_failure(&mut h);
    drop(h);
    let image = Tree::take(root.path()).image();
    assert_eq!(synced(&image, Seed::None).map(|r| r.1), Ok(acknowledged));
    let whole = independent(&image).unwrap();
    assert_eq!(whole.1, acknowledged + 1);
    let certify = |defect| {
        let root = materialize(&image);
        let host = replacement_host();
        host.medium.borrow_mut().defect = defect;
        drop(host.open(root.path(), 1).unwrap());
        Tree::take(root.path()).image()
    };
    assert_eq!(synced(&certify(Defect::None), Seed::None), Ok(whole));
    let refused = synced(&certify(Defect::FrozenAtHeadEnd), Seed::None).unwrap_err();
    assert!(refused.starts_with("CannotRecover"), "{refused}");
    println!("seed FrozenAtHeadEnd: {refused}");
}

/// The first head's files and a later image in which replacement and flush retired them.
fn moments() -> (Vec<u8>, Image, Image) {
    let host = super::super::format_tests::replacement_host();
    let root = tempfile::tempdir().unwrap();
    let mut h = host.create(root.path(), 11, 1).unwrap();
    let row = |n| Batch::new([Operation::Put(vec![1], vec![n; 2850 << 10])]).unwrap();
    h.commit(&row(1), Durability::Strict).unwrap();
    let early = Tree::take(root.path()).image();
    while h.maintain().unwrap() {}
    for n in 2..=3 {
        h.commit(&row(n), Durability::Strict).unwrap();
        while h.maintain().unwrap() {}
    }
    let late = Tree::take(root.path()).image();
    let (selector, early) = super::super::super::cuts_tests::selected(&early).unwrap();
    let (_, late) = super::super::super::cuts_tests::selected(&late).unwrap();
    (selector, early, late)
}

/// The reader over `moments` in turn, then the last for ever: its answer and how many reads
/// it made.
fn moving(attempts: usize, reads: &[&Image]) -> (Outcome, usize) {
    let (selector, mut made) = (moments().0, 0);
    let now = || {
        made += 1;
        assert!(made <= 64, "the reader read 64 times");
        reads[(made - 1).min(reads.len() - 1)].clone()
    };
    let read = exact_store_reader::read_native_moving(PARTITION, &selector, attempts, now);
    (read, made)
}

/// A reader that took its head before the writer's publications retired a file that head's
/// root names finds the file missing, reads the newer head and returns what it names; on a
/// still image whose file is gone it refuses after three reads; under a writer that moves
/// at every read it stops at its bound. The seeded reader that does not retry refuses the
/// first, and the seeded reader without a bound reads until the test stops it.
#[test]
fn a_reader_in_another_process_retries_with_a_newer_head_and_stops() {
    let (selector, early, late) = moments();
    let attempts = exact_store_reader::NATIVE_READ_ATTEMPTS;
    let whole = exact_store_reader::read_native_synced(PARTITION, &selector, &late);
    let Outcome::Store(s) = &whole else {
        panic!("the late image reads: {whole:?}")
    };
    assert_eq!(s.last_commit, 3, "the late head names every commit");
    let missing = Outcome::CannotRecover(exact_store_reader::Rule::Missing);
    // The early head's root names files the late image no longer holds.
    let torn = exact_store_reader::read_native_synced(PARTITION, &selector, &{
        let mut view = late.clone();
        view.insert("0".into(), early["0"].clone());
        view
    });
    assert_eq!(torn, missing, "the early head's files are gone");
    assert_eq!(moving(attempts, &[&early, &late]), (whole.clone(), 4));
    let seeded = moving(1, &[&early, &late]);
    assert_eq!(
        seeded,
        (missing.clone(), 2),
        "the seeded reader does not retry"
    );
    let mut gone = late.clone();
    gone.retain(|name, _| !name.starts_with('l'));
    assert_eq!(moving(attempts, &[&gone]), (missing.clone(), 3));
    // Each attempt opens the files of the other moment, and its second read of the slots
    // finds that moment's head.
    let mut alternating = vec![&late, &late, &early, &early].repeat(20);
    alternating.insert(0, &early);
    let (read, reads) = moving(attempts, &alternating);
    assert_eq!(
        (read, reads),
        (missing, 2 * attempts),
        "the bound ends the retries"
    );
    let unbounded = std::panic::catch_unwind(|| moving(usize::MAX, &alternating));
    assert!(
        unbounded.is_err(),
        "the seeded reader without a bound is stopped by the test"
    );
}
