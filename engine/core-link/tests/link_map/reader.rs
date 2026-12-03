//! The reader of a link map: every kept input section of a product, with the crate
//! whose object holds it and the leading path of its symbol.
use std::collections::BTreeMap;

/// Bytes of one product, by crate (first path segment) and by kept section.
#[derive(Default)]
pub(super) struct Map {
    pub(super) total: u64,
    pub(super) sections: Vec<Section>,
}

pub(super) struct Section {
    /// The symbol's leading path, or the object's crate for an unnamed section.
    pub(super) path: Vec<String>,
    /// The crate whose object holds the section.
    pub(super) object: String,
    pub(super) name: String,
    pub(super) size: u64,
}

impl Section {
    /// A one-segment family also takes what its crate's object holds: the generic
    /// instances it emitted, under other crates' paths, for an item of its own. An instance
    /// over no item of the crate (a vector of integers) is shared: the compiler gives a
    /// product whichever upstream crate's copy it chooses.
    pub(super) fn of(&self, family: &[&str]) -> bool {
        let named =
            self.path.len() >= family.len() && self.path.iter().zip(family).all(|(a, b)| a == b);
        named || family.len() == 1 && self.object == family[0] && self.names(family[0])
    }

    /// Whether the symbol names an item of the crate: the crate's name occurs in it other
    /// than as the instantiating crate that ends a shared instance's name.
    fn names(&self, krate: &str) -> bool {
        let id = format!("{}{krate}", krate.len());
        let name = self.name.split(".llvm.").next().unwrap_or(&self.name);
        name.strip_suffix(&id).unwrap_or(name).contains(&id)
    }
}

impl Section {
    /// Whether the symbol names an item called `id`: a v0 name spells an identifier as
    /// its length and its bytes, after a tag letter or an underscore, never a digit.
    pub(super) fn names_item(&self, id: &str) -> bool {
        let spelled = format!("{}{id}", id.len());
        let after_digit = |at: usize| at > 0 && self.name.as_bytes()[at - 1].is_ascii_digit();
        self.name
            .match_indices(&spelled)
            .any(|(at, _)| !after_digit(at))
    }
}

impl Map {
    pub(super) fn family(&self, path: &[&str]) -> u64 {
        self.held(path).map(|s| s.size).sum()
    }
    fn held<'a>(&'a self, path: &'a [&str]) -> impl Iterator<Item = &'a Section> {
        self.sections.iter().filter(move |s| s.of(path))
    }
    pub(super) fn by_crate(&self) -> BTreeMap<&str, u64> {
        let mut out = BTreeMap::new();
        for s in &self.sections {
            *out.entry(s.object.as_str()).or_default() += s.size;
        }
        out
    }
}

/// Read an lld map: `VMA LMA Size Align Out In Symbol`, where an output section's
/// name starts at column 49, an input section's 8 columns further and a symbol's 16.
pub(super) fn read_map(text: &str) -> Map {
    if text.starts_with("# Path:") {
        return read_object_map(text);
    }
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

/// Kept symbols carry the index of their object. Dead-stripped symbols are in
/// a separate table and contribute no bytes.
fn read_object_map(text: &str) -> Map {
    let mut objects = BTreeMap::new();
    let mut table = "";
    let mut map = Map::default();
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("# ").filter(|s| s.ends_with(':')) {
            table = header;
            continue;
        }
        let Some((columns, entry)) = line.split_once('[') else {
            continue;
        };
        let Some((index, name)) = entry.split_once(']') else {
            continue;
        };
        let index = index.trim();
        let name = name.trim();
        if table == "Object files:" {
            objects.insert(index, object_crate(name));
        } else if table == "Symbols:" {
            let size = columns
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.strip_prefix("0x"))
                .and_then(|s| u64::from_str_radix(s, 16).ok())
                .expect("symbol size");
            let object = objects[index].clone();
            let path = name
                .strip_prefix("__R")
                .and_then(symbol_path)
                .unwrap_or_else(|| vec![object.clone()]);
            map.total += size;
            map.sections.push(Section {
                path,
                object,
                name: name.to_owned(),
                size,
            });
        }
    }
    assert!(map.total > 0, "no kept symbols");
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
pub(super) fn symbol_path(s: &str) -> Option<Vec<String>> {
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

#[test]
fn the_map_reader_names_crates_and_modules() {
    let sym = "NvNtNtCs1a2b_12exact_kernel5style11color_parse5parse";
    assert_eq!(
        symbol_path(sym).unwrap(),
        ["exact_kernel", "style", "color_parse", "parse"]
    );
    let inherent = "NvMs0_NtCs1_12exact_kernel5styleNtB4_8Overflow9from_name";
    assert_eq!(symbol_path(inherent).unwrap(), ["exact_kernel", "style"]);
    // A generic instantiated for a module's type is the generic's own: the drop of the
    // erased column set, which the column-type check counts separately, is attributed
    // to `alloc::rc` and not to the columns' family.
    let erased = "NvMs6_NtCs6SjEax68zxx_5alloc2rcINtB5_2RcDNtNtNtCslXmIYPpdu2g_10exact_core11scene_delta7columns3SetEL_E9drop_slowBK_";
    assert_eq!(symbol_path(erased).unwrap(), ["alloc", "rc"]);
    // A shared instance a crate emitted over no item of its own is not its family's, and
    // one over its own item is.
    let section = |name: &str| Section {
        path: symbol_path(name).unwrap(),
        object: "exact_route".into(),
        name: format!("__R{name}"),
        size: 1,
    };
    let shared =
        "NvMs3_NtCs6SjEax68zxx_5alloc7raw_vecINtB5_6RawVecjE8grow_oneCs4oJygdwv3t_11exact_route";
    assert!(!section(shared).of(&["exact_route"]));
    let own = "NvMs3_NtCs6SjEax68zxx_5alloc7raw_vecINtB5_6RawVecNtNtCs4oJygdwv3t_11exact_route5visit5VisitE8grow_oneBQ_";
    assert!(section(own).of(&["exact_route"]));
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
