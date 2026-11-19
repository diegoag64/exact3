use super::*;
use crate::format::{checksum, header};

fn checked(bytes: &mut Vec<u8>) {
    bytes.extend(checksum(&[bytes]).to_le_bytes());
}

fn image_with_run() -> exact_store_faults::Image {
    let mut files = Files::default();
    for number in [0, 1, 2, 3] {
        files.create(number).unwrap();
    }
    log::initialize(&mut files, 2, 1, 1).unwrap();
    let mut run = header(3);
    let mut block = vec![1, 0, 1, 0, 0, 0, 7, 42];
    checked(&mut block);
    run.extend(&block);
    let index_at = run.len() as u64;
    let mut index = 1u16.to_le_bytes().to_vec();
    index.extend(16u64.to_le_bytes());
    index.extend((block.len() as u32).to_le_bytes());
    index.push(7);
    checked(&mut index);
    run.extend(&index);
    let mut footer = index_at.to_le_bytes().to_vec();
    footer.extend((index.len() as u32).to_le_bytes());
    footer.extend(1u64.to_le_bytes());
    footer.extend(1u64.to_le_bytes());
    checked(&mut footer);
    run.extend(&footer);
    files.write(3, 0, &run).unwrap();
    files.flush(3).unwrap();

    let mut manifest = header(1);
    manifest.extend(1u64.to_le_bytes());
    manifest.extend(1u64.to_le_bytes());
    manifest.extend(4u32.to_le_bytes());
    manifest.extend(3u32.to_le_bytes());
    manifest.extend((run.len() as u64).to_le_bytes());
    manifest.extend(&footer[28..]);
    manifest.extend(1u32.to_le_bytes());
    manifest.extend(2u32.to_le_bytes());
    manifest.extend(2u64.to_le_bytes());
    checked(&mut manifest);
    manifest.resize(132, 0);
    files.write(0, 0, &manifest).unwrap();
    files.flush(0).unwrap();
    files.crash().resolve("-").unwrap()
}

#[test]
fn opens_a_run_from_the_format_and_checks_each_region() {
    let image = image_with_run();
    let dir = Path::new("");
    let directory = Driver::new(TestHost::with_disk(Files::from_image(image.clone())));
    let store = directory.open(dir, 1).unwrap();
    assert_eq!(store.get(&[7]), Ok(Some(vec![42])));
    assert_eq!(store.get(&[8]), Ok(None));

    for offset in 0..image[&3].len() as u64 {
        let disk = Files::from_image(image.clone());
        let damaged = disk.crash().flipped(3, offset, 0).unwrap();
        let host = TestHost::with_disk(Files::from_image(damaged.resolve("-").unwrap()));
        let directory = Driver::new(host);
        let found = directory.open(dir, 1).and_then(|store| store.get(&[7]));
        assert!(
            matches!(found, Err(Refusal::CannotRecover(_))),
            "byte {offset}: {found:?}"
        );
    }
}

#[test]
fn run_writer_matches_the_format() {
    let mut block = crate::run::BlockBuilder::default();
    assert!(block.fits(&[7], &[42]));
    block.push(&[7], &[42]);
    let mut bytes = header(3);
    let mut index = Vec::new();
    let (data, block) = block.finish(16);
    bytes.extend(data);
    block.encode(&mut index);
    let offset = bytes.len() as u64;
    crate::run::append_checksum(&mut index);
    bytes.extend(&index);
    bytes.extend(crate::run::footer(offset, index.len() as u32, 1, 0, 1).0);
    assert_eq!(bytes, *image_with_run()[&3]);
}

fn read_flipped_value(defect: Defect) -> Result<Option<Value>, Refusal> {
    let disk = Files::from_image(image_with_run());
    let damaged = disk.crash().flipped(3, 23, 0).unwrap();
    let host = TestHost::with_disk(Files::from_image(damaged.resolve("-").unwrap()));
    directory(host, defect)
        .open(Path::new(""), 1)
        .unwrap()
        .get(&[7])
}

#[test]
fn seeded_unchecked_run_block() {
    let check = |defect| match read_flipped_value(defect) {
        Err(Refusal::CannotRecover(_)) => Ok(()),
        Ok(Some(value)) if value == [43] => Err("run returned an altered value"),
        other => panic!("unexpected result: {other:?}"),
    };
    assert_eq!(check(Defect::None), Ok(()));
    assert_eq!(
        check(Defect::UncheckedRunBlock),
        Err("run returned an altered value")
    );
}
