//! Contract, corpus, and seeded-fault tests for the DirectWrite step-16 trial.

use directwrite_shaping::{
    contract::{
        clusters_from_dwrite, BoundaryAction, ShapeRequest, Shaper, ShapingTextFlags,
        TextDirection, DWRITE_PROP_CAN_BREAK_SHAPING_AFTER, DWRITE_PROP_IS_SHAPED_ALONE,
        DWRITE_PROP_RESERVED1,
    },
    corpus::{load_chrome_corpus, shaping_probes, RECORDED_BREAKS},
    qualify::{run_qualification, validate_shaped_invariants, SyntheticDirectWriteShaper},
};

#[test]
fn dwrite_shaping_text_properties_bit_layout_matches_sdk() {
    assert_eq!(DWRITE_PROP_IS_SHAPED_ALONE, 0x0001);
    assert_eq!(DWRITE_PROP_RESERVED1, 0x0002);
    assert_eq!(DWRITE_PROP_CAN_BREAK_SHAPING_AFTER, 0x0004);

    let reserved_only = ShapingTextFlags::from_dwrite_bitfield(DWRITE_PROP_RESERVED1);
    assert!(
        !reserved_only.can_break_shaping_after,
        "bit 1 is reserved1, not canBreakShapingAfter"
    );
    assert!(!reserved_only.is_shaped_alone);

    let break_after = ShapingTextFlags::from_dwrite_bitfield(DWRITE_PROP_CAN_BREAK_SHAPING_AFTER);
    assert!(break_after.can_break_shaping_after);
    assert!(!break_after.is_shaped_alone);
    assert_eq!(
        break_after.to_dwrite_bitfield(),
        DWRITE_PROP_CAN_BREAK_SHAPING_AFTER
    );
}

#[test]
fn clusters_handle_surrogate_pairs_and_rtl_order() {
    // Non-BMP emoji uses 2 UTF-16 code units; both must stay in one cluster.
    let text = "a🚀b";
    let (clusters, glyph_sources) = clusters_from_dwrite(
        text,
        10,
        &[0, 1, 1, 2],
        &[
            DWRITE_PROP_CAN_BREAK_SHAPING_AFTER,
            0,
            DWRITE_PROP_CAN_BREAK_SHAPING_AFTER,
            DWRITE_PROP_CAN_BREAK_SHAPING_AFTER,
        ],
        3,
        false,
    )
    .unwrap();
    assert_eq!(clusters.len(), 3);
    assert_eq!(clusters[1].bytes, 11..15);
    assert_eq!(glyph_sources[1], 11..15);

    // Seeded fault: splitting a surrogate pair across two cluster IDs must fail.
    let split_err = clusters_from_dwrite(text, 0, &[0, 1, 2, 3], &[0; 4], 4, false).unwrap_err();
    assert!(split_err.contains("surrogate pair"), "{split_err}");

    // RTL Arabic: logical "لا" (2 UTF-16 units) ligates to glyph 0, followed by "ب" at glyph 1.
    // DirectWrite GetGlyphs emits clusterMap and glyphIndices in logical order even for RTL runs.
    let rtl = "لاب";
    let (rtl_clusters, rtl_sources) = clusters_from_dwrite(
        rtl,
        0,
        &[0, 0, 1],
        &[0, DWRITE_PROP_CAN_BREAK_SHAPING_AFTER, 0],
        2,
        true,
    )
    .unwrap();
    assert_eq!(rtl_clusters.len(), 2);
    assert_eq!(rtl_clusters[0].bytes, 0.."لا".len());
    assert_eq!(rtl_clusters[0].glyphs, 0..1);
    assert_eq!(rtl_clusters[1].bytes, "لا".len()..rtl.len());
    assert_eq!(rtl_clusters[1].glyphs, 1..2);
    assert_eq!(rtl_sources[0], 0.."لا".len());
    assert_eq!(rtl_sources[1], "لا".len()..rtl.len());
}

