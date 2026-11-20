//! The committed files of format 1 and the rows they read as (LLP 1172.026.004.000 §4).
//! The store's upgrade check and the independent reader's share this loader.
use std::{collections::BTreeMap, fs, path::PathBuf, string::String, vec::Vec};

pub type Rows = Vec<(Vec<u8>, Vec<u8>)>;
pub type Files = BTreeMap<u32, Vec<u8>>;

/// `frozen` names a run, a frozen log and a live log. `rewriting` is the same store a few
/// maintenance slices later, with part of an unpublished replacement run beside them.
/// `merging` is that store later still: three runs, the newer two with deletes, a frozen
/// log and a live log, and part of the unpublished run of a job that takes the frozen log
/// and the two newest runs. `four` is that store at the most this build writes: four runs,
/// the newer three with deletes, a frozen log and a live log.
pub const IMAGES: [&str; 4] = ["frozen", "rewriting", "merging", "four"];

pub fn directory() -> PathBuf {
    let crates = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    PathBuf::from(crates).join("web/tests/fixtures/format-1")
}

/// The numbered files of one image. Each is kept as text, because the repository holds no
/// unnamed binary: a byte is two hexadecimal digits, and a run of one byte is the byte,
/// `x` and its length.
pub fn files(image: &str) -> Files {
    let entries = fs::read_dir(directory().join(image)).unwrap();
    entries
        .map(|entry| {
            let path = entry.unwrap().path();
            let number = path.file_name().unwrap().to_str().unwrap().parse();
            (number.unwrap(), decode(&fs::read_to_string(path).unwrap()))
        })
        .collect()
}

pub fn decode(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for token in text.split_ascii_whitespace() {
        let (byte, count) = token.split_once('x').unwrap_or((token, "1"));
        assert_eq!(byte.len(), 2, "{token}");
        let byte = u8::from_str_radix(byte, 16).unwrap();
        bytes.resize(bytes.len() + count.parse::<usize>().unwrap(), byte);
    }
    bytes
}

/// The text `decode` reads back as `bytes`, sixteen tokens a line.
pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::new();
    let (mut at, mut tokens) = (0, 0);
    while at < bytes.len() {
        let run = bytes[at..].iter().take_while(|b| **b == bytes[at]).count();
        let (token, taken) = match run {
            1..=3 => (std::format!("{:02x}", bytes[at]), 1),
            _ => (std::format!("{:02x}x{run}", bytes[at]), run),
        };
        text.push_str(&token);
        (at, tokens) = (at + taken, tokens + 1);
        text.push(if tokens % 16 == 0 || at == bytes.len() {
            '\n'
        } else {
            ' '
        });
    }
    text
}

/// One row a line: the key in ASCII, then the value as one hexadecimal byte, `x` and how
/// many of that byte the value holds.
pub fn render(rows: &Rows) -> String {
    let mut text = String::new();
    for (key, value) in rows {
        assert!(value.iter().all(|byte| *byte == value[0]));
        text.push_str(core::str::from_utf8(key).unwrap());
        text.push_str(&std::format!(" {:02x}x{}\n", value[0], value.len()));
    }
    text
}

/// A file and a byte of `four` under each checksum that image alone places: in the slot
/// the open selects, the count of logs at byte 104 and the checksum at 124; the last
/// byte of each of the four runs' footers; and the epoch in each log's first unit.
pub fn pinned(four: &Files) -> Vec<(u32, usize)> {
    let word =
        |slot: u32, at: usize| u32::from_le_bytes(four[&slot][at..at + 4].try_into().unwrap());
    let slot = if four[&0][16..24] > four[&1][16..24] {
        0
    } else {
        1
    };
    assert_eq!((word(slot, 36), word(slot, 104)), (4, 2));
    let mut places = std::vec![(slot, 104), (slot, 124)];
    for run in (0..4).map(|run| word(slot, 40 + 16 * run)) {
        places.push((run, four[&run].len() - 1));
    }
    places.extend([108, 112].map(|at| (word(slot, at), 16)));
    places
}

/// The rows every image must read as, in key order.
pub fn rows() -> Rows {
    let text = fs::read_to_string(directory().join("rows.txt")).unwrap();
    let rows: Rows = text
        .lines()
        .map(|line| {
            let (key, value) = line.split_once(' ').unwrap();
            let (byte, count) = value.split_once('x').unwrap();
            let byte = u8::from_str_radix(byte, 16).unwrap();
            (
                key.as_bytes().to_vec(),
                std::vec![byte; count.parse().unwrap()],
            )
        })
        .collect();
    assert!(rows.windows(2).all(|pair| pair[0].0 < pair[1].0));
    rows
}
