use super::*;
/// The image consumer has the same C surface, selected by its generated host registry.
pub(super) fn image_api(accessible: bool) -> Result<(String, String)> {
    image_api_from(include_str!("../../../include/Session.h"), accessible)
}
fn image_api_from(source: &str, accessible: bool) -> Result<(String, String)> {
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
        let session = name
            .strip_prefix("exact_session_")
            .is_some_and(|n| selected.contains(&n));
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
        swift += &format!("let {name} = {image}\n");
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
        image_api_from(source, false).unwrap();
        let anchor = "void *exact_snapshot_create(void);";
        assert_eq!(source.matches(anchor).count(), 1);
        for seed in [
            source.replace(anchor, ""),
            source.replace(anchor, &anchor.repeat(2)),
        ] {
            assert!(image_api_from(&seed, false)
                .unwrap_err()
                .to_string()
                .contains("restore exactly one"));
        }
    }
}
