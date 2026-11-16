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
