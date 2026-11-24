//! Every view the instance tree owns with its plan site and instance path, in
//! one traversal: what [`Tree::site`] answers for one view, for all of them at
//! once, so a reader of the whole scene is linear in it.

use super::*;

impl Tree {
    /// Each owned view, its site and the `for` keys and active arms crossed to
    /// reach it, in the order [`Tree::site`] searches.
    pub fn sites_all(&self) -> Vec<(ViewId, NodesId, Vec<InstanceStep>)> {
        let mut out = Vec::new();
        children(&self.children, &mut Vec::new(), &mut out);
        out
    }
}

type Sites = Vec<(ViewId, NodesId, Vec<InstanceStep>)>;

pub(in crate::instance) fn children(list: &[Child], path: &mut Vec<InstanceStep>, out: &mut Sites) {
    for c in list {
        match c {
            Child::Node(n) => node(n, path, out),
            Child::Region(r) => region(r, path, out),
        }
    }
}

fn node(n: &NodeInst, path: &mut Vec<InstanceStep>, out: &mut Sites) {
    out.push((n.view, n.node, path.clone()));
    if let Some(collection) = n.collection() {
        collection.sites_all(path, out);
    }
    children(&n.children, path, out);
}

fn region(r: &RegionInst, path: &mut Vec<InstanceStep>, out: &mut Sites) {
    match &r.active {
        Active::Arm { roots, arm, .. } => {
            path.push(InstanceStep::Arm {
                region: r.region,
                arm: *arm,
            });
            children(roots, path, out);
            path.pop();
        }
        Active::Rows { rows, .. } => {
            for row in rows {
                path.push(InstanceStep::Row {
                    region: r.region,
                    key: row.key.clone(),
                });
                children(&row.roots, path, out);
                path.pop();
            }
        }
    }
}
