//! A product links only the code its plan uses (LLP 1190 C7). Each product is one
//! plan's release executable built with that plan's emitted links. The test relinks
//! it with a link map, attributes every kept input section to the crate and module
//! path of its symbol (the object's crate for an unnamed section), and refuses a
//! family of symbols in a product whose plan does not use it.
//!
//! It builds release products, so the hourly row runs it: `cargo test -p
//! exact-core-link --test link_map -- --ignored`. It needs an lld link map (Linux).
use std::{collections::BTreeMap, path::PathBuf, process::Command};

struct Product {
    name: &'static str,
    contract: &'static str,
    links: &'static str,
}

const PRODUCTS: [Product; 7] = [
    Product {
        name: "state",
        contract: include_str!("fixtures/state.contract"),
        links: include_str!("fixtures/body.expr"),
    },
    Product {
        name: "style",
        contract: include_str!("fixtures/products/style.contract"),
        links: include_str!("fixtures/products/style.expr"),
    },
    Product {
        name: "colour",
        contract: include_str!("fixtures/colour.contract"),
        links: include_str!("fixtures/products/colour.expr"),
    },
    Product {
        name: "scroll",
        contract: include_str!("fixtures/products/scroll.contract"),
        links: include_str!("fixtures/products/scroll.expr"),
    },
    Product {
        name: "link",
        contract: include_str!("fixtures/products/link.contract"),
        links: include_str!("fixtures/products/link.expr"),
    },
    Product {
        name: "flex",
        contract: include_str!("fixtures/products/flex.contract"),
        links: include_str!("fixtures/products/flex.expr"),
    },
    Product {
        name: "field",
        contract: include_str!("fixtures/products/field.contract"),
        links: include_str!("fixtures/products/field.expr"),
    },
];

/// A family is the sections whose symbol path starts with `path`; a one-segment
/// path also takes the unnamed sections of that crate's object. `users` are the
/// products whose plan uses it; every other product must hold none of it.
struct Family {
    path: &'static [&'static str],
    users: &'static [&'static str],
    /// The most bytes any user may hold, where the family is bounded.
    bound: Option<u64>,
}

const ALL: &[&str] = &[
    "state", "style", "colour", "scroll", "link", "field", "flex",
];
/// Plans with state, actions or a property other than text need a session.
const SESSIONS: &[&str] = &["state", "colour", "link", "field"];

