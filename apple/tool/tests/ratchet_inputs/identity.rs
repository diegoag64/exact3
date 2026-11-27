use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
    process::Command,
};

type Comparison<T> = Result<T, String>;

fn field<const N: usize>(bytes: &[u8], at: usize) -> Comparison<[u8; N]> {
    bytes
        .get(at..at + N)
        .map(|field| field.try_into().unwrap())
        .ok_or_else(|| "truncated Mach-O; rebuild the device product".into())
}

fn word(bytes: &[u8], at: usize) -> Comparison<u32> {
    Ok(u32::from_le_bytes(field(bytes, at)?))
}

fn quad(bytes: &[u8], at: usize) -> Comparison<u64> {
    Ok(u64::from_le_bytes(field(bytes, at)?))
}

#[derive(Clone, Copy)]
struct Section {
    address: u64,
    size: u64,
    offset: Option<usize>,
}

impl Section {
    fn file_offset(self, address: u64, length: u64) -> Option<usize> {
        let delta = address.checked_sub(self.address)?;
        (delta.checked_add(length)? <= self.size).then_some(self.offset? + delta as usize)
    }

    fn contains_offset(self, at: usize) -> bool {
        self.offset
            .is_some_and(|start| at >= start && ((at - start) as u64) < self.size)
    }
}

struct Image {
    bytes: Vec<u8>,
    sections: BTreeMap<String, Section>,
}

impl Image {
    fn read(mut bytes: Vec<u8>) -> Comparison<Self> {
        if word(&bytes, 0)? != 0xfeedfacf {
            return Err("expected a little-endian 64-bit Mach-O; build a device product".into());
        }
        let commands = word(&bytes, 16)?;
        let end = 32usize
            .checked_add(word(&bytes, 20)? as usize)
            .filter(|end| *end <= bytes.len())
            .ok_or("invalid Mach-O load commands; rebuild the device product")?;
        let (mut at, mut found) = (32usize, false);
        let mut sections = BTreeMap::new();
        for _ in 0..commands {
            let command = word(&bytes, at)?;
            let size = word(&bytes, at + 4)? as usize;
            if size < 8 || at.checked_add(size).is_none_or(|next| next > end) {
                return Err("invalid Mach-O command; rebuild the device product".into());
            }
            match command {
                0x1b => {
                    if found || size != 24 {
                        return Err("expected one LC_UUID; rebuild the device product".into());
                    }
                    bytes[at + 8..at + 24].fill(0);
                    found = true;
                }
                0x19 => {
                    for (name, section) in
                        Self::segment_sections(&bytes[at..at + size], bytes.len())?
                    {
                        if sections.insert(name, section).is_some() {
                            return Err(
                                "duplicate Mach-O section; rebuild the device product".into()
                            );
                        }
                    }
                }
                _ => {}
            }
            at += size;
        }
        if !found || at != end || sections.is_empty() {
            return Err(
                "expected one LC_UUID, complete commands and sections; rebuild the device product"
                    .into(),
            );
        }
        Ok(Self { bytes, sections })
    }

    fn segment_sections(command: &[u8], file_len: usize) -> Comparison<Vec<(String, Section)>> {
        const HEADER: usize = 72;
        const RECORD: usize = 80;
        let count = word(command, 64)? as usize;
        if command.len() != HEADER + RECORD * count {
            return Err("invalid Mach-O segment size; rebuild the device product".into());
        }
        fn name(bytes: &[u8]) -> Comparison<&str> {
            let end = bytes
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(bytes.len());
            std::str::from_utf8(&bytes[..end]).map_err(|error| error.to_string())
        }
        let mut result = Vec::new();
        for record in command[HEADER..].chunks_exact(RECORD) {
            let key = format!("{},{}", name(&record[16..32])?, name(&record[..16])?);
            let address = quad(record, 32)?;
            let size = quad(record, 40)?;
            let offset = match word(record, 64)? & 0xff {
                // S_ZEROFILL, S_GB_ZEROFILL, S_THREAD_LOCAL_ZEROFILL have no file bytes.
                1 | 0xc | 0x12 => None,
                _ => {
                    let offset = word(record, 48)? as usize;
                    if (offset as u64)
                        .checked_add(size)
                        .is_none_or(|end| end > file_len as u64)
                    {
                        return Err(format!(
                            "section {key} exceeds file; rebuild the device product"
                        ));
                    }
                    Some(offset)
                }
            };
            result.push((
                key,
                Section {
                    address,
                    size,
                    offset,
                },
            ));
        }
        Ok(result)
    }

