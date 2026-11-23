//! The entities of a cell, and of the coarse list: a set of indexes kept in
//! ascending order, in which adding or taking one costs at most one step for
//! each bit of an index. Storage is amortized constant per edit: vectors double,
//! so an individual insert or removal can relocate retained nodes or free slots.
//! Growth bytes count that possible relocation separately from logical shifts.

/// What an edit of a set cost: the nodes it compared the index with, and the
/// indexes it moved to make room or close a gap.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cost {
    pub compared: u64,
    pub moved: u64,
    pub growth: u64,
}

/// A crit-bit tree of indexes in one arena: a branch splits its indexes by one
/// bit, a higher bit nearer the root, so a walk from the root reads an index's
/// bits from the highest down and the tree is never deeper than 32 branches.
/// Under its seed it is a sorted list instead, which shifts what follows an
/// edit.
#[derive(Clone, Debug, Default)]
pub(crate) struct Members {
    nodes: Vec<Node>,
    growth: Growth,
    free: Vec<u32>,
    root: Option<u32>,
    len: u32,
    sorted: Option<Vec<u32>>,
}

#[derive(Clone, Copy, Debug)]
enum Node {
    Leaf(u32),
    Branch { bit: u32, child: [u32; 2] },
}

/// Where a node is linked from: a branch and its side, or the root.
type Link = Option<(u32, usize)>;

fn side(index: u32, bit: u32) -> usize {
    (index >> bit & 1) as usize
}

/// Counts initialized bytes that growth may relocate, even if an allocator can
/// extend in place. The seeded allocator reserves only one new slot each time.
#[derive(Clone, Debug, Default)]
struct Growth {
    #[cfg(test)]
    linear: bool,
}
impl Growth {
    fn push<T>(&self, v: &mut Vec<T>, value: T, cost: &mut Cost) {
        if v.len() == v.capacity() {
            cost.growth += (v.len() * std::mem::size_of::<T>()) as u64;
            let extra = v.capacity().max(4);
            #[cfg(test)]
            let extra = if self.linear { 1 } else { extra };
            v.reserve_exact(extra);
        }
        v.push(value);
    }
}

impl Members {
    /// An empty set; a sorted list that shifts, when `shifting`.
    pub fn new(shifting: bool) -> Members {
        Members {
            sorted: shifting.then(Vec::new),
            ..Members::default()
        }
    }

    pub fn len(&self) -> usize {
        match &self.sorted {
            Some(list) => list.len(),
            None => self.len as usize,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Hands every index to `each`, ascending.
    pub fn each(&self, mut each: impl FnMut(u32)) {
        if let Some(list) = &self.sorted {
            return list.iter().for_each(|i| each(*i));
        }
        let Some(root) = self.root else { return };
        let (mut stack, mut top) = ([0u32; 34], 1);
        stack[0] = root;
        while top > 0 {
            top -= 1;
            match self.nodes[stack[top] as usize] {
                Node::Leaf(index) => each(index),
                Node::Branch { child, .. } => {
                    stack[top] = child[1];
                    stack[top + 1] = child[0];
                    top += 2;
                }
            }
        }
    }

    /// Adds an index, or takes it out; nothing when it is already in, or out.
    pub fn edit(&mut self, index: u32, add: bool) -> Cost {
        if let Some(list) = &mut self.sorted {
            let at = list.binary_search(&index);
            let compared = u64::from(usize::BITS - list.len().leading_zeros());
            let moved = match (at, add) {
                (Err(at), true) => list.len() - at,
                (Ok(at), false) => list.len() - at - 1,
                _ => 0,
            } as u64;
            match (at, add) {
                (Err(at), true) => list.insert(at, index),
                (Ok(at), false) => drop(list.remove(at)),
                _ => {}
            }
            return Cost {
                compared,
                moved,
                growth: 0,
            };
        }
        match add {
            true => self.insert(index),
            false => self.remove(index),
        }
    }

    fn node(&mut self, node: Node, cost: &mut Cost) -> u32 {
        match self.free.pop() {
            Some(at) => {
                self.nodes[at as usize] = node;
                at
            }
            None => {
                self.growth.push(&mut self.nodes, node, cost);
                (self.nodes.len() - 1) as u32
            }
        }
    }

    fn link(&mut self, link: Link, to: u32) {
        match link {
            None => self.root = Some(to),
            Some((at, s)) => {
                if let Node::Branch { child, .. } = &mut self.nodes[at as usize] {
                    child[s] = to;
                }
            }
        }
    }

    fn insert(&mut self, index: u32) -> Cost {
        let mut cost = Cost::default();
        let Some(root) = self.root else {
            self.root = Some(self.node(Node::Leaf(index), &mut cost));
            self.len = 1;
            return cost;
        };
        let (mut path, mut depth) = ([(0u32, None); 33], 0);
        let (mut at, mut link): (u32, Link) = (root, None);
        let near = loop {
            cost.compared += 1;
            path[depth] = (at, link);
            depth += 1;
            match self.nodes[at as usize] {
                Node::Leaf(near) => break near,
                Node::Branch { bit, child } => {
                    link = Some((at, side(index, bit)));
                    at = child[side(index, bit)];
                }
            }
        };
        if near == index {
            return cost;
        }
        // The new branch goes above the first node of the path that splits on a
        // lower bit than the highest at which the index and its neighbour differ.
        let crit = 31 - (near ^ index).leading_zeros();
        let below = |n: &(u32, Link)| match self.nodes[n.0 as usize] {
            Node::Branch { bit, .. } => bit < crit,
            Node::Leaf(_) => true,
        };
        let (at, link) = *path[..depth]
            .iter()
            .find(|n| below(n))
            .expect("the path ends at a leaf");
        let leaf = self.node(Node::Leaf(index), &mut cost);
        let child = match side(index, crit) {
            1 => [at, leaf],
            _ => [leaf, at],
        };
        let branch = self.node(Node::Branch { bit: crit, child }, &mut cost);
        self.link(link, branch);
        self.len += 1;
        cost
    }

    fn remove(&mut self, index: u32) -> Cost {
        let mut cost = Cost::default();
        let Some(mut at) = self.root else {
            return cost;
        };
        let (mut above, mut parent): (Link, Link) = (None, None);
        let leaf = loop {
            cost.compared += 1;
            match self.nodes[at as usize] {
                Node::Leaf(leaf) => break leaf,
                Node::Branch { bit, child } => {
                    above = parent;
                    parent = Some((at, side(index, bit)));
                    at = child[side(index, bit)];
                }
            }
        };
        if leaf != index {
            return cost;
        }
        self.growth.push(&mut self.free, at, &mut cost);
        match parent {
            None => self.root = None,
            Some((branch, s)) => {
                let Node::Branch { child, .. } = self.nodes[branch as usize] else {
                    unreachable!("a parent is a branch")
                };
                self.growth.push(&mut self.free, branch, &mut cost);
                self.link(above, child[1 - s]);
            }
        }
        self.len -= 1;
        if self.len == 0 {
            (self.nodes, self.free) = (Vec::new(), Vec::new());
        }
        cost
    }

    /// The indexes, ascending, for a comparison of two indexes.
    pub fn listed(&self) -> Vec<u32> {
        let mut all = Vec::with_capacity(self.len());
        self.each(|i| all.push(i));
        all
    }
}

#[cfg(all(test, debug_assertions))]
#[path = "members_tests.rs"]
mod tests;
