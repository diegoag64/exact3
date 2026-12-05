use super::*;
use exact_core::layout_seam::{SessionInputs, TextMeasurer, MONOSPACE};
use std::task::Poll;

fn drive(text: &str, previous: Option<&DriverText>, grid: bool) -> (Option<DriverText>, usize) {
    let mut cursor = None::<TextEdit>;
    for polls in 1.. {
        let before = cursor
            .as_ref()
            .and_then(|edit| edit.copy.as_ref())
            .map(|copy| {
                let entries = copy.histogram.as_ref().map_or(0, |h| h.lengths.len());
                (copy.value.len(), entries)
            });
        let (bytes, entries) = before.unwrap_or_default();
        let next = TextEdit::poll(
            &mut cursor,
            "test",
            SlotId::initial(1),
            text,
            previous,
            grid,
        )
        .unwrap();
        match next {
            Poll::Pending => {
                let edit = cursor.as_ref().unwrap();
                if let Some(copy) = edit.copy.as_ref() {
                    assert!(copy.value.len() - bytes <= BYTES_PER_EDIT);
                    let collected = copy.histogram.as_ref().map_or(0, |h| h.lengths.len());
                    assert!(collected - entries <= 128);
                    if !grid {
                        assert!(copy.histogram.is_none());
                    }
                }
            }
            Poll::Ready(value) => {
                if let Some(data) = value.as_ref().and_then(|value| value.0.as_ref()) {
                    assert!(data.value.len() - bytes <= BYTES_PER_EDIT);
                    assert!(data.lengths.len() - entries <= 128);
                }
                return (value, polls);
            }
        }
    }
    unreachable!()
}

#[test]
fn copies_and_summarizes_at_most_one_part_per_edit_poll() {
    let source = TextSource::default();
    let font = font_size(LayoutKind::Text, &ComputedStyle::default());
    let mut previous = DriverText::default();
    for repeat in [2048, 16384, 2048] {
        let text = ("I\r\n日本語\n\n".repeat(repeat)) + "fin\n";
        let start = std::time::Instant::now();
        let (value, polls) = drive(&text, Some(&previous), true);
        let value = value.unwrap();
        assert_eq!(&*value, text);
        for width in [0, 12 * 64, 390 * 64, i32::MAX] {
            let measured = value.measure(&source, font, width).unwrap().unwrap();
            assert_eq!(measured, MONOSPACE.receipt(&text, font, width).unwrap().0);
        }
        println!(
            "{} bytes, {polls} polls, {} ns",
            text.len(),
            start.elapsed().as_nanos()
        );
        assert!((1 + text.len().div_ceil(BYTES_PER_EDIT)
            ..=1 + text.len().div_ceil(BYTES_PER_EDIT - 3))
            .contains(&polls));
        previous = value;
    }
}

#[test]
fn distinct_line_lengths_compact_in_parts_and_measure_as_the_grid() {
    let source = TextSource::default();
    let font = font_size(LayoutKind::Text, &ComputedStyle::default());
    for distinct in [175usize, 1400] {
        let text: String = (1..=distinct)
            .map(|len| format!("{}\n", "x".repeat(len)))
            .collect();
        let start = std::time::Instant::now();
        let (value, polls) = drive(&text, None, true);
        let value = value.unwrap();
        assert_eq!(value.0.as_ref().unwrap().lengths.len(), distinct + 1);
        assert_eq!(
            polls,
            text.len().div_ceil(4096) + (distinct + 1).div_ceil(128)
        );
        for width in [0, 16 * 64, 390 * 64, i32::MAX] {
            assert_eq!(
                value.measure(&source, font, width).unwrap().unwrap(),
                MONOSPACE.receipt(&text, font, width).unwrap().0
            );
        }
        println!(
            "{distinct} distinct lengths, {polls} edit polls, {} ns",
            start.elapsed().as_nanos()
        );
    }
}

#[test]
fn a_linked_platform_measurer_keeps_no_grid_summary() {
    let mut inputs = SessionInputs::from(1);
    inputs.driver = Some(driver_all_without_inline);
    let replies = Rc::new(Cell::new(0));
    let seen = replies.clone();
    inputs.measure = Some(Rc::new(move |_| {
        seen.set(seen.get() + 1);
        [16., 16., 12.]
    }));
    let mut session = inputs.session();
    let text = "long line\n".repeat(4096);
    let slot = session
        .turn(|turn| {
            turn.layout_node(
                &text,
                None,
                LayoutKind::Text,
                Constraints::new(390 * 64, 640 * 64),
                Default::default(),
            )
        })
        .unwrap();
    let driver = (session.layout_driver().unwrap() as &dyn std::any::Any)
        .downcast_ref::<CoreLayoutDriver>()
        .unwrap();
    let source = driver.measurer.borrow();
    assert!(!source.uses_default_grid());
    assert!(replies.get() > 0);
    let kept = &driver.nodes.find(&slot_key(slot)).unwrap().text;
    assert_eq!(&**kept, text);
    assert!(kept.0.as_ref().unwrap().lengths.is_empty());
    let (value, polls) = drive(&text, None, source.uses_default_grid());
    assert_eq!(polls, text.len().div_ceil(4096));
    assert!(value.unwrap().0.unwrap().lengths.is_empty());
}

