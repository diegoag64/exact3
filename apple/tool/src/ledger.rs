//! Every byte of a bundle is attributed to a group (LLP 1172.006 E9): a Rust crate, the Swift
//! module, a generated source location, the system imports, the linker's own, a resource, or
//! the headers and link edit that no symbol owns. `apple/ledger.toml` caps each device group.
use crate::Result;
use std::{collections::BTreeMap, fs, path::Path};

pub type Ledger = BTreeMap<String, u64>;

/// What the link map's symbols do not cover in the stripped executable.
pub const UNOWNED: &str = "headers-alignment-and-linkedit";
/// Remapped generated source locations are stable under the named code ceiling.
pub const BUILD_PATHS: &str = "build-source-paths";
const RESOURCE: &str = "resource:";

/// The executable's groups, from the link map written before stripping, and each other file of
/// the bundle as a resource.
pub fn of_bundle(map: &Path, bundle: &Path, executable: &Path) -> Result<Ledger> {
    // The linker writes literal-string bytes into the map without UTF-8 escaping.
    let bytes = fs::read(map).map_err(|e| format!("read {}: {e}", map.display()))?;
    let size = fs::metadata(executable).map_err(|e| e.to_string())?.len();
    let mut ledger = of_link_map(&bytes, size)?;
    resources(bundle, bundle, executable, &mut ledger)?;
    Ok(ledger)
}

fn resources(
    directory: &Path,
    bundle: &Path,
    executable: &Path,
    ledger: &mut Ledger,
) -> Result<()> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            resources(&path, bundle, executable, ledger)?;
        } else if path != executable {
            let name = path.strip_prefix(bundle).map_err(|e| e.to_string())?;
            let bytes = fs::metadata(&path).map_err(|e| e.to_string())?.len();
            ledger.insert(format!("{RESOURCE}{}", name.display()), bytes);
        }
    }
    Ok(())
}

/// The crate a Rust symbol's path starts in, from either mangling.
pub fn rust_crate(name: &str) -> Option<&str> {
    if let Some(rest) = name.strip_prefix("__ZN") {
        return identifier(rest);
    }
    let rest = name.strip_prefix("__R")?;
    // A crate root is `C`, an optional `s<base62>_` disambiguator, then a length-prefixed name.
    (0..rest.len())
        .filter(|&i| rest.as_bytes()[i] == b'C')
        .find_map(|i| {
            let mut tail = &rest[i + 1..];
            if let Some(after) = tail.strip_prefix('s') {
                tail = &after[after.find('_')? + 1..];
            }
            identifier(tail)
        })
}

fn identifier(text: &str) -> Option<&str> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let length: usize = text[..digits].parse().ok().filter(|&n| n > 0)?;
    let name = text.get(digits..digits + length)?;
    let mut chars = name.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic() || first == '_')
        .then_some(())
        .filter(|()| chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|()| name)
}

