use crate::Result;
use exact_engine_interim::Interim;
include!("../../link_table.rs");
macro_rules! names {
    ($($name:ident => $field:ident),*) => { const NAMES: &[&str] = &[$(stringify!($name)),*]; };
}
apple_links!(names);
pub fn swift(bytes: &[u8]) -> Result<(String, String)> {
    let required = Interim::required_links(bytes)?;
    macro_rules! select {
        ($($name:ident => $field:ident),*) => { vec![$(if required.$field.is_some() { Some(stringify!($name)) } else { None }),*] };
    }
    let selected: Vec<_> = apple_links!(select).into_iter().flatten().collect();
    emit(&selected)
}
fn emit(selected: &[&str]) -> Result<(String, String)> {
    let mut header = "void *exact_links_create(void);\n".to_string();
    let mut swift =
        "import UIKit\nfunc appLinks() -> UnsafeMutableRawPointer {\n    let links = exact_links_create()!\n"
            .to_string();
    for name in selected {
        if !NAMES.contains(name) {
            return Err(format!("unknown link {name}; extend apple/link_table.rs").into());
        }
        header += &format!("void exact_links_{name}(void *);\n");
        swift += &format!("    exact_links_{name}(links)\n");
    }
    swift += "    return links\n}\n";
    if !selected.contains(&"router") {
        swift += "extension SessionView { func presentEntries() throws {} }\n";
    }
    Ok((header, swift))
}
#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;

/// Authored appearance is a separate Swift source, absent from a plan that uses none.
pub fn appearance(plan: &exact_plan::Plan) -> bool {
    let schema: serde_json::Value = serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).expect("kernel schema");
    plan.bindings.iter().any(|b| b.kind == exact_plan::BindingKind::Style && schema["styles"].as_array().unwrap().iter().any(|s| {
        let field=s["field"].as_str().unwrap();
        s["bit"].as_u64()==Some(u64::from(b.id)) && (s["layout"]!=true || field.starts_with("border_") || ["overflow_x","overflow_y"].contains(&field))
    }))
}

/// A dynamic role can produce a heading; the property id comes from the kernel table.
pub fn heading(plan: &exact_plan::Plan) -> bool {
    let schema: serde_json::Value = serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).expect("kernel schema");
    let role = schema["props"].as_array().expect("props").iter().find(|p| p["name"] == "accessibilityRole").expect("role property")["id"].as_u64().unwrap();
    plan.bindings.iter().any(|b| b.kind == exact_plan::BindingKind::Prop && u64::from(b.id) == role)
}

/// The currently admitted native kinds select their own Swift sources from the scene table.
pub fn native(plan: &exact_plan::Plan, kind: &str) -> bool {
    let scene: serde_json::Value = serde_json::from_str(include_str!("../../../scene/tables/scene.json")).expect("scene schema");
    let kernel: serde_json::Value = serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).expect("kernel schema");
    scene["kinds"].as_array().unwrap().iter().filter(|r| r["name"] == kind).flat_map(|r| r["from"].as_array().unwrap()).any(|from| {
        let name = from.as_str().unwrap().split(':').next().unwrap();
        kernel["nodeTypes"].as_array().unwrap().iter().any(|n| n["name"] == name && plan.nodes.iter().any(|p| Some(u64::from(p.node_type)) == n["id"].as_u64()))
    })
}

fn has_heading(plan: &exact_plan::Plan, n: &exact_plan::NodesRow) -> bool {
    n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && u32::from(b.id) == exact_scene::UIKIT_HEADING_PROPERTY
    })
}
/// Translation styles select the styled measurement and presentation link.
pub fn text_styles(plan: &exact_plan::Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && exact_scene_images::uikit_style(b.id.into())
                    .is_some_and(|r| r.3 && !(r.2 && !b.written && has_heading(plan, &n)))
        })
    })
}
/// Every unsupported authored style is refused before a platform revision is applied.
pub fn style_refusals(plan: &exact_plan::Plan) -> Vec<(u32, &'static str)> {
    plan.nodes
        .iter()
        .enumerate()
        .flat_map(|(i, n)| {
            n.bindings
                .iter()
                .map(|id| plan.binding(id))
                .filter(|b| b.kind == exact_plan::BindingKind::Style)
                .filter_map(move |b| {
                    let (name, carried, heading_only, _) =
                        exact_scene_images::uikit_style(b.id.into())
                            .expect("a plan style has a kernel row");
                    (!carried && !(heading_only && has_heading(plan, &n)))
                        .then_some((i as u32, name))
                })
        })
        .collect()
}

/// Optional native image roots are absent from an app that selects no image.
pub fn image_roots(symbols: &str) -> Vec<&'static str> {
    [
        "SceneImageView",
        "ImageLoader",
        "exact_images_create",
        "exact_images_snapshot_source",
    ]
    .into_iter()
    .filter(|name| symbols.contains(name))
    .collect()
}
