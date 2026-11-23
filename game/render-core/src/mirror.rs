//! What a GPU buffer holds, kept on the CPU: fixed-size elements, and the runs of
//! them written since the last upload. A report reads the same bytes a shader does,
//! and a rebuilt device is given them whole.

/// Runs of elements written and not yet uploaded.
#[derive(Clone, Default)]
struct Dirty {
    runs: Vec<(u32, u32)>,
    sort: exact_game_core::data::SortScratch,
}

impl Dirty {
    /// Marks the elements `start..end`.
    fn mark(&mut self, start: u32, end: u32) {
        if start >= end {
            return;
        }
        match self.runs.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => self.runs.push((start, end)),
        }
        // A renderer that syncs and draws no frame keeps merging, so the list is
        // bounded by the elements there are and not by the syncs there were.
        if self.runs.len() >= 4096 {
            self.merge();
        }
    }

    fn merge(&mut self) {
        exact_game_core::data::shared_sort_by_with(&mut self.runs, &mut self.sort, Ord::cmp);
        self.runs.dedup_by(|next, previous| {
            if next.0 > previous.1 {
                return false;
            }
            previous.1 = previous.1.max(next.1);
            true
        });
    }

    /// The runs marked, in order, none overlapping. Nothing is marked afterwards.
    fn take(&mut self) -> Vec<(u32, u32)> {
        self.merge();
        let runs = self.runs.clone();
        self.runs.clear();
        runs
    }
}

/// The elements of one buffer.
#[derive(Clone)]
pub(crate) struct Mirror {
    bytes: Vec<u8>,
    /// What an element holds before it is first written.
    fill: Vec<u8>,
    dirty: Dirty,
}

impl Mirror {
    /// A buffer of elements that each start as `fill`.
    pub fn new(fill: &[u8]) -> Mirror {
        assert!(
            !fill.is_empty() && fill.len().is_multiple_of(4),
            "an element is a positive multiple of four bytes"
        );
        Mirror {
            bytes: Vec::new(),
            fill: fill.to_vec(),
            dirty: Dirty::default(),
        }
    }

    /// A buffer that holds `bytes`, elements of `stride` bytes, all marked.
    pub fn of(stride: usize, bytes: Vec<u8>) -> Mirror {
        let mut mirror = Mirror::new(&vec![0; stride]);
        mirror.bytes = bytes;
        mirror.mark_all();
        mirror
    }

    /// Makes the buffer at least `len` elements long. The new ones hold the fill
    /// and are not marked: nothing reads an element before it is written.
    pub fn reserve(&mut self, len: u32) {
        while self.len() < len {
            self.bytes.extend_from_slice(&self.fill);
        }
    }

    /// The bytes of one element.
    pub fn stride(&self) -> usize {
        self.fill.len()
    }

    /// How many elements there are.
    pub fn len(&self) -> u32 {
        (self.bytes.len() / self.stride()) as u32
    }

    /// Writes an element and marks it. Elements below it that were never written
    /// are filled, and marked too. Returns the bytes marked.
    pub fn set(&mut self, index: u32, element: &[u8]) -> u64 {
        assert_eq!(element.len(), self.stride(), "an element of another size");
        let (stride, before) = (self.stride(), self.len());
        while self.len() <= index {
            self.bytes.extend_from_slice(&self.fill);
        }
        let at = index as usize * stride;
        self.bytes[at..at + stride].copy_from_slice(element);
        let (start, end) = (before.min(index), index + 1);
        self.dirty.mark(start, end);
        (end - start) as u64 * stride as u64
    }

    /// An element, or the fill when it was never written.
    pub fn get(&self, index: u32) -> &[u8] {
        let at = index as usize * self.stride();
        self.bytes.get(at..at + self.stride()).unwrap_or(&self.fill)
    }

    /// The bytes of the elements `start..end`.
    pub fn bytes(&self, start: u32, end: u32) -> &[u8] {
        &self.bytes[start as usize * self.stride()..end as usize * self.stride()]
    }

    /// Drops the elements from `len` up.
    pub fn truncate(&mut self, len: u32) {
        self.bytes.truncate(len as usize * self.stride());
    }

    /// The runs to upload, in order, none overlapping and none past the last
    /// element. Nothing is marked afterwards.
    pub fn take(&mut self) -> Vec<(u32, u32)> {
        let len = self.len();
        let runs = self.dirty.take().into_iter();
        let runs = runs.map(|(start, end)| (start, end.min(len)));
        runs.filter(|(start, end)| start < end).collect()
    }

    /// Marks every element, for a buffer that was made again.
    pub fn mark_all(&mut self) {
        self.dirty = Dirty::default();
        self.dirty.mark(0, self.len());
    }
}

/// The capacity, in elements, of a buffer that must hold `needed`: a power of two,
/// so a buffer that grows is made again a logarithmic number of times.
pub(crate) fn capacity(needed: u32) -> u32 {
    needed.max(64).next_power_of_two()
}
