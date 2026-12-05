//! The core's layout driver over the same worlds: the calls a core session makes on it
//! in a turn, each one bracket. The driver is the job interface's one caller in a
//! product, and what it does around a job's calls (the list it copies before a
//! removal, the records it keeps of an edit, the text its measurer reads) is a run its
//! host waits for as any other. A world whose styles the core's computed style does not
//! carry here is not driven, and its cells say so.
use super::worlds::World;
use super::{Call, Trace};
use exact_core::layout_seam::{Constraints, LayoutDriver, LayoutKind, TextSource};
use exact_core::style_ir::{self, ComputedStyle, StyleValue};
use exact_core::SlotId;
use exact_layout::*;

type Driver = exact_core_layout::CoreLayoutDriver;

/// The core's computed style of a box, where it carries the box's: block and flex
/// boxes of lengths in px, in the initial text style.
fn computed(tree: &SimpleTree, node: NodeKey) -> Option<ComputedStyle> {
    let style = tree.style(node);
    let plain = BoxStyle {
        display: style.display,
        flex_direction: style.flex_direction,
        size: style.size,
        padding: style.padding,
        ..Default::default()
    };
    let px = |length: LengthValue| match length {
        LengthValue::Px(px) => Some(StyleValue::Length((px * 64.).round() as i32)),
        LengthValue::Auto => Some(StyleValue::Auto),
        _ => None,
    };
    let mut s = ComputedStyle::default();
    s.display = match style.display {
        Display::Flex => style_ir::Display::Flex,
        Display::Block => style_ir::Display::Block,
        _ => return None,
    };
    s.flex_direction = match style.flex_direction {
        FlexDirection::Column => style_ir::FlexDirection::Column,
        _ => style_ir::FlexDirection::Row,
    };
    (s.width, s.height) = (px(style.size[0])?, px(style.size[1])?);
    for (side, padding) in style.padding.into_iter().enumerate() {
        s.padding[side] = px(padding)?;
    }
    let plain_text = *tree.text_style(node) == TextStyle::default();
    (*style == plain && plain_text).then_some(s)
}

fn id(node: NodeKey) -> SlotId {
    SlotId::initial(node.index)
}

/// One flush: the call that makes it, each poll, and its drop, after `limit` polls
/// where it has not answered by then. The polls taken, where it answered. A poll is
/// offered a unit, and the one that ends the flush is read as that too; or, `whole`,
/// each is offered a large budget and only the polls are read.
fn flush(driver: &mut Driver, t: &mut Trace, limit: usize, whole: bool) -> Option<usize> {
    let text = TextSource::default();
    let mut emit = |_| Ok(());
    let slices = LayoutCheckpoints::default();
    let (units, poll) = match whole {
        true => (u32::MAX, Call::CoreFlushPollWhole),
        false => (1, Call::CoreFlushPoll),
    };
    let mut quiet = Trace::unread();
    let around = if whole { &mut quiet } else { &mut *t };
    let mut work = around.read(Call::CoreFlush, || {
        Box::pin(driver.flush_at(&text, &mut emit, &slices))
    });
    let mut taken = 0;
    let answer = loop {
        if taken == limit {
            break None;
        }
        taken += 1;
        let poll = t.read(poll, || slices.poll(work.as_mut(), &mut Budget::new(units)));
        if let std::task::Poll::Ready(answer) = poll {
            if !whole {
                t.also(Call::CoreFlushLast);
            }
            break Some(answer);
        }
    };
    let around = if whole { &mut quiet } else { &mut *t };
    around.read(Call::CoreFlushDrop, || drop(work));
    answer.map(|answer| {
        answer.expect("driver layout refused");
        taken
    })
}

