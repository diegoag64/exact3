use super::*;
use crate::style::{Dimension, Display, FlexDirection};
use crate::style_helpers::*;
use crate::util::sys;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Debug)]
struct DropCounter {
    name: &'static str,
    drops: Rc<Cell<usize>>,
}

impl Drop for DropCounter {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

fn counted(name: &'static str) -> (DropCounter, Rc<Cell<usize>>) {
    let drops = Rc::new(Cell::new(0));
    (DropCounter { name, drops: Rc::clone(&drops) }, drops)
}

fn slot(node: NodeId) -> u32 {
    u64::from(node) as u32
}

fn size_measure_function(
    inputs: LayoutInput,
    _node_id: NodeId,
    node_context: Option<&mut Size<f32>>,
    style: &Style,
) -> LayoutOutput {
    compute_leaf_layout(
        inputs,
        style,
        |_, _| 0.0,
        |known_dimensions, _available_space| {
            known_dimensions.unwrap_or(node_context.cloned().unwrap_or(Size::ZERO))
        },
    )
}

#[test]
fn new_should_allocate_default_capacity() {
    const DEFAULT_CAPACITY: usize = 16; // This is the capacity defined in the `impl Default`
    let taffy: TaffyTree<()> = TaffyTree::new();

    assert!(taffy.children.capacity() >= DEFAULT_CAPACITY);
    assert!(taffy.parents.capacity() >= DEFAULT_CAPACITY);
    assert!(taffy.nodes.capacity() >= DEFAULT_CAPACITY);
}

#[test]
fn test_with_capacity() {
    const CAPACITY: usize = 8;
    let taffy: TaffyTree<()> = TaffyTree::with_capacity(CAPACITY);

    assert!(taffy.children.capacity() >= CAPACITY);
    assert!(taffy.parents.capacity() >= CAPACITY);
    assert!(taffy.nodes.capacity() >= CAPACITY);
}

#[test]
fn test_new_leaf() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let res = taffy.new_leaf(Style::default());
    assert!(res.is_ok());
    let node = res.unwrap();

    // node should be in the taffy tree and have no children
    assert!(taffy.child_count(node) == 0);
}

#[test]
fn new_leaf_with_context() {
    let mut taffy: TaffyTree<Size<f32>> = TaffyTree::new();

    let res = taffy.new_leaf_with_context(Style::default(), Size::ZERO);
    assert!(res.is_ok());
    let node = res.unwrap();

    // node should be in the taffy tree and have no children
    assert!(taffy.child_count(node) == 0);
}

/// Test that new_with_children works as expected
#[test]
fn test_new_with_children() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    // node should have two children
    assert_eq!(taffy.child_count(node), 2);
    assert_eq!(taffy.children(node).unwrap()[0], child0);
    assert_eq!(taffy.children(node).unwrap()[1], child1);
}

#[test]
fn remove_node_should_remove() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let node = taffy.new_leaf(Style::default()).unwrap();

    let _ = taffy.remove(node).unwrap();
}

#[test]
fn remove_releases_context_across_replacement_and_slot_reuse() {
    let mut taffy = TaffyTree::new();
    let (removed_context, removed_drops) = counted("removed");
    let (survivor_context, survivor_drops) = counted("survivor");
    let removed = taffy.new_leaf_with_context(Style::default(), removed_context).unwrap();
    let survivor = taffy.new_leaf_with_context(Style::default(), survivor_context).unwrap();

    taffy.remove(removed).unwrap();
    assert_eq!(removed_drops.get(), 1);
    assert!(taffy.get_node_context(removed).is_none());
    assert_eq!(taffy.get_node_context(survivor).map(|context| context.name), Some("survivor"));
    assert_eq!(survivor_drops.get(), 0);

    let (reused_context, reused_drops) = counted("reused");
    let reused = taffy.new_leaf_with_context(Style::default(), reused_context).unwrap();
    assert_eq!(slot(reused), slot(removed));
    assert_eq!(removed_drops.get(), 1);
    assert_eq!(taffy.get_node_context(reused).map(|context| context.name), Some("reused"));

    let (replacement_context, replacement_drops) = counted("replacement");
    taffy.set_node_context(reused, Some(replacement_context)).unwrap();
    assert_eq!(reused_drops.get(), 1);
    assert_eq!(replacement_drops.get(), 0);
    assert_eq!(taffy.get_node_context(reused).map(|context| context.name), Some("replacement"));

    taffy.remove(reused).unwrap();
    assert_eq!(replacement_drops.get(), 1);
    assert!(taffy.get_node_context(reused).is_none());
    assert_eq!(taffy.get_node_context(survivor).map(|context| context.name), Some("survivor"));
    drop(taffy);
    assert_eq!(removed_drops.get(), 1);
    assert_eq!(reused_drops.get(), 1);
    assert_eq!(replacement_drops.get(), 1);
    assert_eq!(survivor_drops.get(), 1);
}

