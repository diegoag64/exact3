//! Native file contents and directory entries have separate barriers.
use super::{disk::Op, Crash, Image};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Debug)]
pub enum NativeOp {
    Write(u64, usize, Vec<u8>),
    Sync(u64),
    Rename(u64, PathBuf, PathBuf),
    Unlink(PathBuf),
    Directory(PathBuf),
}

#[derive(Default)]
pub struct NativeCut {
    numbers: BTreeMap<u64, u32>,
    stable: Image,
    writes: Vec<(u32, Op)>,
    names: BTreeMap<PathBuf, u32>,
    pending: Vec<(PathBuf, Option<u32>)>,
}
impl NativeCut {
    fn number(&mut self, inode: u64) -> u32 {
        let next = self.numbers.len() as u32;
        let n = *self.numbers.entry(inode).or_insert(next);
        self.stable.entry(n).or_default();
        n
    }
    pub fn existing(&mut self, name: PathBuf, inode: u64, b: Vec<u8>) {
        let n = self.number(inode);
        self.stable.insert(n, Rc::new(b));
        self.names.insert(name, n);
    }
    pub fn step(&mut self, op: &NativeOp) {
        match op {
            NativeOp::Write(id, at, b) => {
                let n = self.number(*id);
                self.writes.push((n, Op::Write(*at, b.clone().into())));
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
            NativeOp::Unlink(name) => self.pending.push((name.clone(), None)),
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
    /// Before a successful sync, or after a failed one, any subset of pending writes
    /// and unsynced directory entries can have persisted.
    pub fn images(&self, dir: &Path, mut check: impl FnMut(BTreeMap<String, Vec<u8>>)) {
        let crash = Crash {
            base: self.stable.clone(),
            ops: self.writes.clone(),
        };
        let mut states = crash.states(0x1172, 32, 2).images;
        // A short syscall can stop inside a sector, including just before its checksum.
        for (n, op) in &self.writes {
            let Op::Write(at, b) = op else { continue };
            for size in [b.len() / 2, b.len().saturating_sub(1)] {
                if size == 0 {
                    continue;
                }
                let mut image = self.stable.clone();
                let data = Rc::make_mut(image.get_mut(n).unwrap());
                data.resize(data.len().max(at + size), 0);
                data[*at..at + size].copy_from_slice(&b[..size]);
                states.entry(image).or_default();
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
        for data in states.keys() {
            for names in &names {
                check(
                    names
                        .iter()
                        .filter(|(p, _)| p.parent() == Some(dir))
                        .filter_map(|(path, n)| {
                            Some((
                                path.file_name()?.to_str()?.to_owned(),
                                data.get(n)?.as_ref().clone(),
                            ))
                        })
                        .collect(),
                );
            }
        }
    }
}
