//! Dense page slices resolve the directory once per page.
use super::*;
impl<T: Data + Copy + 'static> PagedVec<T> {
    /// Reads from `start` to the page's end. Refuses a sparse span; absent starts return none.
    pub fn read_page(&self, start: u32) -> Option<&[T]> {
        if start >= self.len {
            return None;
        }
        let end = self.len.min(
            (u64::from(start) / self.kind.rows as u64 + 1)
                .saturating_mul(self.kind.rows as u64)
                .min(u64::from(u32::MAX)) as u32,
        );
        let table = self.leaf(start).table.as_ref().unwrap();
        let row = start as usize % self.kind.rows;
        if !table.has(row as u32) {
            return None;
        }
        let len = (end - start) as usize;
        // SAFETY: the table retains this allocated page; presence words are initialized.
        let mask = unsafe { Kind::mask(table.slot(0).ptr) };
        for (word, mask) in mask
            .iter()
            .enumerate()
            .take((row + len - 1) / 64 + 1)
            .skip(row / 64)
        {
            let low = row.saturating_sub(word * 64);
            let high = (row + len - word * 64).min(64);
            let wanted = (u64::MAX << low) & (u64::MAX >> (64 - high));
            assert!(
                mask.get() & wanted == wanted,
                "read a dense page span; use indexed reads for sparse rows"
            );
        }
        // SAFETY: every row in the span is present, in this allocation of T under an immutable borrow.
        Some(unsafe {
            std::slice::from_raw_parts(table.kind.row(table.slot(0).ptr, row).cast(), len)
        })
    }
    /// Lends a dense span to the page's end. The first write copies and marks that span once.
    pub fn write_page(&mut self, start: u32) -> Option<PagedPage<'_, T>> {
        let len = self.read_page(start)?.len();
        Some(PagedPage {
            values: self,
            start,
            len,
            ptr: None,
        })
    }
}
/// A dense page span; retaining it excludes structural changes and other writers.
pub struct PagedPage<'a, T: Data + Copy + 'static> {
    values: &'a mut PagedVec<T>,
    start: u32,
    len: usize,
    ptr: Option<*mut T>,
}
impl<T: Data + Copy + 'static> Deref for PagedPage<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.values.read_page(self.start).unwrap()
    }
}
impl<T: Data + Copy + 'static> DerefMut for PagedPage<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        let ptr = *self.ptr.get_or_insert_with(|| {
            #[cfg(debug_assertions)]
            let row = self.start as usize % self.values.kind.rows;
            let (ptr, _leaf) = self.values.prepare(self.start);
            #[cfg(debug_assertions)]
            {
                let serial = _leaf.marks[row];
                _leaf.marks[row..row + self.len].fill(serial);
            }
            ptr
        });
        // SAFETY: this guard exclusively holds the vector, prepare owns the page, and construction checked the whole span's presence.
        unsafe { std::slice::from_raw_parts_mut(ptr, self.len) }
    }
}
