use super::*;
use crate::{
    AxisOffer, BlockAxis, ButtonMeasure, ButtonMeasureRequest, Dimension, HostBlock, NodeType,
};
use std::cell::RefCell;

fn control(id: u32, kind: &str) -> [Op; 2] {
    [
        Op::CreateView {
            id,
            node_type: NodeType::Control,
        },
        kind_op(id, kind),
    ]
}

fn kind_op(id: u32, kind: &str) -> Op {
    Op::SetProp {
        id,
        prop: PropId::Type,
        value: kind.into(),
    }
}

fn column() -> Vec<Op> {
    vec![
        view(1),
        style(
            1,
            &[
                (StyleId::Display, t("flex")),
                (StyleId::FlexDirection, t("column")),
                (StyleId::AlignItems, t("start")),
            ],
        ),
        Op::AttachRoot { id: 1 },
    ]
}

const OFFER: Offer = Offer::definite(500., 800.);

fn laid_out(ops: &[Op], host: Box<dyn TextMeasurer>) -> Kernel {
    let mut kernel = Kernel::new(host);
    kernel.apply(0, 1, ops).unwrap();
    kernel.compute_layout(1, OFFER).unwrap();
    kernel
}

fn fallback() -> Box<dyn TextMeasurer> {
    Box::new(MonospaceMeasurer::default())
}

fn edit(kernel: &mut Kernel, ops: &[Op]) {
    let epoch = kernel.epoch() + 1;
    kernel.apply(0, epoch, ops).unwrap();
}

fn frame(kernel: &Kernel, id: u32) -> crate::Frame {
    kernel.node(id).unwrap().frame
}

fn padding(kernel: &Kernel, id: u32) -> Dimension {
    kernel
        .button_face_style(id)
        .unwrap()
        .button
        .padding_top
        .clone()
}

#[test]
fn a_file_picker_that_becomes_a_button_takes_the_fallback_size() {
    let mut ops = column();
    ops.extend(control(2, "file"));
    ops.push(children(1, vec![2]));
    let mut live = laid_out(&ops, fallback());
    assert_eq!((frame(&live, 2).width, frame(&live, 2).height), (347., 25.));
    let patch = kind_op(2, "button");
    edit(&mut live, std::slice::from_ref(&patch));
    live.compute_layout(1, OFFER).unwrap();
    ops.push(patch);
    let fresh = laid_out(&ops, fallback());
    assert_eq!(
        (frame(&fresh, 2).width, frame(&fresh, 2).height),
        (64., 34.)
    );
    assert_eq!(frame(&live, 2), frame(&fresh, 2), "retained control frame");
}

#[test]
fn a_cached_grid_area_keeps_the_published_button_padding() {
    use StyleId::*;
    let mut ops = vec![
        view(1),
        style(
            1,
            &[
                (Display, t("grid")),
                (GridTemplateColumns, t("64px")),
                (GridTemplateRows, t("100px")),
            ],
        ),
        style(2, &[(PaddingTop, t("12.5%"))]),
        children(1, vec![2]),
        Op::AttachRoot { id: 1 },
    ];
    ops.splice(2..2, control(2, "button"));
    let mut live = laid_out(&ops, fallback());
    assert_eq!(padding(&live, 2), Dimension::Points(8.));
    let patch = style(1, &[(GridTemplateColumns, t("min-content"))]);
    edit(&mut live, std::slice::from_ref(&patch));
    live.compute_layout(1, OFFER).unwrap();
    ops.push(patch);
    let fresh = laid_out(&ops, fallback());
    assert_eq!(frame(&live, 2), frame(&fresh, 2));
    assert_eq!(padding(&fresh, 2), Dimension::Points(8.));
    assert_eq!(
        padding(&live, 2),
        padding(&fresh, 2),
        "published face padding"
    );
}

#[derive(Clone, Copy, Debug)]
enum Behavior {
    Decline,
    Settle,
    Label,
    Provisional,
    Sequence,
    Padding,
    Invalid,
}

#[derive(Clone)]
struct Host {
    behavior: Behavior,
    answer: Rc<Cell<u8>>,
    revision: Rc<Cell<u64>>,
    titles: Rc<RefCell<Vec<Option<String>>>>,
}

