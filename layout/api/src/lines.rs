//! Immutable inline output. Positions are relative to the containing fragment.
use crate::*;
use std::{
    hash::{Hash, Hasher},
    ops::Range,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LineRecord {
    pub bytes: Range<usize>,
    pub source: Range<usize>,
    pub origin: LayoutPoint,
    pub height: LayoutUnit,
    /// The baseline relative to this line's top.
    pub baseline: LayoutUnit,
    pub used: LayoutUnit,
    pub forced: bool,
    pub glyphs: Vec<LineGlyph>,
    pub text_ranges: Vec<LineTextRange>,
    pub selection_extension: Option<LineSelectionExtension>,
    /// Scrollable inline start and end in fragment coordinates.
    pub inline_extent: [LayoutUnit; 2],
    pub atomics: Vec<LineAtomic>,
}

impl LineRecord {
    pub fn bounds(&self) -> LayoutRect {
        LayoutRect {
            x: self.origin.x,
            y: self.origin.y,
            width: self.used,
            height: self.height,
        }
    }
}

/// The end of a complete text fragment can extend past its last character's
/// caret. The signed advance extends the fragment toward its visual edge.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineSelectionExtension {
    pub source: Range<usize>,
    pub advance: LayoutUnit,
}

/// The selection interval of a source character with no painted glyph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineTextRange {
    pub character: char,
    pub source: Range<usize>,
    /// Inline start and placed baseline.
    pub position: LayoutPoint,
    pub width: LayoutUnit,
}

#[derive(Clone, Debug)]
pub struct LineGlyph {
    pub glyph: Glyph,
    pub face: u32,
    pub source: Range<usize>,
    pub position: LayoutPoint,
}
impl LineGlyph {
    pub(crate) fn words(&self) -> [u32; 6] {
        [
            self.glyph.id,
            self.glyph.cluster,
            self.face,
            self.glyph.advance.to_bits(),
            self.glyph.x_offset.to_bits(),
            self.glyph.y_offset.to_bits(),
        ]
    }
}
impl PartialEq for LineGlyph {
    fn eq(&self, other: &Self) -> bool {
        self.words() == other.words()
            && self.source == other.source
            && self.position == other.position
    }
}
impl Eq for LineGlyph {}
impl Hash for LineGlyph {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.words().hash(hasher);
        self.source.hash(hasher);
        self.position.hash(hasher);
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineAtomic {
    pub node: NodeKey,
    pub source: Range<usize>,
    pub bounds: LayoutRect,
}

/// The hash a block's lines are interned under: each record's glyphs, then
/// its other fields, record by record, then their number. A producer adds
/// a line's glyphs as it writes them and the rest once the line is
/// complete, so publishing the block hashes no glyph or line again.
#[derive(Clone, Default)]
pub struct LinesHash {
    hasher: std::collections::hash_map::DefaultHasher,
    lines: usize,
    /// The glyphs of the next record already added.
    glyphs: usize,
}
impl LinesHash {
    pub fn of(records: &[LineRecord]) -> Self {
        let mut hash = Self::default();
        records.iter().for_each(|record| hash.add(record));
        hash
    }
    /// The glyphs of `record`, the next to be added, that are not yet:
    /// written glyphs do not change.
    pub fn add_glyphs(&mut self, record: &LineRecord) {
        for glyph in &record.glyphs[self.glyphs..] {
            glyph.hash(&mut self.hasher);
        }
        self.glyphs = record.glyphs.len();
    }
    /// The complete `record`.
    pub fn add(&mut self, record: &LineRecord) {
        self.add_glyphs(record);
        let LineRecord {
            bytes,
            source,
            origin,
            height,
            baseline,
            used,
            forced,
            glyphs,
            text_ranges,
            selection_extension,
            inline_extent,
            atomics,
        } = record;
        let h = &mut self.hasher;
        glyphs.len().hash(h);
        (bytes, source, origin, height, baseline, used, forced).hash(h);
        (text_ranges, selection_extension, inline_extent, atomics).hash(h);
        self.lines += 1;
        self.glyphs = 0;
    }
    /// The complete records added so far.
    pub fn lines(&self) -> usize {
        self.lines
    }
    pub fn is_empty(&self) -> bool {
        self.lines == 0 && self.glyphs == 0
    }
    pub fn finish(&self) -> u64 {
        let mut hasher = self.hasher.clone();
        hasher.write_usize(self.lines);
        hasher.finish()
    }
}

/// A lookup owns the offered lines while it compares the contents of matching
/// hash buckets. IDs increase, so a removed candidate can be skipped on resume.
pub struct LineIntern {
    records: Option<Vec<LineRecord>>,
    hash: u64,
    after: Option<LinesId>,
    candidate: Option<LinesId>,
    line: usize,
    field: usize,
}
impl LineIntern {
    pub fn new(records: Vec<LineRecord>, hash: &LinesHash) -> Self {
        debug_assert_eq!(hash.finish(), LinesHash::of(&records).finish());
        Self {
            records: Some(records),
            hash: hash.finish(),
            after: None,
            candidate: None,
            line: 0,
            field: 0,
        }
    }

