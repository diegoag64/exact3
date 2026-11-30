//! The font rows that move glyphs (LLP 1019 §13 D10): `font-weight`,
//! `font-stretch` and `font-variation-settings` change advances, so no
//! compositor can play them. A `transition` or `@keyframes` that moves one
//! plays in a motion engine of the runner's own; each frame writes the
//! presented value as a presentation-only commit, and layout follows it as
//! it follows any commit. The web links none of this: the browser plays the
//! CSS the rows emit.
//!
//! A change is CSS Transitions §3's. The before-change value is the
//! computed one presented before the commit; the after-change value leaves
//! transitions out (a moving row's target); and a node whose own
//! `transition` covers a row it inherits starts one when an ancestor's
//! value changes. While such a node's row moves the runner writes it, and
//! at rest it clears the write, so the node inherits again.
//!
//! `font-variation-settings` moves axis by axis: the engine keys each axis
//! as a node of its own, its tag above the view's id. Two values that name
//! the same axes interpolate each; two that name different ones change at
//! once, CSS's discrete step for a transition (CSS Fonts 4 §7.2).
use super::*;
use exact_kernel::style::FontVariations;
use exact_kernel::{Op, StyleId, StyleMask, StyleProps};
use exact_motion::{Change, Engine, Property, Transitions, Value};
use std::collections::{BTreeMap, BTreeSet};

mod present;

/// How a runner makes its font-axis engine, when linked.
pub type TextAxesLink = Option<fn() -> Engine>;

/// One font row the runner moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    Weight,
    Stretch,
    Axes,
}

const ROWS: [Row; 3] = [Row::Weight, Row::Stretch, Row::Axes];

impl Row {
    fn id(self) -> StyleId {
        match self {
            Row::Weight => StyleId::FontWeight,
            Row::Stretch => StyleId::FontStretch,
            Row::Axes => StyleId::FontVariationSettings,
        }
    }

    fn property(self) -> Property {
        match self {
            Row::Weight => Property::FontWeight,
            Row::Stretch => Property::FontStretch,
            Row::Axes => Property::FontVariationSettings,
        }
    }

    fn of(property: Property) -> Option<Row> {
        ROWS.into_iter().find(|r| r.property() == property)
    }
}

/// A row's value.
#[derive(Debug, Clone, PartialEq)]
enum Shown {
    Number(f64),
    Axes(FontVariations),
}

fn read(style: &StyleProps, row: Row) -> Shown {
    match row {
        Row::Weight => Shown::Number(f64::from(style.font_weight)),
        Row::Stretch => Shown::Number(f64::from(style.font_stretch)),
        Row::Axes => Shown::Axes(style.font_variation_settings),
    }
}

fn write(patch: &mut StyleProps, row: Row, value: &Shown) {
    match (row, value) {
        // A weight is a whole number on the wire: the steps are 1 of 1000.
        (Row::Weight, Shown::Number(n)) => patch.font_weight = n.round().clamp(1.0, 1000.0) as u16,
        (Row::Stretch, Shown::Number(n)) => patch.font_stretch = *n as f32,
        (Row::Axes, Shown::Axes(axes)) => patch.font_variation_settings = *axes,
        _ => return,
    }
    patch.mask.set(row.id());
}

/// The engine's key for a view's own rows.
fn key(view: ViewId) -> u64 {
    u64::from(view)
}

/// The engine's key for one variation axis of a view.
fn axis_key(view: ViewId, tag: u32) -> u64 {
    (u64::from(tag) << 32) | u64::from(view)
}

/// The axes as engine values.
fn axis_values(axes: &FontVariations) -> impl Iterator<Item = (u32, Value)> + '_ {
    axes.axes()
        .iter()
        .map(|(tag, v)| (*tag, Value::axis(*tag, f64::from(*v))))
}

fn sorted_tags(axes: &FontVariations) -> Vec<u32> {
    let mut tags: Vec<u32> = axes.axes().iter().map(|(t, _)| *t).collect();
    tags.sort_unstable();
    tags
}

/// A row the runner presents: where it moves to, and whether the node only
/// inherits it (then the runner's write is cleared at rest).
#[derive(Debug)]
struct Moving {
    target: Shown,
    inherited: bool,
}