impl Host {
    fn new(behavior: Behavior) -> Self {
        Self {
            behavior,
            answer: Rc::new(Cell::new(0)),
            revision: Rc::new(Cell::new(0)),
            titles: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl TextMeasurer for Host {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        MonospaceMeasurer::default().measure(request)
    }

    fn measure_revision(&self) -> u64 {
        self.revision.get()
    }

    fn button_measure(&mut self, request: &ButtonMeasureRequest) -> Option<ButtonMeasure> {
        let title = request
            .face
            .label
            .as_deref()
            .or(request.face.title.as_deref())
            .unwrap_or_default();
        self.titles.borrow_mut().push(request.face.title.clone());
        let mut height = if title == "large" { 73. } else { 43. };
        let mut provisional = false;
        match self.behavior {
            Behavior::Decline if self.revision.get() == 0 || title != "late" => {
                return MonospaceMeasurer::default().button_measure(request);
            }
            Behavior::Label if title != "large" => {
                return MonospaceMeasurer::default().button_measure(request)
            }
            Behavior::Provisional if title == "small" => {
                provisional = self.answer.get() == 0;
                if !provisional {
                    height = 67.;
                }
            }
            Behavior::Sequence => match self.answer.get() {
                0 => provisional = true,
                1 => return None,
                _ => height = 73.,
            },
            Behavior::Padding if title == "large" => {
                if request.style.button.padding_top != Dimension::Points(30.) {
                    return None;
                }
                height = 90.;
            }
            Behavior::Invalid if title == "invalid" => height = f32::NAN,
            _ => {}
        }
        Some(ButtonMeasure {
            width: match request.width {
                AxisOffer::Definite(w) => w,
                _ => {
                    if title == "large" {
                        91.
                    } else {
                        64.
                    }
                }
            },
            height: height + request.style.root_font_size - 16.,
            provisional,
        })
    }
}

fn labeled_control(id: u32, label_id: u32, label: &str) -> Vec<Op> {
    let mut ops = control(id, "button").to_vec();
    ops.extend(text(label_id, label));
    ops.push(children(id, vec![label_id]));
    ops
}

fn single_button() -> Vec<Op> {
    let mut ops = column();
    ops.extend(labeled_control(2, 3, "small"));
    ops.push(children(1, vec![2]));
    ops
}

#[test]
fn a_provisional_answer_can_be_followed_by_a_decline_then_a_final_answer() {
    let host = Host::new(Behavior::Sequence);
    let mut live = laid_out(&single_button(), Box::new(host.clone()));
    assert_eq!(frame(&live, 2).height, 43.);
    host.answer.set(1);
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&live, 2).height, 34.);
    host.answer.set(2);
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(
        frame(&live, 2).height,
        73.,
        "final answer without an input edit"
    );
}

#[test]
fn a_label_edit_keeps_the_width_basis_for_the_first_request() {
    let host = Host::new(Behavior::Padding);
    let mut ops = single_button();
    ops.extend([
        style(1, &[(StyleId::Width, t("300px"))]),
        style(2, &[(StyleId::PaddingTop, t("10%"))]),
    ]);
    let mut live = laid_out(&ops, Box::new(host));
    assert_eq!(padding(&live, 2), Dimension::Points(30.));
    edit(&mut live, &[set_text(3, "large")]);
    live.compute_layout(1, OFFER).unwrap();
    let first = frame(&live, 2).height;
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&live, 2).height, 90., "settled answer after the edit");
    assert_eq!(first, 90., "answer during the first layout");
}

#[test]
#[ignore = "awaits atomic publication across the page and its host blocks"]
fn an_invalid_host_block_answer_leaves_the_page_publication_intact() {
    let host = Host::new(Behavior::Invalid);
    let mut ops = column();
    ops.extend([
        view(2),
        style(
            2,
            &[(StyleId::Width, t("100px")), (StyleId::Height, t("30px"))],
        ),
        view(3),
    ]);
    ops.extend(labeled_control(4, 5, "small"));
    ops.extend([children(3, vec![4]), children(1, vec![2, 3])]);
    let mut live = laid_out(&ops, Box::new(host));
    live.set_host_block(
        3,
        Some(HostBlock {
            tactic: Default::default(),
            width: BlockAxis::Is(300.),
            height: BlockAxis::Is(200.),
        }),
    )
    .unwrap();
    live.compute_layout(1, OFFER).unwrap();
    let serial = live.publication_serial();
    let page = frame(&live, 2);
    let block = frame(&live, 4);
    edit(
        &mut live,
        &[
            style(2, &[(StyleId::Width, t("120px"))]),
            set_text(5, "invalid"),
        ],
    );
    assert!(matches!(
        live.compute_layout(1, OFFER),
        Err(crate::KernelError::Layout(
            crate::LayoutError::InvalidButtonMeasure(4)
        ))
    ));
    assert_eq!(live.publication_serial(), serial);
    assert_eq!(frame(&live, 4), block);
    assert_eq!(
        frame(&live, 2),
        page,
        "\npage frame after the refused block"
    );
}

