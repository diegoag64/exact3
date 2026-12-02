use crate::fragment::Storage;
use crate::{FragmentId, LayoutPoint};
use std::{
    cell::{Cell, RefCell},
    hash::{Hash, Hasher},
    rc::{Rc, Weak},
};

pub const CHUNK_SIZE: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlacedChild {
    pub offset: LayoutPoint,
    pub fragment: FragmentId,
}
/// A shared group retains its edges once per arena. A list installed in a
/// second arena receives its own group for that arena's fragment ids.
pub(crate) struct Chunk {
    values: Box<[PlacedChild]>,
    arena: RefCell<Weak<RefCell<Storage>>>,
    owners: Cell<usize>,
}

impl Clone for Chunk {
    fn clone(&self) -> Self {
        Self::new(self.values.clone())
    }
}
impl std::fmt::Debug for Chunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.values.fmt(f)
    }
}
impl PartialEq for Chunk {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}
impl Eq for Chunk {}
impl Hash for Chunk {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.values.hash(state)
    }
}
impl std::ops::Deref for Chunk {
    type Target = [PlacedChild];
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}
impl Chunk {
    fn new(values: Box<[PlacedChild]>) -> Self {
        Self {
            values,
            arena: Default::default(),
            owners: Cell::new(0),
        }
    }
    fn foreign(&self, arena: &Rc<RefCell<Storage>>) -> bool {
        self.owners.get() != 0 && self.arena.borrow().as_ptr() != Rc::as_ptr(arena)
    }
    pub(crate) fn retain(&self, arena: &Rc<RefCell<Storage>>) -> bool {
        let first = self.owners.get() == 0;
        if first {
            *self.arena.borrow_mut() = Rc::downgrade(arena);
        }
        self.owners.set(self.owners.get() + 1);
        first
    }
    pub(crate) fn release(&self) -> bool {
        let n = self.owners.get() - 1;
        self.owners.set(n);
        n == 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ChildList {
    chunks: Chunks,
    len: usize,
}
/// A list's chunks. Only a list of more than one chunk holds a directory of them: a
/// leaf's fragment and a short row's allocate none. A list is built in the least of
/// these forms that holds it, so equal lists are equal here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
enum Chunks {
    #[default]
    Empty,
    One(Rc<Chunk>),
    Many(Rc<Vec<Rc<Chunk>>>),
}
impl Chunks {
    fn all(&self) -> &[Rc<Chunk>] {
        match self {
            Self::Empty => &[],
            Self::One(chunk) => std::slice::from_ref(chunk),
            Self::Many(chunks) => chunks,
        }
    }
}
impl FromIterator<PlacedChild> for ChildList {
    fn from_iter<T: IntoIterator<Item = PlacedChild>>(items: T) -> Self {
        let mut iter = items.into_iter().peekable();
        let mut chunk = || -> Option<Rc<Chunk>> {
            iter.peek()
                .is_some()
                .then(|| Rc::new(Chunk::new(iter.by_ref().take(CHUNK_SIZE).collect())))
        };
        let Some(first) = chunk() else {
            return Self::default();
        };
        let mut len = first.len();
        let Some(second) = chunk() else {
            return Self {
                chunks: Chunks::One(first),
                len,
            };
        };
        len += second.len();
        let mut directory = vec![first, second];
        while let Some(next) = chunk() {
            len += next.len();
            directory.push(next);
        }
        Self {
            chunks: Chunks::Many(Rc::new(directory)),
            len,
        }
    }
}
impl From<Vec<PlacedChild>> for ChildList {
    fn from(value: Vec<PlacedChild>) -> Self {
        value.into_iter().collect()
    }
}
impl ChildList {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn get(&self, idx: usize) -> Option<&PlacedChild> {
        self.chunks
            .all()
            .get(idx / CHUNK_SIZE)?
            .get(idx % CHUNK_SIZE)
    }
    pub fn iter(&self) -> impl Iterator<Item = &PlacedChild> {
        self.chunks.all().iter().flat_map(|c| c.iter())
    }
    pub fn chunk_ptr_eq(&self, other: &Self, chunk: usize) -> bool {
        self.chunks
            .all()
            .get(chunk)
            .zip(other.chunks.all().get(chunk))
            .is_some_and(|(a, b)| Rc::ptr_eq(a, b))
    }
    /// Keep complete chunks before the splice and rebuild its boundary chunk.
    pub fn with_suffix(&self, first: usize, suffix: Vec<PlacedChild>) -> Self {
        assert!(first <= self.len);
        let len = first + suffix.len();
        let whole = first / CHUNK_SIZE;
        let mut chunks = self.chunks.all()[..whole].to_vec();
        let boundary = self
            .chunks
            .all()
            .get(whole)
            .map_or(&[][..], |c| &c[..first % CHUNK_SIZE]);
        let rest: Self = boundary.iter().copied().chain(suffix).collect();
        chunks.extend(rest.chunks.all().iter().cloned());
        let chunks = match chunks.len() {
            0 => Chunks::Empty,
            1 => Chunks::One(chunks.pop().unwrap()),
            _ => Chunks::Many(Rc::new(chunks)),
        };
        Self { len, chunks }
    }
    pub fn replace(&self, idx: usize, item: PlacedChild) -> Self {
        self.with_updates([(idx, item)])
    }
    pub fn with_updates(&self, updates: impl IntoIterator<Item = (usize, PlacedChild)>) -> Self {
        let mut new = self.clone();
        for (idx, item) in updates {
            if new.get(idx) == Some(&item) {
                continue;
            }
            assert!(idx < self.len);
            let chunk = match &mut new.chunks {
                Chunks::Empty => unreachable!("an index under the length names a chunk"),
                Chunks::One(chunk) => chunk,
                Chunks::Many(chunks) => &mut Rc::make_mut(chunks)[idx / CHUNK_SIZE],
            };
            Rc::make_mut(chunk).values[idx % CHUNK_SIZE] = item;
        }
        new
    }
}

impl ChildList {
    pub(crate) fn bind(&mut self, arena: &Rc<RefCell<Storage>>) {
        if !self.chunks().any(|chunk| chunk.foreign(arena)) {
            return;
        }
        let chunks = match &mut self.chunks {
            Chunks::Empty => return,
            Chunks::One(chunk) => std::slice::from_mut(chunk),
            Chunks::Many(chunks) => Rc::make_mut(chunks).as_mut_slice(),
        };
        for chunk in chunks {
            if chunk.foreign(arena) {
                *chunk = Rc::new((**chunk).clone());
            }
        }
    }
    pub(crate) fn into_directory(self) -> Option<Vec<Rc<Chunk>>> {
        match self.chunks {
            Chunks::Empty => Some(vec![]),
            Chunks::One(chunk) => Some(vec![chunk]),
            Chunks::Many(chunks) => Rc::try_unwrap(chunks).ok(),
        }
    }
    pub(crate) fn chunks(&self) -> impl Iterator<Item = &Rc<Chunk>> {
        self.chunks.all().iter()
    }
    // When this cursor owns the directory, retire its chunk pointers incrementally too.
    pub(crate) fn take_last_chunk(&mut self) -> Option<Rc<Chunk>> {
        if self.len == 0 {
            return None;
        }
        let index = (self.len - 1) / CHUNK_SIZE;
        let chunk = match &mut self.chunks {
            Chunks::Empty => return None,
            Chunks::One(_) => match std::mem::take(&mut self.chunks) {
                Chunks::One(chunk) => chunk,
                _ => unreachable!(),
            },
            Chunks::Many(chunks) => match Rc::get_mut(chunks) {
                Some(dir) if dir.len() == index + 1 => dir.pop().unwrap(),
                _ => chunks[index].clone(),
            },
        };
        self.len -= chunk.len();
        Some(chunk)
    }
}
