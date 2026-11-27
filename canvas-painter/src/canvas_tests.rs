use super::*;
use exact_canvas::list::{Op, Writer};
use exact_gpu_painter::{CompositeOp, Ink, PaintList, PainterCommand};

fn write(seq: &[(Op, &[f64])]) -> Vec<u8> {
    let mut w = Writer::new();
    for &(op, values) in seq {
        w.op(op, values);
    }
    w.finish()
}

fn draws(list: &PaintList) -> Vec<(&Ink, CompositeOp, usize)> {
    list.0
        .iter()
        .filter_map(|c| match c {
            PainterCommand::Draw { path, ink, op, .. } => Some((ink, *op, path.verbs().len())),
            _ => None,
        })
        .collect()
}

fn solid(list: &PaintList) -> Vec<[f32; 4]> {
    draws(list)
        .into_iter()
        .map(|(ink, ..)| match ink {
            Ink::Solid(c) => *c,
            Ink::Shaded(_) => panic!("expected a solid draw"),
        })
        .collect()
}

const RED: &[f64] = &[255., 0., 0., 1.];

#[test]
fn refusal_after_valid_commands_does_not_publish_a_partial_list() {
    let mut writer = Writer::new();
    writer.op(Op::FillRect, &[1., 2., 12., 13.]);
    let accepted = writer.clone().finish();
    writer.op(Op::StrokeGradient, &[6.]);
    assert_eq!(
        canvas_list(&[&writer.finish()], [32; 2]).unwrap_err(),
        CanvasError::Malformed("StrokeGradient: gradient was not defined".into())
    );
    // The outer level `reset` restores to, then the fill.
    assert_eq!(canvas_list(&[&accepted], [32; 2]).unwrap().0.len(), 2);
    let truncated = &accepted[..accepted.len() - 1];
    assert!(matches!(
        canvas_list(&[&accepted, truncated], [32; 2]),
        Err(CanvasError::Malformed(_))
    ));
}

#[test]
fn seeded_style_path_clip_and_gradient_persist_between_callbacks() {
    let mut cx = Context::new([32; 2]).unwrap();
    let first = write(&[
        (Op::FillColor, RED),
        (Op::LinearGradient, &[4., 0., 0., 8., 0.]),
        (Op::Save, &[]),
        (Op::BeginPath, &[]),
        (Op::MoveTo, &[2., 2.]),
        (Op::LineTo, &[20., 2.]),
        (Op::LineTo, &[20., 20.]),
        (Op::Clip, &[0.]),
        (Op::BeginPath, &[]),
        (Op::MoveTo, &[4., 4.]),
        (Op::LineTo, &[9., 4.]),
    ]);
    cx.translate(&[&first]).unwrap();
    let second = write(&[
        (Op::FillRect, &[0., 0., 8., 8.]),
        (Op::LineTo, &[9., 9.]),
        (Op::Fill, &[0.]),
        (Op::ColorStop, &[4., 0., 0., 0., 255., 1.]),
        (Op::Restore, &[]),
    ]);
    let list = cx.translate(&[&second]).unwrap();
    // The clip comes first, then the saved level, then two red fills.
    let check = |list: &PaintList| {
        matches!(
            list.0.as_slice(),
            [
                PainterCommand::Save,
                PainterCommand::Save,
                PainterCommand::Clip { .. },
                PainterCommand::Draw { .. },
                PainterCommand::Draw { .. },
                PainterCommand::Restore,
            ]
        ) && solid(list) == [[1., 0., 0., 1.]; 2]
            && draws(list)[1].2 == 3
    };
    assert!(check(&list), "{list:?}");
    // A context per callback loses all of it.
    assert!(canvas_list(&[&second], [32; 2]).map_or(true, |l| !check(&l)));
}

#[test]
fn seeded_a_refused_callback_leaves_the_context_as_it_was() {
    let mut cx = Context::new([32; 2]).unwrap();
    cx.translate(&[&write(&[
        (Op::FillColor, RED),
        (Op::LinearGradient, &[1., 0., 0., 8., 0.]),
        (Op::Save, &[]),
        (Op::MoveTo, &[1., 1.]),
        (Op::LineTo, &[9., 1.]),
    ])])
    .unwrap();
    let refused = write(&[
        (Op::FillColor, &[0., 0., 255., 1.]),
        (Op::Restore, &[]),
        (Op::Restore, &[]),
        (Op::BeginPath, &[]),
        (Op::MoveTo, &[30., 30.]),
        (Op::ColorStop, &[1., 0.5, 0., 255., 0., 1.]),
        (Op::RadialGradient, &[2., 0., 0., 1., 0., 0., 4.]),
        (Op::Pattern, &[3., 0., 0.]),
    ]);
    assert_eq!(
        cx.translate(&[&refused]).unwrap_err(),
        CanvasError::Unsupported("Pattern")
    );
    let after = cx
        .translate(&[&write(&[
            (Op::LineTo, &[9., 9.]),
            (Op::Fill, &[0.]),
            (Op::Restore, &[]),
            (Op::RadialGradient, &[2., 0., 0., 1., 0., 0., 4.]),
        ])])
        .unwrap();
    assert_eq!(solid(&after), [[1., 0., 0., 1.]]);
    assert_eq!(draws(&after)[0].2, 3, "the path keeps its first two points");
    assert!(matches!(after.0.first(), Some(PainterCommand::Save)));
    assert_eq!(cx.stops(1), 0);
}

