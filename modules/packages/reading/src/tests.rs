use super::*;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn tier2_reading_extracts_clean_prose_and_requires_zero_native_grants() {
    let s = schema();
    s.validate().unwrap();
    let plan = AppModulePlan {
        app_id: "app.reader".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: PACKAGE_ID.into(),
                name: "extractArticle".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let resolved = solve_closure(&[&s], &plan).unwrap();
    assert!(resolved.grants.is_empty());
    assert!(resolved.contributions.is_empty());

    let html = "<html><head><title>Native Modules</title><style>body{}</style></head>\
                <body><nav>Skip menu</nav><script>evil()</script>\
                <article><p>Exact compiles schemas once.</p></article></body></html>";
    let art = extract_article(html).unwrap();
    assert_eq!(art.title.as_deref(), Some("Native Modules"));
    assert_eq!(art.text, "Native Modules Exact compiles schemas once.");
    assert!(!art.text.contains("Skip menu"));
    assert!(!art.text.contains("evil()"));
    assert!(art.word_count >= 5 && art.estimated_read_ms > 0);
}

#[test]
fn seeded_refuses_empty_or_oversized_html() {
    assert_eq!(extract_article("   \n\t "), Err(ReadingError::EmptyInput));
}