/// Groups the map's live symbols; what they leave of `total` is `UNOWNED`.
pub fn of_link_map(bytes: &[u8], total: u64) -> Result<Ledger> {
    let map = String::from_utf8_lossy(bytes);
    let mut objects: BTreeMap<u32, String> = BTreeMap::new();
    let mut ledger = Ledger::new();
    let mut section = "";
    for line in map.lines() {
        if let Some(header) = line.strip_prefix("# ") {
            if header.ends_with(':') {
                section = header;
            }
            continue;
        }
        if section == "Object files:" {
            if let Some((index, path)) = line.strip_prefix('[').and_then(|l| l.split_once(']')) {
                if let Ok(index) = index.trim().parse() {
                    objects.insert(index, path.trim().to_string());
                }
            }
            continue;
        }
        if section != "Symbols:" {
            continue;
        }
        let mut fields = line.splitn(3, '\t');
        let (Some(_), Some(size), Some(rest)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Ok(size) = u64::from_str_radix(size.trim().trim_start_matches("0x"), 16) else {
            continue;
        };
        let Some((index, name)) = rest.strip_prefix('[').and_then(|l| l.split_once(']')) else {
            continue;
        };
        let object = index
            .trim()
            .parse()
            .ok()
            .and_then(|i| objects.get(&i))
            .ok_or_else(|| format!("link map names no object file for {line}"))?;
        *ledger.entry(group(name.trim(), object)).or_insert(0) += size;
    }
    let live: u64 = ledger.values().sum();
    if live > total {
        return Err(format!("link-map symbols {live} exceed executable bytes {total}").into());
    }
    ledger.insert(UNOWNED.into(), total - live);
    Ok(ledger)
}

fn group(name: &str, object: &str) -> String {
    if let Some(name) = rust_crate(name) {
        return format!("rust:{name}");
    }
    if object == "linker synthesized" {
        "linker-synthesized".into()
    } else if object.ends_with(".tbd")
        || object.ends_with(".dylib")
        || object.contains(".framework/")
    {
        // Stubs and pointers the executable holds for a system library's symbols.
        "system-imports".into()
    } else if object.contains("compiler_builtins") {
        "rust:compiler_builtins".into()
    } else if object.contains(".a(")
        && name.starts_with("literal string: exact3/generated/")
        && name.ends_with(".rs")
    {
        BUILD_PATHS.into()
    } else if object.contains("libExactTransport.a(") {
        "swift:ExactTransport".into()
    } else if object.contains("libExactVectors.a(") {
        "swift:ExactVectors".into()
    } else if object.contains(".a(") {
        // Constants and literals in the one optimized Rust object; the map names no crate.
        "rust-unnamed-data".into()
    } else if object.contains("ExactHello") {
        "swift:ExactHello".into()
    } else {
        let file = Path::new(object)
            .file_name()
            .map_or(object.into(), |f| f.to_string_lossy());
        format!("object:{file}")
    }
}

/// The executable's share of a ledger: everything but its resources.
pub fn executable_bytes(ledger: &Ledger) -> u64 {
    ledger
        .iter()
        .filter(|(group, _)| !group.starts_with(RESOURCE))
        .map(|(_, bytes)| bytes)
        .sum()
}

/// Sum the Swift modules into the Swift ceiling while retaining the raw link attribution.
pub fn components(ledger: &Ledger) -> Ledger {
    let mut groups = Ledger::new();
    for (name, bytes) in ledger {
        let group = if name.starts_with("swift:") {
            "swift"
        } else {
            name
        };
        *groups.entry(group.to_string()).or_default() += bytes;
    }
    groups
}

/// Check coarse ceilings and require the measured groups to account for the whole product.
pub fn check(
    app: &str,
    measured: &Ledger,
    recorded: &Ledger,
    executable: u64,
    bundle: u64,
) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, now) in components(measured) {
        match recorded.get(&name) {
            Some(&ceiling) if now > ceiling => failures.push(format!(
                "{app} {name}: measured {now} bytes exceeds ceiling {ceiling} bytes. Remove bytes."
            )),
            None => failures.push(format!(
                "{app} {name}: unrecorded group of {now} bytes. Attribute it in apple/ledger.toml."
            )),
            _ => {}
        }
    }
    let measured_executable = executable_bytes(measured);
    let measured_bundle = measured.values().sum::<u64>();
    if measured_executable != executable || measured_bundle != bundle {
        failures.push(format!(
            "{app}'s measured groups sum to {measured_executable} and {measured_bundle} bytes, expected {executable} and {bundle}. Fix the attribution."
        ));
    }
    failures
}

/// Read the live names, including non-UTF-8 literals, before the dead-stripped section.
pub fn live_symbols(map: &[u8]) -> Result<Vec<&[u8]>> {
    let mut lines = map.split(|&byte| byte == b'\n');
    if !lines.any(|line| line == b"# Symbols:") {
        return Err("link map lacks live symbols. Rebuild the device product.".into());
    }
    let mut names = Vec::new();
    for line in lines
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .skip_while(|line| line.starts_with(b"# Address"))
        .take_while(|line| !line.starts_with(b"# "))
    {
        let name = line
            .splitn(3, |&byte| byte == b'\t')
            .nth(2)
            .filter(|field| field.starts_with(b"["))
            .and_then(|field| {
                let close = field.iter().position(|&byte| byte == b']')?;
                field[close + 1..].strip_prefix(b" ")
            })
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                format!(
                    "invalid live symbol row: {:?}. Rebuild the device product.",
                    String::from_utf8_lossy(line)
                )
            })?;
        names.push(name);
    }
    if names.is_empty() {
        return Err("link map has no live symbols. Rebuild the device product.".into());
    }
    Ok(names)
}

pub fn product_link_map(product: &crate::build::Product) -> Result<Vec<u8>> {
    let directory = product
        .bundle
        .parent()
        .ok_or("product has no build directory")?;
    let path = directory.join("link.map");
    fs::read(&path)
        .map_err(|error| format!("read {}: {error}; rebuild the product", path.display()).into())
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
