//! Reads across parts (LLP 1172.026.004.002.000 §2.4): a part is format 1's run image at
//! an offset of a run file, so it is read through format 1's run code over a window of
//! the file. A get reads one leaf of a run's table and one part a run; a range walks each
//! run's parts in key order.
#[cfg(test)]
use crate::checks::Defect;
use crate::format::{checksum_by, damage, file_error};
use crate::manifest::FORMAT_RUNS;
use crate::rows::Rows;
use crate::run::{Cursor, Run as Image, HELD, POINTED};
use exact_store_api::{Bound, Range, Refusal, Value};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::ops::RangeBounds;
use std::rc::Rc;

use super::super::parts::table::{
    groups, starting_part, Decoded, Pages, Ref, Sums, Table, Walk, PAGE,
};
use super::super::parts::Part;
use super::{Parts, Run};

/// The bytes of index pages each opened part keeps, and the parts kept open.
const PART_CACHE: usize = 8 << 10;
const OPENED: usize = 384;

pub(crate) const TABLE_BYTES: usize = 1 << 20;
const TABLE_SLOTS: usize = 256;

type Place = (u32, u64);
type Slot = (Place, Rc<Decoded>);

/// Decoded table pages, in address order. The lowest address leaves when space is needed.
#[derive(Default)]
pub(crate) struct PageCache {
    entries: Vec<Slot>,
    decoded: usize,
    #[cfg(any(test, feature = "observe"))]
    pub(crate) peak: usize,
    #[cfg(any(test, feature = "observe"))]
    pub(crate) keep_retired: bool,
}

impl PageCache {
    fn position(&self, place: Place) -> Result<usize, usize> {
        self.entries
            .binary_search_by_key(&place, |(place, _)| *place)
    }

    fn get(&self, at: Ref) -> Result<Option<Rc<Decoded>>, Refusal> {
        let Ok(index) = self.position((at.file, at.offset)) else {
            return Ok(None);
        };
        let page = &self.entries[index].1;
        page.matches(at)?;
        Ok(Some(page.clone()))
    }

    fn bytes(&self) -> usize {
        self.entries.capacity() * size_of::<Slot>() + self.decoded
    }

    fn insert(&mut self, place: Place, page: Rc<Decoded>) {
        if self.entries.capacity() == 0 {
            self.entries = Vec::with_capacity(TABLE_SLOTS);
        }
        if let Ok(index) = self.position(place) {
            self.remove(index);
        }
        let charge = page.bytes();
        while self.entries.len() == TABLE_SLOTS || self.bytes() + charge > TABLE_BYTES {
            self.remove(0);
        }
        let index = self.position(place).expect_err("a new page");
        self.entries.insert(index, (place, page));
        self.decoded += charge;
        #[cfg(any(test, feature = "observe"))]
        {
            self.peak = self.peak.max(self.bytes());
        }
    }

    fn remove(&mut self, index: usize) {
        self.decoded -= self.entries.remove(index).1.bytes();
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Place, &Rc<Decoded>) -> bool) {
        #[cfg(any(test, feature = "observe"))]
        if self.keep_retired {
            return;
        }
        self.entries.retain(|(place, page)| {
            let held = keep(place, page);
            if !held {
                self.decoded -= page.bytes();
            }
            held
        });
    }

    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn retired(&self, listed: impl Fn(u32) -> bool) -> usize {
        self.entries
            .iter()
            .filter(|((file, _), _)| !listed(*file))
            .count()
    }
}

/// A part's bytes as format 1 reads a run file: every file number names the part.
pub(crate) struct Window<'a, F> {
    pub(crate) files: &'a mut F,
    pub(crate) file: u32,
    pub(crate) offset: u64,
    pub(crate) length: u64,
    /// The layout's count of bytes read from the run files.
    pub(crate) read: &'a Cell<u64>,
    resident: Option<&'a [u8]>,
}

