//! Referenced local asset bytes are published under their authored names.
use crate::plan::Plan;
use exact_kernel::PropId;
use exact_plan::BindingKind;
use std::{collections::BTreeMap, path::Path};
pub(crate) fn collect(plan: &Plan, app: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    for binding in plan
        .bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::ImageSource as u16)
    {
        let Ok(crate::lowering::Body {
            value: crate::lowering::Expr::Text(source),
            ..
        }) = crate::lowering::lower(plan, binding.expr)
        else {
            continue;
        };
        if source.starts_with("//") {
            continue;
        }
        let name = source
            .trim_start_matches('/')
            .split(['?', '#'])
            .next()
            .unwrap();
        if !name.starts_with("assets/") || files.contains_key(name) {
            continue;
        }
        if name
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
        {
            return Err(format!(
                "Local asset {name} needs a path without empty or dot segments"
            ));
        }
        let path=app.join(name).canonicalize().map_err(|e|format!("Cannot open local asset {name}: {e}; add it to the app or correct its image source"))?;
        if !path.starts_with(app) {
            return Err(format!(
                "Local asset {name} escapes the app; put its bytes inside the app directory"
            ));
        }
        let bytes = std::fs::read(path).map_err(|e| {
            format!("Cannot read local asset {name}: {e}; restore its readable bytes")
        })?;
        files.insert(name.into(), bytes);
    }
    Ok(files)
}

/// Collected asset names are relative to the publication, independent of route depth.
pub(crate) fn url(source: &str) -> std::borrow::Cow<'_, str> {
    if source.starts_with("assets/") {
        format!("/{source}").into()
    } else {
        source.into()
    }
}
