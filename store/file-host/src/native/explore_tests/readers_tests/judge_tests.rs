//! The three readers of one image, and the unit an image holds that nothing needs.
use super::super::*;
use exact_store_reader::read_native_synced;
use exact_store_web::native::Slots;

/// What a history promises at one cut, in commits numbered from one.
#[derive(Clone, Debug)]
pub struct Promise {
    /// Every commit through this one was acknowledged strict, or covered by one that was.
    pub promised: usize,
    /// No commit past this one was offered.
    pub offered: usize,
    /// No commit past this one had a completed barrier: a head names no more.
    pub barriered: usize,
    /// The newest head a completed barrier made durable and no later write has begun to
    /// overwrite names this commit.
    pub head: usize,
    /// Rows an open of this store returned before the cut.
    pub returned: Option<Rows>,
}

/// The rows each commit count leaves: `prefix[c]` after commits `1..=c`.
pub type Prefixes = Vec<Rows>;

/// A reading's outcome, comparable between an image and its mutant.
pub type Read = Result<(Rows, u64), String>;

/// What the three readers found in one image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The reader in another process: each log to the end its head names.
    pub synced: Read,
    /// The independent reader, offline, over every log's whole chain.
    pub independent: Read,
    /// The writer's open, its first maintenance slice and a scan.
    pub written: Result<Rows, String>,
}

/// The writer's leg, with what its open and first slice did to the image.
pub struct Leg {
    pub reading: Result<Rows, String>,
    /// The partition before the open, with inodes, for a second cut.
    pub before: Option<Tree>,
    /// The open's operations, then the first slice's.
    pub ops: Vec<NativeOp>,
    pub opened: usize,
    /// Laws the leg broke after its open returned.
    pub broken: Vec<(&'static str, String)>,
}

/// A mutation the instrument's seeds make in place of the sound one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Seed {
    #[default]
    None,
    /// The reader in another process reads every log to its chain's end.
    ReaderPastHead,
    /// After the first slice a file the selected root names is gone, as a sweep that
    /// removed it would leave it.
    SweepNamed,
    /// The dead-unit mutation damages the selected root's manifest file instead.
    LiveUnit,
    /// Each run file's unlink comes before the sync of its retiring root's first head.
    UnlinkBeforeHead,
    /// The writer's open recovers with the replaced log unlinked before its root.
    RetireEarly,
    /// The reader in another process reads under the newest valid root with the newer
    /// valid head, whatever root that head was written under.
    NewestRoot,
}

fn store_of(o: Outcome) -> Read {
    match o {
        Outcome::Store(s) => Ok((s.rows, s.last_commit)),
        other => Err(format!("{other:?}")),
    }
}

/// The reader in another process, by LLP 1172.026.004.002 §4: it reads the newest head,
/// opens every file, and reads the head again, retrying while the head moves. An image
/// is still: a file missing under an unchanged head is a refusal.
pub fn synced(image: &Image, seed: Seed) -> Read {
    let (selector, files) =
        super::super::super::cuts_tests::selected(image).ok_or("no selector")?;
    match seed {
        Seed::ReaderPastHead => store_of(read_native(PARTITION, &selector, &files)),
        Seed::NewestRoot => newest_root(&selector, &files),
        _ => store_of(read_native_synced(PARTITION, &selector, &files)),
    }
}

/// The seeded pairing: each log the newest valid root names, read to the end the newer
/// valid head gives it when that head names it, and to its header otherwise.
fn newest_root(selector: &[u8], files: &Image) -> Read {
    let store = read_selector(selector).map_err(|e| format!("{e:?}"))?.store;
    let Some(Ok(slots)) = files.get("0").map(|b| read_slots(b, store)) else {
        return store_of(read_native(PARTITION, selector, files));
    };
    let head = slots.heads.iter().flatten().max_by_key(|h| h.generation);
    let mut view = files.clone();
    let root = slots.root;
    for i in (0..2).filter(|&i| root.logs[i] != 0) {
        let named = head.and_then(|h| {
            (0..2)
                .find(|&j| (h.logs[j], h.ids[j]) == (root.logs[i], root.ids[i]))
                .map(|j| h.ends[j] as usize)
        });
        if let Some(log) = view.get_mut(&root.log_name(i)) {
            log.truncate(named.unwrap_or(UNIT));
        }
    }
    store_of(read_native(PARTITION, selector, &view))
}

/// The independent reader, offline.
pub fn independent(image: &Image) -> Read {
    let (selector, files) =
        super::super::super::cuts_tests::selected(image).ok_or("no selector")?;
    store_of(read_native(PARTITION, &selector, &files))
}

