//! A plain call over dense slices beside one over sparse ones (LLP 1172.026.004 §5): an
//! instrument, not a check. A slice is cut by bytes, so a call's work is by its entries:
//! 32 KiB of index entries of 41 bytes are 792, and of row records of 264 bytes 124. Read
//! with `cargo test --release -p exact-store-web call_parts_by_density -- --ignored
//! --nocapture`.
//!
//! Two histories of each shape: one with the file layer's spans alone, which are a few a
//! call and give a call's time outside its file calls, and one with the parts' spans. A
//! span costs more than an entry's work, so what a call does an entry is counted and not
//! clocked: the pairs of keys it puts in order and the bytes it sums, each beside what
//! one costs here when it is timed alone, as an entry decoded, an entry encoded and a
//! byte copied are. What the counts leave is the cursors' steps, the blocks' vectors, the
//! charges and the index.
use super::*;
use crate::format::{checksum_by, decode_entry, encode_entry, Wide};

/// A row record: 218 bytes under a 40-byte key. An index entry: a 35-byte key alone.
const SHAPES: [(&str, Shape); 2] = [
    (
        "sparse",
        Shape {
            key: 40,
            value: 218,
        },
    ),
    ("dense", Shape { key: 35, value: 0 }),
];

/// A kind's calls of one shape, at the median: the entries of a call, its nanoseconds
/// outside its file calls, the pairs it ordered and the bytes it summed; and the
/// nanoseconds of its blocks' checksums and of its blocks' reads, which are spans a block.
struct Read {
    entries: f64,
    outside: f64,
    ordered: f64,
    summed: f64,
    checksum: f64,
    load: f64,
}

fn read(shape: Shape) -> [Option<Read>; 4] {
    let (files, _) = history(Some(Grain::Files), shape);
    let (parts, _) = history(Some(Grain::Parts), shape);
    std::array::from_fn(|kind| {
        let count = files[kind].len().min(parts[kind].len()).min(CALLS);
        if count < 50 {
            return None;
        }
        let (files, parts) = (&files[kind][..count], &parts[kind][..count]);
        let median = |calls: &[Call], field: &dyn Fn(&Call) -> u64| {
            sorted(calls, field)[calls.len() / 2] as f64
        };
        Some(Read {
            entries: median(parts, &|call| call.counts[Part::Blocks as usize]),
            outside: median(files, &|call| call.whole - call.parts[Part::Files as usize]),
            ordered: median(files, &|call| call.ordered),
            summed: median(files, &|call| call.summed),
            checksum: median(parts, &|call| call.parts[Part::Checksum as usize]),
            load: median(parts, &|call| call.parts[Part::Load as usize]),
        })
    })
}

/// What each unit of a call's work costs here, timed alone over 4,096 entries of the
/// shape, in nanoseconds: a pair of keys put in order, a key summed for its filter, an
/// entry decoded from a block, an entry encoded into one, a KiB copied, and a span of
/// this instrument that reads no clock, of which a call makes four an entry.
fn units(shape: Shape) -> [f64; 6] {
    let keys: Vec<Vec<u8>> = (0..4_096)
        .map(|row| key_bytes(row)[..shape.key].to_vec())
        .collect();
    let timed = |work: &mut dyn FnMut() -> u64, each: usize| {
        let (start, mut sink) = (Instant::now(), 0);
        (0..200).for_each(|_| sink += work());
        std::hint::black_box(sink);
        start.elapsed().as_nanos() as f64 / (200 * each) as f64
    };
    let wide = Wide::new();
    let pairs = || {
        keys.windows(2)
            .map(|pair| crate::run::order(&pair[0], &pair[1]) as u64)
    };
    let order = timed(&mut || pairs().sum(), keys.len() - 1);
    let sums = || {
        keys.iter()
            .map(|key| u64::from(checksum_by(Some(&wide), key)))
    };
    let sum = timed(&mut || sums().sum(), keys.len());
    let (value, mut block) = (vec![1; shape.value], Vec::new());
    let encode = timed(
        &mut || {
            block.clear();
            (keys.iter()).for_each(|key| encode_entry(&mut block, key, Some(&value)));
            block.len() as u64
        },
        keys.len(),
    );
    let decode = timed(
        &mut || {
            let (mut left, mut found) = (&block[..], 0);
            while let Some((key, _)) = decode_entry(&mut left) {
                found += key.len() as u64;
            }
            found
        },
        keys.len(),
    );
    let copy = timed(
        &mut || std::hint::black_box(block.clone()).len() as u64,
        block.len() / 1_024,
    );
    let idle = timed(&mut || u64::from(span(Part::Blocks).0.is_some()), 1);
    compares();
    taken();
    [order, sum, decode, encode, copy, idle]
}

#[test]
#[ignore = "an instrument: a plain maintenance call over dense slices beside sparse ones, natively"]
fn call_parts_by_density() {
    let reads = SHAPES.map(|(_, shape)| read(shape));
    println!("native, one plain call of maintenance by the density of its slice, at the median");
    for (name, shape) in SHAPES {
        let [order, sum, decode, encode, copy, idle] = units(shape);
        println!(
            "{name}, entries of {} B, each unit timed alone: a pair of keys in order {order:.1} ns, a key \
             summed {sum:.1}, an entry decoded {decode:.1}, an entry encoded {encode:.1}, a KiB copied {copy:.1}, a span that reads no clock {idle:.1}",
            6 + shape.key + shape.value
        );
    }
    println!(
        "| job | slice | entries a call | outside its file calls, µs | ns an entry | pairs ordered an entry | \
         B summed an entry | the blocks' checksums, ns an entry | the blocks' reads, ns an entry |"
    );
    for kind in 0..4 {
        for ((name, _), read) in SHAPES.iter().zip(&reads) {
            let Some(read) = &read[kind] else { continue };
            println!(
                "| {} | {name} | {:.0} | {:.1} | {:.0} | {:.2} | {:.0} | {:.0} | {:.0} |",
                KINDS[kind],
                read.entries,
                read.outside / 1_000.0,
                read.outside / read.entries,
                read.ordered / read.entries,
                read.summed / read.entries,
                read.checksum / read.entries,
                read.load / read.entries,
            );
        }
        if let [Some(sparse), Some(dense)] = [&reads[0][kind], &reads[1][kind]] {
            println!(
                "| {} | dense over sparse | {:.2} | {:.2} | | | | | |",
                KINDS[kind],
                dense.entries / sparse.entries,
                dense.outside / sparse.outside,
            );
        }
    }
}
