use super::*;
use crate::{
    generated::{PropKind, ARIA_ROLES},
    AxisOffer, ButtonMeasure, ButtonMeasureRequest, Direction, Env, NodeType, PropValue, StyleMask,
    StyleProps, StyleValue,
};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
};

const OFFER: Offer = Offer::definite(300., 400.);
const POSITIONS: [(u32, &str); 6] = [
    (4, "control"),
    (3, "parent"),
    (2, "grandparent"),
    (5, "sibling"),
    (6, "unrelated"),
    (7, "face child"),
];

fn prop(id: u32, prop: PropId, value: impl Into<PropValue>) -> Op {
    Op::SetProp {
        id,
        prop,
        value: value.into(),
    }
}

fn edit(kernel: &mut Kernel, ops: &[Op]) {
    kernel.apply(0, kernel.epoch() + 1, ops).unwrap();
}

fn fixture() -> Vec<Op> {
    let mut ops = vec![
        view(1),
        view(2),
        view(3),
        view(5),
        view(6),
        Op::CreateView {
            id: 4,
            node_type: NodeType::Control,
        },
        prop(4, PropId::Type, "button"),
    ];
    ops.extend(text(7, "button title"));
    ops.extend([
        children(4, vec![7]),
        children(3, vec![4, 5]),
        children(2, vec![3]),
        children(1, vec![2, 6]),
        Op::AttachRoot { id: 1 },
    ]);
    ops
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Final,
    Provisional,
    Decline,
    Mixed,
    AtWidth(f32),
    TextPending,
}

#[derive(Clone, Copy, Debug, Default)]
struct Schedule {
    phase: Phase,
    revision: u64,
    appearance: bool,
    text_scale: u8,
}

#[derive(Clone, Default)]
struct Host {
    schedule: Rc<Cell<Schedule>>,
    language: String,
    encoded_request: String,
}