    fn section_at(&self, offset: usize) -> &str {
        self.sections
            .iter()
            .find(|(_, section)| section.contains_offset(offset))
            .map_or("outside sections", |(name, _)| name)
    }

    fn location_fields(&self, path: &Path, symbols: &[Symbol<'_>]) -> Comparison<BTreeSet<usize>> {
        let Some(data) = self.sections.get("__DATA_CONST,__const") else {
            return Ok(BTreeSet::new());
        };
        let output = Command::new("xcrun")
            .args(["dyld_info", "-fixups"])
            .arg(path)
            .output()
            .map_err(|error| error.to_string())?;
        if !output.status.success() {
            return Err(format!(
                "read dyld fixups for {}: {}",
                path.display(),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let mut rebases = BTreeMap::new();
        let fixups = std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())?;
        for line in fixups.lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            if let ["__DATA_CONST", "__const", address, "rebase", target] = fields.as_slice() {
                rebases.insert(hex(address)?, hex(target)?);
            }
        }
        let mut fields = BTreeSet::new();
        for symbol in symbols {
            // The pinned Rust compiler emits a 24-byte anonymous atom: a rebased
            // string pointer, its length, then two u32s for the line and column.
            if symbol.size != 24 || !symbol.name.starts_with(b"l_anon.") {
                continue;
            }
            let Some(offset) = data.file_offset(symbol.address, symbol.size) else {
                continue;
            };
            let Some(&target) = rebases.get(&symbol.address) else {
                continue;
            };
            let length = quad(&self.bytes, offset + 8)?;
            let filename = self
                .sections
                .iter()
                .filter(|(key, _)| key.starts_with("__TEXT,"))
                .find_map(|(_, section)| section.file_offset(target, length))
                .map(|start| &self.bytes[start..start + length as usize]);
            if offset % 8 == 0
                && filename.is_some_and(|name| {
                    name.ends_with(b".rs") && name.iter().all(|&byte| byte.is_ascii_graphic())
                })
                && word(&self.bytes, offset + 16)? != 0
                && word(&self.bytes, offset + 20)? != 0
            {
                fields.insert(offset + 16);
            }
        }
        Ok(fields)
    }
}

#[derive(Clone, Copy)]
struct Symbol<'a> {
    address: u64,
    size: u64,
    name: &'a [u8],
}

fn hex(value: &str) -> Comparison<u64> {
    value
        .strip_prefix("0x")
        .and_then(|value| u64::from_str_radix(value, 16).ok())
        .ok_or_else(|| format!("expected a hexadecimal address or size, got {value:?}"))
}

fn symbols(map: &[u8]) -> Comparison<Vec<Symbol<'_>>> {
    // A literal symbol name can contain arbitrary bytes. Compare them losslessly.
    let mut lines = map.split(|&byte| byte == b'\n');
    if !lines.any(|line| line == b"# Symbols:") {
        return Err("link map lacks live symbols; rebuild the device product".into());
    }
    let mut symbols = Vec::new();
    for line in lines
        .skip(1)
        .take_while(|line| !line.starts_with(b"# ") && !line.is_empty())
    {
        let mut fields = line.splitn(3, |&byte| byte == b'\t');
        let (Some(address), Some(size), Some(name)) = (
            fields.next(),
            fields.next(),
            fields.next().and_then(|rest| {
                let close = rest.iter().position(|&byte| byte == b']')?;
                rest[close + 1..].strip_prefix(b" ")
            }),
        ) else {
            return Err(format!(
                "invalid live symbol row: {:?}; rebuild the device product",
                String::from_utf8_lossy(line)
            ));
        };
        let number = |bytes| {
            hex(std::str::from_utf8(bytes)
                .map_err(|error| error.to_string())?
                .trim())
        };
        symbols.push(Symbol {
            address: number(address)?,
            size: number(size)?,
            name,
        });
    }
    if symbols.is_empty() {
        return Err("link map has no live symbols; rebuild the device product".into());
    }
    Ok(symbols)
}

pub(super) fn turn_record_readers(map: &[u8]) -> Comparison<Vec<&'static str>> {
    let entries = [
        "_exact_session_drive",
        "_exact_clock_shown_drive",
        "_exact_app_calls_exchange",
    ];
    Ok(symbols(map)?
        .into_iter()
        .filter_map(|row| entries.into_iter().find(|name| row.name == name.as_bytes()))
        .collect())
}

