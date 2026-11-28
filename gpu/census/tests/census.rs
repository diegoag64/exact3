#[path = "../fixtures/bound.rs"]
mod bound;
mod corpus;
mod native;

fn checked_file(path: &str, data: &str) -> Result<(), String> {
    if data.is_empty() {
        return Err("no game shader was accepted".into());
    }
    if std::env::var("EXACT_REFRESH_SHADER_CENSUS").as_deref() == Ok("1") {
        use std::io::Write;
        let temp = format!("{path}.{}.tmp", std::process::id());
        let mut file = std::fs::File::create_new(&temp).map_err(|e| e.to_string())?;
        let result = file
            .write_all(data.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| std::fs::rename(&temp, path));
        if let Err(e) = result {
            let _ = std::fs::remove_file(temp);
            return Err(e.to_string());
        }
    }
    compare(
        data,
        &std::fs::read_to_string(path).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("{path}: {e}"))
}

fn check_ledger(c: &corpus::Census, baked: Option<std::collections::BTreeMap<String, String>>) {
    let file = std::fs::read_to_string("shaders.tsv").unwrap();
    let old: std::collections::BTreeMap<_, _> = file
        .lines()
        .map(|r| {
            let split = r.rmatch_indices('\t').nth(1).unwrap().0;
            (r.split('\t').next().unwrap(), &r[split + 1..])
        })
        .collect();
    let ledger = c.ledgers();
    let mut result = String::new();
    for r in ledger.shaders.lines() {
        let digest = r.split('\t').next().unwrap();
        let status = match &baked {
            Some(b) => b[digest].as_str(),
            None => old.get(digest).copied().unwrap_or("unmeasured\tunmeasured"),
        };
        result.push_str(&format!("{r}\t{status}\n"));
    }
    let checked = [
        checked_file("shaders.tsv", &result),
        checked_file("pipelines.tsv", &ledger.pipelines),
        checked_file("layouts.tsv", &ledger.layouts),
        checked_file("sets.tsv", &ledger.sets),
    ];
    let failures: Vec<_> = checked.into_iter().filter_map(Result::err).collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "translates every game module and invokes the pinned validator per entry"]
fn game_shader_bakes() {
    let c = corpus::collect();
    let outcomes = native::bake(&c);
    check_ledger(&c, Some(outcomes));
}

fn compare(actual: &str, expected: &str) -> Result<(), String> {
    if actual.is_empty() {
        return Err("no game shader was accepted".into());
    }
    if actual == expected {
        return Ok(());
    }
    let count = |s: &str| s.lines().count();
    let line = actual
        .lines()
        .zip(expected.lines())
        .position(|(a, b)| a != b)
        .unwrap_or(count(actual).min(count(expected)))
        + 1;
    Err(format!(
        "shader ledger differs at line {line} ({} observed, {} recorded); review and refresh",
        count(actual),
        count(expected)
    ))
}

#[test]
#[ignore = "enumerates game producer configurations"]
fn game_shader_ledger() {
    let mut census = corpus::collect();
    check_ledger(&census, None);
    let complete = census.ledger();
    // A widened engine option: one more assembled text, as a further cascade would make.
    let (_, first) = census.0.first_key_value().unwrap();
    let text = format!("{}\n// widened\n", first.text);
    let widened = corpus::Module {
        text: text.clone(),
        renderers: first.renderers.clone(),
        cases: ["solids-4-0-0".to_string()].into(),
        games: Default::default(),
        variants: Default::default(),
    };
    census
        .0
        .insert(exact_gpu_manifest::sha256(text.as_bytes()), widened);
    let refusal = compare(&census.ledger(), &complete).unwrap_err();
    assert!(refusal.contains("ledger differs"), "{refusal}");
    println!("widened engine option: {refusal}");
    census
        .0
        .remove(&exact_gpu_manifest::sha256(text.as_bytes()));
    let (_, lost) = census.0.pop_first().unwrap();
    let missing = census.ledger();
    for (observed, baseline) in [(&missing, &complete), (&complete, &missing)] {
        let refusal = compare(observed, baseline).unwrap_err();
        assert!(refusal.contains("ledger differs"), "{refusal}");
        println!("changed module count: {refusal}");
    }
    assert!(!lost.variants.is_empty());
}