const FAMILIES: &[Family] = &[
    Family {
        path: &["exact_core", "layout_seam", "container"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(10_823),
    },
    Family {
        path: &["exact_core_layout"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(16_409),
    },
    Family {
        path: &["exact_layout"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(132_191),
    },
    Family {
        path: &["exact_layout_block"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(112_414),
    },
    Family {
        path: &["exact_layout_flex"],
        users: &["flex"],
        bound: Some(69_904),
    },
    Family {
        path: &["exact_layout_unit"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(434),
    },
    // An exception, bounded: the block solver's inline phase holds the text engine in
    // every product that links block layout, though every core text reaches the solver
    // as a measured leaf. Only a block entry without that phase removes it.
    Family {
        path: &["exact_text"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(139_881),
    },
    Family {
        path: &["exact_text_tables"],
        users: &["style", "scroll", "link", "flex"],
        bound: Some(48_842),
    },
    Family {
        path: &["exact_layout_grid"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_runner"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_kernel", "style"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_kernel", "generated"],
        users: &["scroll"],
        bound: None,
    },
    Family {
        path: &["exact_color"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_core_plan", "sites", "clip_axes"],
        users: &["scroll"],
        bound: None,
    },
    Family {
        path: &["exact_core_plan", "computed", "parse"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_core_plan", "computed", "bind_style"],
        users: &["colour"],
        bound: None,
    },
    Family {
        path: &["exact_core_plan", "regions"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_core_regions", "template", "interval"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_core_route"],
        users: &[],
        bound: None,
    },
    Family {
        path: &["exact_core_eval", "run"],
        users: SESSIONS,
        bound: None,
    },
    Family {
        path: &["exact_core_eval"],
        users: ALL,
        bound: None,
    },
    Family {
        path: &["exact_core"],
        users: ALL,
        bound: None,
    },
    Family {
        path: &["exact_core_plan"],
        users: ALL,
        bound: None,
    },
];

/// Bytes of one product, by crate (first path segment) and by kept section.
#[derive(Default)]
struct Map {
    total: u64,
    sections: Vec<Section>,
}

struct Section {
    /// The symbol's leading path, or the object's crate for an unnamed section.
    path: Vec<String>,
    /// The crate whose object holds the section.
    object: String,
    name: String,
    size: u64,
}

impl Section {
    /// A one-segment family also takes what its crate's object holds: the generic
    /// instances it emitted, under other crates' paths.
    fn of(&self, family: &[&str]) -> bool {
        let named =
            self.path.len() >= family.len() && self.path.iter().zip(family).all(|(a, b)| a == b);
        named || family.len() == 1 && self.object == family[0]
    }
}

impl Map {
    fn family(&self, path: &[&str]) -> u64 {
        self.held(path).map(|s| s.size).sum()
    }
    fn held<'a>(&'a self, path: &'a [&str]) -> impl Iterator<Item = &'a Section> {
        self.sections.iter().filter(move |s| s.of(path))
    }
    fn by_crate(&self) -> BTreeMap<&str, u64> {
        let mut out = BTreeMap::new();
        for s in &self.sections {
            *out.entry(s.object.as_str()).or_default() += s.size;
        }
        out
    }
}

/// Read an lld map: `VMA LMA Size Align Out In Symbol`, where an output section's
/// name starts at column 49, an input section's 8 columns further and a symbol's 16.
fn read_map(text: &str) -> Map {
    let mut lines = text.lines();
    assert!(
        lines
            .next()
            .is_some_and(|h| h.trim_start().starts_with("VMA")),
        "not an lld link map"
    );
    let mut map = Map::default();
    let mut allocated = false;
    for line in lines {
        let Some(rest) = line.get(49..) else { continue };
        let mut fields = line[..49].split_whitespace();
        let vma = u64::from_str_radix(fields.next().unwrap_or(""), 16);
        let size = fields.next().and_then(|_| fields.next());
        let (Ok(vma), Some(size)) = (vma, size.and_then(|s| u64::from_str_radix(s, 16).ok()))
        else {
            continue;
        };
        if !rest.starts_with(' ') {
            allocated = vma != 0;
            continue;
        }
        let Some(input) = rest
            .strip_prefix("        ")
            .filter(|s| !s.starts_with(' '))
        else {
            continue;
        };
        if !allocated || size == 0 {
            continue;
        }
        let (file, section) = input
            .rsplit_once(":(")
            .map_or((input, ""), |(f, s)| (f, s.trim_end_matches(')')));
        let object = object_crate(file);
        let path = section
            .find("._R")
            .and_then(|at| symbol_path(&section[at + 3..]))
            .unwrap_or_else(|| vec![object.clone()]);
        map.total += size;
        map.sections.push(Section {
            path,
            object,
            name: section.to_owned(),
            size,
        });
    }
    map
}

/// The crate of a thin-LTO object `<bin>-<h>.<crate>-<h>.<crate>.<h>-cgu.0.rcgu.o`
/// or of an archive member `lib<crate>-<h>.rlib(...)`.
fn object_crate(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    if let Some((stem, _)) = name.split_once("-cgu.") {
        if let Some(krate) = stem.split('.').nth(2) {
            return krate.to_owned();
        }
    }
    if let Some(lib) = name.strip_prefix("lib") {
        return lib.split(['-', '.']).next().unwrap_or(lib).to_owned();
    }
    name.to_owned()
}

/// The leading path of a v0 symbol (after `_R`): its crate and the modules and
/// items nested in it, up to the first impl, instantiation or back-reference.
fn symbol_path(s: &str) -> Option<Vec<String>> {
    let mut at = 0;
    let mut out = Vec::new();
    path(s.as_bytes(), &mut at, &mut out).then_some(out)
}

fn path(s: &[u8], at: &mut usize, out: &mut Vec<String>) -> bool {
    let tag = s.get(*at).copied();
    *at += 1;
    match tag {
        Some(b'C') => {
            disambiguator(s, at);
            identifier(s, at).map(|id| out.push(id)).is_some()
        }
        Some(b'N') => {
            *at += 1;
            let complete = matches!(s.get(*at), Some(b'C' | b'N'));
            if !path(s, at, out) || out.is_empty() {
                return false;
            }
            if complete {
                if let Some(id) = identifier(s, at) {
                    if !id.is_empty() {
                        out.push(id);
                    }
                }
            }
            true
        }
        Some(b'M' | b'X') => {
            disambiguator(s, at);
            path(s, at, out)
        }
        Some(b'I') => path(s, at, out),
        _ => false,
    }
}

fn disambiguator(s: &[u8], at: &mut usize) {
    if s.get(*at) == Some(&b's') {
        while s.get(*at).is_some_and(|&c| c != b'_') {
            *at += 1;
        }
        *at += 1;
    }
}

fn identifier(s: &[u8], at: &mut usize) -> Option<String> {
    disambiguator(s, at);
    if s.get(*at) == Some(&b'u') {
        *at += 1;
    }
    let start = *at;
    while s.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    let len: usize = std::str::from_utf8(&s[start..*at]).ok()?.parse().ok()?;
    if s.get(*at) == Some(&b'_') {
        *at += 1;
    }
    let id = s.get(*at..*at + len)?;
    *at += len;
    String::from_utf8(id.to_vec()).ok()
}

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Relink one example with a link map, run it on its plan and read the map.
fn product(example: &str, plan: &[u8]) -> Map {
    let target = std::env::current_exe().unwrap();
    let target = target.ancestors().nth(3).unwrap().to_path_buf();
    let dir = target.join("link-map");
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join(format!("{example}.map"));
    let status = Command::new(env!("CARGO"))
        .current_dir(workspace())
        .args(["rustc", "--release", "--quiet", "-p", "exact-core-link"])
        .args(["--example", example, "--", "-C"])
        .arg(format!("link-arg=-Wl,-Map={}", map.display()))
        .status()
        .unwrap();
    assert!(status.success(), "building {example} failed");
    let plan_path = dir.join(format!("{example}.plan"));
    std::fs::write(&plan_path, plan).unwrap();
    let exe = target.join("release/examples").join(example);
    println!(
        "{example}: {} executable bytes",
        exe.metadata().unwrap().len()
    );
    let run = Command::new(&exe).arg(&plan_path).output().unwrap();
    assert!(
        run.status.success(),
        "{example} failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    read_map(&std::fs::read_to_string(&map).unwrap())
}

fn plan(source: &str) -> exact_plan::Plan {
    let p = contract::compile(source).unwrap();
    exact_plan::Plan::decode(&p.encode()).unwrap()
}

/// Every family a product holds that its plan does not use, and every used one it lacks.
fn refusals(name: &str, map: &Map) -> Vec<String> {
    let mut out = Vec::new();
    for f in FAMILIES {
        let bytes = map.family(f.path);
        let used = f.users.contains(&name);
        if bytes > 0 && !used {
            let mut held: Vec<_> = map.held(f.path).collect();
            held.sort_by_key(|s| std::cmp::Reverse(s.size));
            let largest: Vec<_> = held
                .iter()
                .take(4)
                .map(|s| format!("{} {}", s.size, s.name))
                .collect();
            out.push(format!(
                "{name} holds {} ({bytes} B): {largest:#?}",
                f.path.join("::")
            ));
        } else if bytes == 0 && used {
            out.push(format!("{name} lacks {}", f.path.join("::")));
        } else if f.bound.is_some_and(|b| bytes > b) {
            out.push(format!(
                "{name} holds {} B of {}, over its bound {} B",
                bytes,
                f.path.join("::"),
                f.bound.unwrap()
            ));
        }
    }
    out
}

fn report(name: &str, map: &Map) {
    let crates = map.by_crate();
    let mut line = format!("{name}: {} B", map.total);
    for (k, n) in crates.iter().filter(|(k, _)| k.starts_with("exact")) {
        line += &format!(", {k} {n}");
    }
    println!("{line}");
    for f in FAMILIES {
        println!("  {} {}", f.path.join("::"), map.family(f.path));
    }
}

#[test]
#[ignore = "builds seven release products; the hourly row runs it"]
fn each_product_links_only_what_its_plan_uses() {
    let mut failures = Vec::new();
    for p in &PRODUCTS {
        let compiled = plan(p.contract);
        let links = match exact_core_link::emit(&compiled) {
            Ok(links) => links,
            Err(e) => {
                failures.push(format!("{}: {e}", p.name));
                continue;
            }
        };
        if let Some(dir) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
            std::fs::write(PathBuf::from(dir).join(format!("{}.expr", p.name)), &links).unwrap();
        }
        if links != p.links {
            failures.push(format!(
                "{}: the emitted links differ from the product's",
                p.name
            ));
            continue;
        }
        let map = product(&format!("product_{}", p.name), &compiled.encode());
        report(p.name, &map);
        failures.extend(refusals(p.name, &map));
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The state product with the scroll view's clip lowering linked in: the same
/// check must refuse it by the family's name.
#[test]
#[ignore = "builds a release product; the hourly row runs it"]
fn the_state_product_with_the_clip_lowering_is_refused() {
    let map = product("seed_state_clips", &plan(PRODUCTS[0].contract).encode());
    report("seeded state", &map);
    let refused = refusals("state", &map);
    assert!(
        refused
            .iter()
            .any(|r| r.contains("exact_core_plan::sites::clip_axes")),
        "{refused:#?}"
    );
}

#[test]
fn the_map_reader_names_crates_and_modules() {
    let sym = "NvNtNtCs1a2b_12exact_kernel5style11color_parse5parse";
    assert_eq!(
        symbol_path(sym).unwrap(),
        ["exact_kernel", "style", "color_parse", "parse"]
    );
    let inherent = "NvMs0_NtCs1_12exact_kernel5styleNtB4_8Overflow9from_name";
    assert_eq!(symbol_path(inherent).unwrap(), ["exact_kernel", "style"]);
    assert_eq!(
        object_crate("/t/x-1.exact_runner-2.exact_runner.3-cgu.0.rcgu.o.rcgu.o"),
        "exact_runner"
    );
    let line = |indent: &str, text: &str| {
        format!(
            "{:>16} {:>16} {:>8} {:>5} {indent}{text}",
            "1000", "1000", "20", "16"
        )
    };
    let text = [
        "             VMA              LMA     Size Align Out     In      Symbol".to_owned(),
        line("", ".text"),
        line(
            "        ",
            "/t/x-1.exact_core-2.exact_core.3-cgu.0.rcgu.o:(.text._RNvCs1_10exact_core4boot)",
        ),
        line("                ", "_RNvCs1_10exact_core4boot"),
        line(
            "        ",
            "/t/x-1.exact_color-2.exact_color.3-cgu.0.rcgu.o:(.rodata..Lanon.1)",
        ),
    ]
    .join("\n");
    let map = read_map(&text);
    assert_eq!(map.total, 64);
    assert_eq!(map.family(&["exact_core"]), 32);
    assert_eq!(map.family(&["exact_color"]), 32);
}

/// Seed: one byte of the text families over their bound in a product that uses them.
#[test]
fn a_family_over_its_bound_is_refused() {
    let section = |path: &str, size| Section {
        path: vec![path.to_owned()],
        object: path.to_owned(),
        name: String::new(),
        size,
    };
    for (path, bytes) in [("exact_text", 139_881), ("exact_layout_block", 112_414)] {
        let map = Map {
            total: bytes + 1,
            sections: vec![section(path, bytes), section(path, 1)],
        };
        let refused = refusals("scroll", &map);
        assert!(
            refused.iter().any(|r| r.contains("over its bound")),
            "{refused:#?}"
        );
    }
}