impl TextMeasurer for Host {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        let mut result = MonospaceMeasurer::default().measure(request);
        result.pending = self.schedule.get().phase == Phase::TextPending;
        result
    }

    fn set_language(&mut self, language: &str) {
        self.language = language.to_owned();
    }

    fn measure_revision(&self) -> u64 {
        self.schedule.get().revision
    }

    fn button_measure(&mut self, request: &ButtonMeasureRequest) -> Option<ButtonMeasure> {
        // Debug covers every request field. Materialize shared style defaults
        // so storage presence does not change the digest of equal values.
        fn materialize(style: &mut StyleProps) {
            let rows = &mut *style.ordinary;
            let _ = &mut *rows.rare;
            let _ = &mut *rows.cold;
            let _ = &mut *style.animation;
        }
        let mut request = request.clone();
        let crate::ButtonFaceStyle {
            title,
            subtitle,
            symbol,
            button,
            root_font_size: _,
            neutral_bar_symbol: _,
            neutral_tab_root: _,
            neutral_menu_row: _,
            neutral_role_floor: _,
            image_gap: _,
            segment: _,
        } = &mut request.style;
        for style in [title, symbol, button].into_iter().chain(subtitle) {
            materialize(style);
        }
        use std::fmt::Write;
        self.encoded_request.clear();
        write!(&mut self.encoded_request, "{request:?}").unwrap();
        let mut hasher = DefaultHasher::new();
        hasher.write(self.encoded_request.as_bytes());
        let schedule = self.schedule.get();
        (
            schedule.revision,
            schedule.appearance,
            schedule.text_scale,
            &self.language,
        )
            .hash(&mut hasher);
        let hash = hasher.finish();
        let provisional = match schedule.phase {
            Phase::Decline => return None,
            Phase::AtWidth(w) if request.width != AxisOffer::Definite(w) => return None,
            Phase::Mixed if hash.is_multiple_of(7) => return None,
            Phase::Mixed => hash % 7 == 1,
            Phase::Provisional => true,
            _ => false,
        };
        Some(ButtonMeasure {
            width: match request.width {
                AxisOffer::Definite(w) => w,
                _ => 50. + (hash & 0xffff) as f32 / 1024.,
            },
            height: 30. + ((hash >> 16) & 0xfffff) as f32 / 16384.,
            provisional,
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum Drive {
    WhenNeeded,
    Always,
}

fn publish(kernel: &mut Kernel, drive: Drive, offer: Offer) -> bool {
    let ran = matches!(drive, Drive::Always) || kernel.needs_layout(1, offer).unwrap();
    if ran {
        kernel.compute_layout(1, offer).unwrap();
    }
    ran
}

fn difference(live: &Kernel, fresh: &Kernel) -> Option<String> {
    assert_eq!(live.live_count(), fresh.live_count());
    let mut differences = Vec::new();
    for slot in fresh.arena().iter_live() {
        let id = fresh.arena().local_id(slot);
        let (a, b) = (live.node(id).unwrap(), fresh.node(id).unwrap());
        let bits = |(w, h): (f32, f32)| (w.to_bits(), h.to_bits());
        let pending = |k: &Kernel, key| k.laid_out_frame(key).is_some_and(|(_, pending)| pending);
        if !a.frame.bits_eq(b.frame) {
            differences.push(format!("frame {id}: {:?} != {:?}", a.frame, b.frame));
        }
        if bits(a.arena.content(a.slot)) != bits(b.arena.content(b.slot)) {
            differences.push(format!(
                "overflow {id}: {:?} != {:?}",
                a.arena.content(a.slot),
                b.arena.content(b.slot)
            ));
        }
        if pending(live, a.key) != pending(fresh, b.key) {
            differences.push(format!(
                "pending {id}: {:?} != {:?}",
                pending(live, a.key),
                pending(fresh, b.key)
            ));
        }
    }
    if live.tree().provisional_chrome() != fresh.tree().provisional_chrome() {
        differences.push(format!(
            "native pending: {} != {}",
            live.tree().provisional_chrome(),
            fresh.tree().provisional_chrome()
        ));
    }
    (!differences.is_empty()).then(|| differences.join(". "))
}

#[derive(Default)]
struct Census {
    steps: usize,
    failures: BTreeMap<String, Vec<String>>,
}

impl Census {
    fn compare(
        &mut self,
        cause: &str,
        step: impl std::fmt::Display,
        drive: Drive,
        ran: bool,
        live: &Kernel,
        fresh: &Kernel,
    ) {
        self.steps += 1;
        if let Some(detail) = difference(live, fresh) {
            let key = format!(
                "{cause} / {drive:?} / {}",
                if ran { "laid out" } else { "skipped" }
            );
            self.failures
                .entry(key)
                .or_default()
                .push(format!("{step}: {detail}"));
        }
    }

    fn finish(self, name: &str) {
        let count: usize = self.failures.values().map(Vec::len).sum();
        eprintln!("{name}: {count} of {} steps diverge", self.steps);
        for (cause, steps) in &self.failures {
            eprintln!("{cause}: {}\n  {}", steps.len(), steps.join("\n  "));
        }
        assert!(self.failures.is_empty(), "{name}: {count} divergent steps");
    }
}

fn prop_values(p: PropId) -> [PropValue; 2] {
    if p == PropId::Type {
        return ["button".into(), "file".into()];
    }
    if p == PropId::ButtonStyle {
        return ["plain".into(), "filled".into()];
    }
    if p == PropId::Lang {
        return ["en".into(), "ar".into()];
    }
    match p.kind() {
        PropKind::Str => ["first".into(), "second".into()],
        PropKind::Bool => [false.into(), true.into()],
        PropKind::Int => [1_i64.into(), 2_i64.into()],
        PropKind::Float => [PropValue::Float(0.25), PropValue::Float(0.75)],
    }
}

fn compare_edits(
    census: &mut Census,
    label: &str,
    drive: Drive,
    base: &[Op],
    edits: impl IntoIterator<Item = Op>,
) {
    let host = Host::default();
    let mut live = Kernel::new(Box::new(host.clone()));
    edit(&mut live, base);
    publish(&mut live, drive, OFFER);
    let mut history = Vec::new();
    for patch in edits {
        let step = match &patch {
            Op::SetProp { prop, value, .. } => format!("{} = {value:?}", prop.name()),
            Op::ClearProp { prop, .. } => format!("clear {}", prop.name()),
            Op::SetStyle { .. } => format!("write {}", history.len() + 1),
            Op::ClearStyle { .. } => "clear".to_owned(),
            _ => format!("{patch:?}"),
        };
        edit(&mut live, std::slice::from_ref(&patch));
        let ran = publish(&mut live, drive, OFFER);
        history.push(patch);
        let mut fresh = Kernel::new(Box::new(host.clone()));
        edit(&mut fresh, base);
        for patch in &history {
            edit(&mut fresh, std::slice::from_ref(patch));
        }
        publish(&mut fresh, Drive::Always, OFFER);
        census.compare(label, step, drive, ran, &live, &fresh);
    }
}

#[test]
fn every_schema_property_matches_a_cold_publication() {
    let mut census = Census::default();
    for drive in [Drive::WhenNeeded, Drive::Always] {
        let base = fixture();
        for (id, position) in POSITIONS {
            for p in PropId::ALL {
                let [first, second] = prop_values(p);
                compare_edits(
                    &mut census,
                    position,
                    drive,
                    &base,
                    [
                        prop(id, p, first),
                        prop(id, p, second),
                        Op::ClearProp { id, prop: p },
                    ],
                );
            }
        }
        for (id, position) in [
            (1, "root role"),
            (2, "grandparent role"),
            (3, "parent role"),
        ] {
            // Each role is entered from and then cleared to an ordinary box.
            for role in ARIA_ROLES {
                compare_edits(
                    &mut census,
                    position,
                    drive,
                    &base,
                    [
                        prop(id, PropId::AccessibilityRole, *role),
                        Op::ClearProp {
                            id,
                            prop: PropId::AccessibilityRole,
                        },
                    ],
                );
            }
        }
    }
    assert_eq!(
        census.steps,
        2 * (POSITIONS.len() * PropId::ALL.len() * 3 + 3 * ARIA_ROLES.len() * 2)
    );
    census.finish("property and role transitions");
}

#[derive(Clone)]
enum Change {
    Commit(Vec<Op>),
    CommitsWithoutLayout(usize),
    Host(Schedule),
    Kernel(fn(&mut Kernel)),
    HeightQuery(u32),
    Offer(Offer),
}

fn sequence(
    census: &mut Census,
    cause: &str,
    drive: Drive,
    base: &[Op],
    initial: Schedule,
    steps: &[(&str, Change)],
) {
    let host = Host::default();
    host.schedule.set(initial);
    let mut live = Kernel::new(Box::new(host.clone()));
    edit(&mut live, base);
    let mut offer = OFFER;
    publish(&mut live, drive, offer);
    let mut changes = Vec::new();
    for (step, change) in steps {
        match change {
            Change::Offer(next) => offer = *next,
            Change::HeightQuery(id) => {
                host.schedule.set(Schedule::default());
                let key = live.node(*id).unwrap().key;
                let before = snapshot(&live);
                let serial = live.publication_serial();
                assert!(live.measure_auto_height(key).is_some(), "{cause} {step}");
                assert_eq!(snapshot(&live), before);
                assert_eq!(live.publication_serial(), serial);
            }
            _ => apply_change(&mut live, change, &host),
        }
        if matches!(
            change,
            Change::CommitsWithoutLayout(_) | Change::HeightQuery(_)
        ) {
            changes.push(change);
            continue;
        }
        let ran = publish(&mut live, drive, offer);
        changes.push(change);
        let cold_host = Host::default();
        cold_host.schedule.set(initial);
        let mut fresh = Kernel::new(Box::new(cold_host.clone()));
        edit(&mut fresh, base);
        for change in &changes {
            apply_change(&mut fresh, change, &cold_host);
        }
        publish(&mut fresh, Drive::Always, offer);
        census.compare(cause, step, drive, ran, &live, &fresh);
    }
}

// Reads are independent of the update epoch. These are the published bits
// an unpublished receipt or height query must leave alone.
fn snapshot(kernel: &Kernel) -> (Vec<(u32, [u32; 6], bool)>, bool) {
    let arena = kernel.arena();
    let frames = arena
        .iter_live()
        .map(|slot| {
            let frame = arena.frame(slot);
            let (width, height) = arena.content(slot);
            let pending = kernel
                .laid_out_frame(arena.key(slot))
                .is_some_and(|(_, pending)| pending);
            (
                arena.local_id(slot),
                [frame.x, frame.y, frame.width, frame.height, width, height].map(f32::to_bits),
                pending,
            )
        })
        .collect();
    (frames, kernel.tree().provisional_chrome())
}

fn apply_change(kernel: &mut Kernel, change: &Change, host: &Host) {
    match change {
        Change::Commit(patch) => edit(kernel, patch),
        Change::CommitsWithoutLayout(count) => {
            let serial = kernel.publication_serial();
            let before = snapshot(kernel);
            for value in 0..*count {
                edit(kernel, &[prop(3, PropId::TestId, value.to_string())]);
                assert_eq!(kernel.publication_serial(), serial);
                assert_eq!(snapshot(kernel), before);
            }
        }
        Change::Host(schedule) => host.schedule.set(*schedule),
        Change::Kernel(mutate) => mutate(kernel),
        Change::HeightQuery(_) => host.schedule.set(Schedule::default()),
        Change::Offer(_) => {}
    }
}

fn phase(phase: Phase) -> Change {
    Change::Host(Schedule {
        phase,
        ..Schedule::default()
    })
}

fn patch(op: Op) -> Change {
    Change::Commit(vec![op])
}

fn caller_steps(census: &mut Census, drive: Drive) {
    let base = fixture();
    let mut chooser = base.clone();
    chooser.extend([
        prop(3, PropId::AccessibilityRole, "alertdialog"),
        prop(3, PropId::Popover, "auto"),
    ]);
    sequence(
        census,
        "chooser",
        drive,
        &chooser,
        Schedule::default(),
        &[
            (
                "open",
                Change::Kernel(|k| k.set_popover_source_visible(3, true).unwrap()),
            ),
            (
                "close",
                Change::Kernel(|k| k.set_popover_source_visible(3, false).unwrap()),
            ),
        ],
    );
    let mut alert = base.clone();
    alert.extend([
        prop(3, PropId::AccessibilityRole, "alertdialog"),
        prop(3, PropId::SemanticTag, "dialog"),
        prop(3, PropId::AccessibilityLabel, "A title"),
    ]);
    sequence(
        census,
        "alert prefix",
        drive,
        &alert,
        Schedule::default(),
        &[
            (
                "show",
                Change::Kernel(|k| k.set_alert_prefix(3, true).unwrap()),
            ),
            (
                "hide",
                Change::Kernel(|k| k.set_alert_prefix(3, false).unwrap()),
            ),
        ],
    );
    sequence(
        census,
        "host environment",
        drive,
        &base,
        Schedule::default(),
        &[
            (
                "appearance",
                Change::Host(Schedule {
                    revision: 1,
                    appearance: true,
                    ..Schedule::default()
                }),
            ),
            (
                "text scale",
                Change::Host(Schedule {
                    revision: 2,
                    appearance: true,
                    text_scale: 2,
                    ..Schedule::default()
                }),
            ),
            (
                "language",
                Change::Kernel(|k| {
                    k.apply_document(0, k.epoch() + 1, &[], Some(("ar", Direction::Rtl)))
                        .unwrap();
                }),
            ),
            (
                "font size report",
                Change::Kernel(|k| {
                    k.set_root_font_size(20.).unwrap();
                }),
            ),
            (
                "display scale report",
                Change::Kernel(|k| {
                    k.set_display_scale(2.).unwrap();
                }),
            ),
            (
                "display scale clear",
                Change::Kernel(|k| {
                    k.restore_display_scale_report(None).unwrap();
                }),
            ),
            (
                "bold text report",
                Change::Kernel(|k| {
                    k.set_bold_text(true);
                }),
            ),
            ("publish reports", Change::Commit(vec![])),
            (
                "system font stacks",
                Change::Kernel(|k| k.set_system_stacks(vec![false])),
            ),
            (
                "remeasure text",
                Change::Kernel(|k| {
                    k.remeasure_text();
                }),
            ),
            (
                "safe area",
                Change::Kernel(|k| {
                    k.set_env(Env {
                        top: 10.,
                        ..k.env()
                    })
                    .unwrap();
                }),
            ),
            (
                "root local insets",
                Change::Kernel(|k| {
                    k.set_root_local_insets(Some([1., 2., 3., 4.])).unwrap();
                }),
            ),
            (
                "local insets",
                Change::Kernel(|k| {
                    k.set_local_insets(3, Some([2., 3., 4., 5.])).unwrap();
                }),
            ),
            ("cell borders", Change::Kernel(|k| k.set_cell_borders(true))),
            ("pixel borders", Change::Kernel(Kernel::set_pixel_borders)),
            ("cell spaces", Change::Kernel(|k| k.set_cell_spaces(true))),
        ],
    );
    let mut image = base.clone();
    image.extend([
        Op::CreateView {
            id: 8,
            node_type: NodeType::Image,
        },
        prop(8, PropId::ImageSource, "face.png"),
        children(4, vec![7, 8]),
    ]);
    sequence(
        census,
        "intrinsic raster face",
        drive,
        &image,
        Schedule::default(),
        &[
            (
                "image size",
                Change::Kernel(|k| k.set_intrinsic_size(8, Some((24., 27.))).unwrap()),
            ),
            (
                "forget size",
                Change::Kernel(|k| k.set_intrinsic_size(8, None).unwrap()),
            ),
        ],
    );
}

fn sequence_steps(census: &mut Census, drive: Drive) {
    let base = fixture();
    let provisional = Schedule {
        phase: Phase::Provisional,
        ..Schedule::default()
    };
    sequence(
        census,
        "same revision retry",
        drive,
        &base,
        provisional,
        &[
            ("declined", phase(Phase::Decline)),
            ("settled", phase(Phase::Final)),
        ],
    );
    sequence(
        census,
        "receipt expiry with retry",
        drive,
        &base,
        provisional,
        &[
            (
                "overflow",
                Change::CommitsWithoutLayout(crate::kernel::RECEIPT_RING + 1),
            ),
            ("declined", phase(Phase::Decline)),
            ("settled", phase(Phase::Final)),
        ],
    );
    sequence(
        census,
        "late answer after kind change",
        drive,
        &base,
        provisional,
        &[
            ("file", patch(prop(4, PropId::Type, "file"))),
            ("late", phase(Phase::Final)),
            ("button", patch(prop(4, PropId::Type, "button"))),
        ],
    );
    sequence(
        census,
        "late answer after removal",
        drive,
        &base,
        provisional,
        &[
            ("remove", patch(Op::DestroyView { id: 4 })),
            ("late", phase(Phase::Final)),
            (
                "reuse id",
                Change::Commit(vec![
                    Op::CreateView {
                        id: 4,
                        node_type: NodeType::Control,
                    },
                    prop(4, PropId::Type, "button"),
                    children(3, vec![4, 5]),
                ]),
            ),
        ],
    );
    let mut width = base.clone();
    width.push(style(4, &[(StyleId::Width, t("80px"))]));
    sequence(
        census,
        "decline at a different offer",
        drive,
        &width,
        Schedule {
            phase: Phase::AtWidth(120.),
            ..Schedule::default()
        },
        &[
            (
                "change width",
                patch(style(4, &[(StyleId::Width, t("120px"))])),
            ),
            (
                "remove width",
                patch(Op::ClearStyle {
                    id: 4,
                    mask: {
                        let mut mask = StyleMask::EMPTY;
                        mask.set(StyleId::Width);
                        mask
                    },
                    written: false,
                }),
            ),
            (
                "change viewport",
                Change::Offer(Offer::definite(120., 400.)),
            ),
        ],
    );
    let mut hidden = base.clone();
    hidden.push(style(2, &[(StyleId::Display, t("none"))]));
    sequence(
        census,
        "hidden subtree",
        drive,
        &hidden,
        Schedule::default(),
        &[
            (
                "edit hidden ancestor",
                patch(prop(3, PropId::AccessibilityRole, "menu")),
            ),
            ("reveal", patch(style(2, &[(StyleId::Display, t("block"))]))),
        ],
    );
    let mut menu = base.clone();
    menu.push(prop(6, PropId::AccessibilityRole, "menu"));
    sequence(
        census,
        "reparent",
        drive,
        &menu,
        Schedule::default(),
        &[
            ("into menu", patch(children(6, vec![3]))),
            ("out of menu", patch(children(2, vec![3]))),
        ],
    );
    sequence(
        census,
        "mixed host answers",
        drive,
        &base,
        Schedule {
            phase: Phase::Mixed,
            ..Schedule::default()
        },
        &[
            (
                "label one",
                patch(prop(4, PropId::AccessibilityLabel, "other label")),
            ),
            (
                "label two",
                patch(prop(4, PropId::AccessibilityLabel, "another label")),
            ),
            (
                "grandparent role",
                patch(prop(2, PropId::AccessibilityRole, "menu")),
            ),
        ],
    );
    sequence(
        census,
        "pending text through a height query",
        drive,
        &text_query_fixture(),
        Schedule {
            phase: Phase::TextPending,
            ..Schedule::default()
        },
        &[
            ("measure height", Change::HeightQuery(1)),
            ("equal text metrics", patch(set_text(1, "same digits 2"))),
        ],
    );
}

fn text_query_fixture() -> Vec<Op> {
    let mut ops = text(1, "same digits 1").to_vec();
    ops.extend([
        style(
            1,
            &[(StyleId::Width, t("150px")), (StyleId::Height, t("40px"))],
        ),
        Op::AttachRoot { id: 1 },
    ]);
    ops
}

#[test]
fn cold_publication_refuses_a_cutoff_that_ignores_published_pending() {
    let host = Host::default();
    let mut live = Kernel::new(Box::new(host.clone()));
    let base = text_query_fixture();
    host.schedule.set(Schedule {
        phase: Phase::TextPending,
        ..Schedule::default()
    });
    edit(&mut live, &base);
    publish(&mut live, Drive::Always, OFFER);
    live.tree_mut().probes.ignore_published_text_pending = true;
    host.schedule.set(Schedule::default());
    let key = live.node(1).unwrap().key;
    assert!(live.measure_auto_height(key).is_some());
    let edit_text = [set_text(1, "same digits 2")];
    edit(&mut live, &edit_text);
    publish(&mut live, Drive::WhenNeeded, OFFER);
    let mut fresh = Kernel::new(Box::new(host));
    edit(&mut fresh, &base);
    edit(&mut fresh, &edit_text);
    publish(&mut fresh, Drive::Always, OFFER);
    let failure = difference(&live, &fresh).expect("a stale pending flag differs");
    assert_eq!(failure, "pending 1: true != false");
    eprintln!("seed refused: {failure}");
}

#[test]
fn layout_schedules_match_a_cold_publication() {
    let mut census = Census::default();
    for drive in [Drive::WhenNeeded, Drive::Always] {
        caller_steps(&mut census, drive);
        sequence_steps(&mut census, drive);
    }
    assert_eq!(census.steps, 43 * 2);
    census.finish("layout schedules");
}

fn style_samples(row: StyleId) -> Vec<StyleProps> {
    let candidates = row
        .enum_names()
        .iter()
        .copied()
        .chain([
            "none",
            "auto",
            "normal",
            "red",
            "blue",
            "12px",
            "18px",
            "12%",
            "22%",
            "3 / 2",
            "4 / 3",
            "1",
            "2",
            "4px 12px",
            "8px 16px",
            "opacity 1s",
            "width 2s",
            "slide 1s",
            "fade 2s",
            "1px 2px red",
            "2px 3px blue",
            "inset(10%)",
            "circle(20%)",
            "blur(1px)",
            "brightness(1.1)",
            "translateX(3px)",
            "scale(2)",
            "url(#one)",
            "url(#two)",
            "stroke fill",
            "fill stroke",
            "linear-gradient(red, blue)",
            "linear-gradient(black, white)",
            "--one",
            "--two",
            "entry 10%",
            "exit 20%",
            "cover",
            "contain",
            "flip-block",
            "flip-inline",
            "squircle",
            "bevel",
            "x",
            "y",
            "1 1 0",
            "1 0 1",
            "'wght' 400",
            "'wght' 600",
            "'kern' 1",
            "'kern' 0",
        ])
        .map(t)
        .chain([
            StyleValue::Number(1.),
            StyleValue::Number(2.),
            StyleValue::Vec2(1., 2.),
            StyleValue::Vec2(3., 4.),
        ]);
    let mut samples = Vec::new();
    for value in candidates {
        let mut sample = StyleProps::default();
        if !value.unsets(row)
            && sample.set_dynamic(row, &value).is_ok()
            && sample.mask.has(row)
            && !samples.contains(&sample)
        {
            samples.push(sample);
            if samples.len() == 2 {
                break;
            }
        }
    }
    samples
}

#[test]
fn every_schema_style_matches_a_cold_publication() {
    crate::timeline::link();
    crate::style::link_backdrop_filter();
    let mut census = Census::default();
    let mut samples = Vec::new();
    let mut missing = Vec::new();
    for row in StyleId::ALL {
        let values = style_samples(row);
        let count = if row == StyleId::OutlineStyle { 1 } else { 2 };
        if values.len() != count {
            missing.push((row.name(), row.codec(), values.len()));
        } else {
            samples.push((row, values));
        }
    }
    assert!(
        missing.is_empty(),
        "style rows without two distinct samples: {missing:?}"
    );
    for drive in [Drive::WhenNeeded, Drive::Always] {
        let base = fixture();
        for (id, position) in POSITIONS {
            for (row, values) in &samples {
                let mut mask = StyleMask::EMPTY;
                mask.set(*row);
                let patches = values.iter().map(|value| Op::SetStyle {
                    id,
                    patch: Box::new(value.clone()),
                });
                let clear = Op::ClearStyle {
                    id,
                    mask,
                    written: false,
                };
                compare_edits(
                    &mut census,
                    &format!("{position} style {}", row.name()),
                    drive,
                    &base,
                    patches.chain([clear]),
                );
            }
        }
    }
    assert_eq!(
        census.steps,
        2 * POSITIONS.len() * (StyleId::ALL.len() * 3 - 1)
    );
    census.finish("style transitions");
}

fn candidate_work(seed_hidden_wake: bool) -> Vec<String> {
    let mut failures = Vec::new();
    for count in [8, 64, 512] {
        let started = Instant::now();
        let mut ops = fixture();
        ops.push(style(2, &[(StyleId::Display, t("none"))]));
        for id in 10..10 + count {
            ops.extend([
                Op::CreateView {
                    id,
                    node_type: NodeType::Control,
                },
                prop(id, PropId::Type, "button"),
            ]);
        }
        ops.push(children(3, (10..10 + count).chain([4, 5]).collect()));
        let host = Host::default();
        let mut kernel = Kernel::new(Box::new(host.clone()));
        edit(&mut kernel, &ops);
        publish(&mut kernel, Drive::Always, OFFER);
        edit(&mut kernel, &[view(9), children(6, vec![9])]);
        kernel.tree_mut().probes.clear_all_buttons = seed_hidden_wake;
        publish(&mut kernel, Drive::Always, OFFER);
        let visits = kernel.tree().probes.button_slots;
        if visits != 0 {
            failures.push(format!(
                "{count}: unrelated insertion visited {visits} hidden controls"
            ));
        }
        let mut fresh = Kernel::new(Box::new(host));
        ops.extend([view(9), children(6, vec![9])]);
        edit(&mut fresh, &ops);
        publish(&mut fresh, Drive::Always, OFFER);
        if let Some(detail) = difference(&kernel, &fresh) {
            failures.push(format!("{count}: publication after insertion: {detail}"));
        }
        eprintln!(
            "{count} parked controls, {visits} visited, {:?}",
            started.elapsed()
        );
    }

    for remove in [false, true] {
        let mut kernel = Kernel::with_monospace();
        let mut ops = fixture();
        ops.extend(text(8, "plain text"));
        ops.push(children(6, vec![8]));
        if !remove {
            ops.push(prop(4, PropId::Type, "file"));
        }
        edit(&mut kernel, &ops);
        publish(&mut kernel, Drive::Always, OFFER);
        if remove {
            edit(&mut kernel, &[Op::DestroyView { id: 4 }]);
        }
        for i in 0..64 {
            edit(&mut kernel, &[prop(8, PropId::Text, i.to_string())]);
            publish(&mut kernel, Drive::Always, OFFER);
        }
        if let Some(work) = &kernel.tree().button_work {
            failures.push(format!(
                "{} holds button work, with {} dirty entries",
                if remove {
                    "after removal"
                } else {
                    "file picker alone"
                },
                work.dirty.len()
            ));
        }
    }
    failures
}

#[test]
fn button_candidate_work_is_scoped_to_the_affected_controls() {
    let failures = candidate_work(false);
    assert!(
        failures.is_empty(),
        "{} candidate work failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn unrelated_insertion_refuses_waking_parked_controls() {
    let failures = candidate_work(true);
    assert_eq!(failures.len(), 3);
    for (failure, count) in failures.iter().zip([8, 64, 512]) {
        assert_eq!(
            failure,
            &format!(
                "{count}: unrelated insertion visited {} hidden controls",
                count + 1
            )
        );
        eprintln!("seed refused: {failure}");
    }
}

#[test]
fn cold_publication_refuses_a_lost_ancestor_dependency() {
    for drive in [Drive::WhenNeeded, Drive::Always] {
        let host = Host::default();
        let base = fixture();
        let mut live = Kernel::new(Box::new(host.clone()));
        edit(&mut live, &base);
        publish(&mut live, drive, OFFER);
        live.tree_mut().probes.forget_touched_button = true;
        let menu = [prop(2, PropId::AccessibilityRole, "menu")];
        edit(&mut live, &menu);
        assert!(publish(&mut live, drive, OFFER));
        let mut fresh = Kernel::new(Box::new(host));
        edit(&mut fresh, &base);
        edit(&mut fresh, &menu);
        publish(&mut fresh, Drive::Always, OFFER);
        let failure = difference(&live, &fresh).expect("a dropped scope leaves a stale frame");
        assert!(failure.starts_with("frame 1:"), "{failure}");
        eprintln!("seed refused with {drive:?}: {failure}");
    }
}

#[test]
fn locally_mapped_layout_uses_native_measurement() {
    let host = Host::default();
    let mut kernel = Kernel::new(Box::new(host.clone()));
    edit(
        &mut kernel,
        &[
            Op::CreateView {
                id: 1,
                node_type: NodeType::Control,
            },
            prop(1, PropId::Type, "button"),
            style(1, &[(StyleId::Width, t("120px"))]),
            Op::AttachRoot { id: 1 },
        ],
    );
    publish(&mut kernel, Drive::Always, OFFER);
    let arena = kernel.arena();
    let slot = arena.slot_of(1).unwrap();
    let mut local = crate::layout::LayoutTree::new();
    let root = local.new_leaf(crate::style::taffy_style(arena, slot), slot, true);
    local
        .compute_mapped(root, OFFER, arena, &mut host.clone(), &|s| {
            (s == slot).then_some(root)
        })
        .unwrap();
    let expected = kernel.node(1).unwrap().frame;
    let got = local.layout(root).size;
    assert_eq!((got.width, got.height), (expected.width, expected.height));
}
