//! Every byte of a bundle is attributed to a group (LLP 1172.006 E9): a Rust crate, the Swift
//! module, the system imports, the linker's own, a resource, or the headers and link edit that
//! no symbol owns. `apple/ledger.toml` records the groups of hello's and the reference's device
//! release bundles, and the ratchet test holds a build to them.
use crate::Result;
use std::{collections::BTreeMap, fs, path::Path};

pub type Ledger = BTreeMap<String, u64>;

/// What the link map's symbols do not cover in the stripped executable.
pub const UNOWNED: &str = "headers-alignment-and-linkedit";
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
fn rust_crate(name: &str) -> Option<&str> {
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

/// Checks attribution against group ceilings, allowing growth of 1% or 256 bytes.
/// Measured groups must still account for every measured byte.
pub fn check(
    app: &str,
    measured: &Ledger,
    recorded: &Ledger,
    executable: u64,
    bundle: u64,
) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, &now) in measured {
        match recorded.get(name) {
            Some(&was) => {
                let growth = now.saturating_sub(was);
                if growth > 256 && u128::from(growth) * 100 > u128::from(was) {
                    failures.push(format!(
                        "{app} {name}: recorded {was}, measured {now}, difference +{growth} bytes exceeds the larger of 1% and 256 bytes"
                    ));
                }
            }
            None => failures.push(format!(
                "{app} {name}: unrecorded group, recorded nothing, measured {now}, difference +{now} bytes"
            )),
        }
    }
    if executable_bytes(measured) != executable || measured.values().sum::<u64>() != bundle {
        failures.push(format!(
            "{app}'s measured groups sum to {} and {} bytes, not the executable's {executable} and the bundle's {bundle}; fix the attribution",
            executable_bytes(measured),
            measured.values().sum::<u64>()
        ));
    }
    failures
}

/// The measured attribution table, ready to record after reviewing the change.
pub fn table(app: &str, measured: &Ledger) -> String {
    let rows: Vec<_> = measured
        .iter()
        .map(|(name, bytes)| format!("{name:?} = {bytes}"))
        .collect();
    format!("[{app}]\n{}", rows.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_symbols_are_grouped_by_crate_in_either_mangling() {
        assert_eq!(
            rust_crate("__RNvNtCs1a2B_12exact_kernel4node3new"),
            Some("exact_kernel")
        );
        assert_eq!(
            rust_crate("__RINvNtCsddJKuop4qyB_4core3fmt5writeE"),
            Some("core")
        );
        assert_eq!(rust_crate("__RNCNvC5taffy7compute0"), Some("taffy"));
        assert_eq!(rust_crate("__ZN5alloc3vec3VecE"), Some("alloc"));
        assert_eq!(rust_crate("_$s10ExactHello5LabelC"), None);
    }

    #[test]
    fn every_byte_of_the_map_reaches_a_group() {
        let map = b"# Object files:\n[  0] linker synthesized\n[  1] /tmp/ExactHello-1.o\n[  2] /t/libexact_apple_session.a(exact_apple_session.o)\n[  3] /sdk/libswiftCore.tbd\n# Symbols:\n# Address\tSize    \tFile  Name\n0x1000\t0x10\t[  2] __RNvCs1_12exact_kernel3new\n0x1010\t0x08\t[  2] literal string: \xff\n0x1018\t0x04\t[  1] _$s10ExactHello3AppC\n0x101C\t0x02\t[  3] _swift_retain\n0x101E\t0x02\t[  0] __mh_execute_header\n# Dead Stripped Symbols:\n#        \tSize    \tFile  Name\n<<dead>> \t0x80\t[  2] dead\n";
        let groups = of_link_map(map, 64).unwrap();
        assert_eq!(groups["rust:exact_kernel"], 16);
        assert_eq!(groups["rust-unnamed-data"], 8);
        assert_eq!(groups["swift:ExactHello"], 4);
        assert_eq!(groups["system-imports"], 2);
        assert_eq!(groups["linker-synthesized"], 2);
        assert_eq!(groups[UNOWNED], 32);
        assert_eq!(groups.values().sum::<u64>(), 64);
    }

    fn groups(rows: &[(&str, u64)]) -> Ledger {
        rows.iter()
            .map(|&(name, bytes)| (name.into(), bytes))
            .collect()
    }

    fn compare(recorded: &Ledger, measured: &Ledger) -> Vec<String> {
        check(
            "hello",
            measured,
            recorded,
            executable_bytes(measured),
            measured.values().sum(),
        )
    }

    #[test]
    fn group_growth_within_either_tolerance_passes() {
        let recorded = groups(&[("small", 100), ("large", 30_050)]);
        // The larger allowance applies, including a fractional 1% boundary.
        let measured = groups(&[("small", 356), ("large", 30_350)]);
        assert!(compare(&recorded, &measured).is_empty());
        let measured = groups(&[("small", 357), ("large", 30_351)]);
        let failures = compare(&recorded, &measured);
        assert_eq!(failures.len(), 2);
        assert!(failures[0].contains("large: recorded 30050, measured 30351, difference +301"));
        assert!(failures[1].contains("small: recorded 100, measured 357, difference +257"));
    }

    #[test]
    fn shrinking_and_disappearing_groups_pass() {
        let recorded = groups(&[("smaller", 1000), ("gone", 500)]);
        assert!(compare(&recorded, &groups(&[("smaller", 1)])).is_empty());
        assert!(compare(&recorded, &Ledger::new()).is_empty());
    }

    #[test]
    fn an_unrecorded_group_fails_even_with_zero_bytes() {
        for bytes in [0, 3] {
            let measured = groups(&[("rust:never_recorded", bytes)]);
            let failures = compare(&Ledger::new(), &measured);
            assert_eq!(failures.len(), 1);
            assert!(failures[0].contains("rust:never_recorded: unrecorded group"));
            assert!(
                table("hello", &measured).contains(&format!("\"rust:never_recorded\" = {bytes}"))
            );
        }
    }

    #[test]
    fn attribution_must_sum_to_the_measured_totals() {
        let measured = groups(&[("code", 1000), ("resource:plan", 20)]);
        assert!(check("hello", &measured, &measured, 1000, 1020).is_empty());
        for (executable, bundle) in [(999, 1020), (1000, 1021)] {
            let failures = check("hello", &measured, &measured, executable, bundle);
            assert_eq!(failures.len(), 1);
            assert!(failures[0].contains("fix the attribution"));
        }
    }
}