impl<F: FileLayer> FileLayer for Window<'_, F> {
    fn len(&mut self, _: FileNumber) -> Result<u64, FileRefusal> {
        Ok(self.length)
    }

    fn read(&mut self, _: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        if at + out.len() as u64 > self.length {
            return Err(FileRefusal::ShortRead);
        }
        if let Some(bytes) = self.resident {
            out.copy_from_slice(&bytes[at as usize..at as usize + out.len()]);
            return Ok(());
        }
        self.read.set(self.read.get() + out.len() as u64);
        self.files.read(self.file, self.offset + at, out)
    }

    fn write(&mut self, _: FileNumber, _: u64, _: &[u8]) -> Result<(), FileRefusal> {
        Err(FileRefusal::Host("a part is read only".into()))
    }

    fn truncate(&mut self, _: FileNumber, _: u64) -> Result<(), FileRefusal> {
        Err(FileRefusal::Host("a part is read only".into()))
    }

    fn flush(&mut self, _: FileNumber) -> Result<(), FileRefusal> {
        Ok(())
    }
}

/// Table pages through the writer's cache, read from the run files on a miss and
/// appended where a job writes them.
pub(crate) struct PageIo<'a, F> {
    pub(crate) parts: &'a Parts,
    pub(crate) files: &'a mut F,
    /// Pages a job writes, in order, with the place each will take.
    pub(crate) out: Option<&'a mut super::write::Appends>,
}

impl<F: FileLayer + super::RunFiles> Pages for PageIo<'_, F> {
    fn read(&mut self, at: Ref) -> Result<Vec<u8>, Refusal> {
        let mut page = vec![0; PAGE];
        self.read_file(at, &mut page)?;
        Ok(page)
    }

    fn checked(&mut self, at: Ref) -> Result<Rc<Decoded>, Refusal> {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.parts.counts.get();
            counts.table_visits += 1;
            self.parts.counts.set(counts);
        }
        #[cfg(any(test, feature = "observe"))]
        let hold = self.parts.seed != super::Seed::UnheldTable;
        #[cfg(not(any(test, feature = "observe")))]
        let hold = true;
        if let Some(page) = self.parts.job_pages.borrow().get(at)? {
            return Ok(page);
        }
        if hold {
            if let Some(page) = self.parts.pages.borrow().get(at)? {
                return Ok(page);
            }
        }
        let mut bytes = [0; PAGE];
        self.read_file(at, &mut bytes)?;
        let page = Rc::new(Decoded::read(at, &bytes, |bytes| {
            checksum_by(Some(&self.parts.wide), bytes)
        })?);
        if hold {
            self.parts
                .pages
                .borrow_mut()
                .insert((at.file, at.offset), page.clone());
        }
        Ok(page)
    }

    fn write(&mut self, page: &[u8]) -> Result<(u32, u64), Refusal> {
        let out = self.out.as_mut().expect("a job writes pages");
        let sum = u32::from_le_bytes(page[PAGE - 4..].try_into().expect("a page's checksum"));
        let held = Rc::new(Decoded::written(page, sum)?);
        let at = out.append(self.files, page, super::write::Cause::Table)?;
        self.parts.job_pages.borrow_mut().insert(at, held.clone());
        self.parts.pages.borrow_mut().insert(at, held);
        Ok(at)
    }
}

impl<F: FileLayer + super::RunFiles> PageIo<'_, F> {
    fn read_file(&mut self, at: Ref, page: &mut [u8]) -> Result<(), Refusal> {
        self.parts.check(self.files, at.file, Some(false))?;
        if self.parts.read_held(at.file, at.offset, page) {
            return Ok(());
        }
        self.files
            .read(at.file, at.offset, page)
            .map_err(file_error)?;
        let read = &self.parts.read;
        read.set(read.get() + PAGE as u64);
        self.parts.count_read(0);
        Ok(())
    }
}

impl Parts {
    #[inline]
    pub(crate) fn count_read(&self, _kind: usize) {
        #[cfg(any(test, feature = "observe"))]
        {
            let mut counts = self.counts.get();
            counts.reads[_kind] += 1;
            self.counts.set(counts);
        }
    }

    /// A table's sums, from its root page alone.
    pub(crate) fn root_sums(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        root: Ref,
    ) -> Result<Sums, Refusal> {
        let io = PageIo {
            parts: self,
            files,
            out: None,
        };
        let mut table = Table::new(io);
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::OpenReadsLeaves {
            table.parts(root)?;
        }
        table.sums(root)
    }