pub(super) fn require_no_turn_record_readers(app: &str, map: &[u8]) -> Comparison<()> {
    let readers = turn_record_readers(map).map_err(|error| format!("{app}: {error}"))?;
    if !readers.is_empty() {
        return Err(format!(
            "{app}: device release links turn-record readers {}; keep inspection in simulator and development links",
            readers.join(", ")
        ));
    }
    Ok(())
}

pub(super) fn collection_window_symbols(map: &[u8]) -> Comparison<Vec<&[u8]>> {
    let needle = b"realize_window";
    Ok(symbols(map)?
        .into_iter()
        .map(|row| row.name)
        .filter(|name| name.windows(needle.len()).any(|part| part == needle))
        .collect())
}

pub(super) fn require_collection_window_selection(
    app: &str,
    selects_lists: bool,
    windows: &[&[u8]],
) -> Comparison<()> {
    match (selects_lists, windows.first()) {
        (false, Some(first)) => Err(format!(
            "{app}: device release links {} live collection window symbols (first {}); a product that selects no lists entry must not link the collection window; find what takes its address at construction",
            windows.len(),
            String::from_utf8_lossy(first)
        )),
        (true, None) => Err(format!(
            "{app}: a product that selects the lists entry has no live collection window symbols; update the matcher"
        )),
        _ => Ok(()),
    }
}

// In the link map (man ld, -map), the linker prints unnamed atoms as l%03u.
fn is_anonymous_label(name: &[u8]) -> bool {
    let Some(digits) = name.strip_prefix(b"l") else {
        return false;
    };
    (3..=10).contains(&digits.len())
        && (digits.len() == 3 || digits[0] != b'0')
        && digits[0].is_ascii_digit()
        && std::str::from_utf8(digits).is_ok_and(|digits| digits.parse::<u32>().is_ok())
}

#[derive(PartialEq, Eq, Hash, PartialOrd, Ord)]
enum SymbolIdentity<'a> {
    Named(&'a [u8]),
    Anonymous(u64),
}

fn symbol_differences<'a>(
    before: impl Iterator<Item = Symbol<'a>>,
    after: impl Iterator<Item = Symbol<'a>>,
    content_identical: bool,
) -> Vec<String> {
    // Each live row contributes one update. Sort only differences for diagnostics.
    let mut counts = HashMap::<_, isize>::new();
    for (symbol, delta) in before.map(|row| (row, -1)).chain(after.map(|row| (row, 1))) {
        let identity = if content_identical && is_anonymous_label(symbol.name) {
            SymbolIdentity::Anonymous(symbol.address)
        } else {
            SymbolIdentity::Named(symbol.name)
        };
        *counts.entry((identity, symbol.size)).or_default() += delta;
    }
    let mut changes: Vec<_> = counts
        .into_iter()
        .filter(|&(_, delta)| delta != 0)
        .collect();
    changes.sort_unstable();
    changes
        .into_iter()
        .map(|((identity, size), delta)| {
            let kind = if delta > 0 { "added" } else { "removed" };
            let symbol = match identity {
                SymbolIdentity::Named(name) => format!("symbol {}", String::from_utf8_lossy(name)),
                SymbolIdentity::Anonymous(address) => format!("anonymous label at {address:#x}"),
            };
            format!(
                "{kind} {symbol} ({size} bytes, {} entries)",
                delta.unsigned_abs()
            )
        })
        .collect()
}

pub fn digest(bytes: &[u8]) -> Comparison<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(Image::read(bytes.to_vec())?.bytes)
    ))
}

pub(super) fn measure(
    product: &exact_apple_tool::build::Product,
) -> Comparison<super::record_json::Measured> {
    let bytes = fs::read(&product.executable)
        .map_err(|error| format!("read measured executable: {error}"))?;
    if bytes.len() as u64 != product.executable_bytes {
        return Err("the measured executable changed; rebuild the device product".into());
    }
    let raw_digest = format!("{:x}", Sha256::digest(&bytes));
    let image = Image::read(bytes)?;
    Ok(super::record_json::Measured {
        bytes: product.executable_bytes,
        digest: format!("{:x}", Sha256::digest(&image.bytes)),
        raw_digest,
        sections: image
            .sections
            .into_iter()
            .map(|(name, section)| (name, section.size))
            .collect(),
    })
}

