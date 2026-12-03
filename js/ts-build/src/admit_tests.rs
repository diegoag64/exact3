#[test]
fn seeded_intl_static_global_member_is_a_reference() {
    assert!(super::detect_uses_intl(
        "globalThis.Intl.DateTimeFormat().format(1)"
    ));
    assert!(!super::detect_uses_intl("const obj = {}; obj.Intl;"));
}

#[test]
fn formatted_export_range_counts_bytes_and_preserves_alias_order() {
    let prefix = "const café = 3;\nconst scale = 5;\n";
    let clause = "export { scale as zeta, café as alpha };";
    let suffix = "\n/*! licence */\n";
    let bundle = super::format_exports(format!(
        "{prefix}export {{\n  scale as zeta,\n  café as alpha\n}};{suffix}"
    ))
    .unwrap();
    assert_eq!(&*bundle, format!("{prefix}{clause}{suffix}"));
    let export = bundle.export().unwrap();
    assert_eq!(export.range, prefix.len()..prefix.len() + clause.len());
    assert_eq!(
        export.bindings,
        [
            ("zeta".into(), "scale".into()),
            ("alpha".into(), "café".into())
        ]
    );
}

#[test]
fn seeded_export_range_must_name_the_only_real_clause() {
    let clause = "export { f };";
    let source = format!("const f = () => `\n{clause}\n`;\n{clause}\n/*!\n{clause}\n*/");
    let ranges: Vec<_> = source
        .match_indices(clause)
        .map(|(i, s)| i..i + s.len())
        .collect();
    assert!(super::BundleSource::verify(source.clone(), Some(ranges[1].clone())).is_ok());
    for bad in [
        ranges[0].clone(),
        ranges[2].clone(),
        ranges[1].start + 1..ranges[1].end,
        0..source.len() + 1,
    ] {
        let err = super::BundleSource::verify(source.clone(), Some(bad)).unwrap_err();
        assert_eq!(err.code(), "contract-ts-bundle");
        assert!(err.message.contains("must name the parsed export clause"));
    }
}