    /// Run `at`'s parts in key order, read from its table once and held after.
    pub(crate) fn load(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        at: usize,
    ) -> Result<Rc<Vec<Part>>, Refusal> {
        let run = &self.list[at];
        if let Some(parts) = &*run.held.borrow() {
            return Ok(parts.clone());
        }
        let io = PageIo {
            parts: self,
            files,
            out: None,
        };
        let parts = Rc::new(Table::new(io).parts(run.root)?);
        *run.held.borrow_mut() = Some(parts.clone());
        Ok(parts)
    }

    /// The part of run `at` whose interval holds `key`.
    fn find(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        at: usize,
        key: &[u8],
    ) -> Result<Option<Part>, Refusal> {
        if let Some(parts) = &*self.list[at].held.borrow() {
            return Ok(search(parts, key, self.next_at_boundary()).cloned());
        }
        let io = PageIo {
            parts: self,
            files,
            out: None,
        };
        let mut table = Table::new(io);
        table.lookup(self.list[at].root, key)
    }

    /// How far up a part's pages are read: a part's leaf entries carry their blocks' sums.
    fn lift(&self) -> usize {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::UncheckedBlocks {
            return 2 * crate::run::LIFT;
        }
        crate::run::LIFT
    }

    fn next_at_boundary(&self) -> bool {
        #[cfg(any(test, feature = "observe"))]
        return self.seed == super::Seed::NextAtBoundary;
        #[cfg(not(any(test, feature = "observe")))]
        false
    }

    /// The part as format 1's run, opened once and kept among the last few opened.
    pub(crate) fn open(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        part: &Part,
    ) -> Result<Rc<Image>, Refusal> {
        self.open_from(files, part, None)
    }

    fn open_from(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        part: &Part,
        resident: Option<&[u8]>,
    ) -> Result<Rc<Image>, Refusal> {
        let place = (part.file, part.offset);
        if let Some(run) = self.opened.borrow().get(&place) {
            return Ok(run.clone());
        }
        self.count_read(1);
        self.check(files, part.file, Some(false))?;
        let mut window = window(files, part, &self.read);
        window.resident = resident;
        let file = crate::run::File {
            number: part.file,
            length: part.length.into(),
            checksum: part.checksum,
        };
        let run = Rc::new(Image::open(
            &mut window,
            file,
            (Ok(u64::MAX), false, self.lift()),
            PART_CACHE,
            #[cfg(test)]
            Defect::None,
        )?);
        let mut opened = self.opened.borrow_mut();
        if opened.len() >= OPENED {
            opened.clear();
        }
        opened.insert(place, run.clone());
        Ok(run)
    }

    /// Forgets parts and pages that no listed run names, once a job has published.
    pub(crate) fn forget(&mut self, gone: &[(u32, u64)]) {
        let mut opened = self.opened.borrow_mut();
        for place in gone {
            opened.remove(place);
        }
    }