/// The font-axis engine, made at the first change a transition or an
/// animation moves, and what the runner presents through it.
#[derive(Default)]
pub(super) struct TextAxes {
    engine: Option<Box<Engine>>,
    moving: BTreeMap<(ViewId, Row), Moving>,
    /// Rows whose presentation commit was atomically rejected and must retry
    /// on the next settle or frame (preserving target and inheritance cleanup).
    pending: BTreeSet<(ViewId, Row)>,
    /// Nodes whose own `transition` or `animation` row names a font row.
    watched: BTreeSet<ViewId>,
    /// Per node, the axes its `font-variation-settings` keyframes name.
    keyframed: BTreeMap<ViewId, Vec<u32>>,
}

impl TextAxes {
    /// Whether a font axis is moving or has a deferred presentation retry.
    pub(super) fn running(&self) -> bool {
        !self.pending.is_empty() || self.engine.as_ref().is_some_and(|e| !e.quiescent())
    }

    /// When the last one ends, milliseconds.
    pub(super) fn settle_ms(&self) -> Option<f64> {
        let engine_ms = self
            .engine
            .as_ref()
            .and_then(|e| e.settle_time())
            .map(|s| s * 1000.0);
        if !self.pending.is_empty() {
            Some(engine_ms.unwrap_or(0.0))
        } else {
            engine_ms
        }
    }
}

/// What a commit's ops change, read before they apply.
pub(super) struct AxesBefore {
    /// Each row that may move, and the value presented before the commit.
    rows: Vec<(ViewId, Row, Shown)>,
    /// The rows the ops set on the node itself.
    own: BTreeSet<(ViewId, Row)>,
    /// Views whose transition declaration changes, even without a font edit.
    declarations: BTreeSet<ViewId>,
    /// The views the ops destroy, subtrees included.
    destroyed: Vec<ViewId>,
}

impl AxesBefore {
    /// One commit applied in phases (`scrollIntoView`'s), prepared phase by
    /// phase: `later`, read before its phase, joins what the earlier phases
    /// read. A row keeps the value presented before the first phase that
    /// changes it, and a node an earlier phase created (`created`) had none,
    /// as `prepare_text_axes` skips a node the commit creates.
    pub(super) fn join(
        first: Option<Self>,
        later: Option<Self>,
        created: &BTreeSet<ViewId>,
    ) -> Option<Self> {
        let Some(later) = later else { return first };
        let mut first = first.unwrap_or(AxesBefore {
            rows: Vec::new(),
            own: BTreeSet::new(),
            declarations: BTreeSet::new(),
            destroyed: Vec::new(),
        });
        let seen: BTreeSet<_> = first.rows.iter().map(|(v, r, _)| (*v, *r)).collect();
        first.rows.extend(
            (later.rows.into_iter())
                .filter(|(v, r, _)| !created.contains(v) && !seen.contains(&(*v, *r))),
        );
        first.own.extend(later.own);
        first.declarations.extend(later.declarations);
        first.destroyed.extend(later.destroyed);
        Some(first)
    }
}