    /// The offered lines of a lookup that has not stored them: before it ends, or when
    /// it found an equal list. Their owner releases them a line at a time.
    pub fn into_records(mut self) -> Option<Vec<LineRecord>> {
        self.records.take()
    }
    pub(crate) fn take_records(&mut self) -> Option<Vec<LineRecord>> {
        self.records.take()
    }

    fn compare(&mut self, other: &[LineRecord], left: &mut usize) -> Option<bool> {
        let records = self.records.as_deref().expect("finished line lookup");
        if other.len() != records.len() {
            return Some(false);
        }
        while self.line < records.len() && *left > 0 {
            let a = &records[self.line];
            let b = &other[self.line];
            let LineRecord {
                bytes,
                source,
                origin,
                height,
                baseline,
                used,
                forced,
                glyphs,
                text_ranges,
                selection_extension,
                inline_extent,
                atomics,
            } = a;
            let glyph_end = glyphs.len();
            let range_end = glyph_end + text_ranges.len();
            let last = range_end + atomics.len();
            let i = self.field;
            let same = if i == 0 {
                bytes == &b.bytes
                    && source == &b.source
                    && origin == &b.origin
                    && height == &b.height
                    && baseline == &b.baseline
                    && used == &b.used
                    && forced == &b.forced
                    && selection_extension == &b.selection_extension
                    && inline_extent == &b.inline_extent
                    && glyphs.len() == b.glyphs.len()
                    && text_ranges.len() == b.text_ranges.len()
                    && atomics.len() == b.atomics.len()
            } else if i <= glyph_end {
                glyphs[i - 1] == b.glyphs[i - 1]
            } else if i <= range_end {
                let idx = i - glyph_end - 1;
                text_ranges[idx] == b.text_ranges[idx]
            } else {
                let idx = i - range_end - 1;
                atomics[idx] == b.atomics[idx]
            };
            *left -= 1;
            if !same {
                return Some(false);
            }
            if i == last {
                self.line += 1;
                self.field = 0;
            } else {
                self.field += 1;
            }
        }
        (self.line == records.len()).then_some(true)
    }
}

/// An arena without an inline producer never constructs this table.
pub(crate) trait LineTable {
    fn poll(&mut self, lookup: &mut LineIntern, budget: &mut Budget) -> Option<LinesId>;
    fn records(&self, id: u32) -> Option<std::rc::Rc<Vec<LineRecord>>>;
    fn retain(&mut self, id: u32);
    /// The steps that free the list a line at a time, when this was its last reference
    /// and no reader holds the list still.
    fn release(&mut self, id: u32) -> Option<Box<dyn crate::fragment::Steps>>;
}

struct Entry {
    records: std::rc::Rc<Vec<LineRecord>>,
    hash: u64,
    references: usize,
}

#[derive(Default)]
pub(crate) struct InternedLines {
    next: u32,
    by_hash: std::collections::BTreeSet<(u64, LinesId)>,
    values: crate::pages::Pages<Entry>,
}
impl crate::pages::PageKey for LinesId {
    fn slot(&self) -> u128 {
        u128::from(self.0)
    }
}
impl LineTable for InternedLines {
    fn poll(&mut self, lookup: &mut LineIntern, budget: &mut Budget) -> Option<LinesId> {
        while budget.charge(1) {
            let mut left = 256;
            while left > 0 {
                if lookup.candidate.is_none() {
                    left -= 1;
                    let first = lookup.after.map_or(0, |id| id.0 + 1);
                    let hash = lookup.hash;
                    let range = (hash, LinesId(first))..=(hash, LinesId(u32::MAX));
                    let Some(&(_, id)) = self.by_hash.range(range).next() else {
                        let id = LinesId(self.next);
                        self.next = self.next.checked_add(1).expect("line table exhausted");
                        let records = lookup.records.take().expect("finished line lookup");
                        self.by_hash.insert((hash, id));
                        self.values.get_or_insert_with(id, || Entry {
                            records: std::rc::Rc::new(records),
                            hash,
                            references: 1,
                        });
                        return Some(id);
                    };
                    lookup.after = Some(id);
                    lookup.candidate = Some(id);
                    lookup.line = 0;
                    lookup.field = 0;
                }
                let id = lookup.candidate.unwrap();
                if let Some(entry) = self.values.get_mut(&id) {
                    match lookup.compare(&entry.records, &mut left) {
                        // The lookup keeps the equal list it offered.
                        Some(true) => {
                            entry.references += 1;
                            return Some(id);
                        }
                        Some(false) => (),
                        None => break,
                    }
                }
                lookup.candidate = None;
            }
        }
        None
    }
    fn records(&self, id: u32) -> Option<std::rc::Rc<Vec<LineRecord>>> {
        self.values
            .get(&LinesId(id))
            .map(|entry| entry.records.clone())
    }
    fn retain(&mut self, id: u32) {
        self.values
            .get_mut(&LinesId(id))
            .expect("unknown lines")
            .references += 1;
    }
    fn release(&mut self, id: u32) -> Option<Box<dyn crate::fragment::Steps>> {
        let id = LinesId(id);
        let entry = self.values.get_mut(&id).expect("unknown lines");
        entry.references -= 1;
        if entry.references != 0 {
            return None;
        }
        self.by_hash.remove(&(entry.hash, id));
        let records = self.values.remove(&id)?.records;
        // A reader that still holds the list frees it.
        let records = std::rc::Rc::try_unwrap(records).ok()?;
        crate::fragment::steps_of(records.into_iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suspended_comparison_survives_collisions_and_eviction() {
        fn lookup(last: bool) -> LineIntern {
            let mut records = vec![LineRecord::default(); 513];
            records.last_mut().unwrap().forced = last;
            let hash = LinesHash::of(&records);
            let mut lookup = LineIntern::new(records, &hash);
            lookup.hash = 1;
            lookup
        }
        fn finish(table: &mut InternedLines, lookup: &mut LineIntern) -> LinesId {
            loop {
                if let Some(id) = table.poll(lookup, &mut Budget::new(1)) {
                    return id;
                }
            }
        }
        let mut table = InternedLines::default();
        let first = finish(&mut table, &mut lookup(false));
        let mut different = lookup(true);
        assert!(table.poll(&mut different, &mut Budget::new(1)).is_none());
        let second = finish(&mut table, &mut different);
        assert_ne!(first, second);
        let mut equal = lookup(true);
        assert!(table.poll(&mut equal, &mut Budget::new(1)).is_none());
        table.release(first.0);
        assert_eq!(finish(&mut table, &mut equal), second);
        table.release(second.0);
        table.release(second.0);
        assert!(table.records(second.0).is_none());
    }
}
