use super::frontiers::{Frontiers::End, History, Stop::Returned, Visits};
use super::*;

#[test]
fn r4_reader_keeps_the_returned_close_when_its_witness_is_lost() {
    let mut h = History::start();
    let mut visits = Visits::default();
    h.begin_close(2, Returned, &mut visits, End);
    let mut image = h.without_witness(&mut visits, "returned close with O and D intact");
    let before = image.clone();
    assert_eq!(judge_tests::synced(&image, Seed::None).unwrap().0, rows(2));
    assert!(image == before);

    let (selector, files) = selected(&image).unwrap();
    let store = read_selector(&selector).unwrap().store;
    let slots = read_slots(&files["0"], store).unwrap();
    let (newest, oldest) = slots.view.class.unwrap();
    assert_eq!(newest, oldest);
    let at = (HEADS + newest) * UNIT;
    let name = exact_store_reader::native_directory(PARTITION, &selector).unwrap();
    image.get_mut(&format!("{name}/0")).unwrap()[at..at + UNIT].fill(0);
    assert_eq!(judge_tests::synced(&image, Seed::None).unwrap().0, rows(1));
}

#[test]
fn r4_a_flagged_head_with_its_predecessor_gone_opens_without_head_work() {
    let mut h = History::start();
    let mut visits = Visits::default();
    h.begin_close(2, Returned, &mut visits, End);
    let cut = h
        .reboot_images(&mut visits, "returned close, torn witness")
        .into_iter()
        .find(|image| {
            let (selector, files) = selected(image).unwrap();
            let store = read_selector(&selector).unwrap().store;
            let s = read_slots(&files["0"], store).unwrap();
            let newest = s
                .heads
                .iter()
                .flatten()
                .max_by_key(|head| head.generation)
                .unwrap();
            newest.synced && s.view.class.is_none()
        })
        .expect("a torn witness must be able to destroy D while leaving H");
    let next = h.reboot(&cut);
    let writer = next.host.open(next.root.path(), 1).unwrap();
    assert!(changes(&next.host).is_empty());
    assert_eq!(all_rows(&writer).unwrap(), rows(2));
}

#[test]
fn r4_reader_uses_the_durable_root_if_a_newer_heads_file_is_missing() {
    let mut h = History::start();
    let mut visits = Visits::default();
    let mut writer = h.continue_open(1, &mut visits, End);
    h.offer(&mut writer, 2, Durability::Strict, &mut visits, End);
    drop(writer);
    assert!(h
        .open(frontiers::Stop::BeforeWitness, 2, &mut visits, End)
        .is_none());
    let (selector, mut files) = selected(&Tree::take(h.root.path()).image()).unwrap();
    let store = read_selector(&selector).unwrap().store;
    let slots = read_slots(&files["0"], store).unwrap();
    let newest = slots.heads[slots.view.class.unwrap().0].unwrap();
    let prior = slots.heads[slots.view.durable.unwrap()].unwrap();
    assert_ne!(newest.files[1], prior.files[1]);
    let read = |files: &Image| exact_store_reader::read_native_synced(PARTITION, &selector, files);
    let Outcome::Store(latest) = read(&files) else {
        panic!("the advertised replacement must be readable");
    };
    assert_eq!(latest.rows, rows(2));

    assert!(files.remove(&newest.log_name(1)).is_some());
    let fallback = read(&files);
    assert!(matches!(&fallback, Outcome::Store(s) if s.rows == rows(1)));
    let mut reads = 0;
    let moving = exact_store_reader::read_native_moving(
        PARTITION,
        &selector,
        exact_store_reader::NATIVE_READ_ATTEMPTS,
        || {
            reads += 1;
            files.clone()
        },
    );
    assert_eq!((moving, reads), (fallback, 3));
}