#[test]
fn seeded_engine_method_fails_the_method_census() {
    let recorded = |dir: &str| {
        let mut source = String::new();
        for (ty, d, methods) in corpus::axes::TYPES {
            if *d == dir {
                source += &format!("impl {ty} {{\n");
                for (m, _) in *methods {
                    source += &format!("    pub fn {m}(self) {{}}\n");
                }
                source += "}\n";
            }
        }
        vec![source]
    };
    corpus::axes::check(recorded).unwrap();
    let widened = |dir: &str| {
        let mut sources = recorded(dir);
        if dir == "2d" {
            sources.push("impl crate::Sprites {\n    pub fn glow(mut self) -> Self {\n".into());
        }
        sources
    };
    let refusal = corpus::axes::check(widened).unwrap_err();
    assert!(
        refusal.contains("Sprites::glow is unclassified"),
        "{refusal}"
    );
    let narrowed = |dir: &str| match dir {
        "post" => vec!["impl Post {\n    pub fn new() -> Self {}\n}\n".into()],
        _ => recorded(dir),
    };
    let refusal = corpus::axes::check(narrowed).unwrap_err();
    assert!(
        refusal.contains("Post::lit is no longer public"),
        "{refusal}"
    );
    assert!(
        refusal.contains("Post::builtins is no longer public"),
        "{refusal}"
    );
}

#[test]
fn seeded_carriage_return_is_refused() {
    let text = "@vertex fn vs() -> @builtin(position) vec4f { return vec4f(1.); }\n";
    corpus::line_ends("case", text).unwrap();
    let refusal = corpus::line_ends("case", &text.replace('\n', "\r\n")).unwrap_err();
    assert!(refusal.contains("LF line ends"), "{refusal}");
}

#[test]
fn seeded_widened_bound_widens_the_sweep() {
    let engine = |last: u32| move |n: u32| (1..=last).contains(&n);
    assert_eq!(bound::accepted_up_to(1, 64, engine(3)), Ok(3));
    assert_eq!(bound::accepted_up_to(1, 64, engine(4)), Ok(4));
    let open = bound::accepted_up_to(1, 64, |_| true).unwrap_err();
    assert!(open.contains("bound the census's sweep"), "{open}");
    let closed = bound::accepted_up_to(1, 64, engine(0)).unwrap_err();
    assert!(closed.contains("the engine refuses 1"), "{closed}");
}

/// The census's declared exceptions, each applied by name in its code.
const AWAITED: [&str; 3] = ["engine_requests", "plant_life_art_linux", "sprite_kinds"];

#[test]
fn awaited_record_names_what_the_census_applies() {
    let record = std::fs::read_to_string("awaited.toml").unwrap();
    let mut keys = record
        .lines()
        .filter_map(|l| l.split_once(" = ").map(|(k, _)| k))
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, AWAITED);
    let applied = [
        ("fixtures/places.mjs", "plant_life_art_linux"),
        ("tests/corpus/axes.rs", "sprite_kinds"),
        ("tests/native/bundles.rs", "engine_requests"),
    ];
    for (file, key) in applied {
        assert!(
            std::fs::read_to_string(file).unwrap().contains(key),
            "{file}: {key}"
        );
    }
}
#[test]
fn seeded_missing_or_extra_module_changes_the_ledger() {
    for (found, expected) in [("a\n", "a\nb\n"), ("a\nb\n", "a\n"), ("b\n", "a\n")] {
        assert!(
            compare(found, expected)
                .unwrap_err()
                .contains("ledger differs")
        );
    }
    assert_eq!(compare("", "").unwrap_err(), "no game shader was accepted");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires offscreen Vulkan, validation layers and the pinned SPIR-V validator"]
fn game_shader_parity() {
    native::parity::run(&corpus::collect()).unwrap();
}

#[test]
#[ignore = "bakes and verifies the artifact closure of every registered fixture game"]
fn game_shader_bundles() {
    native::bundles::check(&corpus::collect());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compiles every repository game's Metal libraries with Xcode's compiler"]
fn game_shader_metal() {
    native::bundles::metal(&corpus::collect());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compiles every censused module and vertex-layout pair with Xcode's compiler"]
fn game_shader_metal_pairs() {
    native::metal::compile(&corpus::collect()).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "draws every entry pair on the Metal executor and the reference on this Mac's GPU"]
fn game_shader_metal_parity() {
    native::metal_parity::run(&corpus::collect()).unwrap();
}