fn native_shape(shape: usize) -> (Vec<Op>, u32, Vec<u32>) {
    use StyleId::*;
    let id = if shape == 5 { 6 } else { 5 };
    let mut ops = tree_shape(shape);
    let create = ops
        .iter()
        .position(|op| matches!(op, Op::CreateView { id: leaf, .. } if *leaf == id))
        .unwrap();
    ops.splice(create..create + 2, labeled_control(id, 8, "small"));
    let peers = vec![5, 6];
    ops.push(style(id, &[(PaddingTop, t("12.5%"))]));
    if shape == 0 {
        ops.extend([
            style(3, &[(Display, t("flex")), (FlexWrap, t("wrap"))]),
            style(
                6,
                &[
                    (Width, t("30px")),
                    (FlexShrink, crate::StyleValue::Number(0.)),
                ],
            ),
        ]);
    }
    (ops, id, peers)
}

fn compare_publication(live: &Kernel, fresh: &Kernel, buttons: &[u32]) -> Result<(), String> {
    assert_eq!(live.live_count(), fresh.live_count());
    for s in live.arena().iter_live() {
        let id = live.arena().local_id(s);
        let expected = fresh.node(id).unwrap();
        let got = live.node(id).unwrap();
        if !got.frame.bits_eq(expected.frame)
            || got.arena.content(s) != expected.arena.content(expected.slot)
        {
            return Err(format!(
                "frame or overflow {id}: {:?} != {:?}",
                got.frame, expected.frame
            ));
        }
    }
    for &id in buttons {
        let got = live.button_face_style(id);
        let expected = fresh.button_face_style(id);
        if got != expected {
            return Err(format!("face {id}: {got:?} != {expected:?}"));
        }
    }
    Ok(())
}

#[test]
fn native_controls_in_each_layout_shape_match_a_fresh_kernel() {
    let mut counts = [[0; 7]; 3];
    let mut failures = Vec::new();
    for (case, behavior) in [Behavior::Decline, Behavior::Settle, Behavior::Provisional]
        .into_iter()
        .enumerate()
    {
        for (shape, count) in counts[case].iter_mut().enumerate() {
            for width in [128., 149., 170., 191.] {
                let offer = Offer::definite(width, 240.);
                let host = Host::new(behavior);
                let (ops, id, peers) = native_shape(shape);
                let mut live = Kernel::new(Box::new(host.clone()));
                live.apply(0, 1, &ops).unwrap();
                live.compute_layout(1, offer).unwrap();
                let mut insert = labeled_control(7, 9, "inserted");
                insert.push(children(3, vec![5, 7, 6]));
                let edits = [
                    vec![],
                    vec![set_text(8, "large")],
                    vec![kind_op(id, "file")],
                    vec![kind_op(id, "button")],
                    vec![style(id, &[(StyleId::PaddingTop, t("25%"))])],
                    insert,
                    vec![children(3, peers), Op::DestroyView { id: 7 }],
                ];
                let mut history = Vec::new();
                for (step, patch) in edits.into_iter().enumerate() {
                    if step == 1 {
                        host.answer.set(1);
                    }
                    edit(&mut live, &patch);
                    live.compute_layout(1, offer).unwrap();
                    history.push(patch);
                    let mut fresh = Kernel::new(Box::new(host.clone()));
                    fresh.apply(0, 1, &ops).unwrap();
                    for patch in &history {
                        edit(&mut fresh, patch);
                    }
                    fresh.compute_layout(1, offer).unwrap();
                    let controls = [id, 7];
                    if let Err(error) = compare_publication(
                        &live,
                        &fresh,
                        &controls[..if step == 5 { 2 } else { 1 }],
                    ) {
                        failures.push(format!(
                            "{behavior:?} shape {shape} width {width} step {step}: {error}"
                        ));
                    }
                    *count += 1;
                }
            }
        }
    }
    eprintln!("declined / settled / provisional cases by shape: {counts:?}");
    assert!(
        failures.is_empty(),
        "{} of 588 cases differ:\n{}",
        failures.len(),
        failures.into_iter().take(14).collect::<Vec<_>>().join("\n")
    );
    assert_eq!(counts, [[28; 7]; 3]);
}