#[test]
fn clear_releases_contexts_and_reused_slots_start_empty() {
    let mut taffy = TaffyTree::new();
    let (first_context, first_drops) = counted("first");
    let (second_context, second_drops) = counted("second");
    let first = taffy.new_leaf_with_context(Style::default(), first_context).unwrap();
    let second = taffy.new_leaf_with_context(Style::default(), second_context).unwrap();

    taffy.clear();
    assert_eq!(first_drops.get(), 1);
    assert_eq!(second_drops.get(), 1);
    assert!(taffy.get_node_context(first).is_none());
    assert!(taffy.get_node_context(second).is_none());

    let (fresh_context, fresh_drops) = counted("fresh");
    let fresh = taffy.new_leaf_with_context(Style::default(), fresh_context).unwrap();
    assert!(slot(fresh) == slot(first) || slot(fresh) == slot(second));
    assert_eq!(first_drops.get(), 1);
    assert_eq!(second_drops.get(), 1);
    assert_eq!(fresh_drops.get(), 0);
    assert_eq!(taffy.get_node_context(fresh).map(|context| context.name), Some("fresh"));

    taffy.clear();
    assert_eq!(fresh_drops.get(), 1);
    assert!(taffy.get_node_context(fresh).is_none());
    drop(taffy);
    assert_eq!(first_drops.get(), 1);
    assert_eq!(second_drops.get(), 1);
    assert_eq!(fresh_drops.get(), 1);
}

#[test]
fn remove_node_should_detach_hierarchy() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    // Build a linear tree layout: <0> <- <1> <- <2>
    let node2 = taffy.new_leaf(Style::default()).unwrap();
    let node1 = taffy.new_with_children(Style::default(), &[node2]).unwrap();
    let node0 = taffy.new_with_children(Style::default(), &[node1]).unwrap();

    // Both node0 and node1 should have 1 child nodes
    assert_eq!(taffy.children(node0).unwrap().as_slice(), &[node1]);
    assert_eq!(taffy.children(node1).unwrap().as_slice(), &[node2]);

    // Disconnect the tree: <0> <2>
    let _ = taffy.remove(node1).unwrap();

    // Both remaining nodes should have no child nodes
    assert!(taffy.children(node0).unwrap().is_empty());
    assert!(taffy.children(node2).unwrap().is_empty());
}

#[test]
fn remove_last_node() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let parent = taffy.new_leaf(Style::default()).unwrap();
    let child = taffy.new_leaf(Style::default()).unwrap();
    taffy.add_child(parent, child).unwrap();

    taffy.remove(child).unwrap();
    taffy.remove(parent).unwrap();
}

#[test]
fn remove_node_marks_parent_dirty() {
    use crate::prelude::*;

    let mut taffy: TaffyTree<()> = TaffyTree::new();

    // The root's height comes entirely from its child's 1px bottom border
    let child = taffy
        .new_leaf(Style { border: Rect { bottom: length(1f32), ..Rect::zero() }, ..Default::default() })
        .unwrap();
    let root = taffy.new_with_children(Style::default(), &[child]).unwrap();

    taffy.compute_layout(root, Size::MIN_CONTENT).unwrap();
    assert_eq!(taffy.layout(root).unwrap().size.height, 1f32);

    taffy.remove(child).unwrap();
    assert_eq!(taffy.dirty(root), Ok(true));

    // The root no longer has any children, so its height should shrink back to zero
    taffy.compute_layout(root, Size::MIN_CONTENT).unwrap();
    assert_eq!(taffy.layout(root).unwrap().size.height, 0f32);
}

#[test]
fn set_measure() {
    let mut taffy: TaffyTree<Size<f32>> = TaffyTree::new();
    let node = taffy.new_leaf_with_context(Style::default(), Size { width: 200.0, height: 200.0 }).unwrap();
    taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, size_measure_function).unwrap();
    assert_eq!(taffy.layout(node).unwrap().size.width, 200.0);

    taffy.set_node_context(node, Some(Size { width: 100.0, height: 100.0 })).unwrap();
    taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, size_measure_function).unwrap();
    assert_eq!(taffy.layout(node).unwrap().size.width, 100.0);
}

#[test]
fn set_measure_of_previously_unmeasured_node() {
    let mut taffy: TaffyTree<Size<f32>> = TaffyTree::new();
    let node = taffy.new_leaf(Style::default()).unwrap();
    taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, size_measure_function).unwrap();
    assert_eq!(taffy.layout(node).unwrap().size.width, 0.0);

    taffy.set_node_context(node, Some(Size { width: 100.0, height: 100.0 })).unwrap();
    taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, size_measure_function).unwrap();
    assert_eq!(taffy.layout(node).unwrap().size.width, 100.0);
}

