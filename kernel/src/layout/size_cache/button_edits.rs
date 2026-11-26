use super::*;
use crate::{AxisOffer, ButtonMeasure, ButtonMeasureRequest, NodeType};
use std::cell::RefCell;

#[derive(Clone, Copy, Debug)]
enum HostKind {
    Declined,
    Settled,
    Provisional,
    Constrained,
}

#[derive(Clone)]
struct Host {
    kind: HostKind,
    revision: Rc<Cell<u64>>,
    pending: Rc<Cell<bool>>,
    calls: Rc<RefCell<Vec<String>>>,
}

impl Host {
    fn new(kind: HostKind) -> Self {
        Self {
            kind,
            revision: Rc::new(Cell::new(0)),
            pending: Rc::new(Cell::new(true)),
            calls: Rc::new(RefCell::new(Vec::new())),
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
        let title = request.face.title.as_deref().unwrap();
        self.calls.borrow_mut().push(title.to_owned());
        if matches!(self.kind, HostKind::Declined) && (self.revision.get() != 1 || title != "2") {
            return MonospaceMeasurer::default().button_measure(request);
        }
        if matches!(self.kind, HostKind::Constrained)
            && request.style.button.padding_top != crate::Dimension::Points(40.0)
        {
            return None;
        }
        Some(ButtonMeasure {
            width: match request.width {
                AxisOffer::Definite(width) => width,
                _ => 70.0,
            },
            height: match (self.revision.get(), title) {
                (9, "65") => f32::NAN,
                (_, "changed") => 49.0,
                _ => 43.0,
            } + request.style.root_font_size
                - 16.0,
            provisional: matches!(self.kind, HostKind::Provisional)
                && title == "2"
                && self.pending.get(),
        })
    }
}

fn buttons(n: u32) -> Vec<Op> {
    let mut ops = vec![
        view(1),
        style(
            1,
            &[
                (StyleId::Display, t("flex")),
                (StyleId::FlexDirection, t("column")),
            ],
        ),
    ];
    ops.extend(text(2, "leaf a"));
    for id in 3..3 + n {
        ops.extend([
            Op::CreateView {
                id,
                node_type: NodeType::Control,
            },
            Op::SetProp {
                id,
                prop: PropId::Type,
                value: "button".into(),
            },
        ]);
        ops.extend(text(id + n, &(id - 1).to_string()));
        ops.push(children(id, vec![id + n]));
    }
    ops.push(style(3, &[(StyleId::PaddingTop, t("10%"))]));
    ops.extend([children(1, (2..3 + n).collect()), Op::AttachRoot { id: 1 }]);
    ops
}

fn scratch_after_publications(n: u32, seed: bool) -> [usize; 3] {
    let mut kernel = Kernel::with_monospace();
    let offer = Offer::definite(320.0, 800.0);
    kernel.apply(0, 1, &buttons(n)).unwrap();
    kernel.compute_layout(1, offer).unwrap();
    if seed {
        kernel.tree_mut().deferred.reserve(n as usize);
    }
    let count = |kernel: &Kernel| {
        let tree = kernel.tree();
        tree.deferred.capacity()
            + tree.absolute.scratch_capacity()
            + tree.button_work.as_ref().unwrap().scratch_capacity()
    };
    let mut sizes = [count(&kernel), 0, 0];
    for (size, (epoch, text)) in sizes[1..].iter_mut().zip([(2, "a"), (3, "b")]) {
        kernel
            .apply(0, epoch, &[set_text(n * 2 + 2, text)])
            .unwrap();
        let start = Instant::now();
        kernel.compute_layout(1, offer).unwrap();
        *size = count(&kernel);
        eprintln!(
            "{n} buttons, edit {epoch}: {size} scratch entries, {:?}",
            start.elapsed()
        );
    }
    sizes
}

#[test]
fn publication_retires_dense_layout_scratch() {
    let within_bound = |sizes: [usize; 3]| sizes.iter().all(|&size| size == 0);
    let cases = [10, 100, 1000].map(|n| {
        (
            n,
            scratch_after_publications(n, false),
            scratch_after_publications(n, true),
        )
    });
    eprintln!("scratch bucket counts (buttons, normal, seed): {cases:?}");
    assert!(cases.iter().all(|&(n, normal, seed)| {
        within_bound(normal) && !within_bound(seed) && seed[0] >= n as usize && seed[1..] == [0, 0]
    }));
}

fn unrelated_edit(kind: HostKind, n: u32, seed: bool) -> Option<String> {
    let host = Host::new(kind);
    let mut kernel = Kernel::new(Box::new(host.clone()));
    let offer = Offer::definite(320.0, 800.0);
    kernel.apply(0, 1, &buttons(n)).unwrap();
    kernel.compute_layout(1, offer).unwrap();
    kernel.tree_mut().probes.always_retry_declined = seed;
    host.calls.borrow_mut().clear();
    kernel.apply(0, 2, &[set_text(2, "leaf b")]).unwrap();
    let start = Instant::now();
    kernel.compute_layout(1, offer).unwrap();
    let elapsed = start.elapsed();
    let calls = host.calls.borrow();
    let probes = &kernel.tree().probes;
    let pending = matches!(kind, HostKind::Provisional);
    let expected_prepares = usize::from(pending);
    let within_bound = probes.button_probes == expected_prepares
        && probes.button_width_writes == 0
        && if pending {
            !calls.is_empty() && calls.len() <= 16 && calls.iter().all(|title| title == "2")
        } else {
            calls.is_empty()
        };
    let distinct = calls
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let record = format!(
        "{kind:?} {n}: {} prepares, {} host calls on {distinct} controls, {} width writes, {elapsed:?}",
        probes.button_probes,
        calls.len(),
        probes.button_width_writes
    );
    eprintln!("{record}");
    (!within_bound).then_some(record)
}

#[test]
fn unrelated_text_asks_only_pending_controls_and_writes_no_button_widths() {
    let failures: Vec<_> = [HostKind::Declined, HostKind::Settled, HostKind::Provisional]
        .into_iter()
        .flat_map(|kind| [8, 64, 512].map(|n| unrelated_edit(kind, n, false)))
        .flatten()
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_work_bound_refuses_reprobing_settled_declines() {
    for n in [8, 64, 512] {
        let failure = unrelated_edit(HostKind::Declined, n, true).unwrap();
        assert!(
            failure.contains(&format!("host calls on {n} controls")),
            "{failure}"
        );
    }
}

fn compare_fresh(
    label: &str,
    live: &Kernel,
    host: &Host,
    ops: &[Op],
    offer: Offer,
    font: f32,
) -> Result<(), String> {
    let mut fresh = Kernel::new(Box::new(host.clone()));
    fresh.set_root_font_size(font).unwrap();
    fresh.apply(0, 1, ops).unwrap();
    fresh.compute_layout(1, offer).unwrap();
    for slot in live.arena().iter_live() {
        let id = live.arena().local_id(slot);
        let actual = live.node(id).unwrap().frame;
        let expected = fresh.node(id).unwrap().frame;
        let bits = |f: crate::Frame| [f.x, f.y, f.width, f.height].map(f32::to_bits);
        if bits(actual) != bits(expected) {
            return Err(format!("{label}: frame {id}: {actual:?} != {expected:?}"));
        }
    }
    let padding = |k: &Kernel| k.button_face_style(3).unwrap().button.padding_top.clone();
    if padding(live) != padding(&fresh) {
        return Err(format!(
            "{label}: button padding {:?} != {:?}",
            padding(live),
            padding(&fresh)
        ));
    }
    Ok(())
}

fn revision_edits(seed: bool) -> Result<usize, String> {
    let host = Host::new(HostKind::Declined);
    let mut live = Kernel::new(Box::new(host.clone()));
    let offer = Offer::definite(320.0, 800.0);
    let ops = buttons(64);
    live.apply(0, 1, &ops).unwrap();
    live.compute_layout(1, offer).unwrap();
    live.tree_mut().probes.never_retry_declined = seed;
    for (revision, label, height) in [(1, "arrival", 43.0), (2, "withdrawal", 66.0)] {
        host.revision.set(revision);
        assert!(live.needs_layout(1, offer).unwrap());
        live.compute_layout(1, offer).unwrap();
        compare_fresh(label, &live, &host, &ops, offer, 16.0)?;
        assert_eq!(live.node(3).unwrap().frame.height, height);
    }
    Ok(2)
}

fn request_edits(seed: bool) -> Result<usize, String> {
    let host = Host::new(HostKind::Settled);
    let mut live = Kernel::new(Box::new(host.clone()));
    let mut offer = Offer::definite(320.0, 800.0);
    let mut ops = buttons(64);
    live.apply(0, 1, &ops).unwrap();
    live.compute_layout(1, offer).unwrap();
    live.tree_mut().probes.skip_button_width_write = seed;

    let label = set_text(3 + 64, "changed");
    live.apply(0, 2, std::slice::from_ref(&label)).unwrap();
    ops.push(label);
    host.calls.borrow_mut().clear();
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.tree().probes.button_probes, 1);
    assert_eq!(live.tree().probes.button_width_writes, 0);
    assert!(host.calls.borrow().iter().all(|title| title == "changed"));
    compare_fresh("label", &live, &host, &ops, offer, 16.0)?;

    live.set_root_font_size(20.0).unwrap();
    live.apply(0, 3, &[]).unwrap();
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.tree().probes.button_probes, 64);
    assert_eq!(live.tree().probes.button_width_writes, 0);
    compare_fresh("font", &live, &host, &ops, offer, 20.0)?;

