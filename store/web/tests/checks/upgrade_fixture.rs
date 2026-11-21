//! The committed files of format 1 and the rows they read as (LLP 1172.026.004.000 §4).
//! The store's upgrade check and the independent reader's share this loader.
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    string::{String, ToString},
    vec::Vec,
};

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

/// The numbered files of one image, which are the bytes its line of `digests.txt` states
/// or the load fails with the image's name. Each is kept as text, because the repository
/// holds no unnamed binary: a byte is two hexadecimal digits, and a run of one byte is
/// the byte, `x` and its length.
pub fn files(image: &str) -> Files {
    let files = read(image);
    if let Err(difference) = verify(image, &files, stated().get(image).copied()) {
        panic!("{difference}");
    }
    files
}

/// The files of one image as the directory holds them, each named by its number.
fn read(image: &str) -> Files {
    let entries = fs::read_dir(directory().join(image)).unwrap();
    entries
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            let number = name
                .parse::<u32>()
                .map(|number| (number.to_string(), number));
            let Ok((canonical, number)) = number else {
                panic!("image `{image}` holds `{name}`, which is not a numbered file");
            };
            assert_eq!(canonical, name, "image `{image}` names a file twice");
            (number, decode(&fs::read_to_string(path).unwrap()))
        })
        .collect()
}

/// The digest of an image: CRC-32C, a bit at a time, over each file in the order of its
/// number, as the number, the file's length and its decoded bytes. A file changed, added,
/// removed, renamed, emptied or lengthened changes what is summed. The sum is against an
/// accidental edit, not a deliberate one: it differs for any change within 32 consecutive
/// bits, a changed byte among them, and for any other change but one in 2^32.
pub fn digest(files: &Files) -> u32 {
    let mut sum = !0u32;
    let mut take = |bytes: &[u8]| {
        for byte in bytes {
            sum ^= u32::from(*byte);
            for _ in 0..8 {
                sum = (sum >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(sum & 1));
            }
        }
    };
    for (number, bytes) in files {
        take(&number.to_le_bytes());
        take(&(bytes.len() as u64).to_le_bytes());
        take(bytes);
    }
    !sum
}

/// The digest `digests.txt` states for each image, a line each: the image's name and
/// eight hexadecimal digits. No code writes that file. The images stated are the
/// directories the fixture holds, so an image with no digest fails every load.
pub fn stated() -> BTreeMap<String, u32> {
    let text = fs::read_to_string(directory().join("digests.txt")).unwrap();
    let stated: BTreeMap<String, u32> = text
        .lines()
        .map(|line| {
            let (image, digest) = line.split_once(' ').unwrap();
            assert_eq!(digest.len(), 8, "{line}");
            (image.to_string(), u32::from_str_radix(digest, 16).unwrap())
        })
        .collect();
    assert_eq!(
        stated.len(),
        text.lines().count(),
        "an image is stated twice"
    );
    let mut held = Vec::new();
    for entry in fs::read_dir(directory()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            held.push(entry.file_name().into_string().unwrap());
        }
    }
    held.sort();
    let named: Vec<_> = stated.keys().cloned().collect();
    assert_eq!(held, named, "the fixture's images and its stated digests");
    stated
}

/// Whether `files` are the bytes stated for `image`; a refusal names the image.
pub fn verify(image: &str, files: &Files, stated: Option<u32>) -> Result<(), String> {
    let (found, bytes) = (digest(files), files.values().map(Vec::len).sum::<usize>());
    let held = std::format!(
        "{} files of {bytes} bytes with digest {found:08x}",
        files.len()
    );
    match stated {
        Some(stated) if stated == found => Ok(()),
        Some(stated) => Err(std::format!(
            "image `{image}` is not the bytes format 1 wrote: it holds {held}, and \
             digests.txt states {stated:08x}. Format 1 is frozen: restore the image"
        )),
        None => Err(std::format!(
            "image `{image}` has no digest: it holds {held}. State `{image} {found:08x}` \
             in digests.txt beside the image"
        )),
    }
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