/// Test that adding `add_child()` works
#[test]
fn add_child() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let node = taffy.new_leaf(Style::default()).unwrap();
    assert_eq!(taffy.child_count(node), 0);

    let child0 = taffy.new_leaf(Style::default()).unwrap();
    taffy.add_child(node, child0).unwrap();
    assert_eq!(taffy.child_count(node), 1);

    let child1 = taffy.new_leaf(Style::default()).unwrap();
    taffy.add_child(node, child1).unwrap();
    assert_eq!(taffy.child_count(node), 2);
}

#[test]
fn insert_child_at_index() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let child2 = taffy.new_leaf(Style::default()).unwrap();

    let node = taffy.new_leaf(Style::default()).unwrap();
    assert_eq!(taffy.child_count(node), 0);

    taffy.insert_child_at_index(node, 0, child0).unwrap();
    assert_eq!(taffy.child_count(node), 1);
    assert_eq!(taffy.children(node).unwrap()[0], child0);

    taffy.insert_child_at_index(node, 0, child1).unwrap();
    assert_eq!(taffy.child_count(node), 2);
    assert_eq!(taffy.children(node).unwrap()[0], child1);
    assert_eq!(taffy.children(node).unwrap()[1], child0);

    taffy.insert_child_at_index(node, 1, child2).unwrap();
    assert_eq!(taffy.child_count(node), 3);
    assert_eq!(taffy.children(node).unwrap()[0], child1);
    assert_eq!(taffy.children(node).unwrap()[1], child2);
    assert_eq!(taffy.children(node).unwrap()[2], child0);
}

#[test]
fn set_children() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    assert_eq!(taffy.child_count(node), 2);
    assert_eq!(taffy.children(node).unwrap()[0], child0);
    assert_eq!(taffy.children(node).unwrap()[1], child1);

    let child2 = taffy.new_leaf(Style::default()).unwrap();
    let child3 = taffy.new_leaf(Style::default()).unwrap();
    taffy.set_children(node, &[child2, child3]).unwrap();

    assert_eq!(taffy.child_count(node), 2);
    assert_eq!(taffy.children(node).unwrap()[0], child2);
    assert_eq!(taffy.children(node).unwrap()[1], child3);
}

/// Test that removing a child works
#[test]
fn remove_child() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    assert_eq!(taffy.child_count(node), 2);

    taffy.remove_child(node, child0).unwrap();
    assert_eq!(taffy.child_count(node), 1);
    assert_eq!(taffy.children(node).unwrap()[0], child1);

    taffy.remove_child(node, child1).unwrap();
    assert_eq!(taffy.child_count(node), 0);
}

#[test]
fn remove_child_at_index() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    assert_eq!(taffy.child_count(node), 2);

    taffy.remove_child_at_index(node, 0).unwrap();
    assert_eq!(taffy.child_count(node), 1);
    assert_eq!(taffy.children(node).unwrap()[0], child1);

    taffy.remove_child_at_index(node, 0).unwrap();
    assert_eq!(taffy.child_count(node), 0);
}

#[test]
fn remove_children_range() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let child2 = taffy.new_leaf(Style::default()).unwrap();
    let child3 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1, child2, child3]).unwrap();

    assert_eq!(taffy.child_count(node), 4);

    taffy.remove_children_range(node, 1..=2).unwrap();
    assert_eq!(taffy.child_count(node), 2);
    assert_eq!(taffy.children(node).unwrap(), [child0, child3]);
    for child in [child0, child3] {
        assert_eq!(taffy.parent(child), Some(node));
    }
    for child in [child1, child2] {
        assert_eq!(taffy.parent(child), None);
    }
}

#[test]
fn remove_child_updates_parents() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let parent = taffy.new_leaf(Style::default()).unwrap();
    let child = taffy.new_leaf(Style::default()).unwrap();

    taffy.add_child(parent, child).unwrap();

    taffy.remove(parent).unwrap();

    // Once the parent is removed this shouldn't panic.
    assert!(taffy.set_children(child, &[]).is_ok());
}

#[test]
fn replace_child_at_index() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();

    let node = taffy.new_with_children(Style::default(), &[child0]).unwrap();
    assert_eq!(taffy.child_count(node), 1);
    assert_eq!(taffy.children(node).unwrap()[0], child0);

    taffy.replace_child_at_index(node, 0, child1).unwrap();
    assert_eq!(taffy.child_count(node), 1);
    assert_eq!(taffy.children(node).unwrap()[0], child1);
}
#[test]
fn test_child_at_index() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let child2 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1, child2]).unwrap();

    assert!(if let Ok(result) = taffy.child_at_index(node, 0) { result == child0 } else { false });
    assert!(if let Ok(result) = taffy.child_at_index(node, 1) { result == child1 } else { false });
    assert!(if let Ok(result) = taffy.child_at_index(node, 2) { result == child2 } else { false });
}
#[test]
fn test_child_count() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    assert!(taffy.child_count(node) == 2);
    assert!(taffy.child_count(child0) == 0);
    assert!(taffy.child_count(child1) == 0);
}