#[test]
fn qualification_passes_invariants_and_reports_e6_fallbacks() {
    let mut paragraphs = load_chrome_corpus(RECORDED_BREAKS);
    // Cover a diverse slice spanning Latin, CJK, Arabic, Hindi, Hebrew, Thai, and Myanmar.
    paragraphs.truncate(12);
    let probes = shaping_probes();
    let mut shaper = SyntheticDirectWriteShaper::default();
    let report = run_qualification(&mut shaper, &paragraphs, &probes, Some(b"OTTOdummy")).unwrap();

    assert!(report.invariants_hold);
    assert_eq!(report.in_memory_font_registered, Some(true));
    assert_eq!(report.corpus.paragraphs_tested, 12);
    assert!(report.corpus.chrome_opportunities > 100);
    assert!(
        report.required_fallbacks.len() >= 2,
        "DirectWrite profile must record cross-run and safe-to-concatenate paragraph fallbacks"
    );

    for outcome in &report.probes {
        assert!(
            outcome.edit_matches_fresh,
            "probe {} edit diverged from fresh shape",
            outcome.id
        );
        assert_eq!(
            outcome.edit_action,
            BoundaryAction::ReshapeParagraph,
            "without safe-to-concatenate, edits fall back to paragraph reshape"
        );
    }

    let var_probe = report
        .probes
        .iter()
        .find(|p| p.id == "variable-opsz-display")
        .unwrap();
    assert!(var_probe.variable_axes_applied);
}

#[test]
fn seeded_wrong_break_bit_and_unsafe_cross_run_reuse_are_detected() {
    // Seed 1: mis-decoding bit 1 (reserved1) instead of bit 2 drops all safe breaks.
    let mut wrong_bit = SyntheticDirectWriteShaper::default();
    wrong_bit.seed_wrong_break_bit = true;
    let req = ShapeRequest {
        family: "Segoe UI Variable".into(),
        font_size: 16.0,
        weight: 400.0,
        optical_size: None,
        locale: "en-US".into(),
        direction: TextDirection::Ltr,
    };
    let shaped = wrong_bit.shape_paragraph("hello world", &req).unwrap();
    validate_shaped_invariants("hello world", &shaped).unwrap();
    assert_eq!(
        shaped.break_action(6),
        BoundaryAction::ReshapeParagraph,
        "wrong bit clears canBreakShapingAfter and forces fallback"
    );

    let mut right_bit = SyntheticDirectWriteShaper::default();
    let shaped_ok = right_bit.shape_paragraph("hello world", &req).unwrap();
    assert_eq!(
        shaped_ok.break_action(6),
        BoundaryAction::ReuseRuns,
        "correct bit 2 marks intra-run space boundary reusable"
    );

    // Seed 2: falsely claiming safe-to-concatenate breaks when inserting 'f' before 'i'
    // forms an "fi" ligature whose advance differs from separate glyphs.
    let mut unsafe_reuse = SyntheticDirectWriteShaper::default();
    unsafe_reuse.seed_unsafe_cross_run_reuse = true;
    let before = unsafe_reuse.shape_paragraph("a item", &req).unwrap();
    let after = unsafe_reuse.shape_paragraph("afitem", &req).unwrap();
    assert_eq!(
        before.edit_action(1..2),
        BoundaryAction::ReshapeAdjacentRuns
    );
    // Naive reuse of the untouched suffix "item" preserves unligated 'i' advance,
    // which disagrees with the fresh "fi" ligature advance.
    assert!(
        (before.measure_range(2..6) - after.measure_range(2..6)).abs() > 1e-2,
        "ligature across edit boundary proves naive suffix reuse disagrees with fresh shape"
    );
}

#[cfg(windows)]
#[test]
fn live_directwrite_qualifies_multilingual_probes() {
    use directwrite_shaping::dwrite::DirectWriteShaper;

    let mut shaper = DirectWriteShaper::new().expect("DirectWrite factory initializes");
    let mut paragraphs = load_chrome_corpus(RECORDED_BREAKS);
    paragraphs.truncate(24);
    let probes = shaping_probes();
    let report = run_qualification(&mut shaper, &paragraphs, &probes, None).unwrap();

    assert!(report.invariants_hold);
    assert_eq!(report.shaper, "directwrite");
    assert_eq!(
        report.corpus.missing_opportunities, 0,
        "Chrome corpus breaks must not miss opportunities over DirectWrite runs"
    );
    assert_eq!(
        report.corpus.extra_opportunities, 0,
        "Chrome corpus first 24 paragraphs must match Chrome opportunities exactly"
    );
    for outcome in &report.probes {
        assert!(
            outcome.glyph_count > 0,
            "probe {} produced glyphs",
            outcome.id
        );
        assert!(
            outcome.edit_matches_fresh,
            "probe {} matched fresh shape",
            outcome.id
        );
    }
    let var_probe = report
        .probes
        .iter()
        .find(|p| p.id == "variable-opsz-display")
        .unwrap();
    if var_probe
        .resolved_fonts
        .iter()
        .any(|f| f.contains("Variable"))
    {
        assert!(
            var_probe.variable_axes_applied,
            "variable family must receive explicit opsz/wght instancing"
        );
    }
}