fn many_buttons(n: u32) -> Vec<Op> {
    let mut ops = column();
    ops.extend(text(2, "plain a"));
    for id in 3..3 + n {
        ops.extend(labeled_control(
            id,
            id + n,
            if id == 3 { "small" } else { "other" },
        ));
    }
    ops.push(children(1, (2..3 + n).collect()));
    ops
}

#[derive(Clone, Copy, Debug)]
enum Seed {
    SkipClear,
    ClearAll,
    ForgetTouch,
}

fn work(n: u32, seed: Option<Seed>) -> Result<(), String> {
    let decline = Host::new(Behavior::Decline);
    let mut fallback = laid_out(&many_buttons(n), Box::new(decline.clone()));
    fallback.tree_mut().probes.clear_all_buttons = matches!(seed, Some(Seed::ClearAll));
    edit(&mut fallback, &[set_text(3 + n, "large")]);
    fallback.compute_layout(1, OFFER).unwrap();
    let cleared = fallback.tree().probes.button_clears;
    if cleared != 0 || frame(&fallback, 3).height != 34. {
        return Err(format!(
            "{n}: fallback clears {cleared}, height {}",
            frame(&fallback, 3).height
        ));
    }

    let host = Host::new(Behavior::Label);
    let mut settled = laid_out(&many_buttons(n), Box::new(host));
    settled.tree_mut().probes.skip_button_clear = matches!(seed, Some(Seed::SkipClear));
    settled.tree_mut().probes.forget_touched_button = matches!(seed, Some(Seed::ForgetTouch));
    assert_eq!(frame(&settled, 3).height, 34.);
    edit(&mut settled, &[set_text(3 + n, "large")]);
    settled.compute_layout(1, OFFER).unwrap();
    let height = frame(&settled, 3).height;
    if height != 73. {
        return Err(format!("{n}: retained frame height {height}, expected 73"));
    }
    let cleared = settled.tree().probes.button_clears;
    if cleared != 1 {
        return Err(format!(
            "{n}: native size change cleared {cleared} controls, expected one"
        ));
    }
    Ok(())
}

#[test]
fn only_a_changed_native_size_clears_its_fallback() {
    for n in [8, 64, 512] {
        assert_eq!(work(n, None), Ok(()));
    }
}

#[test]
fn clearing_every_fallback_and_never_clearing_have_distinct_failures() {
    for n in [8, 64, 512] {
        let excess = work(n, Some(Seed::ClearAll)).unwrap_err();
        assert_eq!(excess, format!("{n}: fallback clears {n}, height 34"));
        let stale = work(n, Some(Seed::SkipClear)).unwrap_err();
        assert_eq!(stale, format!("{n}: retained frame height 34, expected 73"));
        eprintln!("{excess}; {stale}");
    }
}

#[test]
fn forgetting_an_edited_control_leaves_its_published_frame_stale() {
    for n in [8, 64, 512] {
        let stale = work(n, Some(Seed::ForgetTouch)).unwrap_err();
        assert_eq!(stale, format!("{n}: retained frame height 34, expected 73"));
        eprintln!("{stale}");
    }
}