    pub(crate) fn get(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        key: &[u8],
    ) -> Result<Option<Value>, Refusal> {
        for at in 0..self.list.len() {
            let Some(part) = self.find(files, at, key)? else {
                continue;
            };
            let run = self.open(files, &part)?;
            let mut requests = [(key, 0)];
            let mut answer = [None];
            run.points(
                &mut window(files, &part, &self.read),
                &mut requests,
                &mut answer,
                Some(self.wide.clone()),
                #[cfg(test)]
                Defect::None,
            )?;
            let [answer] = answer;
            match requests[0].1 {
                HELD => return Ok(answer),
                POINTED => {
                    let pointer = answer.ok_or_else(|| damage("a pointer is missing"))?;
                    return self.value(files, &pointer).map(Some);
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Answers unresolved requests in key order, newest run first.
    pub(crate) fn points(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        requests: &mut Vec<(&[u8], usize)>,
        answers: &mut [Option<Value>],
    ) -> Result<(), Refusal> {
        for run in &self.list {
            if requests.is_empty() {
                break;
            }
            let mut point = |files: &mut _, part: &Part, group: &mut [(&[u8], usize)]| {
                let image = self.open(files, part)?;
                image.points(
                    &mut window(files, part, &self.read),
                    group,
                    answers,
                    Some(self.wide.clone()),
                    #[cfg(test)]
                    Defect::None,
                )
            };
            if let Some(parts) = &*run.held.borrow() {
                groups(parts, requests, |part, group| point(files, part, group))?;
            } else {
                let io = PageIo {
                    parts: self,
                    files,
                    out: None,
                };
                Table::new(io).groups(run.root, requests, &mut |io, part, group| {
                    point(io.files, part, group)
                })?;
            }
            // A key a part held as a pointer is answered by the value it names.
            for request in requests.iter_mut() {
                if request.1 != HELD && request.1 > HELD / 2 {
                    let position = POINTED - request.1;
                    let pointer = answers[position].take();
                    let pointer = pointer.ok_or_else(|| damage("a pointer is missing"))?;
                    answers[position] = Some(self.value(files, &pointer)?);
                    request.1 = HELD;
                }
            }
            requests.retain(|&(_, position)| position != HELD);
        }
        Ok(())
    }

    /// Steps through older runs without repeating a filter already checked for this key.
    pub(crate) fn may_hold(
        &self,
        files: &mut (impl FileLayer + super::RunFiles),
        at: &mut usize,
        key: &[u8],
    ) -> Result<Option<bool>, Refusal> {
        while *at < self.list.len() {
            let Some(part) = self.find(files, *at, key)? else {
                *at += 1;
                continue;
            };
            if !self.opened.borrow().contains_key(&(part.file, part.offset))
                && !self.admits_read(Image::open_read_bound() + self.header_read(part.file))
            {
                return Ok(None);
            }
            let run = self.open(files, &part)?;
            if !self.admits_read(run.index_read_bound()) {
                return Ok(None);
            }
            let mut path = crate::run::Path::default();
            if run.may_hold(
                &mut window(files, &part, &self.read),
                &mut path,
                key,
                #[cfg(test)]
                Defect::None,
            )? {
                return Ok(Some(true));
            }
            *at += 1;
        }
        Ok(Some(false))
    }

    pub(crate) fn range(
        &self,
        files: &RefCell<impl FileLayer + super::RunFiles>,
        memory: [&Rows; 2],
        mut range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        if !range.has_entries()? {
            return Ok(());
        }
        let bounds = (range.lo, range.hi);
        let mut sources: Vec<_> = self
            .list
            .iter()
            .map(|run| Chain::for_run(run, bounds, range.reverse))
            .collect();
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::EagerRangeTable {
            let mut files = files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
            for (at, source) in sources.iter_mut().enumerate() {
                let parts = self.load(&mut *files, at)?;
                *source = Chain::new(parts, bounds, range.reverse, true, 0);
            }
        }
        let mut live = edits(memory[0], range).peekable();
        let mut frozen = edits(memory[1], range).peekable();
        while range.limit > 0 {
            {
                let mut files = files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
                for chain in &mut sources {
                    chain.fill(self, &mut *files, bounds)?;
                }
            }
            let mut entries = [None; 2 + FORMAT_RUNS];
            (entries[0], entries[1]) = (live.peek().copied(), frozen.peek().copied());
            for (entry, chain) in entries[2..].iter_mut().zip(&sources) {
                *entry = chain.entry();
            }
            #[cfg(any(test, feature = "observe"))]
            let row_local;
            #[cfg(any(test, feature = "observe"))]
            let entries = if self.seed == super::Seed::RowLocalCandidates {
                row_local = entries.to_vec();
                &row_local[..]
            } else {
                &entries
            };
            let (mut winner, mut same, mut won) = (None::<(&[u8], Option<&[u8]>)>, 0u64, 0);
            for (at, entry) in entries.iter().enumerate() {
                let Some((key, _)) = entry else { continue };
                let ordering = winner.map_or(Ordering::Less, |(selected, _)| {
                    if range.reverse {
                        selected.cmp(key)
                    } else {
                        key.cmp(&selected)
                    }
                });
                match ordering {
                    Ordering::Less => (winner, same, won) = (*entry, 1 << at, at),
                    Ordering::Equal => same |= 1 << at,
                    Ordering::Greater => {}
                }
            }
            let Some((key, value)) = winner else { break };
            if let Some(value) = value {
                // A row of a part that holds a pointer returns the value it names.
                let named;
                let value = match won.checked_sub(2).is_some_and(|at| sources[at].pointer()) {
                    true => {
                        let mut files = files.try_borrow_mut().map_err(|_| Refusal::Busy)?;
                        named = self.value(&mut *files, value)?;
                        &named[..]
                    }
                    false => value,
                };
                if !visit(key, value) {
                    break;
                }
                range.limit -= 1;
            }
            if same & 1 != 0 {
                live.next();
            }
            if same & 2 != 0 {
                frozen.next();
            }
            for (at, chain) in sources.iter_mut().enumerate() {
                if same >> (at + 2) & 1 != 0 {
                    chain.advance();
                }
            }
        }
        Ok(())
    }
}

/// The part of a list whose interval holds `key`.
pub(crate) fn search<'p>(
    parts: &'p [Part],
    key: &[u8],
    next_at_boundary: bool,
) -> Option<&'p Part> {
    let below = if next_at_boundary {
        parts.partition_point(|p| p.first.as_slice() < key)
    } else {
        parts.partition_point(|p| p.first.as_slice() <= key)
    };
    let part = below.checked_sub(1).map(|at| &parts[at]);
    part.filter(|p| key <= p.last.as_slice())
}

/// `bounds` within `part`'s listed interval.
fn clamp<'k>(
    (lo, hi): (Bound<&'k [u8]>, Bound<&'k [u8]>),
    part: &'k Part,
) -> (Bound<&'k [u8]>, Bound<&'k [u8]>) {
    let lo = match lo {
        Bound::Included(key) | Bound::Excluded(key) if key >= part.first.as_slice() => lo,
        _ => Bound::Included(part.first.as_slice()),
    };
    let hi = match hi {
        Bound::Included(key) | Bound::Excluded(key) if key <= part.last.as_slice() => hi,
        _ => Bound::Included(part.last.as_slice()),
    };
    (lo, hi)
}

/// Whether `key` lies below the lower bound `lo`.
fn below(lo: Bound<&[u8]>, key: &[u8]) -> bool {
    match lo {
        Bound::Included(lo) => key < lo,
        Bound::Excluded(lo) => key <= lo,
        Bound::Unbounded => false,
    }
}

pub(crate) fn window<'a, F>(files: &'a mut F, part: &Part, read: &'a Cell<u64>) -> Window<'a, F> {
    Window {
        files,
        file: part.file,
        offset: part.offset,
        length: part.length.into(),
        read,
        resident: None,
    }
}

enum Source {
    Listed(Rc<Vec<Part>>, usize),
    Table(Walk),
}

/// A walk over the entries of a run's parts in key order, either way, within bounds.
pub(crate) struct Chain {
    source: Source,
    reverse: bool,
    cached: bool,
    most: usize,
    open: Option<(Rc<Image>, Part, Cursor)>,
    ended: bool,
    positioned: bool,
    resident: Vec<u8>,
}

impl Chain {
    pub(crate) fn new(
        parts: Rc<Vec<Part>>,
        (lo, hi): (Bound<&[u8]>, Bound<&[u8]>),
        reverse: bool,
        cached: bool,
        most: usize,
    ) -> Self {
        let next = starting_part(&parts, if reverse { hi } else { lo }, reverse);
        Self::with_source(Source::Listed(parts, next), reverse, cached, most)
    }

