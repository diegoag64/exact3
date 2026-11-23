//! The mechanical source rewrite, compiled and compared after authoring its rows.
use exact_kernel::StyleId;
use exact_plan::{BindingKind, NodesId, Plan};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

fn copy_app(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if ["target", "node_modules", ".git"].contains(&name.to_str().unwrap_or("")) {
            continue;
        }
        if kind.is_symlink() {
            return Err("source rewrite input contains a symlink".into());
        }
        if kind.is_dir() {
            copy_app(&entry.path(), &to.join(name))?;
        } else {
            std::fs::copy(entry.path(), to.join(name)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn source(
    app: &Path,
    original: &Plan,
    reading: &Value,
    omit_rows: bool,
) -> Result<Value, String> {
    let (mapped, map) =
        contract::compile_path_mapped(&app.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    if mapped.nodes.len() != original.nodes.len() {
        return Err("mapped and unmapped node censuses differ".into());
    }
    let d = crate::apply(original.clone(), crate::Arm::D)?;
    let canonical = app.canonicalize().map_err(|e| e.to_string())?;
    let mut edits = BTreeMap::<(PathBuf, u32), BTreeSet<u16>>::new();
    for site in reading["affected_sites"]
        .as_array()
        .ok_or("missing affected sites")?
    {
        let site = NodesId(site.as_u64().ok_or("invalid site")? as u32);
        let before = original.node(site);
        for i in d.node(site).bindings.iter() {
            let row = d.bindings.get(i.0 as usize).unwrap();
            if row.kind != BindingKind::Style
                || !matches!(
                    StyleId::from_bit(row.id as u32),
                    Some(StyleId::MinWidth | StyleId::MinHeight | StyleId::BoxSizing)
                )
                || before.bindings.iter().any(|i| {
                    let b = original.bindings.get(i.0 as usize).unwrap();
                    b.kind == row.kind && b.id == row.id
                })
            {
                continue;
            }
            let (path, (start, _)) = map
                .node(site.0 as usize)
                .ok_or("affected box has no source location")?;
            let path = path.canonicalize().map_err(|e| e.to_string())?;
            let relative = path
                .strip_prefix(&canonical)
                .map_err(|_| "source rewrite leaves the app directory")?
                .to_path_buf();
            edits
                .entry((relative, start.line))
                .or_default()
                .insert(row.id);
        }
    }
    let output = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/layout-protocol-output/source-rewrites")
        .join(std::process::id().to_string())
        .join(format!(
            "{}-{}",
            app.file_name().ok_or("app has no name")?.to_string_lossy(),
            if omit_rows { "seed" } else { "control" }
        ));
    if output.exists() {
        return Err("rewrite destination already exists".into());
    }
    copy_app(app, &output)?;
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(output.join("app.json")).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    manifest["layoutDefaults"] = json!("D");
    std::fs::write(
        output.join("app.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    let mut published = Vec::new();
    let mut files = BTreeMap::<PathBuf, Vec<(u32, BTreeSet<u16>)>>::new();
    for ((file, line), rows) in edits {
        files.entry(file).or_default().push((line, rows));
    }
    for (file, lines) in files {
        let source = std::fs::read_to_string(output.join(&file)).map_err(|e| e.to_string())?;
        let mut source: Vec<_> = source.lines().map(str::to_string).collect();
        for (line, rows) in lines {
            let mut attributes = String::new();
            for row in rows {
                attributes.push_str(match StyleId::from_bit(row as u32).unwrap() {
                    StyleId::MinWidth => " min-width=\"auto\"",
                    StyleId::MinHeight => " min-height=\"auto\"",
                    StyleId::BoxSizing => " box-sizing=\"content-box\"",
                    _ => unreachable!(),
                });
            }
            let text = source
                .get_mut(line.checked_sub(1).ok_or("invalid source line")? as usize)
                .ok_or("source line outside file")?;
            let position = text.find(" //").unwrap_or(text.len());
            if !omit_rows {
                text.insert_str(position, &attributes);
            }
            published.push(json!({"file":file,"line":line,"attributes":attributes.trim()}));
        }
        std::fs::write(output.join(file), source.join("\n") + "\n").map_err(|e| e.to_string())?;
    }
    let rewritten =
        contract::compile_path(&output.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    let mut moved = 0;
    let mut boxes = 0;
    for url in reading["routes"].as_array().ok_or("missing routes")? {
        let url = url.as_str().ok_or("invalid route")?;
        for width in [320., 390., 768., 1280.] {
            let (_, _, before) = crate::migration::seen(original.clone(), url, width)?;
            let (_, _, after) = crate::migration::seen(rewritten.clone(), url, width)?;
            boxes += before.len();
            moved += crate::migration::moved(&before, &after)?.len();
        }
    }
    Ok(json!({"boxes":boxes,"moved":moved,"edits":published}))
}