#[test]
fn button_preparation_visits_only_edited_pending_or_globally_invalidated_controls() {
    let mut failures = Vec::new();
    for n in [8, 64, 512] {
        for (behavior, pending) in [
            (Behavior::Decline, 0),
            (Behavior::Settle, 0),
            (Behavior::Provisional, 1),
        ] {
            let host = Host::new(behavior);
            let mut live = laid_out(&many_buttons(n), Box::new(host.clone()));
            let mut check = |kernel: &mut Kernel, operation: &str, expected| {
                let start = Instant::now();
                kernel.compute_layout(1, OFFER).unwrap();
                let p = &kernel.tree().probes;
                let counts = (p.button_slots, p.button_matches);
                let reading = format!(
                    "{n} {behavior:?} {operation}: {counts:?}, expected {expected:?}, {:?}",
                    start.elapsed()
                );
                eprintln!("{reading}");
                if counts != expected {
                    failures.push(reading);
                }
            };
            edit(&mut live, &[set_text(2, "plain b")]);
            check(&mut live, "unrelated text", (pending, 0));
            edit(&mut live, &[set_text(3 + n, "large")]);
            check(&mut live, "label", (1, 1));
            let expected_height = if matches!(behavior, Behavior::Decline) {
                34.
            } else {
                73.
            };
            assert_eq!(frame(&live, 3).height, expected_height);
            live.set_root_font_size(20.).unwrap();
            live.apply(0, live.epoch() + 1, &[]).unwrap();
            check(&mut live, "root font", (n as usize, 0));
            if matches!(behavior, Behavior::Decline) {
                edit(&mut live, &[set_text(3 + n, "late")]);
                live.compute_layout(1, OFFER).unwrap();
                assert!(!live.needs_layout(1, OFFER).unwrap());
                host.revision.set(1);
                assert!(live.needs_layout(1, OFFER).unwrap());
                check(&mut live, "host revision", (n as usize, 0));
                assert_eq!(frame(&live, 3).height, 47.);
                assert!(host
                    .titles
                    .borrow()
                    .iter()
                    .any(|t| t.as_deref() == Some("late")));
            }
        }
        let host = Host::new(Behavior::Provisional);
        let mut live = laid_out(&many_buttons(n), Box::new(host.clone()));
        assert_eq!(frame(&live, 3).height, 43.);
        host.answer.set(1);
        live.compute_layout(1, OFFER).unwrap();
        assert_eq!(frame(&live, 3).height, 67.);
        let p = &live.tree().probes;
        let counts = (p.button_slots, p.button_matches);
        eprintln!("{n} late provisional answer: {counts:?}");
        if counts != (1, 0) {
            failures.push(format!(
                "{n} late provisional answer: {counts:?} expected (1, 0)"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn hidden_and_other_roots_keep_button_edits_until_they_can_publish() {
    let host = Host::new(Behavior::Label);
    let mut ops = column();
    ops.extend(text(2, "plain a"));
    ops.extend([
        view(10),
        style(10, &[(StyleId::Display, t("none"))]),
        children(1, vec![2, 10]),
        view(20),
        Op::AttachRoot { id: 20 },
    ]);
    ops.extend(labeled_control(11, 12, "small"));
    ops.extend(labeled_control(21, 22, "small"));
    ops.extend([children(10, vec![11]), children(20, vec![21])]);
    let mut live = laid_out(&ops, Box::new(host));

    edit(&mut live, &[set_text(12, "large"), set_text(22, "large")]);
    live.compute_layout(1, OFFER).unwrap();
    edit(&mut live, &[set_text(2, "plain b")]);
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(
        live.tree().probes.button_slots,
        0,
        "no open button work under the page"
    );

    edit(&mut live, &[style(10, &[(StyleId::Display, t("block"))])]);
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&live, 11).height, 73.);
    live.compute_layout(20, OFFER).unwrap();
    assert_eq!(frame(&live, 21).height, 73.);
}

#[test]
fn a_paint_only_face_prop_reaches_the_next_measurement() {
    let host = Host::new(Behavior::Label);
    let mut live = laid_out(&single_button(), Box::new(host));
    assert_eq!(frame(&live, 2).height, 34.);
    edit(
        &mut live,
        &[Op::SetProp {
            id: 2,
            prop: PropId::AccessibilityLabel,
            value: "large".into(),
        }],
    );
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(live.tree().probes.button_matches, 1);
    assert_eq!(frame(&live, 2).height, 73.);
}

#[test]
fn a_revision_keeps_other_visible_roots_eligible_for_layout() {
    let host = Host::new(Behavior::Decline);
    let mut ops = column();
    ops.extend(labeled_control(2, 3, "late"));
    ops.push(children(1, vec![2]));
    ops.extend(labeled_control(4, 5, "late"));
    ops.push(Op::AttachRoot { id: 4 });
    let mut live = laid_out(&ops, Box::new(host.clone()));
    live.compute_layout(4, OFFER).unwrap();
    assert_eq!(frame(&live, 4).height, 34.);
    assert!(!live.needs_layout(4, OFFER).unwrap());

    host.revision.set(1);
    live.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&live, 2).height, 43.);
    assert!(
        live.needs_layout(4, OFFER).unwrap(),
        "the second root still has an old answer"
    );
    live.compute_layout(4, OFFER).unwrap();
    assert_eq!(frame(&live, 4).height, 43.);
}