#[test]
fn r4_close_syncs_a_floor_that_an_ordinary_head_already_advertises() {
    let mut h = History::start();
    let mut visits = Visits::default();
    let mut writer = h.continue_open(1, &mut visits, End);
    let value = vec![2; (64 << 10) + 1];
    let batch = Batch::new([Operation::Put(vec![2], value.clone())]).unwrap();
    writer.commit(&batch, Durability::Strict).unwrap();
    for _ in 0..8 {
        assert_eq!(writer.get(&[1]).unwrap(), Some(vec![1; 5]));
    }
    changes(&h.host).iter().for_each(|op| h.medium.step(op));
    writer.disk.head().unwrap();
    let advertised = changes(&h.host);
    assert_eq!(
        (count(&advertised).writes, count(&advertised).barriers),
        (1, 0)
    );
    advertised.iter().for_each(|op| h.medium.step(op));

    h.host.close(writer).unwrap();
    let closed = changes(&h.host);
    assert_eq!((count(&closed).writes, count(&closed).barriers), (2, 1));
    closed.iter().for_each(|op| h.medium.step(op));
    let mut images = 0;
    h.medium.images(h.root.path(), |image| {
        let (found, _) = judge_tests::synced(&image, Seed::None).unwrap();
        assert_eq!(found, vec![(vec![1], vec![1; 5]), (vec![2], value.clone())]);
        images += 1;
    });
    assert!(images > 1);
    println!("close of an advertised floor: {images} cut visits");
}

const CHILD_PATH: &str = "EXACT_R4_READER_TEST_PATH";
const CHILD_FLOOR: &str = "EXACT_R4_READER_TEST_FLOOR";

fn child_read(image: &Image, floor: u8) {
    let root = materialize(image);
    let test = concat!(
        module_path!(),
        "::r4_recovery_creation_and_retirement_cut_frontiers"
    );
    let test = test.split_once("::").unwrap().1;
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--include-ignored", "--exact", test])
        .env(CHILD_PATH, root.path())
        .env(CHILD_FLOOR, floor.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&output.stdout),
    );
}

fn cut_at(h: &History, visits: &mut Visits, name: &str, count: &mut usize) {
    let before = h.medium.sampled();
    let mut first = None;
    h.medium.images(h.root.path(), |image| {
        visits.check(&image, h.close_floor, h.close_floor, name);
        if first.is_none() && image.contains_key("selector") {
            first = Some(image);
        }
    });
    visits.sampled += h.medium.sampled() - before;
    if let Some(image) = first {
        child_read(&image, h.close_floor);
        *count += 1;
    }
}

/// Judge both sides of each file-0 write or barrier, and each copy, unlink and
/// directory barrier that makes a log replacement visible.
fn replay(
    h: &mut History,
    ops: &[NativeOp],
    visits: &mut Visits,
    name: &str,
) -> (usize, usize, usize) {
    let (mut head_writes, mut barriers, mut processes) = (0, 0, 0);
    for op in ops {
        let at_head = match op {
            NativeOp::Write(ino, _, _) if *ino == h.inode => {
                head_writes += 1;
                true
            }
            NativeOp::Sync(ino) if *ino == h.inode => {
                barriers += 1;
                true
            }
            NativeOp::Create(..)
            | NativeOp::Rename(..)
            | NativeOp::Directory(_)
            | NativeOp::Unlink(_) => true,
            _ => false,
        };
        if at_head {
            cut_at(h, visits, name, &mut processes);
        }
        h.medium.step(op);
        if at_head {
            cut_at(h, visits, name, &mut processes);
        }
    }
    (head_writes, barriers, processes)
}

fn recovery_after_failed_log_sync(visits: &mut Visits) {
    let mut h = History::start();
    let mut writer = h.continue_open(1, visits, End);
    let slots = h.inode;
    *h.host.fault.borrow_mut() = Some(Box::new(move |op| match op {
        NativeOp::Sync(ino) if *ino != slots => Some(io::ErrorKind::Other),
        _ => None,
    }));
    assert!(matches!(
        writer.commit(&put(2), Durability::Strict),
        Err(Refusal::HostFailure(_))
    ));
    let mut failed = changes(&h.host);
    let Some(NativeOp::Sync(log)) = failed.pop() else {
        panic!("the log barrier must be the failing operation");
    };
    failed.iter().for_each(|op| h.medium.step(op));
    h.medium.lose(log);
    drop(writer);
    let mut writer = h.host.open(h.root.path(), 1).unwrap();
    assert_eq!(all_rows(&writer).unwrap(), rows(2));
    let recovered = changes(&h.host);
    assert!(recovered.iter().any(|op| matches!(op, NativeOp::Unlink(_))));
    let recovery = replay(
        &mut h,
        &recovered,
        visits,
        "recover after lost log writeback",
    );
    h.offer(&mut writer, 3, Durability::Relaxed, visits, End);
    h.host.close(writer).unwrap();
    let closed = changes(&h.host);
    let close = replay(&mut h, &closed, visits, "close after recovery");
    h.close_floor = 3;
    let mut processes = 0;
    cut_at(&h, visits, "close returned after recovery", &mut processes);
    assert_eq!(processes, 1);
    let writer = h.host.open(h.root.path(), 1).unwrap();
    assert!(changes(&h.host).is_empty());
    assert_eq!(all_rows(&writer).unwrap(), rows(3));
    cut_at(
        &h,
        visits,
        "clean open after recovery and close",
        &mut processes,
    );
    assert_eq!(
        (recovery.0, recovery.1, close.0, close.1, processes),
        (3, 2, 2, 1, 2)
    );
    println!(
        "failed log sync: recovery {recovery:?}, close {close:?}, final reader runs {processes}"
    );
}

