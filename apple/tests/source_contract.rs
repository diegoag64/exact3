use std::{fs, path::Path};

fn sources(directory: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| ["rs", "swift", "c", "h"].iter().any(|s| e == *s))
        {
            out.push(path);
        }
    }
}

#[test]
fn source_limits_and_session_ownership_hold() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths = Vec::new();
    sources(root, &mut paths);
    sources(&root.join("../scene"), &mut paths);
    for path in paths {
        let source = fs::read_to_string(&path).unwrap();
        assert!(
            source.lines().count() <= 1500,
            "{} exceeds 1500 lines",
            path.display()
        );
        for forbidden in [
            ["static", "mut"].join(" "),
            ["thread", "local!"].join("_"),
            ["lazy", "static!"].join("_"),
            ["Once", "Lock"].concat(),
            ["Lazy", "Lock"].concat(),
            ["static", "var"].join(" "),
        ] {
            assert!(
                !source.contains(&forbidden),
                "{} contains process state: {forbidden}",
                path.display()
            );
        }
    }
}

#[test]
fn applier_and_swift_stay_within_their_ceilings() {
    let count = |files: &[&str]| {
        files
            .iter()
            .map(|f| {
                fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("swift").join(f))
                    .unwrap()
                    .lines()
                    .count()
            })
            .sum::<usize>()
    };
    let limits: toml::Value = toml::from_str(include_str!("../ratchets.toml")).unwrap();
    let applier = limits["applier_lines"].as_integer().unwrap() as usize;
    let swift = limits["swift_lines"].as_integer().unwrap() as usize;
    assert!(
        count(&[
            "Applier.swift",
            "Snapshot.swift",
            "Navigation.swift",
            "Style.swift",
            "Heading.swift",
            "Head.swift",
            "Button.swift",
            "Control.swift",
            "Field.swift",
            "FieldSubmit.swift",
            "TextStyle.swift",
            "Typography.swift",
            "Dialogs.swift",
            "NativeAppearance.swift",
            "ColourScopes.swift",
            "Snap.swift",
            "Href.swift",
            "Chrome.swift",
            "Viewport.swift",
            "NativeInput.swift",
            "FieldKeys.swift",
            "Hover.swift"
        ]) <= applier
    );
    let files: Vec<_> = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("swift"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "swift"))
        .collect();
    assert!(
        files
            .iter()
            .map(|p| fs::read_to_string(p).unwrap().lines().count())
            .sum::<usize>()
            <= swift
    );
}

#[test]
fn swift_submit_delegate_is_counted_as_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let generator = fs::read_to_string(root.join("tool/src/build/captured_inputs.rs")).unwrap();
    let entry = "func textFieldShouldReturn(";
    assert!(
        !generator.contains(entry),
        "the Return delegate belongs in counted Swift source"
    );
    let source = fs::read_to_string(root.join("swift/FieldSubmit.swift")).unwrap();
    assert_eq!(source.matches(entry).count(), 1);
}

#[test]
fn before_ios_17_identifier_containers_leave_the_voiceover_projection_alone() {
    let identifiers = include_str!("../swift/TestIdentifiers.swift");
    let projection = |source: &str| {
        source
            .split_once("func identifiedContainer(")
            .and_then(|(_, body)| body.split_once("\n"))
            .and_then(|(_, body)| body.lines().next())
            == Some("        guard forAutomation, #available(iOS 17.0, *) else { return nil }")
    };
    assert!(
        projection(identifiers),
        "an identifier creates a VoiceOver container before iOS 17"
    );
    let anchor = "guard forAutomation, #available(iOS 17.0, *)";
    assert_eq!(identifiers.matches(anchor).count(), 1);
    let seed = identifiers.replace(anchor, "guard forAutomation");
    assert!(!projection(&seed));
    assert!(identifiers.contains("view.accessibilityIdentifier = identifier"));
    let access = include_str!("../swift/Accessibility.swift");
    assert!(access.contains("return [element] + (role.control ? [] : children())"));
}

#[test]
fn canvas_swift_preserves_imported_settlement_names() {
    let swift = include_str!("../canvas/swift/ResidentCanvas.swift");
    let tokens: Vec<_> = swift.split_whitespace().collect();
    for symbol in ["exact_session_acknowledge", "exact_session_refuse"] {
        assert!(
            !tokens
                .windows(2)
                .any(|pair| { pair[0] == "func" && pair[1].split('(').next() == Some(symbol) }),
            "the Canvas Swift source shadows imported C function {symbol}"
        );
    }
}