#[allow(clippy::vec_init_then_push)]
#[test]
fn test_children() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    let mut children = sys::Vec::new();
    children.push(child0);
    children.push(child1);

    let children_result = taffy.children(node).unwrap();
    assert_eq!(children_result, children);

    assert!(taffy.children(child0).unwrap().is_empty());
}
#[test]
fn test_set_style() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let node = taffy.new_leaf(Style::default()).unwrap();
    assert_eq!(taffy.style(node).unwrap().display, Display::Flex);

    taffy.set_style(node, Style { display: Display::None, ..Style::default() }).unwrap();
    assert_eq!(taffy.style(node).unwrap().display, Display::None);
}
#[test]
fn test_style() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let style = Style { display: Display::None, flex_direction: FlexDirection::RowReverse, ..Default::default() };

    let node = taffy.new_leaf(style.clone()).unwrap();

    let res = taffy.style(node);
    assert!(res.is_ok());
    assert!(res.unwrap() == &style);
}
#[test]
fn test_layout() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let node = taffy.new_leaf(Style::default()).unwrap();

    // TODO: Improve this test?
    let res = taffy.layout(node);
    assert!(res.is_ok());
}

#[test]
fn test_mark_dirty() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child0 = taffy.new_leaf(Style::default()).unwrap();
    let child1 = taffy.new_leaf(Style::default()).unwrap();
    let node = taffy.new_with_children(Style::default(), &[child0, child1]).unwrap();

    taffy.compute_layout(node, Size::MAX_CONTENT).unwrap();

    assert_eq!(taffy.dirty(child0), Ok(false));
    assert_eq!(taffy.dirty(child1), Ok(false));
    assert_eq!(taffy.dirty(node), Ok(false));

    taffy.mark_dirty(node).unwrap();
    assert_eq!(taffy.dirty(child0), Ok(false));
    assert_eq!(taffy.dirty(child1), Ok(false));
    assert_eq!(taffy.dirty(node), Ok(true));

    taffy.compute_layout(node, Size::MAX_CONTENT).unwrap();
    taffy.mark_dirty(child0).unwrap();
    assert_eq!(taffy.dirty(child0), Ok(true));
    assert_eq!(taffy.dirty(child1), Ok(false));
    assert_eq!(taffy.dirty(node), Ok(true));
}

#[test]
fn compute_layout_should_produce_valid_result() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let node_result = taffy.new_leaf(Style {
        size: Size { width: Dimension::from_length(10f32), height: Dimension::from_length(10f32) },
        ..Default::default()
    });
    assert!(node_result.is_ok());
    let node = node_result.unwrap();
    let layout_result = taffy.compute_layout(
        node,
        Size { width: AvailableSpace::Definite(100.), height: AvailableSpace::Definite(100.) },
    );
    assert!(layout_result.is_ok());
}

#[test]
fn make_sure_layout_location_is_top_left() {
    use crate::prelude::*;

    let mut taffy: TaffyTree<()> = TaffyTree::new();

    let node = taffy
        .new_leaf(Style {
            size: Size { width: Dimension::from_percent(1f32), height: Dimension::from_percent(1f32) },
            ..Default::default()
        })
        .unwrap();

    let root = taffy
        .new_with_children(
            Style {
                size: Size { width: Dimension::from_length(100f32), height: Dimension::from_length(100f32) },
                padding: Rect {
                    left: length(10f32),
                    right: length(20f32),
                    top: length(30f32),
                    bottom: length(40f32),
                },
                ..Default::default()
            },
            &[node],
        )
        .unwrap();

    taffy.compute_layout(root, Size::MAX_CONTENT).unwrap();

    // If Layout::location represents top-left coord, 'node' location
    // must be (due applied 'root' padding): {x: 10, y: 30}.
    //
    // It's important, since result will be different for each other
    // coordinate space:
    // - bottom-left:  {x: 10, y: 40}
    // - top-right:    {x: 20, y: 30}
    // - bottom-right: {x: 20, y: 40}
    let layout = taffy.layout(node).unwrap();
    assert_eq!(layout.location.x, 10f32);
    assert_eq!(layout.location.y, 30f32);
}

#[test]
fn set_children_reparents() {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let child = taffy.new_leaf(Style::default()).unwrap();
    let old_parent = taffy.new_with_children(Style::default(), &[child]).unwrap();

    let new_parent = taffy.new_leaf(Style::default()).unwrap();
    taffy.set_children(new_parent, &[child]).unwrap();

    assert!(taffy.children(old_parent).unwrap().is_empty());
}