pub(super) fn check_stored(
    app: &str,
    bytes: &[u8],
    baseline: &serde_json::Value,
) -> Comparison<()> {
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Stored<'a> {
        executable_bytes: u64,
        content_sha256: &'a str,
        sections: BTreeMap<String, u64>,
    }

    let stored =
        Stored::deserialize(baseline).map_err(|error| format!("{app} baseline: {error}"))?;
    let raw = Sha256::digest(bytes);
    let image = Image::read(bytes.to_vec())?;
    let digest = Sha256::digest(&image.bytes);
    eprintln!(
        "{app}: content sha256 {digest:x}, stored {}; raw sha256 {raw:x}",
        stored.content_sha256
    );
    let mut failures = Vec::new();
    if bytes.len() as u64 > stored.executable_bytes {
        failures.push(format!(
            "{app}: executable {} bytes exceeds stored ceiling {} bytes",
            bytes.len(),
            stored.executable_bytes
        ));
    }
    for (name, section) in image.sections {
        match stored.sections.get(&name) {
            Some(&size) if section.size > size => failures.push(format!(
                "{app}: section {name} exceeds its {size}-byte ceiling by +{} bytes",
                section.size - size
            )),
            None => failures.push(format!(
                "{app}: unrecorded section {name} measures {} bytes",
                section.size
            )),
            _ => {}
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

pub struct Artifact<'a> {
    pub executable: &'a Path,
    pub link_map: &'a Path,
}

pub(super) fn text_growth(
    control: Artifact<'_>,
    candidate: Artifact<'_>,
) -> Comparison<(u64, u64, Vec<String>)> {
    let read = |path: &Path| fs::read(path).map_err(|error| format!("read {path:?}: {error}"));
    let before = Image::read(read(control.executable)?)?;
    let after = Image::read(read(candidate.executable)?)?;
    let code = |image: &Image| {
        image
            .sections
            .get("__TEXT,__text")
            .copied()
            .ok_or_else(|| "device product has no linked text".to_owned())
    };
    let before_code = code(&before)?;
    let after_code = code(&after)?;
    let before_map = read(control.link_map)?;
    let after_map = read(candidate.link_map)?;
    let in_text = |code: Section, symbol: &Symbol<'_>| {
        code.file_offset(symbol.address, symbol.size).is_some()
    };
    let changed = symbol_differences(
        symbols(&before_map)?
            .into_iter()
            .filter(|symbol| in_text(before_code, symbol)),
        symbols(&after_map)?
            .into_iter()
            .filter(|symbol| in_text(after_code, symbol)),
        before.bytes == after.bytes,
    );
    Ok((before_code.size, after_code.size, changed))
}

pub fn compare(control: Artifact<'_>, candidate: Artifact<'_>) -> Comparison<String> {
    let read = |path| fs::read(path).map_err(|error| format!("read {path:?}: {error}"));
    let before = Image::read(read(control.executable)?)?;
    let after = Image::read(read(candidate.executable)?)?;
    let before_map = read(control.link_map)?;
    let after_map = read(candidate.link_map)?;
    let before_symbols = symbols(&before_map)?;
    let after_symbols = symbols(&after_map)?;
    let mut failures = Vec::new();
    if before.bytes.len() != after.bytes.len() {
        failures.push(format!(
            "executable size {} -> {} bytes",
            before.bytes.len(),
            after.bytes.len()
        ));
    }
    for name in before
        .sections
        .keys()
        .chain(after.sections.keys())
        .collect::<BTreeSet<_>>()
    {
        let was = before.sections.get(name).map(|section| section.size);
        let now = after.sections.get(name).map(|section| section.size);
        if was != now {
            failures.push(format!("section {name} size {was:?} -> {now:?} bytes"));
        }
    }
    let content_identical = before.bytes == after.bytes;
    failures.extend(symbol_differences(
        before_symbols.iter().copied(),
        after_symbols.iter().copied(),
        content_identical,
    ));
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    if content_identical {
        return Ok("content-identical".into());
    }

    let was = before.location_fields(control.executable, &before_symbols)?;
    let now = after.location_fields(candidate.executable, &after_symbols)?;
    let mut allowed = 0;
    let mut outside = BTreeMap::new();
    let mut first = None;
    for (offset, (a, b)) in before.bytes.iter().zip(&after.bytes).enumerate() {
        if a == b {
            continue;
        }
        let field = offset & !7;
        if was.contains(&field) && now.contains(&field) {
            allowed += 1;
        } else {
            *outside.entry(after.section_at(offset)).or_insert(0) += 1;
            first.get_or_insert(offset);
        }
    }
    if let Some(first) = first {
        return Err(format!(
            "bytes differ outside source locations: {outside:?}; first file offset {first:#x}"
        ));
    }
    Ok(format!(
        "same size and symbols; {allowed} bytes of source locations differ (__DATA_CONST,__const)"
    ))
}
