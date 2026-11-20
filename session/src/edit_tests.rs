use super::*;

#[test]
fn seeded_duplicate_literal_test_id_is_ambiguous() {
    let text = "component App\n  view\n    column\n      text \"First\" testId=\"target\" opacity=1\n      text \"Second\" testId=\"target\" opacity=1\n";
    let result = apply(text, "target", "opacity", "0.5");
    assert!(
        matches!(&result, Err(Refusal::Target(message)) if message.contains("ambiguous")),
        "{result:?}"
    );
}
#[test]
fn seeded_two_literal_inverses_restore_each_saved_preimage() {
    let original = "component App\r\n  view\r\n    column testId=\"target\" gap=8.0\r\n      text \"A\"\r\n      text \"B\"\r\n";
    let set = |text: &str, value: &str| apply(text, "target", "gap", value).unwrap().0;
    let first = set(original, "16.00");
    let second = set(&first, "24");
    let undo_second = set(&second, "16.00");
    let undo_first = set(&undo_second, "8.0");
    assert_eq!(undo_second, first);
    assert_eq!(undo_first, original);
    assert!(first.contains("gap=16.00\r\n"));
    assert!(set(original, "+.5").contains("gap=0.5\r\n"));
}

#[test]
fn insertion_and_replacement_preserve_the_authored_header() {
    let before = "component App\r\n  view\r\n    text \"é\" testId=\"target\" // comment\r\n";
    let expected = |value: &str| {
        format!(
        "component App\r\n  view\r\n    text \"é\" testId=\"target\" font-size=\"{value}\" // comment\r\n"
    )
    };
    let (inserted, diff) = apply(before, "target", "font-size", "20px").unwrap();
    assert_eq!(inserted, expected("20px"));
    assert_eq!(diff.len(), 2);
    let (replaced, _) = apply(&inserted, "target", "font-size", "21px").unwrap();
    assert_eq!(replaced, expected("21px"));
    let formatted = contract_syntax::fmt::format(&replaced).unwrap();
    assert!(contract_syntax::parse(&formatted).is_ok());
}

#[test]
fn typed_values_refuse_wrong_kinds_and_keep_bound_values() {
    let before =
        "component App\n  view\n    text \"A\" testId=\"target\" color=\"control.accent\"\n";
    for (property, value) in [
        ("opacity", "20px"),
        ("box-shadow", "2px malformed"),
        ("color", "control.accent"),
    ] {
        let refused = apply(before, "target", property, value).unwrap_err();
        assert!(matches!(&refused, Refusal::Type(message) if message.contains(property)));
    }
    let refused = apply(before, "target", "color", "#245f93").unwrap_err();
    assert!(matches!(&refused, Refusal::Target(message) if message.contains("set-token")));
}

#[test]
fn seeded_insertions_stay_on_the_authored_element() {
    use contract_syntax::{Expr, Node};
    let cases = [
        ("heading", "h1 testId=\"target\"\n      text \"Child\""),
        ("list", "list testId=\"target\"\n      text \"Child\""),
        ("link", "link \"/\" testId=\"target\"\n      text \"Child\""),
        (
            "button",
            "button \"Label\" testId=\"target\"\n      text \"Child\"",
        ),
        (
            "slot fill",
            "Shell()\n      h2 testId=\"target\"\n        text \"Child\"",
        ),
        (
            "comment",
            "column testId=\"target\" // keep\n      text \"Child\"",
        ),
        (
            "continued",
            "column\n      testId=\"target\"\n      gap=8\n      text \"Child\"",
        ),
        (
            "attribute-free neighbor",
            "column\n      text \"Child\" testId=\"target\"",
        ),
    ];
    let mut failures = Vec::new();
    for (label, body) in cases {
        let before = format!("component App\n  view\n    {body}\n");
        let after = apply(&before, "target", "opacity", "0.5").unwrap().0;
        let anchor = if label == "continued" {
            "gap=8"
        } else {
            "testId=\"target\""
        };
        assert_eq!(before.matches(anchor).count(), 1, "{label}");
        assert_eq!(
            after,
            before.replacen(anchor, &format!("{anchor} opacity=0.5"), 1),
            "{label} changes only the selected header"
        );
        let file = contract_syntax::parse(&after).unwrap();
        let mut edits = 0;
        for node in Node::walk(&file.components[0].view) {
            if let Node::Element { attrs, .. } = node {
                let target = attrs.iter().any(|attr| matches!(&attr.value, Expr::Str(id, _) if attr.name == "testId" && id == "target"));
                let opacity = attrs.iter().find(|attr| attr.name == "opacity");
                edits += usize::from(opacity.is_some());
                if target != opacity.is_some()
                    || opacity.is_some_and(|attr| !matches!(attr.value, Expr::Number(0.5, _)))
                {
                    failures.push(label);
                }
            }
        }
        assert_eq!(edits, 1, "{label}");
    }
    assert!(
        failures.is_empty(),
        "opacity landed on the wrong element in {failures:?}"
    );
}

#[test]
fn seeded_candidate_with_the_right_property_on_the_wrong_node_refuses() {
    let before =
        "component App\n  view\n    h1 testId=\"target\" opacity=1\n      text \"Child\"\n";
    let after = "component App\n  view\n    h1 testId=\"target\" opacity=0.5\n      text \"Child\" opacity=0.5\n";
    let mut file = contract_syntax::parse(before).unwrap();
    let head = file.components[0].view[0].span();
    assert!(!same_except_property(
        &mut file, after, head, "opacity", "0.5"
    ));
}