/// A turn ended, committed or rolled back a unit a step, the step that ends it read as
/// that too; or, `whole`, each step offered a large budget.
fn end(driver: &mut Driver, t: &mut Trace, commit: bool, whole: bool) {
    let units = if whole { u32::MAX } else { 1 };
    let (call, last) = match (commit, whole) {
        (true, false) => (Call::CoreCommit, Some(Call::CoreCommitLast)),
        (false, false) => (Call::CoreRollback, Some(Call::CoreRollbackLast)),
        (true, true) => (Call::CoreCommitWhole, None),
        (false, true) => (Call::CoreRollbackWhole, None),
    };
    loop {
        let done = t.read(call, || match commit {
            true => driver.commit_step(&mut Budget::new(units)),
            false => driver.rollback_step(&mut Budget::new(units)).is_some(),
        });
        if done {
            return last.into_iter().for_each(|last| t.also(last));
        }
    }
}

/// A box as the driver mounts it: a box with a text or a measured leaf is a text.
struct Mounted {
    node: NodeKey,
    parent: Option<NodeKey>,
    style: ComputedStyle,
    text: String,
}

/// Every box of the world in the order a session mounts them, parents first; or none
/// where the core's style does not carry one of them.
fn mounts(world: &World) -> Option<Vec<Mounted>> {
    let tree = &world.tree;
    let mut all = vec![];
    let mut stack: Vec<NodeKey> = world.roots.iter().rev().copied().collect();
    while let Some(node) = stack.pop() {
        let text = match tree.has_measured_leaf(node) {
            true => "a".to_string(),
            false => tree.text(node).to_string(),
        };
        all.push(Mounted {
            node,
            parent: tree.parent(node),
            style: computed(tree, node)?,
            text,
        });
        stack.extend(tree.children(node).iter().rev().copied());
    }
    Some(all)
}

fn viewport(width: i32) -> Constraints {
    Constraints::new(width * 64, 844 * 64)
}

/// A driver with every box mounted and laid out in a turn committed.
fn mounted(boxes: &[Mounted], t: &mut Trace) -> Driver {
    mounted_with(boxes, t, &mut Trace::unread(), false)
}

/// `mounted`, the mounts read by `t` and the turn's flush and commit by `turn`, which
/// are offered a large budget where `whole`.
fn mounted_with(boxes: &[Mounted], t: &mut Trace, turn: &mut Trace, whole: bool) -> Driver {
    let mut driver = exact_core_layout::inspectable_driver();
    t.read(Call::CoreBegin, || driver.begin());
    for b in boxes {
        let kind = match b.text.is_empty() {
            true => LayoutKind::Container,
            false => LayoutKind::Text,
        };
        let (parent, offer) = (b.parent.map(id), b.parent.is_none().then(|| viewport(390)));
        while !t
            .read(Call::CoreMount, || {
                driver.mount(id(b.node), parent, kind, &b.style, &b.text, offer)
            })
            .unwrap()
        {}
    }
    let turn = if whole { turn } else { t };
    flush(&mut driver, turn, usize::MAX, whole).expect("mount flush finishes");
    end(&mut driver, turn, true, whole);
    driver
}

/// One turn of a core session over a world of rows in which every boundary holds,
/// read apart from the turn that mounts the rows, which is made and not read: each
/// row's text made longer, the flush polled a unit at a time and the turn committed a
/// step at a time. In `driven` the mounting turn lays the root out whole, and its
/// polls are the dearest of the script: this is the turn they hide.
pub fn held(world: World, t: &mut Trace) {
    let boxes = mounts(&world).expect("rows of a fixed size, each over a text");
    let mut driver = mounted(&boxes, &mut Trace::unread());
    t.read(Call::CoreBegin, || driver.begin());
    for &node in &world.edits {
        t.read(Call::CoreSetText, || driver.set_text(id(node), "ay"))
            .unwrap();
    }
    flush(&mut driver, t, usize::MAX, false).expect("the flush answers");
    end(&mut driver, t, true, false);
    let mut unread = Trace::unread();
    let owner = driver.retire();
    while !unread.read(Call::OwnerStep, || owner.step(&mut Budget::new(1))) {}
}