fn first_heads(visits: &mut Visits) {
    let root = tempfile::tempdir().unwrap();
    let base = Tree::take(root.path());
    let host = plain_host().with_draws(101);
    let writer = host.create(root.path(), 0, 1).unwrap();
    let creation = changes(&host);
    drop(writer);
    let mut h = History::from_tree(root, host, 0, 0);
    h.medium = base.model();
    let created = replay(&mut h, &creation, visits, "creation");
    assert_eq!((created.0, created.1), (5, 2));
    assert!(created.2 > 0);

    let writer = h.host.open(h.root.path(), 2).unwrap();
    let certified = changes(&h.host);
    assert_eq!(all_rows(&writer).unwrap(), rows(0));
    let certified = replay(&mut h, &certified, visits, "certification");
    assert_eq!((certified.0, certified.1), (3, 2));
    assert!(certified.2 > 0);

    let (selector, files) = selected(&Tree::take(h.root.path()).image()).unwrap();
    let store = read_selector(&selector).unwrap().store;
    let s = read_slots(&files["0"], store).unwrap();
    let root = s.roots[s.anchor].unwrap().generation;
    let first = s
        .heads
        .iter()
        .flatten()
        .filter(|head| head.root == root)
        .min_by_key(|head| head.generation)
        .unwrap();
    let durable = s.heads[s.view.durable.unwrap()].unwrap();
    assert_eq!(first.generation, durable.generation);
    println!("first heads: creation {created:?}, certification {certified:?}");
}

fn retries_with_the_anchor_as_predecessor(visits: &mut Visits) {
    let mut h = History::start();
    let mut writer = h.host.open(h.root.path(), 2).unwrap();
    let certified = changes(&h.host);
    replay(
        &mut h,
        &certified,
        visits,
        "certification before a stopped close",
    );
    let (selector, files) = selected(&Tree::take(h.root.path()).image()).unwrap();
    let store = read_selector(&selector).unwrap().store;
    let s = read_slots(&files["0"], store).unwrap();
    let predecessor = s.view.durable.unwrap();
    let first = s.heads[predecessor].unwrap();
    assert_eq!(first.root, s.root.generation);
    assert_eq!(
        s.heads
            .iter()
            .flatten()
            .filter(|head| head.root == first.root)
            .map(|head| head.generation)
            .min(),
        Some(first.generation),
    );

    h.offer(&mut writer, 2, Durability::Relaxed, visits, End);
    h.close(writer, frontiers::Stop::BeforeSync, 2, visits, End);
    let (_, files) = selected(&Tree::take(h.root.path()).image()).unwrap();
    let s = read_slots(&files["0"], store).unwrap();
    let (newest, oldest) = s.view.class.unwrap();
    let original = s.heads[oldest].unwrap();
    assert_eq!(newest, oldest);
    assert_eq!(s.view.durable, Some(predecessor));
    let ino = h.inode;
    let mut scratch = None;
    for _ in 0..3 {
        *h.host.fault.borrow_mut() = Some(Box::new(move |op| {
            matches!(op, NativeOp::Sync(i) if *i == ino).then_some(io::ErrorKind::Interrupted)
        }));
        assert!(matches!(
            h.host.open(h.root.path(), 2),
            Err(Refusal::HostFailure(_))
        ));
        let mut ops = changes(&h.host);
        assert!(matches!(ops.pop(), Some(NativeOp::Sync(i)) if i == ino));
        assert_eq!(ops.len(), 1);
        let NativeOp::Write(_, offset, _) = &ops[0] else {
            unreachable!()
        };
        assert_eq!(*offset, *scratch.get_or_insert(*offset));
        replay(
            &mut h,
            &ops,
            visits,
            "stopped restatement with F equal to D",
        );
        let (_, files) = selected(&Tree::take(h.root.path()).image()).unwrap();
        let s = read_slots(&files["0"], store).unwrap();
        assert_eq!(s.heads[predecessor], Some(first));
        assert_eq!(s.heads[oldest], Some(original));
        assert_eq!(s.view.class, Some((offset / UNIT - HEADS, oldest)));
    }
    let writer = h.host.open(h.root.path(), 2).unwrap();
    assert_eq!(all_rows(&writer).unwrap(), rows(2));
    let resolved = changes(&h.host);
    assert_eq!(resolved.len(), 3);
    assert!(matches!(resolved[0], NativeOp::Write(_, offset, _) if Some(offset) == scratch));
    assert!(matches!(resolved[1], NativeOp::Sync(ino) if ino == h.inode));
    assert!(matches!(&resolved[2], NativeOp::Write(_, offset, bytes)
        if *offset != (HEADS + predecessor) * UNIT && Some(*offset) != scratch
            && !read_head(bytes, store).unwrap().synced));
    replay(
        &mut h,
        &resolved,
        visits,
        "returned restatement with F equal to D",
    );
}