    fn for_run(run: &Run, bounds: (Bound<&[u8]>, Bound<&[u8]>), reverse: bool) -> Self {
        if let Some(parts) = &*run.held.borrow() {
            return Self::new(parts.clone(), bounds, reverse, true, 0);
        }
        Self::with_source(Source::Table(Walk::new(run.root)), reverse, true, 0)
    }

    fn with_source(source: Source, reverse: bool, cached: bool, most: usize) -> Self {
        Self {
            source,
            reverse,
            cached,
            most,
            open: None,
            ended: false,
            positioned: false,
            resident: Vec::new(),
        }
    }

    /// A walk over the given parts whole, forward, for a job.
    pub(crate) fn whole(parts: Vec<Part>, most: usize) -> Self {
        let unbounded = (Bound::Unbounded, Bound::Unbounded);
        Self::new(Rc::new(parts), unbounded, false, false, most)
    }

    fn next_part(
        &mut self,
        parts: &Parts,
        files: &mut (impl FileLayer + super::RunFiles),
        bounds: (Bound<&[u8]>, Bound<&[u8]>),
    ) -> Result<Option<Part>, Refusal> {
        match &mut self.source {
            Source::Listed(parts, next) => {
                let at = if self.reverse {
                    parts.len().checked_sub(*next + 1)
                } else {
                    Some(*next)
                };
                *next += 1;
                Ok(at.and_then(|at| parts.get(at)).cloned())
            }
            Source::Table(walk) => walk.next(
                &mut PageIo {
                    parts,
                    files,
                    out: None,
                },
                if self.reverse { bounds.1 } else { bounds.0 },
                self.reverse,
            ),
        }
    }