/// A core session's turns on its driver: every box mounted and laid out; each edited
/// box given a new text or style in a turn flushed and rolled back, again in one whose
/// flush is dropped half way, and again in one committed; a box moved; a text made an
/// absent one and a text again; the root given another width; and the first edited box
/// unmounted.
pub fn driven(world: World, t: &mut Trace) {
    let Some(boxes) = mounts(&world) else {
        t.skip(
            &Call::CORE,
            "the core's computed style does not carry the world's",
        );
        return;
    };
    let mut driver = mounted(&boxes, t);
    let text_of = |node: NodeKey| boxes.iter().find(|b| b.node == node).map(|b| &b.text);
    let edit = |driver: &mut Driver, t: &mut Trace, nodes: &[NodeKey], turn: usize| {
        for &node in nodes {
            let mut text = text_of(node).unwrap().clone();
            if text.is_empty() {
                let mut style = computed(&world.tree, node).unwrap();
                style.padding[0] = StyleValue::Length(64 * (7 + turn as i32));
                t.read(Call::CoreSetStyle, || driver.set_style(id(node), &style))
                    .unwrap();
                t.skip(&[Call::CoreSetText], "the box edited holds no text");
            } else {
                // Longer by a character, and otherwise the text held.
                text.push(['y', 'z', 'w', 'v'][turn % 4]);
                while !t
                    .read(Call::CoreSetText, || driver.set_text(id(node), &text))
                    .unwrap()
                {}
                t.skip(&[Call::CoreSetStyle], "the box edited is a text");
            }
        }
    };
    if !world.prelude.is_empty() {
        let mut unread = Trace::unread();
        driver.begin();
        edit(&mut driver, &mut unread, &world.prelude, 3);
        flush(&mut driver, &mut unread, usize::MAX, false).expect("prelude flush finishes");
        end(&mut driver, &mut unread, true, false);
    }
    t.read(Call::CoreBegin, || driver.begin());
    edit(&mut driver, t, &world.edits, 0);
    let whole = flush(&mut driver, t, usize::MAX, false).expect("first edit flush finishes");
    end(&mut driver, t, false, false);
    t.read(Call::CoreBegin, || driver.begin());
    edit(&mut driver, t, &world.edits, 1);
    assert!(
        flush(&mut driver, t, whole / 2, false).is_none(),
        "cancelled flush finished"
    );
    end(&mut driver, t, false, false);
    t.read(Call::CoreBegin, || driver.begin());
    edit(&mut driver, t, &world.edits, 2);
    flush(&mut driver, t, usize::MAX, false).expect("flush finishes");
    end(&mut driver, t, true, false);
    // The box moved among its parent's children, which is the move the driver makes:
    // before the box now at its place, or to the end.
    let (mover, parent, index) = world.mover;
    if world.tree.parent(mover) == Some(parent) {
        let siblings = world.tree.children(parent).iter().filter(|c| **c != mover);
        let before = siblings.copied().nth(index).map(id);
        t.read(Call::CoreBegin, || driver.begin());
        t.read(Call::CorePlace, || {
            driver.place_before(id(mover), id(parent), before)
        })
        .unwrap();
        flush(&mut driver, t, usize::MAX, false).expect("flush finishes");
        end(&mut driver, t, true, false);
    } else {
        t.skip(
            &[Call::CorePlace],
            "the world moves a box to another parent",
        );
    }
    // The core changes the kind of a text that comes or goes. The turn is rolled back,
    // and only its edits are read: the box and its layout are what they were.
    let first = world.edits[0];
    if text_of(first).unwrap().is_empty() {
        t.skip(&[Call::CoreSetKind], "the box edited holds no text");
    } else {
        driver.begin();
        for kind in [LayoutKind::AbsentText, LayoutKind::Text] {
            t.read(Call::CoreSetKind, || driver.set_kind(id(first), kind))
                .unwrap();
        }
        end(&mut driver, &mut Trace::unread(), false, false);
    }
    t.read(Call::CoreBegin, || driver.begin());
    t.read(Call::CoreConstrain, || {
        driver.constrain_root(id(world.roots[0]), viewport(430))
    })
    .unwrap();
    flush(&mut driver, t, usize::MAX, false).expect("flush finishes");
    end(&mut driver, t, true, false);
    t.read(Call::CoreBegin, || driver.begin());
    let gone = id(world.edits[0]);
    while !t.read(Call::CoreUnmount, || driver.unmount(gone)).unwrap() {}
    flush(&mut driver, t, usize::MAX, false).expect("flush finishes");
    end(&mut driver, t, true, false);
    let owner = t.read(Call::CoreRetire, || driver.retire());
    while !t.read(Call::OwnerStep, || owner.step(&mut Budget::new(1))) {}
    t.read(Call::OwnerDrop, || drop(owner));
}