/// The writer opens a copy of `image`, scans, runs its first maintenance slice (the sweep
/// among it), scans again, and is killed; the independent reader then reads what the
/// slice left, and a second open must return every row the first returned.
pub fn writer_leg(image: &Image, host: &NativeDirectory, seed: Seed) -> Leg {
    let root = materialize(image);
    let before = Tree::take(root.path());
    host.events.take();
    if seed == Seed::RetireEarly {
        host.medium.borrow_mut().defect = Defect::RetireEarly;
    }
    let open = || match host.open(root.path(), 1) {
        Err(Refusal::Superseded { recorded, .. }) => host.open(root.path(), recorded),
        other => other,
    };
    let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(open));
    host.medium.borrow_mut().defect = Defect::None;
    let mut leg = Leg {
        reading: Err(String::new()),
        before: Some(before),
        ops: Vec::new(),
        opened: 0,
        broken: Vec::new(),
    };
    let mut h = match opened {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            leg.reading = Err(format!("open refused: {e:?}"));
            leg.ops = host.events.take();
            leg.opened = leg.ops.len();
            return leg;
        }
        Err(_) => {
            leg.reading = Err("open panicked".into());
            return leg;
        }
    };
    let rows = match all_rows(&h) {
        Ok(rows) => rows,
        Err(e) => {
            leg.reading = Err(format!("scan refused: {e:?}"));
            return leg;
        }
    };
    leg.ops = host.events.take();
    leg.opened = leg.ops.len();
    leg.reading = Ok(rows.clone());
    match h.maintain() {
        Err(e) => leg.broken.push(("slice-refused", format!("{e:?}"))),
        Ok(_) => match all_rows(&h) {
            Ok(after) if after == rows => {}
            other => leg.broken.push((
                "slice-changed-rows",
                format!(
                    "the scan after the slice found {:?}",
                    other.map(|r| r.len())
                ),
            )),
        },
    }
    leg.ops.extend(host.events.take());
    drop(h);
    if seed == Seed::SweepNamed {
        remove_named(root.path());
    }
    // Every file the selected root names still exists: the independent reader reads it.
    let after = Tree::take(root.path()).image();
    match independent(&after) {
        Ok((r, _)) if r == rows => {}
        other => leg.broken.push((
            "named-file-missing",
            format!(
                "after the slice the reader found {:?}",
                other.map(|r| r.0.len())
            ),
        )),
    }
    match host.open(root.path(), 1).map(|h| all_rows(&h)) {
        Ok(Ok(again)) if rows.iter().all(|r| again.contains(r)) => {}
        other => leg.broken.push((
            "second-open-lost",
            format!(
                "a second open answered {:?}",
                other.map(|r| r.map(|r| r.len()))
            ),
        )),
    }
    host.events.take();
    leg
}

/// The live log the selected root names, removed from a partition directory.
fn remove_named(root: &Path) {
    let image = Tree::take(root).image();
    let (selector, files) = super::super::super::cuts_tests::selected(&image).unwrap();
    let store = read_selector(&selector).unwrap().store;
    let slots = read_slots(&files["0"], store).unwrap();
    let dir = exact_store_reader::native_directory(PARTITION, &selector).unwrap();
    fs::remove_file(root.join(dir).join(slots.root.log_name(1))).unwrap();
}

/// Laws the three readings break under `p`; `prefix` holds each commit count's rows.
pub fn laws(r: &Reading, p: &Promise, prefix: &Prefixes) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    // The commit count whose rows these are, at or below `offered`.
    let count = |rows: &Rows| (0..=p.offered).rev().find(|&c| prefix[c] == *rows);
    let returned = |rows: &Rows| {
        let lost = p.returned.iter().flatten().filter(|r| !rows.contains(r));
        lost.count()
    };
    match &r.synced {
        Err(e) => out.push(("synced-refused", e.clone())),
        Ok((rows, c)) => {
            let c = *c as usize;
            if count(rows) != Some(c) {
                out.push((
                    "synced-not-prefix",
                    format!("{} rows at commit {c}", rows.len()),
                ));
            } else if c > p.barriered {
                out.push((
                    "synced-past-barrier",
                    format!("commit {c} > {}", p.barriered),
                ));
            } else if c < p.head {
                out.push(("synced-below-head", format!("commit {c} < {}", p.head)));
            }
        }
    }
    match &r.independent {
        Err(e) => out.push(("reader-refused", e.clone())),
        Ok((rows, c)) => {
            let c = *c as usize;
            if count(rows) != Some(c) {
                out.push((
                    "reader-not-prefix",
                    format!("{} rows at commit {c}", rows.len()),
                ));
            } else if c < p.promised {
                out.push((
                    "reader-lost-acknowledged",
                    format!("commit {c} < {}", p.promised),
                ));
            } else if returned(rows) > 0 {
                out.push(("reader-lost-returned", format!("{} rows", returned(rows))));
            }
        }
    }
    match &r.written {
        Err(e) => out.push(("writer-refused", e.clone())),
        Ok(rows) => match count(rows) {
            None => out.push(("writer-not-prefix", format!("{} rows", rows.len()))),
            Some(c) if c < p.promised => out.push((
                "writer-lost-acknowledged",
                format!("commit {c} < {}", p.promised),
            )),
            Some(_) if returned(rows) > 0 => {
                out.push(("writer-lost-returned", format!("{} rows", returned(rows))))
            }
            Some(_) => {}
        },
    }
    out
}

