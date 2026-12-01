use super::{churn::Volume, parts, run_law, *};
use exact_store_api::{Bound, Range};
use std::time::Instant;

#[test]
fn portable_crc_matches_the_format_table() {
    let wide = format::Wide::new();
    let selected = format::Wide::for_reads();
    let mut data = vec![0; 4096 + 16];
    let mut state = 1_u32;
    for byte in &mut data {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *byte = state as u8;
    }
    for at in 0..16 {
        for len in (0..=128).chain([255, 256, 257, 1023, 1024, 1025, 4095, 4096]) {
            let bytes = &data[at..at + len];
            let expected = format::checksum(&[bytes]);
            assert_eq!(format::checksum_by(Some(&selected), bytes), expected);
            assert_eq!(
                format::checksum_by(Some(&wide), bytes),
                expected,
                "{at}/{len}"
            );
        }
    }
    for bytes in [&[][..], b"123456789", &[0; 4096], &[255; 4096]] {
        assert_eq!(
            format::checksum_by(Some(&wide), bytes),
            format::checksum(&[bytes])
        );
    }
    assert_eq!(format::checksum_by(Some(&wide), b"123456789"), 0xe306_9283);
}

fn law(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let volume = Volume::new();
    let dir = Path::new("");
    let options = Options {
        freeze_bytes: 1,
        ..one_run()
    };
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(dir, 1).unwrap();
    store
        .commit(&run_law::batch(0..rows, 41), Durability::Strict)
        .unwrap();
    run_law::Slices::default().drain(&volume, &mut store)?;
    store.defect = defect;
    let first = run_law::key_bytes(rows / 2);
    let next = run_law::key_bytes(rows / 2 + 1);
    for operation in ["get", "gather", "forward", "reverse"] {
        parts::taken();
        let start = Instant::now();
        match operation {
            "get" => assert_eq!(store.get(&first), Ok(Some(vec![41; 300]))),
            "gather" => assert_eq!(
                store.get_many(&[&next, &first]),
                Ok(vec![Some(vec![41; 300]); 2])
            ),
            _ => {
                let mut count = 0;
                store
                    .range(
                        Range {
                            lo: Bound::Included(&first),
                            hi: Bound::Included(&next),
                            limit: 2,
                            reverse: operation == "reverse",
                        },
                        &mut |_, value| {
                            assert_eq!(value, &[41; 300]);
                            count += 1;
                            true
                        },
                    )
                    .unwrap();
                assert_eq!(count, 2);
            }
        }
        let [scalar, wide] = parts::taken();
        println!(
            "{rows} rows, {operation}: {scalar} scalar B, {wide} wide B, {:?}",
            start.elapsed()
        );
        // The block has eleven 346-byte entries, including their headers. The key
        // filters may cost a scalar checksum per entry and up to two for the request.
        if scalar > (wide / 4) || !(3_806..=3 * 4_096).contains(&wide) {
            return Err("read checksummed a block a byte at a time");
        }
    }
    Ok(())
}

#[test]
fn read_checksum_work_is_wide() {
    for rows in [128, 1024] {
        law(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_byte_at_a_time_read_exceeds_the_checksum_law() {
    for rows in [128, 1024] {
        assert_eq!(
            law(rows, Defect::ReadByteAtATime),
            Err("read checksummed a block a byte at a time")
        );
    }
}

#[cfg(all(
    unix,
    feature = "observe",
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
#[test]
fn writing_log_record_spans_uses_the_processor_checksum() {
    let instructions = matches!(format::Wide::for_reads(), format::Wide::Instructions(_));
    let bytes: Vec<u8> = (0..4096u32).map(|i| (i ^ (i >> 3)) as u8).collect();
    for length in [512, 4096] {
        let prefix = b"previous span";
        let record = &bytes[..length];
        let mut scalar = format::Checksum::default();
        scalar.update(prefix);
        scalar.update(record);
        crate::native::runs::take_read_work();

        let mut encoded = Vec::new();
        let mut sum = format::Checksum::default();
        sum.extend(&mut encoded, prefix);
        sum.extend(&mut encoded, record);
        assert_eq!(encoded, [prefix.as_slice(), record].concat());
        assert_eq!(sum.finish(), scalar.finish());
        let (_, work) = crate::native::runs::take_read_work();
        if instructions {
            assert_eq!(work[2], length, "record bytes using CRC instructions");
            assert_eq!(work[0], prefix.len(), "record bytes using the byte table");
        }
    }
}