impl<D: DataSource> Runner<D> {
    /// Before `ops` apply: font edits with their presented values, inherited
    /// changes on watched nodes, and transition declarations. Nothing changes
    /// here, so a refused commit has nothing to undo.
    pub(super) fn prepare_text_axes(&self, ops: &[Op]) -> Option<AxesBefore> {
        self.links.text_axes?;
        let mut changed: BTreeSet<(ViewId, Row)> = BTreeSet::new();
        let mut own = BTreeSet::new();
        let mut declarations = BTreeSet::new();
        let mut destroyed = Vec::new();
        for op in ops {
            let (id, mask, sets) = match op {
                Op::SetStyle { id, patch } => (*id, patch.mask, true),
                Op::ClearStyle { id, mask, .. } => (*id, *mask, false),
                Op::DestroyView { id } => {
                    if let Some(node) = self.kernel.node(*id) {
                        let arena = self.kernel.arena();
                        let slots = arena.subtree(node.key.index);
                        destroyed.extend(slots.into_iter().map(|s| arena.local_id(s)));
                    }
                    continue;
                }
                _ => continue,
            };
            if self.kernel.node(id).is_none() {
                continue;
            }
            if mask.has(StyleId::Transition)
                && ROWS
                    .iter()
                    .any(|row| self.text_axes.moving.contains_key(&(id, *row)))
            {
                declarations.insert(id);
            }
            for row in ROWS.into_iter().filter(|r| mask.has(r.id())) {
                changed.insert((id, row));
                if sets {
                    own.insert((id, row));
                }
            }
        }
        if changed.is_empty() && declarations.is_empty() && destroyed.is_empty() {
            return None;
        }
        // A moving node still inherits target changes after its declaration
        // becomes unset, even though it can no longer start a transition.
        let mut rows: BTreeSet<(ViewId, Row)> = changed.clone();
        let watched = self
            .text_axes
            .watched
            .iter()
            .copied()
            .chain(self.text_axes.moving.keys().map(|(view, _)| *view));
        for view in watched {
            let Some(node) = self.kernel.node(view) else {
                continue;
            };
            let mut cur = node.parent;
            while let Some(at) = cur {
                for row in ROWS {
                    let inherits = !node.style.mask.has(row.id())
                        || self
                            .text_axes
                            .moving
                            .get(&(view, row))
                            .is_some_and(|m| m.inherited);
                    if inherits && changed.contains(&(at, row)) {
                        rows.insert((view, row));
                    }
                }
                cur = self.kernel.node(at).and_then(|n| n.parent);
            }
        }
        let rows = rows
            .into_iter()
            .filter_map(|(view, row)| {
                let node = self.kernel.node(view)?;
                Some((view, row, node.computed_row(row.id(), |s| read(s, row))))
            })
            .collect();
        Some(AxesBefore {
            rows,
            own,
            declarations,
            destroyed,
        })
    }

    /// After a commit applied: start, retarget or drop what its changes
    /// move, and write the values presented now as one more commit, which
    /// `receipt` takes in.
    pub(super) fn settle_text_axes(
        &mut self,
        before: Option<AxesBefore>,
        receipt: &CommitReceipt,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(make) = self.links.text_axes else {
            return Ok(None);
        };
        let before = before.unwrap_or(AxesBefore {
            rows: Vec::new(),
            own: BTreeSet::new(),
            declarations: BTreeSet::new(),
            destroyed: Vec::new(),
        });
        for view in &before.destroyed {
            self.forget_text_axes(*view);
        }
        // Who watches: a node's own `transition` and `animation` rows.
        let arena = self.kernel.arena();
        let mut animated = Vec::new();
        for node_key in exact_kernel::motion::receipt_nodes(receipt) {
            let view = arena.local_id(node_key.index);
            let Some(node) = self.kernel.node(view).filter(|n| n.key == node_key) else {
                continue;
            };
            let covers = (node.style.transition.0.iter())
                .any(|t| ROWS.iter().any(|r| t.property.covers(r.property())));
            let animates = !node.style.animation.0.is_empty()
                && (node.style.animation.properties().into_iter()).any(|p| Row::of(p).is_some());
            if covers || animates {
                self.text_axes.watched.insert(view);
            } else {
                self.text_axes.watched.remove(&view);
            }
            let had = self.text_axes.keyframed.contains_key(&view)
                || (self.text_axes.engine.as_ref())
                    .is_some_and(|e| !e.animation_plays(key(view)).is_empty());
            if animates || had {
                animated.push(view);
            }
        }
        let mut dirty: BTreeSet<(ViewId, Row)> = BTreeSet::new();
        // Parents first: a child's after-change value is its parent's.
        let mut rows = before.rows;
        rows.sort_by_cached_key(|(view, row, _)| (self.depth(*view), *view, *row));
        let now = self.now_ms / 1000.0;
        for (view, row, shown) in rows {
            if self.kernel.node(view).is_none() {
                continue;
            }
            let inherits = !before.own.contains(&(view, row)) && {
                let node = self.kernel.node(view).expect("live");
                let ours = self
                    .text_axes
                    .moving
                    .get(&(view, row))
                    .is_some_and(|m| m.inherited);
                !node.style.mask.has(row.id()) || ours
            };
            let target = if inherits {
                self.target_of(view, row, true)
            } else {
                self.kernel
                    .node(view)
                    .map(|n| read(n.style, row))
                    .expect("live")
            };
            let transitions =
                exact_kernel::motion::transitions(self.kernel.node(view).expect("live").style);
            let engine = self
                .text_axes
                .engine
                .get_or_insert_with(|| Box::new(make()));
            let at = now.max(engine.now());
            let _ = engine.advance(at);
            if moves(engine, view, row, &shown, &target, transitions) {
                self.text_axes.moving.insert(
                    (view, row),
                    Moving {
                        target,
                        inherited: inherits,
                    },
                );
                dirty.insert((view, row));
            }
        }
        for view in before.declarations {
            let Some(node) = self.kernel.node(view) else {
                continue;
            };
            let transitions = exact_kernel::motion::transitions(node.style);
            let Some(engine) = self.text_axes.engine.as_mut() else {
                continue;
            };
            let _ = engine.advance(now.max(engine.now()));
            for row in ROWS {
                if dirty.contains(&(view, row)) {
                    continue;
                }
                let Some(moving) = self.text_axes.moving.get(&(view, row)) else {
                    continue;
                };
                // The kernel holds presentation; a declaration edit observes
                // the saved target so coverage alone decides cancellation.
                let target = &moving.target;
                if moves(engine, view, row, target, target, transitions.clone()) {
                    dirty.insert((view, row));
                }
            }
        }
        for &view in &animated {
            self.animate_text_axes(view, make, &mut dirty);
        }
        self.commit_text_axes(dirty)
    }

