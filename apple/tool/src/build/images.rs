use super::*;
/// The image consumer has the same C surface, selected by its generated host registry.
pub(super) fn image_api(
    accessible: bool,
    reports: bool,
    ordered_clock: bool,
) -> Result<(String, String)> {
    image_api_from(
        include_str!("../../../include/Session.h"),
        accessible,
        reports,
        ordered_clock,
    )
}
fn image_api_from(
    source: &str,
    accessible: bool,
    reports: bool,
    ordered_clock: bool,
) -> Result<(String, String)> {
    for (selected, entry) in [(reports, "scrolled"), (ordered_clock, "wake")] {
        let name = format!("exact_session_{entry}");
        if selected && source.matches(&format!("{name}(")).count() != 1 {
            return Err(
                format!("image input needs exactly one {name} declaration in Session.h").into(),
            );
        }
    }
    for implementation in [
        include_str!("../../../src/snapshot.rs"),
        include_str!("../../../src/revision.rs"),
        include_str!("../../../src/observation.rs"),
    ] {
        for line in implementation.lines() {
            if let Some(declaration) = line.strip_prefix("pub unsafe extern \"C\" fn ") {
                let name = declaration.split('(').next().unwrap();
                let count = source.matches(&format!("{name}(")).count();
                if count != 1 {
                    return Err(format!("image export {name} has {count} declarations; restore exactly one in Session.h").into());
                }
            }
        }
    }
    let selected = [
        "take",
        "free",
        "acknowledge",
        "refuse",
        "press",
        "text",
        "run",
    ];
    let (mut header, mut swift) = (String::new(), String::new());
    for line in source.lines().filter(|l| l.ends_with(';')) {
        let Some(start) = line.find("exact_") else {
            continue;
        };
        let end = line[start..]
            .find('(')
            .ok_or("C image export has no parameters; restore its declaration")?
            + start;
        let name = &line[start..end];
        let session = name.strip_prefix("exact_session_").is_some_and(|n| {
            selected.contains(&n) || (reports && n == "scrolled") || (ordered_clock && n == "wake")
        });
        if !session && !name.starts_with("exact_snapshot_") && !name.starts_with("exact_revision_")
        {
            continue;
        }
        if source.matches(&format!("{name}(")).count() != 1 {
            return Err(format!(
                "image export {name} must have one declaration; restore Session.h"
            )
            .into());
        }
        let image = if accessible && name == "exact_session_take" {
            "exact_images_take_accessible".into()
        } else if session {
            name.replacen("exact_session_", "exact_images_", 1)
        } else {
            name.replacen("exact_", "exact_images_", 1)
        };
        let declaration = line.replace(name, &image);
        header += &if name.ends_with("_header") {
            declaration.replace(&format!("*{image}"), &format!("* _Nonnull {image}"))
        } else {
            declaration
        };
        header.push('\n');
        if name != "exact_session_scrolled" {
            swift += &format!("let {name} = {image}\n");
        }
    }
    Ok((header, swift))
}

pub(super) fn copy_assets(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_assets(&entry.path(), &dest)?;
        } else {
            fs::copy(entry.path(), dest).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_image_api_hooks_refuse_missing_and_duplicate_declarations() {
        let source = include_str!("../../../include/Session.h");
        image_api_from(source, false, false, false).unwrap();
        let anchor = "void *exact_snapshot_create(void);";
        assert_eq!(source.matches(anchor).count(), 1);
        for seed in [
            source.replace(anchor, ""),
            source.replace(anchor, &anchor.repeat(2)),
        ] {
            assert!(image_api_from(&seed, false, false, false)
                .unwrap_err()
                .to_string()
                .contains("restore exactly one"));
        }
    }

    #[test]
    fn selected_image_scroll_requires_its_declaration_once() {
        let source = include_str!("../../../include/Session.h");
        let anchor =
            "bool exact_session_scrolled(void *, uint64_t, const ExactSceneTarget *, double);";
        assert_eq!(source.matches(anchor).count(), 1);
        let (header, _) = image_api_from(source, false, false, false).unwrap();
        assert!(!header.contains("exact_images_scrolled"));
        let (header, _) = image_api_from(source, false, true, false).unwrap();
        assert_eq!(header.matches("exact_images_scrolled(").count(), 1);
        for seed in [
            source.replace(anchor, ""),
            source.replace(anchor, &anchor.repeat(2)),
        ] {
            assert!(image_api_from(&seed, false, true, false)
                .unwrap_err()
                .to_string()
                .contains("exactly one exact_session_scrolled declaration"));
        }
    }

    #[test]
    fn ordered_clock_alias_is_present_only_when_selected() {
        let source = include_str!("../../../include/Session.h");
        let declaration = "bool exact_session_wake(void *, double);";
        assert_eq!(source.matches(declaration).count(), 1);
        let (header, swift) = image_api_from(source, false, true, false).unwrap();
        assert!(!header.contains("exact_images_wake(") && !swift.contains("exact_images_wake"));
        let (header, swift) = image_api_from(source, false, true, true).unwrap();
        assert_eq!(header.matches("exact_images_wake(").count(), 1);
        assert!(swift.contains("let exact_session_wake = exact_images_wake"));
        let seed = source.replacen(declaration, "", 1);
        assert!(image_api_from(&seed, false, true, true)
            .unwrap_err()
            .to_string()
            .contains("exactly one exact_session_wake declaration"));
    }
}
