#[path = "support/host.rs"]
mod host;

#[path = "support/tree.rs"]
#[allow(dead_code)]
mod tree;

use exact_scene_focus::{
    find, Address, Arrow, Axis, Child, Composite, Direction, Node, Position, Query, Target,
};
use host::{
    ArrowInput, Completion, Cursor, Decision, Effect, Host, Observation, Restore, Seed, Window,
};
use std::cell::Cell;
use tree::{control, Reader, Tree};

const A: Address = Address(3, 100, 1, 8);
const A_AX: Address = Address(3, 100, 2, 8);
const REINSERTED: Address = Address(3, 100, 1, 9);
const B: Address = Address(3, 101, 1, 10);
const LIST: Address = Address(3, 0, 0, 1);
const KEYBOARD_CHANGE: Observation =
    Observation { keyboard: Some((Some(A), Some(B))), descendant: None };
const DESCENDANT_CHANGE: Observation = Observation { keyboard: None, descendant: Some((10, 12)) };

fn check(yes: bool, failure: &'static str) -> Result<(), &'static str> {
    if yes {
        Ok(())
    } else {
        Err(failure)
    }
}

fn reuse(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host { responder: Some(A), focused: Some(A), cell: Some(A), ..Host::default() };
    let before = host.clone();
    for decision in [Decision::Abort, Decision::Refuse] {
        host.rebind(B, LIST, decision, seed);
        check(host == before, "rejected rebind changed the host")?;
    }
    host.rebind(A, LIST, Decision::Accept, seed);
    check(host == before, "physical move of the same mount changed focus")?;
    host.rebind(B, LIST, Decision::Accept, seed);
    check(
        host.focused == Some(LIST)
            && host.responder == Some(LIST)
            && host.effects == [Effect::Resign(A), Effect::Rebind(B)],
        "focused cell must resign before rebind",
    )?;
    let rebound = host.clone();
    host.autofocus(B, 19, Decision::Abort);
    check(host == rebound, "aborted mount consumed autofocus")?;
    host.autofocus(B, 19, Decision::Refuse);
    check(host == rebound, "refused mount consumed autofocus")?;
    host.autofocus(B, 19, Decision::Accept);
    check(
        host.focused == Some(B) && host.consumed.contains(&(B, 19)),
        "new mount missed autofocus",
    )?;
    let landed = host.clone();
    host.autofocus(B, 19, Decision::Accept);
    check(host == landed, "autofocus serial was consumed twice")
}

fn restore(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host { responder: Some(B), focused: Some(B), ..Host::default() };
    let target = Restore { keyboard: A, accessibility: A_AX, fallback: LIST };
    let mut window = Window::default();
    window.mounts.insert((3, 100), 8);
    let before = host.clone();
    for decision in [Decision::Abort, Decision::Refuse] {
        host.dismiss(9, target, &window, decision, seed);
        check(host == before, "uncommitted close requested restoration")?;
    }

    host.dismiss(9, target, &window, Decision::Accept, seed);
    check(host.effects == [Effect::Realize(A)], "offscreen invoker was lost")?;
    check(host.focused == Some(B) && host.accessibility.is_none(), "restored before attach")?;
    let pending = host.clone();
    host.complete(8, Completion::Attached(A, Decision::Accept), seed);
    host.complete(9, Completion::Attached(REINSERTED, Decision::Accept), seed);
    check(host == pending, "stale request or wrong incarnation landed")?;
    host.complete(9, Completion::Attached(A_AX, Decision::Accept), seed);
    check(host.keyboard_and_ax() == (Some(B), Some(A_AX)), "AX landing moved the keyboard")?;
    host.complete(9, Completion::Attached(A, Decision::Accept), seed);
    check(host.keyboard_and_ax() == (Some(A), Some(A_AX)), "matching attach did not restore")?;
    let restored = host.clone();
    host.complete(9, Completion::Attached(A, Decision::Accept), seed);
    check(host == restored, "restore landed twice")?;

    window.mounts.remove(&(3, 100));
    let mut deleted = host.clone();
    deleted.dismiss(10, target, &window, Decision::Accept, seed);
    check(deleted.keyboard_and_ax() == (Some(LIST), Some(LIST)), "deleted item missed fallback")?;

    window.mounts.insert((3, 100), 9);
    window.attached.insert(REINSERTED);
    let mut reinserted = host.clone();
    reinserted.dismiss(11, target, &window, Decision::Accept, seed);
    check(
        reinserted.keyboard_and_ax() == (Some(LIST), Some(LIST)),
        "retired incarnation missed fallback",
    )?;

    window.mounts.insert((3, 100), 8);
    window.attached.extend([A, A_AX]);
    host.dismiss(12, target, &window, Decision::Accept, seed);
    check(
        host.keyboard_and_ax() == (Some(A), Some(A_AX)) && host.deferred_restore.is_none(),
        "attached return target missed landing",
    )
}

impl Host {
    fn keyboard_and_ax(&self) -> (Option<Address>, Option<Address>) {
        (self.focused, self.accessibility)
    }
}

fn repeated_arrow(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host {
        responder: Some(LIST),
        focused: Some(LIST),
        applied_descendant: 10,
        descendant: 10,
        marked: true,
        ..Host::default()
    };
    let group = Composite {
        len: 3,
        preferred: None,
        container_entry: true,
        axis: Axis::Horizontal,
        wrap: false,
        ends: true,
        aria_disabled_focusable: false,
        unprojected: false,
    };
    let mut tree = Tree { active: Some(1), ..Tree::default() };
    tree.add(1, None, Node { composite: Some(group), ..control() });
    for key in [10, 11, 12] {
        tree.add(key, Some(1), control());
    }
    tree.set_members(1, vec![10, 11, 12]);
    let counts = Cell::default();
    let reader = Reader::new(&tree, &counts);
    let mut input =
        ArrowInput { key: Arrow::Right, direction: Direction::Ltr, editor_owns_key: true };
    let before = host.clone();
    host.arrow(&reader, input, |_| panic!("editor owns the key"), seed);
    check(host == before, "candidate key moved composite focus")?;
    host.marked = false;
    input.editor_owns_key = false;
    let mut refused = host.clone();
    refused.arrow(&reader, input, |_| false, seed);
    check(refused == host, "refused arrow changed live focus")?;
    let mut offers = vec![];
    refused.arrow(
        &reader,
        input,
        |target| {
            offers.push(target);
            target == Target::Mounted(12)
        },
        seed,
    );
    check(
        offers == [Target::Mounted(11), Target::Mounted(12)] && refused.descendant == 12,
        "arrow refusal did not continue",
    )?;
    input.direction = Direction::Rtl;
    refused.arrow(&reader, input, |_| true, Seed::None);
    check(refused.descendant == 11, "writing direction did not reverse the arrow")?;
    input.direction = Direction::Ltr;
    host.arrow(&reader, input, |_| true, seed);
    host.arrow(&reader, input, |_| true, seed);
    check(
        (host.descendant, host.applied_descendant, host.responder) == (12, 10, Some(LIST)),
        "second arrow restarted at the applied descendant",
    )?;
    let mut both = host.clone();
    host.settle();
    check(
        host.effects == [Effect::Observed(DESCENDANT_CHANGE)],
        "repeat posted more than one settled change",
    )?;
    both.land(B, Decision::Accept, seed);
    both.settle();
    check(
        both.effects
            == [Effect::Observed(Observation {
                keyboard: Some((Some(LIST), Some(B))),
                descendant: DESCENDANT_CHANGE.descendant,
            })],
        "settlement lost an independent focus change",
    )
}

fn marked_tab(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host { responder: Some(A), focused: Some(A), marked: true, ..Host::default() };
    host.land(B, Decision::Accept, seed);
    host.settle();
    host.settle();
    check(
        host.focused == Some(B)
            && !host.marked
            && host.effects == [Effect::EditorCommit, Effect::Observed(KEYBOARD_CHANGE)],
        "editor commit must precede a single focus observation",
    )
}

fn refused_report(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host { responder: Some(A), focused: Some(A), marked: true, ..Host::default() };
    let before = host.clone();
    for decision in [Decision::Abort, Decision::Refuse] {
        host.land(B, decision, seed);
        check(host == before, "unaccepted native landing changed session state")?;
    }
    host.land(B, Decision::Accept, seed);
    check(host.focused == Some(B), "accepted landing lost the new key")?;
    for (shown, held, decision) in [(1, 1, Decision::Refuse), (1, 2, Decision::Accept)] {
        let mut report = host.clone();
        report.report(shown, held, decision, seed);
        check(
            report.pending.is_none() && report.focused == Some(B) && report.responder == Some(B),
            "rejected report reapplied old focus",
        )?;
        check(
            report.effects == [Effect::EditorCommit],
            "rejected report delivered an observation",
        )?;
    }
    host.report(2, 2, Decision::Accept, seed);
    check(
        host.effects == [Effect::EditorCommit, Effect::Observed(KEYBOARD_CHANGE)],
        "valid report never settled",
    )
}

#[test]
fn awaited_focused_cell_reuse() {
    assert_eq!(reuse(Seed::None), Ok(()));
}

#[test]
fn awaited_offscreen_invoker_restore() {
    assert_eq!(restore(Seed::None), Ok(()));
}

#[test]
fn awaited_two_arrows_before_revision() {
    assert_eq!(repeated_arrow(Seed::None), Ok(()));
}

#[test]
fn awaited_tab_during_marked_text() {
    assert_eq!(marked_tab(Seed::None), Ok(()));
}

#[test]
fn awaited_refused_landing_report() {
    assert_eq!(refused_report(Seed::None), Ok(()));
}

type NativeFailure = (fn(Seed) -> Result<(), &'static str>, Seed, &'static str);

#[test]
fn seeded_native_failures_are_refused_by_their_acceptance_paths() {
    let cases: [NativeFailure; 6] = [
        (reuse, Seed::FollowCell, "focused cell must resign before rebind"),
        (restore, Seed::FallbackOffscreen, "offscreen invoker was lost"),
        (repeated_arrow, Seed::RestartArrow, "second arrow restarted at the applied descendant"),
        (repeated_arrow, Seed::DropDescendant, "settlement lost an independent focus change"),
        (
            marked_tab,
            Seed::FocusBeforeCommit,
            "editor commit must precede a single focus observation",
        ),
        (refused_report, Seed::ReplayRefusedReport, "rejected report reapplied old focus"),
    ];
    for (accept, seed, expected) in cases {
        let actual = accept(seed);
        eprintln!("native seed: {actual:?}");
        assert_eq!(actual, Err(expected));
    }
}

fn pending_completions(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host { focused: Some(B), responder: Some(B), ..Host::default() };
    let mut window = Window::default();
    window.mounts.insert((3, 100), 8);
    let target = Restore { keyboard: A, accessibility: A_AX, fallback: LIST };
    host.dismiss(9, target, &window, Decision::Accept, Seed::None);
    let pending = host.clone();
    host.complete(9, Completion::Attached(A, Decision::Abort), seed);
    check(host == pending, "aborted attachment changed the pending restore")?;
    host.complete(8, Completion::Retired(A), seed);
    check(host == pending, "stale retirement changed the pending restore")?;
    let mut retired = pending.clone();
    retired.complete(9, Completion::Retired(A), seed);
    check(
        retired.keyboard_and_ax() == (Some(LIST), Some(LIST)) && retired.deferred_restore.is_none(),
        "retirement after dismissal did not take both fallbacks",
    )?;

    let mut refused = pending.clone();
    refused.complete(9, Completion::Attached(A, Decision::Refuse), seed);
    check(
        refused.keyboard_and_ax() == (Some(LIST), None),
        "native refusal did not take keyboard fallback",
    )?;
    refused.complete(9, Completion::Attached(A_AX, Decision::Refuse), seed);
    check(
        refused.keyboard_and_ax() == (Some(LIST), Some(LIST)) && refused.deferred_restore.is_none(),
        "native refusal did not take accessibility fallback",
    )?;

    for decision in [Decision::Refuse, Decision::Abort] {
        host.observe(10, Cursor::Keyboard, Some(B), decision, seed);
        check(host == pending, "rejected focus observation consumed restore authority")?;
    }
    host.observe(10, Cursor::Keyboard, Some(B), Decision::Accept, seed);
    host.complete(9, Completion::Attached(A, Decision::Accept), seed);
    host.complete(9, Completion::Attached(A_AX, Decision::Accept), seed);
    check(
        host.keyboard_and_ax() == (Some(B), Some(A_AX)) && host.deferred_restore.is_none(),
        "newer keyboard observation did not supersede restore",
    )?;

    let mut observed_ax = pending.clone();
    observed_ax.observe(10, Cursor::Accessibility, Some(B), Decision::Accept, seed);
    observed_ax.complete(9, Completion::Attached(A_AX, Decision::Accept), seed);
    observed_ax.complete(9, Completion::Attached(A, Decision::Accept), seed);
    check(
        observed_ax.keyboard_and_ax() == (Some(A), Some(B))
            && observed_ax.deferred_restore.is_none(),
        "newer accessibility observation did not supersede restore",
    )?;

    window.attached.extend([A, A_AX]);
    window.refused.insert(A);
    let mut immediate = pending;
    immediate.dismiss(12, target, &window, Decision::Accept, seed);
    check(
        immediate.keyboard_and_ax() == (Some(LIST), Some(A_AX))
            && immediate.deferred_restore.is_none(),
        "immediate native refusal did not take fallback",
    )?;

    window.mounts.remove(&(3, 100));
    window.mounts.insert((4, 100), 8);
    window.attached.insert(Address(4, 100, 1, 8));
    host.dismiss(13, target, &window, Decision::Accept, seed);
    check(
        host.keyboard_and_ax() == (Some(LIST), Some(LIST)),
        "cross-list move did not use fallback",
    )
}

fn removal(seed: Seed) -> Result<(), &'static str> {
    let mut host = Host { focused: Some(A), responder: Some(A), ..Host::default() };
    let gap = Position { parent: 7, slot: 2 };
    let before = host.clone();
    for decision in [Decision::Refuse, Decision::Abort] {
        host.remove(4, A, gap, decision, seed);
        check(host == before, "unaccepted removal changed keyboard focus")?;
    }
    host.remove(4, A, gap, Decision::Accept, seed);
    host.settle();
    check(
        host.focused.is_none() && host.responder.is_none() && host.removed_anchor == Some((4, gap)),
        "removal lost the restart gap",
    )?;
    check(
        host.effects
            == [
                Effect::Resign(A),
                Effect::Observed(Observation { keyboard: Some((Some(A), None)), descendant: None }),
            ],
        "removal did not settle without a responder",
    )
}

