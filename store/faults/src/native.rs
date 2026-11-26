//! Native file contents and directory entries have separate barriers.
use super::{disk::Op, Crash, Image};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Debug)]
pub enum NativeOp {
    /// A new, empty file; its name is durable only after its directory's sync.
    Create(u64, PathBuf),
    Write(u64, usize, Vec<u8>),
    /// A new length, which can persist without an earlier write.
    Truncate(u64, usize),
    Sync(u64),
    Rename(u64, PathBuf, PathBuf),
    Unlink(PathBuf),
    /// A directory made or removed, durable only after its parent's sync.
    Mkdir(PathBuf),
    Rmdir(PathBuf),
    Directory(PathBuf),
}

/// A directory's entry in `names`.
const FOLDER: u32 = u32::MAX;
const BOUND: usize = 256;
const SAMPLES: usize = 24;
const SECTOR: usize = 512;

#[derive(Default)]
pub struct NativeCut {
    numbers: BTreeMap<u64, u32>,
    stable: Image,
    writes: Vec<(u32, Op)>,
    names: BTreeMap<PathBuf, u32>,
    pending: Vec<(PathBuf, Option<u32>)>,
    owner: Option<Rc<[u8]>>,
}

impl NativeCut {
    fn fresh(&mut self) -> u32 {
        let n = self.stable.len() as u32;
        self.stable.insert(n, Rc::default());
        n
    }
    fn number(&mut self, inode: u64) -> u32 {
        match self.numbers.get(&inode) {
            Some(&n) => n,
            None => {
                let n = self.fresh();
                self.numbers.insert(inode, n);
                n
            }
        }
    }
    pub fn existing(&mut self, name: PathBuf, inode: u64, b: Vec<u8>) {
        let n = self.number(inode);
        self.stable.insert(n, Rc::new(b));
        self.names.insert(name, n);
    }
    pub fn folder(&mut self, name: PathBuf) {
        self.names.insert(name, FOLDER);
    }
    /// A unit a write allocates may hold these bytes, at the same offset, until the write
    /// itself is stable: a previous owner's data under ext4 `data=writeback` or f2fs.
    pub fn previous_owner(&mut self, bytes: Vec<u8>) {
        self.owner = Some(bytes.into());
    }
    pub fn step(&mut self, op: &NativeOp) {
        match op {
            NativeOp::Create(id, path) => {
                // A reused inode number is a new file that does not carry its old bytes.
                let n = self.fresh();
                self.numbers.insert(*id, n);
                self.pending.push((path.clone(), Some(n)));
            }
            NativeOp::Write(id, at, b) => {
                let n = self.number(*id);
                self.writes.push((n, Op::Write(*at, b.clone().into())));
            }
            NativeOp::Truncate(id, len) => {
                let n = self.number(*id);
                self.writes.push((n, Op::Resize(*len)));
            }
            NativeOp::Sync(id) => {
                let n = self.number(*id);
                let data = Rc::make_mut(self.stable.get_mut(&n).unwrap());
                self.writes.retain(|(f, w)| {
                    if *f != n {
                        return true;
                    }
                    w.apply(data, &vec![b'1'; w.units()]);
                    false
                });
            }
            NativeOp::Rename(id, from, to) => {
                let n = self.number(*id);
                self.pending
                    .extend([(from.clone(), None), (to.clone(), Some(n))]);
            }
            NativeOp::Unlink(name) | NativeOp::Rmdir(name) => {
                self.pending.push((name.clone(), None))
            }
            NativeOp::Mkdir(name) => self.pending.push((name.clone(), Some(FOLDER))),
            NativeOp::Directory(dir) => self.pending.retain(|(path, n)| {
                if path.parent() != Some(dir) {
                    return true;
                }
                match n {
                    Some(n) => {
                        self.names.insert(path.clone(), *n);
                    }
                    None => {
                        self.names.remove(path);
                    }
                }
                false
            }),
        }
    }
    /// Each pending write as the medium may hold it: whole, cut short inside a sector, or
    /// with its first sector old while the later ones landed.
    fn variants(&self) -> Vec<Vec<(u32, Op)>> {
        let mut out = vec![self.writes.clone()];
        for (i, (n, op)) in self.writes.iter().enumerate() {
            let Op::Write(at, b) = op else { continue };
            let after = (at / SECTOR + 1) * SECTOR - at;
            let parts = [
                (0, b.len() / 2),
                (0, b.len().saturating_sub(1)),
                (after, b.len()),
            ];
            for (from, to) in parts
                .into_iter()
                .filter(|(f, t)| f < t && (*f, *t) != (0, b.len()))
            {
                let mut ops = self.writes.clone();
                ops[i] = (*n, Op::Write(at + from, b[from..to].into()));
                out.push(ops);
            }
        }
        out
    }
    /// Before a successful sync, or after a failed one, any subset of pending writes and
    /// unsynced directory entries can have persisted. Each image names the files under
    /// `root` by their path from it, each present only while every directory above it is.
    pub fn images(&self, root: &Path, mut check: impl FnMut(BTreeMap<String, Vec<u8>>)) {
        let mut bases = vec![self.stable.clone()];
        if let Some(owner) = &self.owner {
            // A write's units are allocated, and the length recorded, before its data lands.
            let mut base = self.stable.clone();
            for (n, op) in &self.writes {
                let Op::Write(at, b) = op else { continue };
                let data = Rc::make_mut(base.get_mut(n).unwrap());
                let (start, end) = (data.len(), (at + b.len()).next_multiple_of(4096));
                if end > start {
                    data.extend((start..end).map(|i| owner.get(i).copied().unwrap_or(0)));
                }
            }
            bases.push(base);
        }
        let mut states = BTreeSet::new();
        for base in bases {
            for ops in self.variants() {
                let crash = Crash {
                    base: base.clone(),
                    ops,
                };
                states.extend(crash.states(0x1172, BOUND, SAMPLES).images.into_keys());
            }
        }
        let mut names = BTreeSet::from([self.names.clone()]);
        for (path, value) in &self.pending {
            let mut new = Vec::new();
            for old in &names {
                let mut map = old.clone();
                match value {
                    Some(n) => {
                        map.insert(path.clone(), *n);
                    }
                    None => {
                        map.remove(path);
                    }
                }
                new.push(map);
            }
            names.extend(new);
        }
        let tracked = |p: &Path| {
            self.names.get(p) == Some(&FOLDER) || self.pending.iter().any(|(q, _)| q == p)
        };
        for data in &states {
            for names in &names {
                let present = |p: &Path| {
                    p.ancestors()
                        .skip(1)
                        .take_while(|a| *a != root)
                        .all(|a| !tracked(a) || names.get(a) == Some(&FOLDER))
                };
                check(
                    names
                        .iter()
                        .filter(|(p, n)| **n != FOLDER && p.starts_with(root) && present(p))
                        .filter_map(|(path, n)| {
                            let name = path.strip_prefix(root).ok()?.to_str()?.to_owned();
                            Some((name, data.get(n)?.as_ref().clone()))
                        })
                        .collect(),
                );
            }
        }
    }
}
