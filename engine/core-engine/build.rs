use std::{env, fs, path::PathBuf};

fn main() {
    let source = "../../apps/hello/app.contract";
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    println!("cargo:rerun-if-changed={source}");
    let plan = contract::compile(include_str!("../../apps/hello/app.contract")).unwrap();
    fs::write(output.join("hello.plan"), plan.encode()).unwrap();
    fs::write(
        output.join("hello.links.rs"),
        exact_core_link::emit(&plan).unwrap(),
    )
    .unwrap();
    let style_source = "../core-link/tests/fixtures/colour.contract";
    println!("cargo:rerun-if-changed={style_source}");
    let style = contract::compile(&fs::read_to_string(style_source).unwrap()).unwrap();
    fs::write(
        output.join("colour.links.rs"),
        exact_core_link::emit(&style).unwrap(),
    )
    .unwrap();
    let (visit, remove) = sides_visit();
    fs::write(output.join("sides_visit.rs"), visit).unwrap();
    fs::write(output.join("sides_remove.rs"), remove).unwrap();
}

/// The comparison visits, and a delta-built revision clears a node's rows from, every side
/// table of the selected scene catalogue: both are generated from the catalogue, so a new
/// table takes part once it is declared.
fn sides_visit() -> (String, String) {
    let catalogue = "../../scene/tables/scene.json";
    println!("cargo:rerun-if-changed={catalogue}");
    let table: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(catalogue).unwrap()).unwrap();
    let (mut fields, mut visits, mut removes) = (String::new(), String::new(), String::new());
    for t in table["tables"].as_array().unwrap() {
        let (Some(rows), Some(name)) = (t["rows"].as_str(), t["name"].as_str()) else {
            continue;
        };
        if rows == "nodes" {
            continue;
        }
        let cfg = match t["feature"].as_str() {
            None => String::new(),
            Some("images") => "#[cfg(exact_canvas_images)] ".into(),
            Some("native") => "#[cfg(exact_native)] ".into(),
            Some("admission") => "#[cfg(exact_scene_admission)] ".into(),
            Some("vectors") => "#[cfg(exact_vectors)] ".into(),
            Some(other) => panic!("map the scene feature {other} to its selection"),
        };
        fields += &format!("{cfg}{rows},\n");
        visits += &format!("{cfg}add::<exact_scene::{name}>(scene, identities, {rows});\n");
        removes += &format!(
            "{cfg}if <exact_scene::{name} as exact_scene::Side>::BY_NODE {{ {rows}.remove(&node); }}\n"
        );
    }
    let destructure = format!("let exact_scene::Sides {{\n{fields}}} = sides;\n");
    (
        format!("{{\n{destructure}{visits}}}\n"),
        format!("{{\n{destructure}{removes}}}\n"),
    )
}