#[test]
fn seeded_pending_restore_completes_and_supersedes_by_authority() {
    assert_eq!(pending_completions(Seed::None), Ok(()));
    assert_eq!(
        pending_completions(Seed::ForgetFallback),
        Err("retirement after dismissal did not take both fallbacks")
    );
    assert_eq!(
        pending_completions(Seed::IgnoreNewFocus),
        Err("newer keyboard observation did not supersede restore")
    );
}

#[test]
fn seeded_removed_responder_observes_an_empty_destination() {
    assert_eq!(removal(Seed::None), Ok(()));
    assert_eq!(removal(Seed::DropRemovalGap), Err("removal lost the restart gap"));
}

#[test]
fn next_field_realizes_then_lands_on_the_matching_item() {
    let mut tree = Tree { active: Some(1), ..Tree::default() };
    tree.add(1, None, Node::default());
    tree.add(3, Some(1), Node::default());
    tree.add(7, Some(3), Node { editable: true, ..control() });
    tree.add(8, Some(3), Node::default());
    tree.items.remove(&8);
    tree.unrealized.insert(8, Child::Unrealized { address: A, editable: true });
    tree.add(9, Some(1), Node { editable: true, ..control() });

    let counts = Cell::default();
    let reader = Reader::new(&tree, &counts);
    let mut host = Host { focused: Some(B), responder: Some(B), ..Host::default() };
    let target = find(&reader, Query::NextField(7), |target| {
        if let Target::Realize(address) = target {
            host.realize_keyboard(9, address);
        }
        true
    })
    .unwrap();
    assert_eq!(target, Some(Target::Realize(A)));
    assert_eq!(host.effects, [Effect::Realize(A)]);
    assert_eq!(host.responder, Some(B));
    let before = host.clone();
    host.complete(9, Completion::Attached(REINSERTED, Decision::Accept), Seed::None);
    assert_eq!(host, before);
    host.complete(9, Completion::Attached(A, Decision::Accept), Seed::None);
    host.settle();
    assert_eq!(host.responder, Some(A));
    assert!(host.deferred_restore.is_none());
}