#[test]
#[cfg(debug_assertions)]
fn a_pending_mount_guards_each_argument_before_advancing() {
    let mut driver = inspectable_driver();
    let id = SlotId::initial(1);
    let style = ComputedStyle::default();
    let mut changed = style.clone();
    changed.width = exact_core::style_ir::StyleValue::Length(64);
    let text = "x".repeat(5000);
    let space = Some(Constraints::new(390 * 64, 640 * 64));
    let kind = LayoutKind::Text;
    driver.begin();
    assert!(!driver.mount(id, None, kind, &style, &text, space).unwrap());
    for (parent, kind, style, space) in [
        (Some(SlotId::initial(2)), kind, &style, space),
        (None, LayoutKind::Container, &style, space),
        (None, kind, &changed, space),
        (None, kind, &style, None),
    ] {
        let denied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            driver.mount(id, parent, kind, style, &text, space)
        }));
        let message = denied.unwrap_err();
        assert_eq!(
            message.downcast_ref::<&str>(),
            Some(&"pending mount arguments changed")
        );
        assert!(driver.solver_box(id).is_none());
    }
    while !driver.mount(id, None, kind, &style, &text, space).unwrap() {}
    assert!(driver.solver_box(id).is_some());
}

#[test]
fn multiline_fields_build_no_line_length_histogram() {
    let first = "first line\n".repeat(4096);
    let replacement = "replacement\nother length\n".repeat(2048);
    for kind in [
        LayoutKind::TextArea,
        LayoutKind::Field,
        LayoutKind::Text,
        LayoutKind::AbsentText,
    ] {
        let fields = matches!(kind, LayoutKind::TextArea | LayoutKind::Field);
        let mut driver = inspectable_driver();
        let id = SlotId::initial(1);
        let style = ComputedStyle::default();
        let constraints = Some(Constraints::new(390 * 64, 640 * 64));
        driver.begin();
        let check = |driver: &CoreLayoutDriver, expected: &str| {
            let text = &driver.nodes.find(&slot_key(id)).unwrap().text;
            assert_eq!(&**text, expected);
            assert_eq!(text.0.as_ref().unwrap().lengths.is_empty(), fields);
        };
        let check_pending = |driver: &CoreLayoutDriver| {
            if let Some(copy) = &driver.text_edit.as_ref().unwrap().copy {
                assert_eq!(
                    copy.histogram.is_none(),
                    fields,
                    "{kind:?} has the wrong histogram"
                );
            }
        };
        while !driver
            .mount(id, None, kind, &style, &first, constraints)
            .unwrap()
        {
            check_pending(&driver);
        }
        check(&driver, &first);
        while !driver.set_text(id, &replacement).unwrap() {
            check_pending(&driver);
        }
        check(&driver, &replacement);
    }
}

#[test]
fn a_long_native_button_caption_only_copies_its_text() {
    for rows in [512, 4096] {
        caption_copy_and_promotion(rows);
    }
}

fn caption_copy_and_promotion(rows: usize) {
    let mut driver = inspectable_driver();
    let button = SlotId::initial(1);
    let caption = SlotId::initial(2);
    let style = ComputedStyle::default();
    let space = Some(Constraints::new(390 * 64, 640 * 64));
    let before = "long caption\n".repeat(rows);
    let after = before.clone() + "last line";
    driver.begin();
    assert!(driver
        .mount(button, None, LayoutKind::Button, &style, "", space)
        .unwrap());
    let start = std::time::Instant::now();
    for polls in 1.. {
        if driver
            .mount(
                caption,
                Some(button),
                LayoutKind::Text,
                &style,
                &before,
                None,
            )
            .unwrap()
        {
            assert_eq!(polls, before.len().div_ceil(BYTES_PER_EDIT));
            println!(
                "{} caption bytes, {polls} mount polls, {} ns",
                before.len(),
                start.elapsed().as_nanos()
            );
            break;
        }
    }
    let start = std::time::Instant::now();
    for polls in 1.. {
        if driver.set_text(caption, &after).unwrap() {
            assert_eq!(polls, after.len().div_ceil(BYTES_PER_EDIT));
            println!(
                "{} caption bytes, {polls} update polls, {} ns",
                after.len(),
                start.elapsed().as_nanos()
            );
            break;
        }
    }
    let meta = driver.nodes.find(&slot_key(caption)).unwrap();
    assert!(meta.is_caption);
    assert_eq!(&*meta.text, after);
    assert!(meta.text.0.as_ref().unwrap().lengths.is_empty());

    use std::pin::pin;
    let source = TextSource::default();
    let slices = LayoutCheckpoints::default();
    let mut emit = |_| Ok(());
    {
        let mut flush = pin!(driver.flush_at(&source, &mut emit, &slices));
        loop {
            if let Poll::Ready(result) = slices.poll(flush.as_mut(), &mut Budget::new(u32::MAX)) {
                result.unwrap();
                break;
            }
        }
    }
    while !driver.commit() {}

    driver.begin();
    while !driver.unmount(button).unwrap() {}
    {
        let mut flush = pin!(driver.flush_at(&source, &mut emit, &slices));
        assert!(slices
            .poll(flush.as_mut(), &mut Budget::new(1))
            .is_pending());
    }
    while driver.rollback().is_none() {}
    let kept = driver.nodes.find(&slot_key(caption)).unwrap();
    assert!(kept.is_caption);
    assert_eq!(&*kept.text, after);
    assert!(kept.text.0.as_ref().unwrap().lengths.is_empty());

    driver.begin();
    while !driver.unmount(button).unwrap() {}
    {
        let mut flush = pin!(driver.flush_at(&source, &mut emit, &slices));
        loop {
            if let Poll::Ready(result) = slices.poll(flush.as_mut(), &mut Budget::new(u32::MAX)) {
                result.unwrap();
                break;
            }
        }
    }
    let promoted = driver.nodes.find(&slot_key(caption)).unwrap();
    assert!(!promoted.is_caption);
    let font = font_size(LayoutKind::Text, &style);
    assert_eq!(
        promoted
            .text
            .measure(&source, font, 390 * 64)
            .unwrap()
            .unwrap(),
        MONOSPACE.receipt(&after, font, 390 * 64).unwrap().0,
    );
    while !driver.commit() {}
}
