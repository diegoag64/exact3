#![forbid(unsafe_code)]

use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    let input = "data/CaseFolding.txt";
    println!("cargo:rerun-if-changed={input}");
    let source = fs::read_to_string(input).expect("read the pinned Unicode case folding data");
    assert_eq!(source.lines().next(), Some("# CaseFolding-18.0.0.txt"));
    let mut ranges: Vec<(u32, u32, i32)> = Vec::new();
    for line in source.lines() {
        let mut fields = line.split('#').next().unwrap().split(';').map(str::trim);
        let from = fields.next().unwrap();
        if from.is_empty() || !matches!(fields.next(), Some("C" | "S")) {
            continue;
        }
        let from = u32::from_str_radix(from, 16).expect("case folding source");
        let to =
            u32::from_str_radix(fields.next().unwrap(), 16).expect("simple case folding target");
        let delta = to as i32 - from as i32;
        if let Some((_, end, previous)) = ranges.last_mut() {
            assert!(from > *end && to <= 0x10ffff);
            if *end + 1 == from && *previous == delta {
                *end = from;
                continue;
            }
        }
        ranges.push((from, from, delta));
    }
    let mut rust = String::from("static FOLD: &[(u32, u32, i32)] = &[\n");
    for (first, last, delta) in ranges {
        writeln!(rust, "    ({first}, {last}, {delta}),").unwrap();
    }
    rust.push_str("];\n");
    identifiers(&mut rust);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build output directory"));
    fs::write(out.join("properties.bin"), properties()).expect("write the Unicode property table");
    fs::write(out.join("case_folding.rs"), rust).expect("write the Unicode case folding table");
}

fn identifiers(out: &mut String) {
    let input = "data/IdentifierProperties.txt";
    println!("cargo:rerun-if-changed={input}");
    let text = fs::read_to_string(input).expect("read the pinned Unicode identifier properties");
    assert_eq!(
        text.lines().next(),
        Some("# DerivedCoreProperties-18.0.0.txt")
    );
    for (property, constant) in [("ID_Start", "ID_START"), ("ID_Continue", "ID_CONTINUE")] {
        writeln!(out, "static {constant}: &[(u32, u32)] = &[").unwrap();
        let mut prior = None;
        for (span, _) in text
            .lines()
            .filter_map(|line| line.split_once(';'))
            .filter(|(_, value)| value.trim() == property)
        {
            let span = span.trim();
            let (start, end) = span.split_once("..").unwrap_or((span, span));
            let start = u32::from_str_radix(start, 16).expect("identifier range start");
            let end = u32::from_str_radix(end, 16).expect("identifier range end");
            assert!(start <= end && end <= 0x10ffff && prior.is_none_or(|p| p < start));
            writeln!(out, "    ({start}, {end}),").unwrap();
            prior = Some(end);
        }
        assert!(prior.is_some());
        out.push_str("];\n");
    }
}

/// Decodes the property table from its hexadecimal text.
fn properties() -> Vec<u8> {
    let input = "data/properties.txt";
    println!("cargo:rerun-if-changed={input}");
    let source = fs::read_to_string(input).expect("read the Unicode property table");
    let mut table = Vec::with_capacity(source.len() / 2);
    for line in source.lines() {
        assert!(line.len() % 2 == 0, "an odd hexadecimal line in {input}");
        for pair in line.as_bytes().chunks(2) {
            let pair = std::str::from_utf8(pair).expect("ASCII hexadecimal");
            table.push(u8::from_str_radix(pair, 16).expect("hexadecimal byte"));
        }
    }
    table
}