#[test]
fn an_attribute_free_header_ends_before_its_children() {
    let text = "component App\n  view\n    column // keep\n      text \"Child\"\n";
    let file = contract_syntax::parse(text).unwrap();
    let head = file.components[0].view[0].span();
    assert_eq!(
        header_end(text, head, head.line),
        Some(contract_syntax::Span::point(3, 11))
    );
}

#[test]
fn seeded_bound_values_name_their_source_and_survive() {
    let cases = [
        ("column", "padding", "\"space.md\"", "16", "space.md"),
        (
            "text \"Label\"",
            "color",
            "\"-exact-secondary-label\"",
            "#123456",
            "-exact-secondary-label",
        ),
        (
            "text \"Label\"",
            "color",
            "\"ink.dial\"",
            "#123456",
            "ink.dial",
        ),
        (
            "column",
            "padding",
            "(compact ? 8 : 16)",
            "24",
            "compact ? 8 : 16",
        ),
        ("column", "padding", "inset", "24", "inset"),
    ];
    let mut failures = Vec::new();
    for (element, property, binding, next, name) in cases {
        let before = format!(
            "component App\n  view\n    Tile(inset=8)\ncomponent Tile\n  props\n    inset: number\n  state compact = false\n  view\n    {element} testId=\"target\" {property}={binding}\n"
        );
        let result = apply(&before, "target", property, next);
        if !matches!(&result, Err(Refusal::Target(message)) if message.contains(name)) {
            failures.push((name, result));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");

    let before =
        "component App\n  view\n    text \"Label\" testId=\"target\" color=\"transparent\"\n";
    let after = apply(before, "target", "color", "#123456").unwrap().0;
    assert!(after.contains("color=\"#123456\""));
}

#[test]
fn seeded_style_lookup_resolves_the_source_graph() {
    let app = std::env::temp_dir().join(format!("exact-writer-graph-{}", std::process::id()));
    std::fs::create_dir(&app).unwrap();
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let _remove = Remove(app.clone());
    let entry = app.join("app.contract");
    let imported = app.join("badge.contract");
    let badge = "component Badge\n  view\n    text \"Imported\" testId=\"x\"\n";
    std::fs::write(&imported, badge).unwrap();
    let imported_twice = "use Badge from \"./badge.contract\"\ncomponent App\n  view\n    column\n      Badge()\n      Badge()\n";
    std::fs::write(&entry, imported_twice).unwrap();
    let unique = (|| {
        let edit = check(&app, "x", "opacity", "0.5")?;
        assert_eq!(edit.path, imported.canonicalize().unwrap());
        assert_eq!(edit.before, badge);
        let staged = stage(&edit).unwrap();
        assert_eq!(std::fs::read_to_string(&imported).unwrap(), badge);
        drop(staged);
        assert_eq!(std::fs::read_to_string(&imported).unwrap(), badge);
        commit(&edit).unwrap();
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), imported_twice);
        assert_eq!(
            std::fs::read_to_string(&imported).unwrap(),
            badge.replace("testId=\"x\"", "testId=\"x\" opacity=0.5")
        );
        Ok::<_, Refusal>(())
    })();
    let collision = "use Badge from \"./badge.contract\"\ncomponent App\n  state local = false\n  view\n    column\n      if local\n        text \"Local\" testId=\"x\"\n      else\n        Badge()\n";
    std::fs::write(&entry, collision).unwrap();
    let ambiguous = check(&app, "x", "opacity", "0.5");
    let expression =
        "component App\n  state nodeId = \"x\"\n  view\n    text \"Expression\" testId=nodeId\n";
    std::fs::write(&entry, expression).unwrap();
    let computed = check(&app, "x", "opacity", "0.5");
    assert!(
        unique.is_ok()
            && matches!(&ambiguous, Err(Refusal::Target(message)) if message.contains("ambiguous") && message.contains("app.contract:7") && message.contains("badge.contract:3"))
            && matches!(&computed, Err(Refusal::Target(message)) if message.contains("not literal") && message.contains("app.contract:4")),
        "unique: {unique:?}, collision: {ambiguous:?}, expression: {computed:?}"
    );
}

#[test]
fn compiled_scale_and_dial_readers_survive_refused_edits() {
    let app = std::env::temp_dir().join(format!("exact-writer-bound-{}", std::process::id()));
    std::fs::create_dir(&app).unwrap();
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let _remove = Remove(app.clone());
    let source = "component App\n  view\n    column testId=\"scale\" padding=\"space.md\"\n      text \"Label\" testId=\"dial\" color=\"ink\"\n";
    let design = "forma bound\ndials\n  accent: color = #111111\ntheme\n  ink = accent\n  space.md: length = 12px\n";
    let entry = app.join("app.contract");
    let forma = app.join("app.forma");
    std::fs::write(&entry, source).unwrap();
    std::fs::write(&forma, design).unwrap();
    contract::compile_path(&entry).unwrap();
    for (target, property, binding, value) in [
        ("scale", "padding", "space.md", "16"),
        ("dial", "color", "ink", "#223344"),
    ] {
        let reason = check(&app, target, property, value).unwrap_err();
        assert!(
            matches!(&reason, Refusal::Target(message) if message.contains(binding)),
            "{reason:?}"
        );
    }
    assert_eq!(std::fs::read_to_string(entry).unwrap(), source);
    assert_eq!(std::fs::read_to_string(forma).unwrap(), design);
}