    fn handle_text_axes_apply_error(
        &mut self,
        error: exact_kernel::KernelError,
        retry_rows: BTreeSet<(ViewId, Row)>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        if matches!(
            error,
            exact_kernel::KernelError::Apply(exact_kernel::ApplyError::Internal { .. })
        ) {
            // Partial arena mutation requires host reset; never swallow or arm a retry.
            return Err(error.into());
        }
        // Retain target/inheritance bookkeeping and queue these rows for retry on
        // the next settle or frame so inheriting children still clear stale
        // overrides and cancelled transitions still snap to committed targets.
        self.text_axes.pending.extend(retry_rows);
        self.log(format!("text axes presentation skipped: {error}"));
        Ok(None)
    }

    /// How many ancestors a view has.
    fn depth(&self, view: ViewId) -> usize {
        let mut depth = 0;
        let mut cur = self.kernel.node(view).and_then(|n| n.parent);
        while let Some(at) = cur {
            depth += 1;
            cur = self.kernel.node(at).and_then(|n| n.parent);
        }
        depth
    }

    /// A row's after-change value: the nearest own value up the tree, a
    /// moving row's target in place of what the runner presents, else the
    /// initial value. `skip_self` starts at the parent, for a node that
    /// inherits the row.
    fn target_of(&self, view: ViewId, row: Row, skip_self: bool) -> Shown {
        let mut cur = self.kernel.node(view);
        let mut own = !skip_self;
        while let Some(node) = cur {
            if own {
                if let Some(moving) = self.text_axes.moving.get(&(node.id, row)) {
                    return moving.target.clone();
                }
                if node.style.mask.has(row.id()) {
                    return read(node.style, row);
                }
            }
            // A platform control's start stops inheritance (LLP 1104 D4).
            if node.starts(row.id()) {
                break;
            }
            own = true;
            cur = node.parent.and_then(|p| self.kernel.node(p));
        }
        read(&StyleProps::default(), row)
    }

    /// Forget a destroyed view's rows and axes.
    fn forget_text_axes(&mut self, view: ViewId) {
        let axes = &mut self.text_axes;
        axes.watched.remove(&view);
        let mut tags = axes.keyframed.remove(&view).unwrap_or_default();
        for row in ROWS {
            axes.pending.remove(&(view, row));
            if let Some(Moving {
                target: Shown::Axes(list),
                ..
            }) = axes.moving.remove(&(view, row))
            {
                tags.extend(list.axes().iter().map(|(t, _)| *t));
            }
        }
        if let Some(engine) = axes.engine.as_mut() {
            engine.remove(key(view));
            for tag in tags {
                engine.remove(axis_key(view, tag));
            }
        }
    }

    /// When the last font-axis transition or finite animation ends,
    /// milliseconds; a host's `settle` takes the later of this and its own
    /// engine's.
    pub fn text_axes_settle_ms(&self) -> Option<f64> {
        self.text_axes.settle_ms()
    }
}