    offer = Offer::definite(400.0, 800.0);
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.tree().probes.button_probes, 64);
    compare_fresh("viewport", &live, &host, &ops, offer, 20.0)?;
    assert_eq!(live.tree().probes.button_width_writes, 64);
    Ok(3)
}

#[test]
fn native_button_request_and_revision_edits_match_a_fresh_kernel() {
    assert_eq!(revision_edits(false), Ok(2));
    assert_eq!(request_edits(false), Ok(3));
}

#[test]
fn the_oracle_refuses_a_lost_decline_retry_and_a_lost_width_write() {
    let late = revision_edits(true).unwrap_err();
    assert!(late.starts_with("arrival: frame "), "{late}");
    eprintln!("{late}");
    let width = request_edits(true).unwrap_err();
    assert!(width.starts_with("viewport: button padding"), "{width}");
    eprintln!("{width}");
}

#[test]
fn a_provisional_button_settles_when_the_host_is_ready() {
    let host = Host::new(HostKind::Provisional);
    let mut live = Kernel::new(Box::new(host.clone()));
    let offer = Offer::definite(320.0, 800.0);
    let mut ops = buttons(64);
    live.apply(0, 1, &ops).unwrap();
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.provisional_layouts(), 1);
    host.pending.set(false);
    host.calls.borrow_mut().clear();
    let edit = set_text(2, "leaf b");
    live.apply(0, 2, std::slice::from_ref(&edit)).unwrap();
    ops.push(edit);
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.provisional_layouts(), 1);
    assert_eq!(live.tree().probes.button_probes, 1);
    assert!(host.calls.borrow().iter().all(|title| title == "2"));
    assert_eq!(
        compare_fresh("settled provisional", &live, &host, &ops, offer, 16.0),
        Ok(())
    );
}

