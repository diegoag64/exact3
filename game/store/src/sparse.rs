//! Sparse entity-indexed storage with empty-page reclamation.

// The entity index selects three directory entries and one 512-row page slot.
// Directories and row pages exist only along indexes that have held a scope.
#[derive(Clone)]
struct Page<T> {
    rows: [Option<T>; 512],
    live: u16,
}
type Pages<T> = [Option<Box<Page<T>>>; 256];
type Branches<T> = [Option<Box<Pages<T>>>; 256];
#[derive(Clone)]
pub struct Sparse<T> {
    roots: Vec<Option<Box<Branches<T>>>>,
    pub pages: Vec<u32>,
    inactive: Vec<u32>,
}
impl<T> Sparse<T> {
    pub fn get(&self, index: u32) -> Option<&T> {
        let i = index as usize;
        self.roots.get(i >> 25)?.as_ref()?[i >> 17 & 255].as_ref()?[i >> 9 & 255]
            .as_ref()?
            .rows[i & 511]
            .as_ref()
    }
    pub fn entry(&mut self, index: u32) -> &mut Option<T> {
        let index = index as usize;
        let (a, b, c, d) = (
            index >> 25,
            index >> 17 & 255,
            index >> 9 & 255,
            index & 511,
        );
        if self.roots.len() <= a {
            self.roots.resize_with(a + 1, || None);
        }
        let branch = self.roots[a].get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)));
        let pages = branch[b].get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)));
        if pages[c].as_ref().is_none_or(|page| page.live == 0) {
            let id = (index / 512) as u32;
            if let Some(at) = self.inactive.iter().position(|p| *p == id) {
                self.inactive.swap_remove(at);
            }
            self.pages.push(id);
        }
        let page = pages[c].get_or_insert_with(|| {
            Box::new(Page {
                rows: std::array::from_fn(|_| None),
                live: 0,
            })
        });
        &mut page.rows[d]
    }
    pub fn reserve_removals(&mut self, count: usize) {
        self.inactive.reserve(count);
    }
    pub fn resize(&mut self, index: u32, added: bool, removed: bool) {
        let i = index as usize;
        let branch = self.roots[i >> 25].as_mut().unwrap();
        let pages = branch[i >> 17 & 255].as_mut().unwrap();
        let page = pages[i >> 9 & 255].as_mut().unwrap();
        page.live = page.live + u16::from(added) - u16::from(removed);
        if page.live != 0 {
            return;
        }
        self.pages.retain(|page| *page != index / 512);
        self.inactive.push(index / 512);
    }
    /// Keeps at most `limit` empty pages as a reserve; visits no live slots.
    pub fn compact(&mut self, limit: usize) -> usize {
        while self.inactive.len() > limit {
            let i = self.inactive.pop().unwrap() as usize * 512;
            let branch = self.roots[i >> 25].as_mut().unwrap();
            let pages = branch[i >> 17 & 255].as_mut().unwrap();
            pages[i >> 9 & 255] = None;
            if pages.iter().all(Option::is_none) {
                branch[i >> 17 & 255] = None;
            }
            if branch.iter().all(Option::is_none) {
                self.roots[i >> 25] = None;
            }
        }
        for list in [&mut self.pages, &mut self.inactive] {
            if list.capacity() > 4 * (list.len() + limit) {
                list.shrink_to_fit();
            }
        }
        limit - self.inactive.len()
    }
}

impl<T> Default for Sparse<T> {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            pages: Vec::new(),
            inactive: Vec::new(),
        }
    }
}
impl<T> Sparse<T> {
    /// Bytes retained by directories and pages, excluding allocations inside T.
    #[cfg(debug_assertions)]
    pub fn retained_bytes(&self) -> usize {
        let mut bytes = self.roots.capacity() * std::mem::size_of::<Option<Box<Branches<T>>>>()
            + (self.pages.capacity() + self.inactive.capacity()) * std::mem::size_of::<u32>();
        for branch in self.roots.iter().flatten() {
            bytes += std::mem::size_of::<Branches<T>>();
            for pages in branch.iter().flatten() {
                bytes += std::mem::size_of::<Pages<T>>();
                bytes += pages.iter().flatten().count() * std::mem::size_of::<Page<T>>();
            }
        }
        bytes
    }
}