#[test]
fn seeded_an_operand_count_past_the_end_is_refused_before_it_is_multiplied() {
    let mut bytes = write(&[(Op::Save, &[])]);
    let n: u32 = 0x2000_0001; // n × 8 wraps to 8 in a 32-bit usize.
    bytes.extend(u32::to_le_bytes(Op::LineDash as u32));
    bytes.extend(n.to_le_bytes());
    bytes.extend([0; 8]);
    let refusal = canvas_list(&[&bytes], [8; 2]).unwrap_err();
    let check = |e: &CanvasError| {
        *e == CanvasError::Malformed(format!("record at byte 16 counts {n} operands; 1 remain"))
    };
    assert!(check(&refusal), "{refusal:?}");
    // The decoder's own refusal is a different one.
    let decoded = exact_canvas::list::records(&bytes).unwrap_err();
    assert!(!check(&CanvasError::Malformed(decoded.0)));
}

/// Every opcode of the record table, in three malformed forms and one
/// well-formed one: each is drawn, read as metadata or refused by name.
#[test]
fn seeded_every_record_kind_is_drawn_read_or_refused_by_name() {
    let refused = [
        "ShadowColor",
        "ShadowBlur",
        "ShadowOffset",
        "ImageSmoothing",
        "Pattern",
        "PatternTransform",
        "FillPattern",
        "StrokePattern",
        "FillText",
        "StrokeText",
        "DrawImage",
        "PutImageData",
    ];
    let mut kinds = 0;
    let mut names = vec![];
    for code in 0..256 {
        let Some(op) = Op::from_code(code) else {
            continue;
        };
        kinds += 1;
        let arity = op.arity().unwrap_or(9);
        let frame = |n: usize, value: f64| {
            let mut bytes = write(&[]);
            bytes.extend(code.to_le_bytes());
            bytes.extend((n as u32).to_le_bytes());
            for _ in 0..n {
                bytes.extend(value.to_le_bytes());
            }
            bytes
        };
        if op.arity().is_some() {
            assert!(
                matches!(
                    canvas_list(&[&frame(arity + 1, 0.)], [8; 2]),
                    Err(CanvasError::Malformed(_))
                ),
                "{op:?} with an extra operand"
            );
        }
        if arity > 0 {
            assert!(
                matches!(
                    canvas_list(&[&frame(arity, f64::NAN)], [8; 2]),
                    Err(CanvasError::Malformed(_))
                ),
                "{op:?} with a NaN operand"
            );
        }
        // A variable-arity record is read at every length without panicking.
        if op.arity().is_none() {
            for n in 0..=arity {
                let _ = canvas_list(&[&frame(n, 1.)], [8; 2]);
            }
        }
        let mut truncated = frame(arity, 1.);
        truncated.pop();
        assert!(
            matches!(
                canvas_list(&[&truncated], [8; 2]),
                Err(CanvasError::Malformed(_))
            ),
            "{op:?} truncated"
        );
        match canvas_list(&[&frame(arity, 1.)], [8; 2]) {
            Err(CanvasError::Unsupported(name)) => names.push(name),
            Ok(_) | Err(CanvasError::Malformed(_)) => {}
            Err(other) => panic!("{op:?}: {other:?}"),
        }
    }
    assert!(kinds >= 50, "the record table has {kinds} kinds");
    assert_eq!(names, refused);
}

