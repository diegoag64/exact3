use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=data/sources.tsv");
    println!("cargo:rerun-if-changed=data/slices.tsv");
    let slices = fs::read_to_string("data/slices.tsv").expect("Intl slices.tsv");
    let mut generated = String::new();
    let mut en = Sha256::new();
    let mut gb = Sha256::new();
    let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    const GRAPHEME: &str = "../../../text/tables/src/gen_grapheme.rs";
    println!("cargo:rerun-if-changed={GRAPHEME}");
    let grapheme = Sha256::digest(fs::read(GRAPHEME).expect("pinned grapheme table"));
    let mut files: Vec<PathBuf> = fs::read_dir("src")
        .expect("Intl sources")
        .map(|entry| entry.expect("Intl source").path())
        .collect();
    files.push("build.rs".into());
    files.sort();
    let mut digest = Sha256::new();
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
        digest.update(file.to_string_lossy().as_bytes());
        digest.update(fs::read(file).expect("Intl source"));
    }
    let sources: [u8; 32] = digest.finalize().into();
    for id in [&mut en, &mut gb] {
        id.update(b"internationalisation/v1");
        id.update(grapheme);
        // The algorithms: every source of the unit, so a changed algorithm refuses old images.
        id.update(&sources);
        // The case mappings are the pinned toolchain's Unicode tables.
        let (major, minor, update) = char::UNICODE_VERSION;
        id.update([major, minor, update]);
    }
    for row in slices.lines() {
        let (file, expected) = row.split_once('\t').expect("Intl slice digest row");
        println!("cargo:rerun-if-changed=data/{file}");
        let bytes = fs::read(format!("data/{file}")).expect("Intl slice");
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            expected,
            "Intl slice {file}"
        );
        let identity = if let Some(name) = file.strip_suffix(".hex") {
            let mut binary = Vec::new();
            for line in std::str::from_utf8(&bytes)
                .expect("Intl packed slice")
                .lines()
            {
                let (pairs, spare) = line.as_bytes().as_chunks::<2>();
                assert!(spare.is_empty());
                for pair in pairs {
                    let pair = std::str::from_utf8(pair).expect("Intl packed byte");
                    binary.push(u8::from_str_radix(pair, 16).expect("Intl packed byte"));
                }
            }
            fs::write(output.join(name), &binary).unwrap();
            format!("{name}\t{:x}", Sha256::digest(&binary))
        } else {
            row.to_string()
        };
        if file != "en-GB.tsv" {
            en.update(identity.as_bytes());
        }
        gb.update(identity.as_bytes());
        match file {
            "aliases.tsv" | "en.tsv" | "en-GB.tsv" | "supplemental.tsv" => {
                let name = match file {
                    "aliases.tsv" => "ALIASES",
                    "en.tsv" => "ENGLISH",
                    "en-GB.tsv" => "BRITISH",
                    _ => "SUPPLEMENTAL",
                };
                let text = std::str::from_utf8(&bytes).unwrap();
                let mut offsets = vec![0u32];
                let mut previous = "";
                for row in text.split_inclusive('\n') {
                    let (key, _) = row.split_once('\t').expect("Intl locale row");
                    assert!(previous < key, "Intl table {file}: {key}");
                    previous = key;
                    offsets.push(offsets.last().unwrap() + row.len() as u32);
                }
                generated.push_str(&format!(
                    "static {name}: Table = Table {{ text: include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data/{file}\")), offsets: &{offsets:?} }};\n"
                ));
            }
            "zones.tsv" => {
                generated.push_str("static ZONES: &[(&str, &str, usize, usize)] = &[\n");
                for row in std::str::from_utf8(&bytes).unwrap().lines() {
                    let columns = row.split('\t').collect::<Vec<_>>();
                    let [key, name, start, length] = columns[..] else {
                        panic!("Intl zone row")
                    };
                    let start: usize = start.parse().unwrap();
                    let length: usize = length.parse().unwrap();
                    generated.push_str(&format!("({key:?}, {name:?}, {start}, {length}),\n"));
                }
                generated.push_str("];\n");
            }
            "zones.bin.hex" | "collation.bin.hex" => {}
            _ => panic!("unexpected Intl slice {file}"),
        }
    }
    let en_id: [u8; 32] = en.finalize().into();
    let gb_id: [u8; 32] = gb.finalize().into();
    generated.push_str(&format!("const EN_ID: [u8; 32] = {en_id:?};\n"));
    generated.push_str(&format!("const GB_ID: [u8; 32] = {gb_id:?};\n"));
    fs::write(output.join("data.rs"), generated).unwrap();
}
