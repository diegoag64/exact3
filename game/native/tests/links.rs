//! Which executor a native game links, chosen at build by the entry point its
//! binary calls (LLP 1187 D1): Wharf's example that calls `metal::run` links the
//! Metal executor and no symbol of wgpu under any name, read from every kept
//! symbol's object file and mangled name; the one that calls `run` links none
//! of the Metal executor. The Metal one is built without the `wgpu` feature, as
//! a game on the Metal screen alone is. Read from the linker's map of
//! each example built in release, in a target directory of its own (this
//! process holds the workspace's). Ignored by default:
//! `cargo test -p exact-game-native --test links -- --ignored --nocapture`.
#![cfg(target_os = "macos")]
mod bundle;
mod common;

use std::path::PathBuf;
use std::process::Command;

type Check = Result<(), String>;

/// Where the examples are built: a directory of this workspace's target.
fn target() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/links")
}

/// `example`'s map, the symbols the linker kept in it, and the binary Cargo reported.
fn linked(example: &str) -> Result<(String, String, PathBuf), String> {
    let map = target().join(format!("{example}.map"));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../Cargo.toml");
    let helper = manifest.with_file_name("scripts").join("artifact.mjs");
    let out = Command::new("bun")
        .arg(helper)
        .args(["--name", example, "--kind", "example", "--executable", "--"])
        .args([
            "rustc",
            "--release",
            "-j",
            "4",
            "-p",
            "exact-game-native",
            "--example",
            example,
        ])
        // A binary on the Metal screen alone is built without the wgpu screen.
        .args(
            example
                .ends_with("-metal")
                .then_some("--no-default-features"),
        )
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target-dir")
        .arg(target())
        .arg("--")
        .arg(format!("-Clink-arg=-Wl,-map,{}", map.display()))
        .output()
        .map_err(|e| format!("building {example}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let text = std::fs::read(&map).map_err(|e| format!("{}: {e}", map.display()))?;
    // C strings in the map are bytes of their own.
    let text = String::from_utf8_lossy(&text);
    // Only the symbols kept: the map lists those stripped after them.
    let kept = text
        .split("# Symbols:")
        .nth(1)
        .and_then(|s| s.split("# Dead Stripped Symbols:").next())
        .ok_or("the map lists no symbols")?
        .to_string();
    let path = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    Ok((text.into_owned(), kept, PathBuf::from(path.trim_end())))
}

/// The crate whose code a mangled Rust symbol is: its path's root, the first
/// crate in it. A generic of another crate instantiated with this one's types,
/// or a literal the linker merged, is not this crate's code.
fn root(symbol: &str) -> Option<&str> {
    let path = symbol.trim_start_matches('_').strip_prefix('R')?;
    let at = path.find('C')?;
    let mut rest = &path[at + 1..];
    if let Some(after) = rest.strip_prefix('s') {
        rest = &after[after.find('_')? + 1..];
    }
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let len: usize = rest[..digits].parse().ok()?;
    rest.get(digits..digits + len)
}

#[test]
fn a_symbol_is_its_root_crates() {
    let own = "__RNvMs_NtCs90U8edS3wE1_15exact_gpu_metal6window4next";
    let instance = "__RNvMsn_NtCs6SjEax68zxx_5alloc4syncINtB5_3ArcNtCs90U8edS3wE1_15exact_gpu_metal4LinkE9drop_slowCs90U8edS3wE1_15exact_gpu_metal";
    assert_eq!(root(own), Some("exact_gpu_metal"));
    assert_eq!(root(instance), Some("alloc"));
    assert_eq!(root("literal string: exact_gpu_metal"), None);
}

/// Functions defined by crate `name` that the linker kept.
fn of(symbols: &str, name: &str) -> usize {
    fn symbol(line: &str) -> &str {
        line.split("] ").nth(1).map(str::trim).unwrap_or("")
    }
    symbols
        .lines()
        .filter(|l| root(symbol(l)) == Some(name))
        .count()
}

/// Of these, wgpu's Metal backend's.
fn of_hal_metal(symbols: &str) -> usize {
    symbols
        .lines()
        .filter(|l| l.contains("8wgpu_hal5metal") && l.contains("] __R"))
        .count()
}

/// The map's object files by index: each one's file name, an archive's with
/// its member (`libwgpu_hal-….rlib(wgpu_hal-….o)`), and none of its directory.
fn objects(map: &str) -> std::collections::BTreeMap<usize, String> {
    let section = map
        .split("# Object files:")
        .nth(1)
        .and_then(|s| s.split("# Sections:").next())
        .unwrap_or("");
    section
        .lines()
        .filter_map(|line| {
            let (index, path) = line.trim().strip_prefix('[')?.split_once(']')?;
            let path = path.trim();
            let name = match path.rfind('(') {
                Some(open) if path.ends_with(')') => {
                    let archive = path[..open].rsplit('/').next().unwrap_or("");
                    format!("{archive}{}", &path[open..])
                }
                _ => path.rsplit('/').next().unwrap_or("").to_string(),
            };
            Some((index.trim().parse().ok()?, name))
        })
        .collect()
}

/// Every kept symbol of wgpu's, under any name: one from an object file or
/// archive of a crate named for wgpu or naga (`wgpu`, `wgpu_core`, `wgpu_hal`,
/// `wgpu_types`, `naga`, `exact_gpu_wgpu`, …), C and legacy symbols with it,
/// and one wherever it was compiled whose mangled name (v0 or legacy) names
/// such a crate, a generic of it instantiated in the binary's own code with it.
fn wgpu_contributions(map: &str, symbols: &str) -> Vec<String> {
    let objects = objects(map);
    let named = |name: &str| name.contains("wgpu") || name.contains("naga");
    let mut found = vec![];
    for line in symbols.lines() {
        let Some((file, name)) = line.split_once("] ") else {
            continue;
        };
        let Some(index) = file
            .rsplit('[')
            .next()
            .and_then(|i| i.trim().parse::<usize>().ok())
        else {
            continue;
        };
        let object = objects.get(&index).map(String::as_str).unwrap_or("");
        let name = name.trim();
        // A literal the linker coalesces by content (a C string, an 8-byte
        // constant) is kept once, attributed to whichever object gave it first:
        // its bytes are every object's that had them, and no code.
        let coalesced = name.starts_with("literal string:") || name.ends_with("-byte-literal");
        let mangled = name.starts_with('_');
        if (named(object) && !coalesced) || (mangled && named(name)) {
            found.push(format!("{name} in {object}"));
        }
    }
    found
}

#[test]
fn every_object_file_is_named_with_its_archive_and_no_directory() {
    let map = "# Object files:\n[  0] linker synthesized\n[  1] /work/wgpu-tree/libexact_gpu_metal.rlib(exact_gpu_metal.x.rcgu.o)\n[  2] /work/wgpu-tree/wharf_metal-1.cgu.o\n# Sections:\n";
    let objects = objects(map);
    assert_eq!(
        objects[&1],
        "libexact_gpu_metal.rlib(exact_gpu_metal.x.rcgu.o)"
    );
    assert_eq!(objects[&2], "wharf_metal-1.cgu.o");
}

/// A binary on the Metal screen: the Metal executor and no wgpu.
fn on_metal(map: &str, symbols: &str) -> Check {
    let metal = of(symbols, "exact_gpu_metal");
    let wgpu = wgpu_contributions(map, symbols);
    match (metal > 0, &wgpu[..]) {
        (true, []) => Ok(()),
        _ => Err(format!(
            "a Metal binary links {metal} Metal executor functions and {} symbols of wgpu: {:?}",
            wgpu.len(),
            &wgpu[..wgpu.len().min(4)]
        )),
    }
}

/// A map whose objects are `objects` and whose kept symbols are `symbols`, each
/// `(object index, name)`.
#[cfg(test)]
fn map_of(objects: &[(usize, &str)], symbols: &[(usize, &str)]) -> (String, String) {
    let objects: String = objects
        .iter()
        .map(|(i, p)| format!("[{i:3}] {p}\n"))
        .collect();
    let symbols: String = symbols
        .iter()
        .map(|(i, n)| format!("0x100000000\t0x00000010\t[{i:3}] {n}\n"))
        .collect();
    (format!("# Object files:\n{objects}# Sections:\n"), symbols)
}

/// The Metal executor's own function, with a contribution of wgpu beside it:
/// from wgpu_types's archive, data of a wgpu archive, a legacy-mangled
/// function of wgpu in the binary's object, a C symbol of a wgpu archive and a
/// generic of wgpu_naga_bridge; each is refused, and the executor alone, or
/// with a literal coalesced from a wgpu archive, passes.
#[test]
fn seeded_a_metal_binary_with_any_wgpu_contribution_is_refused() {
    let metal = (1, "__RNvMs_NtCs90U8edS3wE1_15exact_gpu_metal6window4next");
    let objects = [
        (
            1,
            "/t/deps/libexact_gpu_metal-1.rlib(exact_gpu_metal-1.cgu.o)",
        ),
        (2, "/t/deps/libwgpu_types-2.rlib(wgpu_types-2.cgu.o)"),
        (3, "/t/examples/wharf_metal-3.cgu.o"),
        (4, "/t/deps/libwgpu_hal-4.rlib(wgpu_hal-4.cgu.o)"),
    ];
    let (map, alone) = map_of(&objects, &[metal]);
    on_metal(&map, &alone).unwrap();
    let literal = (2, "8-byte-literal");
    let (map, coalesced) = map_of(&objects, &[metal, literal]);
    on_metal(&map, &coalesced).unwrap();
    for (what, symbol) in [
        ("wgpu_types's archive", (2, "__RNvCs1_10wgpu_types4mask")),
        ("data of a wgpu archive", (4, "_wgpu_hal_table")),
        (
            "a legacy symbol",
            (3, "__ZN4wgpu5Queue6submit17h0123456789abcdefE"),
        ),
        ("a C symbol of a wgpu archive", (4, "_wgpu_hal_c_shim")),
        (
            "a generic of a wgpu crate",
            (3, "__RINvCs1_5alloc4dropNtCs2_16wgpu_naga_bridge5StateE"),
        ),
    ] {
        let (map, mixed) = map_of(&objects, &[metal, symbol]);
        let refusal = on_metal(&map, &mixed).unwrap_err();
        assert!(refusal.contains("1 symbols of wgpu"), "{what}: {refusal}");
    }
}

/// A binary on the wgpu screen: wgpu, and none of the Metal executor.
fn on_wgpu(symbols: &str) -> Check {
    let (metal, wgpu) = (
        of(symbols, "exact_gpu_metal"),
        of(symbols, "exact_gpu_wgpu"),
    );
    match (wgpu > 0, metal) {
        (true, 0) => Ok(()),
        _ => Err(format!(
            "a wgpu binary links {wgpu} functions of its executor and {metal} of the Metal executor"
        )),
    }
}

#[test]
#[ignore = "builds two examples in release"]
fn each_screen_links_its_executor_and_not_the_other() {
    let (metal_map, metal, metal_binary) = linked("wharf-metal").unwrap();
    let (wgpu_map, wgpu, wgpu_binary) = linked("wharf").unwrap();
    let metal_bytes = metal_binary.metadata().unwrap().len();
    let wgpu_bytes = wgpu_binary.metadata().unwrap().len();
    on_metal(&metal_map, &metal).unwrap();
    on_wgpu(&wgpu).unwrap();
    println!(
        "wharf-metal: {metal_bytes} bytes, {} Metal executor functions; wharf: {wgpu_bytes} bytes, {} wgpu executor functions, {} of its Metal backend",
        of(&metal, "exact_gpu_metal"),
        of(&wgpu, "exact_gpu_wgpu"),
        of_hal_metal(&wgpu)
    );
    // The seeds: each screen's map read as the other's is refused.
    let refusal = on_metal(&wgpu_map, &wgpu).unwrap_err();
    assert!(refusal.contains("0 Metal executor functions"), "{refusal}");
    println!(
        "wharf read as a Metal binary: {} symbols of wgpu",
        wgpu_contributions(&wgpu_map, &wgpu).len()
    );
    let refusal = on_wgpu(&metal).unwrap_err();
    assert!(refusal.contains("0 functions of its executor"), "{refusal}");
    // Wharf's bundle beside the release examples, for a run of the Metal one.
    let start = exact_game_native::Start::new(exact_game_wharf::IDENTITY, Default::default());
    let start = start.seed(1).producers(exact_game_wharf::producers);
    let options = exact_game_native::Options::<exact_game_wharf::WharfGame> {
        title: "Wharf",
        start,
        bindings: None,
        size: [960.0, 540.0],
    };
    let bundle = bundle::bundle(&options, exact_game_wharf::producers, 60, "wharf");
    let path = metal_binary.with_file_name("wharf.shaders");
    std::fs::write(&path, bundle).unwrap();
}