#[test]
fn seeded_font_and_image_are_validated_as_metadata() {
    for op in [Op::Font, Op::Image] {
        let mut bytes = write(&[]);
        bytes.extend((op as u32).to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        assert!(
            matches!(
                canvas_list(&[&bytes], [8; 2]),
                Err(CanvasError::Malformed(_))
            ),
            "{op:?} with no operands"
        );
    }
    let list = canvas_list(
        &[&write(&[
            (Op::Font, &[0.; 9]),
            (Op::Image, &[3.]),
            (Op::FillRect, &[0., 0., 4., 4.]),
        ])],
        [8; 2],
    )
    .unwrap();
    assert_eq!(draws(&list).len(), 1);
}

#[test]
fn seeded_copy_erases_under_a_dashed_path_whose_dashes_cover_nothing() {
    let copy = exact_canvas::COMPOSITE
        .iter()
        .position(|c| *c == "copy")
        .unwrap() as f64;
    let list = canvas_list(
        &[&write(&[
            (Op::Composite, &[copy]),
            (Op::LineDash, &[0., 6.]),
            (Op::MoveTo, &[2., 4.]),
            (Op::LineTo, &[30., 4.]),
            (Op::Stroke, &[]),
        ])],
        [32; 2],
    )
    .unwrap();
    let check = |list: &PaintList| {
        draws(list)
            .iter()
            .any(|&(_, op, verbs)| op == CompositeOp::Copy && verbs == 0)
    };
    assert!(check(&list), "{list:?}");
    assert!(!check(&PaintList::default()));
}

#[test]
fn seeded_a_paint_time_translation_leaves_a_resolved_stroke_unchanged() {
    let stroke = |translate: f64| {
        let list = canvas_list(
            &[&write(&[
                (Op::MoveTo, &[3., 5.]),
                (Op::LineTo, &[3.25, 5.]),
                (Op::LineTo, &[3.25, 5.5]),
                (Op::SetTransform, &[1., 0., 0., 1., translate, 0.]),
                (Op::LineWidth, &[0.5]),
                (Op::Stroke, &[]),
            ])],
            [32; 2],
        )
        .unwrap();
        format!("{:?}", list.0)
    };
    assert_eq!(stroke(0.), stroke(268_435_456.));
}

#[test]
fn seeded_repeated_fills_share_one_device_path() {
    let n = 64;
    let mut seq: Vec<(Op, Vec<f64>)> = vec![(Op::MoveTo, vec![0., 0.])];
    for x in 1..=n {
        seq.push((Op::LineTo, vec![x as f64, 4.]));
    }
    seq.extend((0..n).map(|_| (Op::Fill, vec![0.])));
    let mut w = Writer::new();
    for (op, v) in &seq {
        w.op(*op, v);
    }
    let list = canvas_list(&[&w.finish()], [128; 2]).unwrap();
    let paths: Vec<_> = list
        .0
        .iter()
        .filter_map(|c| match c {
            PainterCommand::Draw { path, .. } => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(paths.len(), n);
    assert!(paths.iter().all(|p| std::sync::Arc::ptr_eq(p, paths[0])));
}

#[test]
fn seeded_a_recording_that_would_exhaust_memory_is_refused_by_name() {
    // Alternating stops and fills: each fill would snapshot every stop so far.
    let mut w = Writer::new();
    w.op(Op::LinearGradient, &[0., 0., 0., 8., 0.]);
    w.op(Op::FillGradient, &[0.]);
    for i in 0..4096 {
        w.op(Op::ColorStop, &[0., f64::from(i) / 4096., 0., 0., 0., 1.]);
        w.op(Op::FillRect, &[0., 0., 4., 4.]);
    }
    assert_eq!(
        canvas_list(&[&w.finish()], [8; 2]).unwrap_err(),
        CanvasError::Exhausted("a gradient stop snapshot")
    );
    // Round dots of a huge width along a long line.
    let dots = write(&[
        (Op::LineCap, &[1.]),
        (Op::LineWidth, &[1e12]),
        (Op::LineDash, &[0., 1.]),
        (Op::MoveTo, &[0., 0.]),
        (Op::LineTo, &[100_000., 0.]),
        (Op::Stroke, &[]),
    ]);
    assert_eq!(
        canvas_list(&[&dots], [8; 2]).unwrap_err(),
        CanvasError::Exhausted("a dashed stroke outline")
    );
    // Curves that never flatten, filled again after each new one.
    let mut w = Writer::new();
    w.op(Op::MoveTo, &[0., 0.]);
    for _ in 0..64 {
        w.op(Op::CubicTo, &[1e30, 0., -1e30, 1e30, 1e30, 1e30]);
        w.op(Op::Fill, &[0.]);
    }
    assert_eq!(
        canvas_list(&[&w.finish()], [8; 2]).unwrap_err(),
        CanvasError::Exhausted("a flattened path")
    );
}

#[test]
fn a_seal_does_not_reset_the_path_saved_state_or_gradient_object() {
    let sequence: &[(Op, &[f64])] = &[
        (Op::LinearGradient, &[1., 0., 0., 15., 15.]),
        (Op::ColorStop, &[1., 0., 111., 255., 0., 1.]),
        (Op::FillGradient, &[1.]),
        (Op::Save, &[]),
        (Op::FillColor, &[0., 0., 255., 0.25]),
        (Op::MoveTo, &[1., 1.]),
        (Op::LineTo, &[31., 31.]),
        (Op::LineTo, &[31., 1.]),
        (Op::Restore, &[]),
        (Op::ColorStop, &[1., 1., 255., 0., 255., 0.5]),
        (Op::Fill, &[0.]),
    ];
    let cold = canvas_list(&[&write(sequence)], [32; 2]).unwrap();
    for split in 0..=sequence.len() {
        let (head, tail) = sequence.split_at(split);
        let sealed = canvas_list(&[&write(head), &write(tail)], [32; 2]).unwrap();
        assert_eq!(format!("{cold:?}"), format!("{sealed:?}"), "seal {split}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_extra_translation_is_outside_the_record_and_geometry_law() {
    for n in [8, 64] {
        let mut w = Writer::new();
        for _ in 0..n {
            w.op(Op::Save, &[]);
        }
        w.op(Op::MoveTo, &[0., 0.]);
        for x in 1..=n {
            w.op(Op::LineTo, &[x as f64, 4.]);
        }
        for _ in 0..2 {
            w.op(Op::Fill, &[0.]);
        }
        for _ in 0..n {
            w.op(Op::Restore, &[]);
        }
        let bytes = w.finish();
        let begin = std::time::Instant::now();
        let mut cx = Context::new([128; 2]).unwrap();
        // Records once, operands once, and the shared path's verbs once.
        let check = |work: &translate::Work| {
            work.records == 3 * n + 3 && work.operands == 2 * n + 4 && work.path_verbs == n + 1
        };
        cx.translate(&[&bytes]).unwrap();
        assert!(check(&cx.work));
        eprintln!(
            "translate n={n} records={} operands={} path={} wall={:?}",
            cx.work.records,
            cx.work.operands,
            cx.work.path_verbs,
            begin.elapsed()
        );
        cx.translate(&[&bytes]).unwrap();
        assert!(
            !check(&cx.work),
            "re-reading the full unchanged recording missed the bound"
        );
    }
}

#[test]
fn seeded_zero_length_subpaths_draw_their_caps() {
    let stroke = |cap: f64, closed: bool| {
        let mut seq: Vec<(Op, &[f64])> = vec![
            (Op::LineWidth, &[8.]),
            (Op::LineCap, std::slice::from_ref(&cap)),
            (Op::MoveTo, &[20., 20.]),
        ];
        seq.push(if closed {
            (Op::ClosePath, &[])
        } else {
            (Op::LineTo, &[20., 20.])
        });
        seq.push((Op::Stroke, &[]));
        let list = canvas_list(&[&write(&seq)], [32; 2]).unwrap();
        draws(&list).first().map_or(0, |d| d.2)
    };
    for closed in [false, true] {
        assert!(stroke(1., closed) > 8, "round");
        assert_eq!(stroke(2., closed), 5, "square: four sides and a close");
        assert_eq!(stroke(0., closed), 0, "butt");
    }
    // A lone moveTo draws nothing.
    let lone = write(&[
        (Op::LineCap, &[1.]),
        (Op::MoveTo, &[2., 2.]),
        (Op::Stroke, &[]),
    ]);
    assert!(draws(&canvas_list(&[&lone], [32; 2]).unwrap()).is_empty());
}

#[test]
fn seeded_an_aliased_clear_steps_its_edges_as_the_browser_does() {
    use exact_gpu_painter::{Allowance, Transform};
    // The right edge crosses row 29's centre 0.0034 pixel right of 43.5;
    // the browser's fixed-point edge reaches 43.488 and leaves pixel 43.
    let t = Transform([1.1875, 0.125, 0.25, 0.925, 2., 4.]);
    let rows = crate::shapes::aliased([0., 0., 30., 30.], t, [64; 2], &mut Allowance::unlimited());
    let row = |y: f32| {
        let contours = rows.as_ref().unwrap().flatten(Transform::identity());
        contours
            .iter()
            .find(|c| c.points[0][1] == y)
            .map(|c| c.points[1][0])
    };
    let check = |right: Option<f32>| right == Some(43.);
    assert!(check(row(29.)), "{:?}", row(29.));
    // Pixel-centre membership against the exact edge would clear pixel 43.
    let exact = 37.625 + (29.5 - 7.75) / (35.5 - 7.75) * 7.5;
    assert!(!check(Some(((exact + 0.5) as i32) as f32)));
}