#[test]
fn a_decline_is_reasked_under_a_new_containing_width() {
    let host = Host::new(HostKind::Constrained);
    let mut live = Kernel::new(Box::new(host.clone()));
    let offer = Offer::definite(500.0, 800.0);
    let mut ops = buttons(8);
    ops.push(style(1, &[(StyleId::Width, t("320px"))]));
    live.apply(0, 1, &ops).unwrap();
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.node(3).unwrap().frame.height, 66.0);

    let resize = style(1, &[(StyleId::Width, t("400px"))]);
    live.apply(0, 2, std::slice::from_ref(&resize)).unwrap();
    ops.push(resize);
    live.compute_layout(1, offer).unwrap();
    assert_eq!(live.node(3).unwrap().frame.height, 43.0);
    assert_eq!(
        compare_fresh("constraint", &live, &host, &ops, offer, 16.0),
        Ok(())
    );
}

#[test]
fn an_invalid_button_answer_leaves_published_width_and_frames_intact() {
    let host = Host::new(HostKind::Settled);
    let mut live = Kernel::new(Box::new(host.clone()));
    let offer = Offer::definite(320.0, 800.0);
    let ops = buttons(64);
    live.apply(0, 1, &ops).unwrap();
    live.compute_layout(1, offer).unwrap();
    let publication = live.publication_serial();
    let bases = live.arena().button_bases.clone();
    let frames: Vec<_> = live
        .arena()
        .iter_live()
        .map(|slot| live.arena().frame(slot))
        .collect();

    host.revision.set(9);
    let next = Offer::definite(400.0, 800.0);
    assert!(matches!(
        live.compute_layout(1, next),
        Err(crate::KernelError::Layout(
            crate::LayoutError::InvalidButtonMeasure(66)
        ))
    ));
    assert_eq!(live.publication_serial(), publication);
    assert_eq!(live.arena().button_bases, bases);
    assert_eq!(
        live.arena()
            .iter_live()
            .map(|slot| live.arena().frame(slot))
            .collect::<Vec<_>>(),
        frames
    );

    host.revision.set(10);
    live.compute_layout(1, next).unwrap();
    assert_eq!(
        compare_fresh("valid retry", &live, &host, &ops, next, 16.0),
        Ok(())
    );
}
