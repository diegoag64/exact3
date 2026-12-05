use super::*;

type Scan = fn(&mut TextScan, &dyn LayoutTree, NodeKey) -> Option<bool>;
type Walk = Vec<(NodeKey, usize)>;

struct RawOps {
    scan: Scan,
    restart: fn(NodeKey) -> BoxChildren,
}

const RAW: RawOps = RawOps {
    scan: TextScan::step,
    restart: BoxChildren::new,
};

struct RawCursor {
    walk: Walk,
    ops: &'static RawOps,
    text: TextScan,
}

const BEFORE_TEXT: usize = usize::MAX;

enum Cursor {
    Measured(Walk),
    Raw(Box<RawCursor>),
}

/// Source-order principal box children for flex and grid item discovery.
/// A node's own text comes before its children: the container's own text and
/// a `display: contents` wrapper's text each yield the owner's anonymous text
/// key (`NodeKey::anonymous_text`), unless the text is collapsible white
/// space only.
pub struct BoxChildren(Cursor);

impl BoxChildren {
    pub fn new(node: NodeKey) -> Self {
        Self(Cursor::Raw(Box::new(RawCursor {
            walk: vec![(node, BEFORE_TEXT)],
            ops: &RAW,
            text: TextScan::default(),
        })))
    }

    /// For stores that represent every text item as a measured leaf.
    #[inline(never)]
    pub fn measured(node: NodeKey) -> Self {
        Self(Cursor::Measured(vec![(node, 0)]))
    }

    /// Begin another walk with the same text selection.
    pub fn restarted(&self, node: NodeKey) -> Self {
        match &self.0 {
            Cursor::Measured(_) => Self::measured(node),
            Cursor::Raw(raw) => (raw.ops.restart)(node),
        }
    }

    pub fn has_raw_text(&self, tree: &dyn LayoutTree, node: NodeKey) -> bool {
        matches!(self.0, Cursor::Raw(_)) && !tree.text(node).is_empty()
    }

    pub fn scan_text(&mut self, tree: &dyn LayoutTree, node: NodeKey) -> Option<bool> {
        match &mut self.0 {
            Cursor::Measured(_) => Some(false),
            Cursor::Raw(raw) => (raw.ops.scan)(&mut raw.text, tree, node),
        }
    }

    /// Advance over at most one tree edge, including display:contents ancestors.
    pub fn step(&mut self, tree: &dyn LayoutTree) -> Option<Option<NodeKey>> {
        let (walk, scanner) = match &mut self.0 {
            Cursor::Measured(walk) => (walk, None),
            Cursor::Raw(raw) => (&mut raw.walk, Some((raw.ops.scan, &mut raw.text))),
        };
        let &(parent, i) = walk.last()?;
        let measured = scanner.is_none();
        if i == BEFORE_TEXT {
            let (scan, text) = scanner.unwrap();
            let Some(renders) = scan(text, tree, parent) else {
                return Some(None);
            };
            walk.last_mut().unwrap().1 = 0;
            return Some(renders.then(|| parent.anonymous_text()));
        }
        let Some(&child) = tree.children(parent).get(i) else {
            walk.pop();
            return Some(None);
        };
        walk.last_mut().unwrap().1 += 1;
        match tree.style(child).display {
            Display::None => Some(None),
            Display::Contents => {
                walk.push((child, if measured { 0 } else { BEFORE_TEXT }));
                Some(None)
            }
            _ => Some(Some(child)),
        }
    }
}

#[test]
fn measured_flex_and_grid_cursors_have_no_text_scan_storage() {
    let root = NodeKey::default();
    let BoxChildren(Cursor::Measured(measured)) = BoxChildren::measured(root) else {
        panic!("measured flex and grid cursors use a plain walk");
    };
    let BoxChildren(Cursor::Raw(raw)) = BoxChildren::new(root) else {
        panic!("raw flex and grid cursors hold a scanner");
    };
    assert_eq!(
        std::mem::size_of_val(&measured),
        std::mem::size_of::<Walk>()
    );
    assert!(std::mem::size_of::<BoxChildren>() < std::mem::size_of_val(&*raw));
    println!(
        "{} bytes for a measured cursor, {} extra bytes allocated by a raw cursor",
        std::mem::size_of::<BoxChildren>(),
        std::mem::size_of_val(&*raw),
    );
}
