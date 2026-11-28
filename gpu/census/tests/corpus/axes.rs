//! Each renderer type's public methods, against how the census covers each one. The
//! sprite kinds have no public list (awaited.toml, sprite_kinds), so a method the
//! engine adds to any of these types fails here until it is classified.
use std::path::Path;

/// How the census covers a method:
/// `swept`, the option sweep registers each choice it makes;
/// `probed`, the sweep runs to the first count the engine refuses;
/// `data`, its arguments reach buffers or textures only (asserted in the sweep where named);
/// `asset`, its text follows a game's catalogue, captured from each game;
/// `query`, it reads state and registers nothing;
/// `development`, a seed, counter or fault no game build selects.
type Methods = &'static [(&'static str, &'static str)];
pub const TYPES: &[(&str, &str, Methods)] = &[
    (
        "Sprites",
        "2d",
        &[
            ("new", "swept"),
            ("shapes", "swept"),
            ("numbers", "swept"),
            ("text", "swept"),
            ("pixel_art", "swept"),
            ("particles", "swept"),
            ("particles_with", "data"),
            ("particle_layers", "data"),
            ("particles_reported_with", "data"),
            ("layers", "swept"),
            ("pictures", "swept"),
            ("kept", "swept"),
            ("register_for", "swept"),
            ("register_cutout_for", "swept"),
            ("glyph_set", "data"),
            ("without_atlas", "data"),
            ("glyph_picture", "asset"),
            ("quad", "query"),
            ("sprite_part", "query"),
            ("watch_glyph_cache", "development"),
            ("watch_glyph_storage", "development"),
            ("watch_glyph_payloads", "development"),
            ("seed_number_metrics", "development"),
            ("seed_particle_sync", "development"),
            ("seed_builtin_advance", "development"),
            ("seed_layer_depth", "development"),
            ("inject", "development"),
        ],
    ),
    (
        "PixelArt",
        "2d",
        &[
            ("new", "swept"),
            ("integer_scale", "swept"),
            ("attach", "swept"),
            ("snapping", "data"),
            ("parallax", "data"),
        ],
    ),
    (
        "Tiles",
        "tiles",
        &[
            ("new", "swept"),
            ("of", "swept"),
            ("report_index", "query"),
            ("counter", "query"),
            ("seed_forget_removed", "development"),
            ("seed_ignore_alpha", "development"),
            ("seed_ignore_blend", "development"),
            ("seed_layer_depth", "development"),
            ("seed_unscoped", "development"),
            ("seed_retain_slots", "development"),
            ("seed_rebuild_all", "development"),
        ],
    ),
    (
        "Solids",
        "3d",
        &[
            ("new", "swept"),
            ("lamps", "swept"),
            ("shadows", "probed"),
            ("panes", "swept"),
            ("models", "swept"),
            ("shape", "data"),
            ("material", "data"),
            ("fitted", "query"),
            ("kept", "query"),
            ("visits", "query"),
            ("cluster_work", "development"),
            ("clear_cluster_work", "development"),
            ("cluster_seed", "development"),
            ("inject", "development"),
        ],
    ),
    (
        "Shadows",
        "3d",
        &[
            ("new", "swept"),
            ("cascades", "probed"),
            ("size", "data"),
            ("distance", "data"),
        ],
    ),
    (
        "ModelAssets",
        "3d",
        &[
            ("new", "probed"),
            ("work", "query"),
            ("ready", "query"),
            ("group", "query"),
            ("socket", "query"),
        ],
    ),
    (
        "Post",
        "post",
        &[
            ("new", "swept"),
            ("effect", "swept"),
            ("builtins", "swept"),
            ("lit", "swept"),
            ("seeded", "development"),
        ],
    ),
    (
        "Meshes",
        "mesh",
        &[
            ("new", "swept"),
            ("linear", "swept"),
            ("model", "data"),
            ("inject", "development"),
        ],
    ),
];

/// The public methods of `ty`'s inherent impl blocks in `source`.
pub fn methods_in(source: &str, ty: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut inside = false;
    for line in source.lines() {
        if let Some(rest) = line.strip_prefix("impl") {
            let rest = rest.trim_start_matches(|c| c != ' ').trim_start();
            let rest = rest.strip_prefix("crate::").unwrap_or(rest);
            inside = rest.strip_prefix(ty).is_some_and(|r| r.trim() == "{");
        } else if line.starts_with('}') {
            inside = false;
        } else if let (true, Some(rest)) = (inside, line.strip_prefix("    pub fn ")) {
            let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
            names.push(rest[..end.unwrap_or(rest.len())].to_string());
        }
    }
    names
}

/// The sources of a crate under the game workspace.
pub fn read(dir: &str) -> Vec<String> {
    fn walk(path: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&Path::new("../../game").join(dir).join("src"), &mut files);
    files.sort();
    files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect()
}

/// Every unclassified and every absent method, in one refusal.
pub fn check(read: impl Fn(&str) -> Vec<String>) -> Result<(), String> {
    let mut failures = Vec::new();
    for (ty, dir, recorded) in TYPES {
        let sources = read(dir);
        let mut found = sources
            .iter()
            .flat_map(|s| methods_in(s, ty))
            .collect::<Vec<_>>();
        found.sort();
        found.dedup();
        for name in &found {
            if !recorded.iter().any(|(n, _)| n == name) {
                failures.push(format!("{ty}::{name} is unclassified"));
            }
        }
        for (name, _) in *recorded {
            if !found.iter().any(|n| n == name) {
                failures.push(format!("{ty}::{name} is no longer public"));
            }
        }
    }
    match failures.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "{}; fix: sweep, probe or classify each in gpu/census/tests/corpus/axes.rs",
            failures.join("; ")
        )),
    }
}