    /// Loads the next entry within the bounds, opening parts as the walk reaches them.
    pub(crate) fn fill(
        &mut self,
        parts: &Parts,
        files: &mut (impl FileLayer + super::RunFiles),
        bounds: (Bound<&[u8]>, Bound<&[u8]>),
    ) -> Result<(), Refusal> {
        self.fill_from(parts, files, bounds, false).map(|_| ())
    }

    pub(crate) fn fill_job(
        &mut self,
        parts: &Parts,
        files: &mut (impl FileLayer + super::RunFiles),
        bounds: (Bound<&[u8]>, Bound<&[u8]>),
    ) -> Result<bool, Refusal> {
        self.fill_from(parts, files, bounds, true)
    }

    fn fill_from(
        &mut self,
        parts: &Parts,
        files: &mut (impl FileLayer + super::RunFiles),
        bounds: (Bound<&[u8]>, Bound<&[u8]>),
        bounded: bool,
    ) -> Result<bool, Refusal> {
        while !self.ended {
            if self.open.is_none() {
                let Some(part) = self.next_part(parts, files, bounds)? else {
                    self.ended = true;
                    break;
                };
                let outside = if self.reverse {
                    match bounds.0 {
                        Bound::Included(key) => part.last.as_slice() < key,
                        Bound::Excluded(key) => part.last.as_slice() <= key,
                        Bound::Unbounded => false,
                    }
                } else {
                    match bounds.1 {
                        Bound::Included(key) => part.first.as_slice() > key,
                        Bound::Excluded(key) => part.first.as_slice() >= key,
                        Bound::Unbounded => false,
                    }
                };
                if outside {
                    self.ended = true;
                    break;
                }
                if bounded
                    && !parts
                        .opened
                        .borrow()
                        .contains_key(&(part.file, part.offset))
                    && !parts.admits_read(Image::open_read_bound() + parts.header_read(part.file))
                {
                    let Source::Listed(_, next) = &mut self.source else {
                        unreachable!("a maintenance cursor follows a part list");
                    };
                    *next -= 1;
                    return Ok(false);
                }
                let resident = if bounded && u64::from(part.length) > super::budget::READ_BYTES {
                    if !parts.read_chunk(
                        files,
                        (part.file, part.offset, u64::from(part.length)),
                        &mut self.resident,
                        false,
                    )? {
                        let Source::Listed(_, next) = &mut self.source else {
                            unreachable!("a maintenance cursor follows a part list");
                        };
                        *next -= 1;
                        return Ok(false);
                    }
                    Some(&self.resident[..])
                } else {
                    None
                };
                let run = parts.open_from(files, &part, resident)?;
                let wide = Some(parts.wide.clone());
                let cursor =
                    Cursor::new(self.reverse, self.cached, [wide.clone(), wide], self.most);
                self.open = Some((run, part, cursor));
            }
            let (run, part, cursor) = self.open.as_mut().expect("an open part");
            // A part is read within its listed interval: a merge in progress narrows a
            // part whose lower rows its output already holds.
            let within = clamp(bounds, part);
            if cursor.lacks() {
                let mut window = window(files, part, &parts.read);
                window.resident = (!self.resident.is_empty()).then_some(&self.resident[..]);
                if bounded && window.resident.is_none() {
                    if !cursor.load_forward(
                        run,
                        &mut window,
                        within,
                        &mut self.positioned,
                        || parts.read_room(),
                    )? {
                        parts.read_stalled.set(true);
                        return Ok(false);
                    }
                } else {
                    cursor.load(
                        run,
                        &mut window,
                        within,
                        #[cfg(test)]
                        Defect::None,
                    )?;
                }
                continue;
            }
            match cursor.entry() {
                Some((key, _)) if within.contains(&key) => break,
                Some((key, _)) if self.reverse != below(within.0, key) => cursor.advance(),
                _ => {
                    self.open = None;
                    self.resident.clear();
                }
            }
        }
        Ok(true)
    }