/// A unit of an image no live record, live root or owed replay needs, by class: bytes past
/// a run file's published end, a file neither the selected root nor the newest valid
/// head's root names, a zero unit past the last written unit of a log the root names, and
/// a root slot older than the selected root that no valid head is under. Answers (class,
/// file, offset) for each.
pub fn dead_units(image: &Image) -> Vec<(&'static str, String, usize)> {
    let mut out = Vec::new();
    let Some((selector, files)) = super::super::super::cuts_tests::selected(image) else {
        return out;
    };
    let Ok(s) = read_selector(&selector) else {
        return out;
    };
    let Some(slots) = files.get("0").and_then(|b| read_slots(b, s.store).ok()) else {
        return out;
    };
    let dir = format!("{:032x}/", s.store);
    let root = slots.root;
    let mut named = vec!["0".to_string()];
    for f in &slots.layout.files {
        let name = format!("r{}", f.number);
        let end = (f.end as usize).next_multiple_of(UNIT);
        if files.get(&name).is_some_and(|b| b.len() > end) {
            out.push(("past a run file's published end", dir.clone() + &name, end));
        }
    }
    let mut listed = true;
    for under in [Some(&slots), headed(&files["0"], &slots, s.store).as_ref()]
        .into_iter()
        .flatten()
    {
        named.push(format!("m{}", under.root.manifest));
        named.extend(
            (0..2)
                .filter(|&i| under.root.logs[i] != 0)
                .map(|i| under.root.log_name(i)),
        );
        named.extend(under.layout.files.iter().map(|f| format!("r{}", f.number)));
        listed &= under.layout.list.root.is_none();
    }
    for (name, b) in &files {
        if !name.contains('/') && !named.contains(name) && !b.is_empty() && listed {
            out.push(("a file the root does not name", dir.clone() + name, 0));
        }
    }
    for i in (0..2).filter(|&i| root.logs[i] != 0) {
        let name = root.log_name(i);
        let Some(b) = files.get(&name) else { continue };
        let units = b.len() / UNIT;
        let last = (0..units)
            .rev()
            .find(|&u| b[u * UNIT..(u + 1) * UNIT].iter().any(|&x| x != 0));
        if let Some(u) = last.map(|u| u + 1).filter(|&u| u < units) {
            out.push((
                "a zero unit past a log's last written unit",
                dir.clone() + &name,
                u * UNIT,
            ));
        }
    }
    let heads: Vec<u64> = slots.heads.iter().flatten().map(|h| h.root).collect();
    for (i, r) in slots.roots.iter().enumerate() {
        let Some(r) = r else { continue };
        let older = r.generation < root.generation && i != slots.anchor;
        if older && heads.iter().all(|&h| r.generation < h) {
            out.push((
                "a root slot older than the selected and every head's",
                dir.clone() + "0",
                i * UNIT,
            ));
        }
    }
    out
}

/// The slots as the newest valid head's root reads them, when that root is not the
/// selected one: the reader in another process reads under it.
fn headed(file: &[u8], slots: &Slots, store: u128) -> Option<Slots> {
    let head = slots.heads.iter().flatten().max_by_key(|h| h.generation)?;
    if head.root == slots.root.generation {
        return None;
    }
    let mut only = file.to_vec();
    for (i, r) in slots.roots.iter().enumerate() {
        if r.as_ref().is_some_and(|r| r.generation != head.root) {
            only[i * UNIT..(i + 1) * UNIT].fill(0);
        }
    }
    read_slots(&only, store).ok()
}

/// `image` with 64 bytes at `at` of `file` changed.
pub fn damaged(image: &Image, file: &str, at: usize) -> Image {
    let mut m = image.clone();
    let b = m.get_mut(file).unwrap();
    let end = (at + 64).min(b.len());
    b[at..end].iter_mut().for_each(|x| *x ^= 0x5a);
    m
}

/// The unit a seeded mutation aims at instead: the selected root's manifest, which is live.
pub fn live_unit(image: &Image) -> Option<(&'static str, String, usize)> {
    let (selector, files) = super::super::super::cuts_tests::selected(image)?;
    let s = read_selector(&selector).ok()?;
    let slots = read_slots(files.get("0")?, s.store).ok()?;
    let name = format!("{:032x}/m{}", s.store, slots.root.manifest);
    Some(("a live manifest (seeded)", name, 0))
}