/// Feed one row's change to the engine: whether the runner now presents
/// it. A row the engine has not seen and no transition can start costs
/// nothing, so a frame task that sets a weight each frame stays cheap.
fn moves(
    engine: &mut Engine,
    view: ViewId,
    row: Row,
    before: &Shown,
    after: &Shown,
    transitions: Transitions,
) -> bool {
    let property = row.property();
    let starts = transitions
        .matching(property)
        .is_some_and(|t| t.governing(property).starts());
    let change = |node, value| Change {
        node,
        property,
        value,
        velocity: None,
    };
    match (before, after) {
        (Shown::Number(was), Shown::Number(now)) => {
            let node = key(view);
            let seen = engine.value(node, property).is_some();
            if !starts && !seen {
                return false;
            }
            if !seen {
                let _ = engine.observe(change(node, Value::scalar(*was)));
            }
            let _ = engine.set_transitions(node, transitions);
            let _ = engine.observe(change(node, Value::scalar(*now)));
            true
        }
        (Shown::Axes(was), Shown::Axes(now)) => {
            let seen: Vec<u32> = (was.axes().iter().chain(now.axes()))
                .map(|(t, _)| *t)
                .filter(|t| engine.value(axis_key(view, *t), property).is_some())
                .collect();
            if !starts && seen.is_empty() {
                return false;
            }
            // Different axes are a discrete step: no transition runs.
            let same = sorted_tags(was) == sorted_tags(now);
            for (tag, value) in axis_values(now) {
                let node = axis_key(view, tag);
                if same && !seen.contains(&tag) {
                    let at = was.get(&tag.to_be_bytes()).map_or(value.x, f64::from);
                    let _ = engine.observe(change(node, Value::axis(tag, at)));
                }
                let row = if same {
                    transitions.clone()
                } else {
                    Transitions::default()
                };
                let _ = engine.set_transitions(node, row);
                let _ = engine.observe(change(node, value));
            }
            for (tag, _) in was.axes() {
                if now.get(&tag.to_be_bytes()).is_none()
                    && engine.animation_plays(axis_key(view, *tag)).is_empty()
                {
                    engine.remove(axis_key(view, *tag));
                }
            }
            true
        }
        _ => false,
    }
}