    pub(crate) fn entry(&self) -> Option<(&[u8], Option<&[u8]>)> {
        self.open.as_ref().and_then(|(_, _, cursor)| cursor.entry())
    }

    /// Seeded: the part a forward walk over listed parts is in is opened again at its
    /// next fill and read from its start.
    #[cfg(any(test, feature = "observe"))]
    pub(crate) fn reopen(&mut self) {
        if let (Source::Listed(_, next), Some(_), false) =
            (&mut self.source, &self.open, self.reverse)
        {
            (*next, self.open) = (*next - 1, None);
            self.positioned = false;
            self.resident.clear();
        }
    }

    /// Whether the entry the walk is on holds a pointer.
    pub(crate) fn pointer(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|(_, _, cursor)| cursor.pointer())
    }

    /// The key-checksum of the entry the walk is on.
    pub(crate) fn hash(&self) -> Option<u32> {
        self.open.as_ref().and_then(|(_, _, cursor)| cursor.hash())
    }

    pub(crate) fn advance(&mut self) {
        if let Some((_, _, cursor)) = &mut self.open {
            cursor.advance();
        }
    }
}

pub(crate) type PartRow = (Vec<u8>, Option<Vec<u8>>, Option<u32>, bool);

/// Holds one part's rows while a bounded read goes on across calls.
pub(crate) struct RowsOfPart {
    chain: Chain,
    rows: Vec<PartRow>,
}

impl RowsOfPart {
    pub(crate) fn new(part: &Part, window: usize) -> Self {
        Self {
            chain: Chain::whole(vec![part.clone()], window),
            rows: Vec::new(),
        }
    }

    pub(crate) fn read(
        &mut self,
        parts: &Parts,
        files: &mut (impl FileLayer + super::RunFiles),
        lower: Bound<&[u8]>,
    ) -> Result<Option<Vec<PartRow>>, Refusal> {
        loop {
            if !self
                .chain
                .fill_job(parts, files, (lower, Bound::Unbounded))?
            {
                return Ok(None);
            }
            let Some((key, value)) = self.chain.entry() else {
                return Ok(Some(std::mem::take(&mut self.rows)));
            };
            self.rows.push((
                key.to_vec(),
                value.map(<[u8]>::to_vec),
                self.chain.hash(),
                self.chain.pointer(),
            ));
            self.chain.advance();
        }
    }
}

fn edits<'a>(
    rows: &'a Rows,
    range: Range<'a>,
) -> impl Iterator<Item = (&'a [u8], Option<&'a [u8]>)> {
    let mut iter = rows.range(range.lo, range.hi);
    std::iter::from_fn(move || {
        if range.reverse {
            iter.next_back()
        } else {
            iter.next()
        }
    })
}

impl Run {
    pub(crate) fn new(root: Ref, sums: Sums, parts: Option<Vec<Part>>) -> Self {
        Self {
            held: std::cell::RefCell::new(parts.map(Rc::new)),
            root,
            sums,
            adjacent: std::cell::Cell::new(sums.stretch.min(sums.deletes)),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/native_parts/cache.rs"]
mod cache_tests;
