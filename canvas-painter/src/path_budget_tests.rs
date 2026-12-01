use super::*;
use exact_canvas::list::Writer;
use std::{
    cell::Cell,
    ops::{Deref, DerefMut},
};

/// Count each verb read, including a scan that stops at the first segment.
#[derive(Default)]
pub(super) struct Verbs {
    items: Vec<Verb>,
    visits: Cell<usize>,
}

impl Deref for Verbs {
    type Target = Vec<Verb>;
    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

impl DerefMut for Verbs {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.items
    }
}

impl Verbs {
    pub(super) fn iter(&self) -> impl Iterator<Item = &Verb> {
        self.items
            .iter()
            .inspect(|_| self.visits.set(self.visits.get() + 1))
    }
}

#[test]
fn held_path_refuses_a_changed_width_before_building_the_path() {
    let mut cx = Context::new([32; 2]).unwrap();
    let mut path = Writer::new();
    path.op(Op::MoveTo, &[0., 0.]);
    for x in 1..1024 {
        path.op(Op::LineTo, &[x as f64, 1.]);
    }
    path.op(Op::Stroke, &[]);
    cx.translate(&[&path.finish()]).unwrap();
    let mut stroke = Writer::new();
    stroke.op(Op::LineWidth, &[2.]);
    stroke.op(Op::Stroke, &[]);
    #[cfg(debug_assertions)]
    let built = cx.work.path_verbs;
    cx.retained = RECORDING_POINTS - 1;
    cx.current.verbs.visits.set(0);
    let error = cx.translate(&[&stroke.finish()]).unwrap_err();
    assert_eq!(error, CanvasError::Exhausted("a stroke centerline"));
    #[cfg(debug_assertions)]
    assert_eq!(cx.work.path_verbs - built, 0);
    assert_eq!(cx.current.verbs.visits.get(), 0);
}

#[test]
fn held_moves_take_no_verb_visits_per_stroke() {
    let mut cx = Context::new([32; 2]).unwrap();
    let mut moves = Writer::new();
    for x in 0..1000 {
        moves.op(Op::MoveTo, &[x as f64, 0.]);
    }
    cx.translate(&[&moves.finish()]).unwrap();
    let mut strokes = Writer::new();
    for _ in 0..100 {
        strokes.op(Op::Stroke, &[]);
    }
    cx.current.verbs.visits.set(0);
    cx.translate(&[&strokes.finish()]).unwrap();
    assert_eq!(cx.current.verbs.visits.get(), 0);
}

fn callback(cx: &mut Context, records: &[(Op, &[f64])]) -> Result<PaintList, CanvasError> {
    let mut list = Writer::new();
    for &(op, operands) in records {
        list.op(op, operands);
    }
    cx.translate(&[&list.finish()])
}

#[test]
fn the_flatten_spends_the_reservation_and_leaves_no_unused_credit() {
    // Two verbs, four stored points, two flattened points.
    let curve: &[(Op, &[f64])] = &[
        (Op::MoveTo, &[0., 0.]),
        (Op::CubicTo, &[1., 0., 2., 0., 3., 0.]),
    ];
    let fill = (Op::Fill, &[0.][..]);
    let mut cx = Context::new([32; 2]).unwrap();
    callback(&mut cx, curve).unwrap();
    cx.retained = RECORDING_POINTS - 3;
    assert_eq!(
        callback(&mut cx, &[fill]).unwrap_err(),
        CanvasError::Exhausted("a flattened path")
    );
    assert_eq!(cx.current.verbs.visits.get(), 0);

    cx.retained = RECORDING_POINTS - 4;
    assert_eq!(
        callback(&mut cx, &[fill, (Op::ClosePath, &[])]).unwrap_err(),
        CanvasError::Exhausted("a path verb")
    );
    callback(&mut cx, &[fill, fill]).unwrap();
    let visited = cx.current.verbs.visits.get();
    cx.retained = RECORDING_POINTS - 3;
    let shadow: &[(Op, &[f64])] = &[
        (Op::ShadowColor, &[0., 0., 0., 1.]),
        (Op::ShadowOffset, &[0., 1.]),
        fill,
    ];
    assert_eq!(
        callback(&mut cx, shadow).unwrap_err(),
        CanvasError::Exhausted("a shadow outline")
    );
    assert_eq!(cx.current.verbs.visits.get(), visited);
}

#[test]
fn current_and_temporary_paths_restore_their_painted_fact_with_their_verbs() {
    let mut cx = Context::new([32; 2]).unwrap();
    let moves: &[(Op, &[f64])] = &[(Op::MoveTo, &[1., 1.]), (Op::PathMoveTo, &[2., 2.])];
    let closes: &[(Op, &[f64])] = &[(Op::ClosePath, &[]), (Op::PathClose, &[])];
    callback(&mut cx, moves).unwrap();
    let invalid = (Op::LineWidth, &[-1.][..]);
    // Roll back an append, then an append followed by two clears.
    for clear in [false, true] {
        let mut edits = closes.to_vec();
        if clear {
            edits.extend([(Op::Reset, &[][..]), (Op::Reset, &[])]);
        }
        edits.push(invalid);
        assert!(callback(&mut cx, &edits).is_err());
        for g in [&cx.current, &cx.temporary] {
            assert_eq!((g.painted, g.verbs.len(), g.points), (false, 1, 1));
        }
    }

    callback(&mut cx, closes).unwrap();
    let clear: &[(Op, &[f64])] = &[(Op::BeginPath, &[]), (Op::StrokePath, &[])];
    let mut refused = clear.to_vec();
    refused.extend(moves);
    refused.push(invalid);
    assert!(callback(&mut cx, &refused).is_err());
    for g in [&cx.current, &cx.temporary] {
        assert_eq!((g.painted, g.verbs.len(), g.points), (true, 2, 2));
    }
    callback(&mut cx, clear).unwrap();
    for g in [&cx.current, &cx.temporary] {
        assert_eq!((g.painted, g.verbs.len(), g.points), (false, 0, 0));
    }
}
