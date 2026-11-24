//! Persistent key directories. Children stay attached across comparison unwinds.
use std::rc::Rc;
const FANOUT: usize = 32;
#[derive(Clone)]
enum Link<K: Copy + Ord> {
    Slot(u32),
    Child(Rc<Node<K>>),
}
#[derive(Clone)]
struct Node<K: Copy + Ord> {
    entries: Vec<(K, Link<K>)>,
    leaf: bool,
}
impl<K: Copy + Ord> Node<K> {
    fn new(leaf: bool) -> Self {
        Self {
            entries: Vec::new(),
            leaf,
        }
    }
    fn position(&self, key: &K) -> Result<usize, usize> {
        self.entries.binary_search_by(|(k, _)| k.cmp(key))
    }
    fn child(&self, key: &K) -> usize {
        self.position(key).unwrap_or_else(|i| i.saturating_sub(1))
    }
    fn get(&self, key: &K) -> Option<&u32> {
        if self.entries.is_empty() {
            return None;
        }
        let at = if self.leaf {
            self.position(key).ok()?
        } else {
            self.child(key)
        };
        match &self.entries[at].1 {
            Link::Slot(i) => Some(i),
            Link::Child(c) => c.get(key),
        }
    }
    fn insert(&mut self, key: K, slot: u32) -> Option<Rc<Self>> {
        if self.leaf {
            match self.position(&key) {
                Ok(i) => self.entries[i].1 = Link::Slot(slot),
                Err(i) => self.entries.insert(i, (key, Link::Slot(slot))),
            }
        } else {
            let at = self.child(&key);
            let Link::Child(child) = &mut self.entries[at].1 else {
                unreachable!()
            };
            let split = Rc::make_mut(child).insert(key, slot);
            self.entries[at].0 = child.entries[0].0;
            if let Some(right) = split {
                self.entries
                    .insert(at + 1, (right.entries[0].0, Link::Child(right)));
            }
        }
        (self.entries.len() > FANOUT).then(|| {
            Rc::new(Self {
                entries: self.entries.split_off(FANOUT / 2),
                leaf: self.leaf,
            })
        })
    }
    fn remove(&mut self, key: &K) {
        if self.leaf {
            if let Ok(i) = self.position(key) {
                self.entries.remove(i);
            }
        } else {
            let at = self.child(key);
            let Link::Child(child) = &mut self.entries[at].1 else {
                unreachable!()
            };
            Rc::make_mut(child).remove(key);
            if child.entries.is_empty() {
                self.entries.remove(at);
            } else {
                self.entries[at].0 = child.entries[0].0;
            }
        }
    }
}
#[derive(Clone)]
pub(crate) struct Index<K: Copy + Ord> {
    root: Rc<Node<K>>,
    len: usize,
}
impl<K: Copy + Ord> Index<K> {
    pub fn new() -> Self {
        Self {
            root: Rc::new(Node::new(true)),
            len: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn get(&self, key: &K) -> Option<&u32> {
        self.root.get(key)
    }
    pub fn insert(&mut self, key: K, slot: u32) {
        let new = self.get(&key).is_none();
        if let Some(right) = Rc::make_mut(&mut self.root).insert(key, slot) {
            self.root = Rc::new(Node {
                entries: vec![
                    (self.root.entries[0].0, Link::Child(self.root.clone())),
                    (right.entries[0].0, Link::Child(right)),
                ],
                leaf: false,
            });
        }
        self.len += usize::from(new);
    }
    pub fn remove(&mut self, key: &K) {
        Rc::make_mut(&mut self.root).remove(key);
        self.len -= 1;
        if self.len == 0 {
            self.root = Rc::new(Node::new(true));
        }
    }
    pub fn iter(&self) -> Iter<'_, K> {
        Iter {
            stack: vec![self.root.entries.iter()],
        }
    }
}
pub(crate) struct Iter<'a, K: Copy + Ord> {
    stack: Vec<std::slice::Iter<'a, (K, Link<K>)>>,
}
impl<'a, K: Copy + Ord> Iterator for Iter<'a, K> {
    type Item = (&'a K, &'a u32);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.stack.last_mut()?.next() {
                None => {
                    self.stack.pop();
                }
                Some((key, Link::Slot(slot))) => return Some((key, slot)),
                Some((_, Link::Child(child))) => self.stack.push(child.entries.iter()),
            }
        }
    }
}