pub fn wide_undo(world: World, t: &mut Trace) {
    let boxes = mounts(&world).expect("the driver admits this world");
    let mut driver = mounted(&boxes, &mut Trace::unread());
    let (child, parent, target) = world.mover;
    let siblings = world.tree.children(parent);
    assert_eq!(siblings[0], child);
    assert_eq!(target, siblings.len() - 1);
    let expected: Vec<_> = siblings
        .iter()
        .map(|&node| driver.solver_box(id(node)).unwrap().1)
        .collect();
    let (child, parent) = (id(child), id(parent));
    let assert_order = |driver: &Driver, expected: &[NodeKey]| {
        let (job, key) = driver.solver_box(parent).unwrap();
        assert_eq!(job.tree().children(key), expected);
    };
    assert_order(&driver, &expected);

    driver.begin();
    while !t.read(Call::CoreUnmount, || driver.unmount(child)).unwrap() {}
    assert_order(&driver, &expected[1..]);
    end(&mut driver, t, false, false);
    assert_order(&driver, &expected);

    driver.begin();
    t.read(Call::CorePlace, || driver.place_before(child, parent, None))
        .unwrap();
    let mut moved = expected.clone();
    moved.rotate_left(1);
    assert_order(&driver, &moved);
    end(&mut driver, t, false, false);
    assert_order(&driver, &expected);
}

/// `driven`, every poll of a flush and every step that ends a turn offered a large
/// budget, and only those read: the turn that mounts the boxes, and each edited box
/// given a new text or style in a turn rolled back and in one committed.
pub fn driven_whole(world: World, t: &mut Trace) {
    const WHOLE: [Call; 3] = [
        Call::CoreFlushPollWhole,
        Call::CoreCommitWhole,
        Call::CoreRollbackWhole,
    ];
    let Some(boxes) = mounts(&world) else {
        t.skip(
            &WHOLE,
            "the core's computed style does not carry the world's",
        );
        return;
    };
    let mut unread = Trace::unread();
    let mut driver = mounted_with(&boxes, &mut unread, t, true);
    for (turn, commit) in [(0, false), (2, true)] {
        driver.begin();
        for &node in &world.edits {
            let b = boxes.iter().find(|b| b.node == node).unwrap();
            if b.text.is_empty() {
                let mut style = computed(&world.tree, node).unwrap();
                style.padding[0] = StyleValue::Length(64 * (7 + turn));
                driver.set_style(id(node), &style).unwrap();
            } else {
                let text = format!("{}{}", b.text, ['y', 'z', 'w'][turn as usize]);
                while !driver.set_text(id(node), &text).unwrap() {}
            }
        }
        flush(&mut driver, t, usize::MAX, true).expect("flush finishes");
        end(&mut driver, t, commit, true);
    }
    let owner = driver.retire();
    while !owner.step(&mut Budget::new(u32::MAX)) {}
}