/// The rows a font row's clear restores.
fn mask_of(row: Row) -> StyleMask {
    let mut mask = StyleMask::EMPTY;
    mask.set(row.id());
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoData;
    impl DataSource for NoData {
        fn query(
            &mut self,
            name: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, DataError> {
            panic!("unexpected {name}")
        }
    }

    #[test]
    fn restated_font_targets_keep_curves_under_covering_zero_duration_rows() {
        for declaration in [
            None,
            Some("all 0s"),
            Some("font-weight 0s, font-stretch 0s, font-variation-settings 0s"),
        ] {
            let plan = contract::compile(r#"component App
  view
    text "Library" testId="title" font-weight=300 font-stretch="75%" font-variation-settings="'wght' 300" transition="all 400ms linear"
"#).unwrap();
            let mut r = Runner::boot(
                plan,
                NoData,
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let id = r
                .kernel
                .node_by_key(r.kernel.find_by_test_id("title")[0])
                .unwrap()
                .id;
            let mut target = StyleProps::default();
            write(&mut target, Row::Weight, &Shown::Number(700.));
            write(&mut target, Row::Stretch, &Shown::Number(125.));
            write(
                &mut target,
                Row::Axes,
                &Shown::Axes(FontVariations::from_axes(&[(
                    u32::from_be_bytes(*b"wght"),
                    700.,
                )])),
            );
            let restate = Op::SetStyle {
                id,
                patch: Box::new(target),
            };
            r.apply(vec![restate.clone()]).unwrap();
            r.advance(100.).unwrap();
            let mut patch = StyleProps::default();
            let op = if let Some(declaration) = declaration {
                patch
                    .set_dynamic(
                        StyleId::Transition,
                        &exact_kernel::StyleValue::Text(declaration.into()),
                    )
                    .unwrap();
                Op::SetStyle {
                    id,
                    patch: Box::new(patch),
                }
            } else {
                let mut mask = StyleMask::EMPTY;
                mask.set(StyleId::Transition);
                Op::ClearStyle {
                    id,
                    mask,
                    written: false,
                }
            };
            let shown =
                |r: &Runner<NoData>| ROWS.map(|row| read(r.kernel.node(id).unwrap().style, row));
            let before = shown(&r);
            r.apply(vec![op]).unwrap();
            assert_eq!(shown(&r), before, "{declaration:?}: declaration");
            r.apply(vec![restate]).unwrap();
            assert_eq!(shown(&r), before, "{declaration:?}: restatement");
            assert_eq!(r.text_axes_settle_ms(), Some(400.));
            r.advance(400.).unwrap();
            assert!(!r.wants_frames());
        }
    }

    #[test]
    fn failed_presentation_retries_inheritance_cleanup_and_propagates_internal() {
        let plan = contract::compile(
            r#"component App
  view
    column testId="parent" font-weight=300
      text "Child" testId="child" transition="font-weight 400ms linear"
"#,
        )
        .unwrap();
        let mut r = Runner::boot(
            plan,
            NoData,
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let parent_id = r
            .kernel
            .node_by_key(r.kernel.find_by_test_id("parent")[0])
            .unwrap()
            .id;
        let child_id = r
            .kernel
            .node_by_key(r.kernel.find_by_test_id("child")[0])
            .unwrap()
            .id;
        // Start an inherited transition on child (300 -> 700) and advance halfway so
        // child holds an explicit presentation style override (~400).
        let mut parent_patch = StyleProps::default();
        write(&mut parent_patch, Row::Weight, &Shown::Number(700.));
        r.apply(vec![Op::SetStyle {
            id: parent_id,
            patch: Box::new(parent_patch),
        }])
        .unwrap();
        r.advance(100.).unwrap();
        assert!(r.text_axes.running());
        assert!(r
            .kernel
            .node(child_id)
            .unwrap()
            .style
            .mask
            .has(StyleId::FontWeight));
        assert_ne!(
            read(r.kernel.node(child_id).unwrap().style, Row::Weight),
            Shown::Number(700.)
        );

        // Cancel child's font-weight transition via a non-covering transition
        // declaration (CSS Transitions: switching to `opacity 1s` drops coverage
        // of `font-weight`, requiring immediate `Op::ClearStyle` to restore
        // inheritance), then force an atomic presentation refusal.
        let mut cancel_patch = StyleProps::default();
        cancel_patch
            .set_dynamic(
                StyleId::Transition,
                &exact_kernel::StyleValue::Text("opacity 1s".into()),
            )
            .unwrap();
        let cancel_ops = vec![Op::SetStyle {
            id: child_id,
            patch: Box::new(cancel_patch),
        }];
        let before = r.prepare_text_axes(&cancel_ops);
        let author_batch = r.batch + 1;
        let receipt = r.kernel.apply(0, author_batch, &cancel_ops).unwrap();
        r.batch = author_batch;

        r.kernel
            .begin_document_commit(0, r.batch + 1, &[], None)
            .unwrap();
        let settled = r.settle_text_axes(before, &receipt).unwrap();
        assert!(settled.is_none());
        assert_eq!(
            r.batch, author_batch,
            "rejected settle presentation must not advance batch"
        );
        // A frame tick while presentation is still refused must likewise retain
        // pending rows without advancing `batch`.
        let tick_result = r.tick_text_axes().unwrap();
        assert!(tick_result.is_none());
        assert_eq!(
            r.batch, author_batch,
            "rejected frame presentation must not advance batch"
        );
        assert!(r.kernel.abort_document_commit());
        assert!(
            r.text_axes.running() && r.text_axes.pending.contains(&(child_id, Row::Weight)),
            "deferred cleanup must remain queued until presentation commit succeeds"
        );

        // Next frame retries the deferred ClearStyle, restoring child inheritance cleanly.
        r.advance(116.).unwrap();
        assert!(
            !r.kernel
                .node(child_id)
                .unwrap()
                .style
                .mask
                .has(StyleId::FontWeight),
            "retry must clear explicit presentation override so child inherits again"
        );
        assert_eq!(
            r.target_of(child_id, Row::Weight, false),
            Shown::Number(700.)
        );
        assert!(!r.text_axes.running());

        // Non-atomic ApplyError::Internal must propagate as Err (never swallowed).
        let err = r
            .handle_text_axes_apply_error(
                exact_kernel::KernelError::Apply(exact_kernel::ApplyError::Internal {
                    op_index: 0,
                    what: "partial mutation".into(),
                }),
                BTreeSet::from([(child_id, Row::Weight)]),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            RunnerError::Kernel(exact_kernel::KernelError::Apply(
                exact_kernel::ApplyError::Internal { .. }
            ))
        ));
    }
}