fn file_retirement(visits: &mut Visits) {
    let mut h = History::start();
    let mut writer = h.continue_open(1, visits, End);
    h.offer(&mut writer, 2, Durability::Strict, visits, End);
    drop(writer);
    let writer = h.host.open(h.root.path(), 1).unwrap();
    let recovered = changes(&h.host);
    let at = recovered
        .iter()
        .position(|op| matches!(op, NativeOp::Unlink(_)))
        .unwrap();
    let Some(NativeOp::Unlink(old)) = recovered.get(at) else {
        unreachable!()
    };
    assert!(!old.exists());
    assert_eq!(all_rows(&writer).unwrap(), rows(2));
    let last_head = recovered[..at]
        .iter()
        .rposition(
            |op| matches!(op, NativeOp::Write(i, pos, _) if *i == h.inode && *pos >= HEADS * UNIT),
        )
        .unwrap();
    let (_, files) = selected(&Tree::take(h.root.path()).image()).unwrap();
    let store = read_selector(&fs::read(h.root.path().join("selector")).unwrap())
        .unwrap()
        .store;
    let NativeOp::Write(_, _, bytes) = &recovered[last_head] else {
        unreachable!()
    };
    assert!(
        !read_head(bytes, store).unwrap().synced,
        "retirement follows the witness"
    );
    assert_eq!(files["0"].len(), SLOTS * UNIT);
    let counted = replay(&mut h, &recovered, visits, "recovery retires the old log");
    assert_eq!((counted.0, counted.1), (3, 2));
    println!("file retirement: {counted:?} writes to file 0, barriers on file 0, reader processes");
}

#[test]
#[ignore = "starts a reader process on each readable creation, recovery and retirement frontier"]
fn r4_recovery_creation_and_retirement_cut_frontiers() {
    if let Some(path) = std::env::var_os(CHILD_PATH).map(PathBuf::from) {
        let floor = std::env::var(CHILD_FLOOR).unwrap().parse().unwrap();
        let image = Tree::take(&path).image();
        let found = judge_tests::synced(&image, Seed::None).unwrap().0;
        assert!(rows(floor).iter().all(|row| found.contains(row)));
        assert!(Tree::take(&path).image() == image);
        return;
    }
    for (name, run) in [
        (
            "failed log sync",
            recovery_after_failed_log_sync as fn(&mut Visits),
        ),
        ("first heads", first_heads),
        ("file retirement", file_retirement),
        (
            "shared anchor and durable slot",
            retries_with_the_anchor_as_predecessor,
        ),
    ] {
        let started = Instant::now();
        let mut visits = Visits::default();
        run(&mut visits);
        visits.finish(name, started);
    }
}
