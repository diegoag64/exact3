use exact_store_faults::{Files, UNIT};
use exact_store_files::{FileLayer, Refusal};

#[test]
fn every_call_can_refuse_at_its_number() {
    type Call = fn(&mut Files) -> Result<(), Refusal>;
    let calls: [Call; 5] = [
        |files| files.len(2).map(|_| ()),
        |files| files.read(2, 0, &mut [0]),
        |files| files.write(2, 0, &[8]),
        |files| files.truncate(2, 0),
        |files| files.flush(2),
    ];
    for (number, call) in calls.into_iter().enumerate() {
        for refusal in [Refusal::NoSpace, Refusal::Host("handle closed".into())] {
            let mut files = Files::default();
            files.create(2).unwrap();
            files.write(2, 0, &[7]).unwrap();
            files.flush(2).unwrap();
            files.fail_at(4, refusal.clone());
            assert_eq!(files.len(2), Ok(1));
            let before = files.crash();
            assert_eq!(call(&mut files), Err(refusal.clone()));
            let after = files.crash();
            if number == 2 && refusal == Refusal::NoSpace {
                assert_eq!(after.resolve("-"), before.resolve("-"));
                assert_eq!(after.resolve("0:1").unwrap()[&2].as_slice(), &[8]);
            } else {
                assert_eq!(after, before);
            }
            assert_eq!(call(&mut files), Ok(()));
        }
    }
}

#[test]
fn no_space_can_leave_a_partial_write() {
    let mut files = Files::default();
    files.create(2).unwrap();
    files.flush(2).unwrap();
    files.fail_at(2, Refusal::NoSpace);
    assert_eq!(
        files.write(2, (UNIT - 1) as u64, &[1, 2]),
        Err(Refusal::NoSpace)
    );
    assert_eq!(files.len(2), Ok(UNIT as u64));
    let mut last = [9, 9];
    assert_eq!(
        files.read(2, (UNIT - 1) as u64, &mut last),
        Err(Refusal::ShortRead)
    );
    assert_eq!(last, [9, 9]);
    assert_eq!(files.read(2, (UNIT - 1) as u64, &mut last[..1]), Ok(()));
    assert_eq!(last, [1, 9]);
    let crash = files.crash();
    let states = crash.states(1, 32, 2);
    assert!(states.exhaustive);
    assert_eq!(states.images.len(), 7);
    assert_eq!(&crash.resolve("0:11").unwrap()[&2][UNIT - 1..], &[1, 2]);
    assert_eq!(crash.resolve("-").unwrap()[&2].len(), 0);
    assert_eq!(crash.resolve("0:10").unwrap()[&2][UNIT - 1], 1);
}

#[test]
fn absolute_units_can_keep_old_bytes_write_new_bytes_or_zero() {
    let mut files = Files::default();
    files.create(2).unwrap();
    files.write(2, 0, &vec![1; UNIT + 1]).unwrap();
    files.flush(2).unwrap();
    files.write(2, (UNIT - 1) as u64, &[2, 3]).unwrap();
    let crash = files.crash();
    let states = crash.states(1, 32, 2);
    assert!(states.exhaustive);
    assert_eq!(states.images.len(), 9);
    for (image, choices) in states.images {
        assert_eq!(crash.resolve(&choices), Some(image));
    }
    let image = crash.resolve("0:02").unwrap();
    assert_eq!(&image[&2][UNIT - 1..], &[1, 0]);
    let image = crash.resolve("0:20").unwrap();
    assert!(image[&2][..UNIT].iter().all(|&byte| byte == 0));
    assert_eq!(image[&2][UNIT], 1);
    let image = crash.resolve("0:11").unwrap();
    assert_eq!(&image[&2][UNIT - 1..], &[2, 3]);
    assert!(crash.resolve("0:11,0:11").is_none());
    assert!(crash.resolve("9:00").is_none());
    assert!(crash.resolve("0:03").is_none());
    assert!(crash.resolve("0:0").is_none());
}

#[test]
fn persisted_operations_can_reorder() {
    let mut files = Files::default();
    files.create(2).unwrap();
    files.write(2, 0, &[1, 2]).unwrap();
    files.flush(2).unwrap();
    files.write(2, 1, &[3]).unwrap();
    files.truncate(2, 1).unwrap();
    let crash = files.crash();
    let states = crash.states(0, 32, 2);
    let write_first = crash.resolve("0:1,1:").unwrap();
    let truncate_first = crash.resolve("1:,0:1").unwrap();
    assert_eq!(write_first[&2].as_slice(), &[1]);
    assert_eq!(truncate_first[&2].as_slice(), &[1, 3]);
    assert!(states.images.contains_key(&write_first));
    assert!(states.images.contains_key(&truncate_first));
}

#[test]
fn existence_and_corruption_are_independent() {
    let mut files = Files::default();
    files.create(2).unwrap();
    files.write(2, 0, &[2]).unwrap();
    files.flush(2).unwrap();
    files.remove(2).unwrap();
    files.create(3).unwrap();
    assert_eq!(files.len(2), Err(Refusal::NotFound));
    assert!(files.create(2).is_err());

    let crash = files.crash();
    let states = crash.states(0, 32, 2);
    assert!(states.exhaustive);
    assert_eq!(states.images.len(), 4);
    assert!(states.images.keys().any(|image| image.is_empty()));
    let corrupt = crash.flipped(2, 0, 1).unwrap();
    assert_eq!(corrupt.resolve("-").unwrap()[&2].as_slice(), &[0]);
    assert_eq!(crash.resolve("-").unwrap()[&2].as_slice(), &[2]);
    assert!(crash.flipped(3, 0, 0).is_none());
    assert!(crash.flipped(2, 0, 8).is_none());
    assert!(crash.flipped(2, u64::MAX, 0).is_none());
    assert_eq!(files.write(3, u64::MAX, &[0]), Err(Refusal::NoSpace));
    assert_eq!(files.truncate(3, u64::MAX), Err(Refusal::NoSpace));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_excess_histories_exceed_the_search_law() {
    const BOUND: usize = 16;
    const SAMPLES: usize = 4;

    let run = |crash: &exact_store_faults::Crash, repeat| {
        let states = crash.states(11, BOUND, SAMPLES);
        let mut replays = states.histories;
        if repeat {
            for (image, path) in &states.images {
                assert_eq!(crash.resolve(path).as_ref(), Some(image));
                replays += 1;
            }
        }
        (states, replays)
    };
    for size in [1, 8] {
        let writes = 3 * size;
        let units = writes;
        let cuts = 2 * size;
        let gaps = size;
        let truncates = size;
        let ceiling = BOUND + SAMPLES + 2 + writes + units + cuts + gaps + 2 * truncates;
        let mut files = Files::default();
        files.create(2).unwrap();
        files.write(2, 0, &vec![7; UNIT * size]).unwrap();
        files.flush(2).unwrap();
        for unit in 0..size {
            let start = (unit * UNIT) as u64;
            files.write(2, start, &[2; 1536]).unwrap();
            files.write(2, start, &[3]).unwrap();
            files.write(2, start, &[4]).unwrap();
            files.truncate(2, start + 1024).unwrap();
        }
        let crash = files.crash();
        let start = std::time::Instant::now();
        let (bounded, replays) = run(&crash, false);
        let elapsed = start.elapsed();
        let (seeded, excess) = run(&crash, true);
        println!(
            "{size} retained units, {writes} writes: {replays} bounded replays, {excess} seeded replays, {elapsed:?} wall"
        );
        assert!(!bounded.exhaustive);
        assert_eq!(replays, ceiling);
        assert!(bounded.images.len() <= replays);
        assert!(excess > ceiling, "{excess} replays must exceed {ceiling}");
        assert_eq!(bounded.images, seeded.images);
    }
}

#[test]
fn sector_prefixes_preserve_the_old_suffix_even_on_refusal() {
    for refused in [false, true] {
        let mut files = Files::default();
        files.create(2).unwrap();
        files.write(2, 0, &vec![1; UNIT]).unwrap();
        files.flush(2).unwrap();
        if refused {
            files.fail_at(3, Refusal::NoSpace);
        }
        assert_eq!(
            files.write(2, 0, &vec![2; UNIT]),
            if refused {
                Err(Refusal::NoSpace)
            } else {
                Ok(())
            }
        );
        let crash = files.crash();
        let states = crash.states(1, 32, 2);
        assert!(states.exhaustive);
        for at in (512..UNIT).step_by(512) {
            let mut expected = vec![1; UNIT];
            expected[..at].fill(2);
            let (image, choices) = states
                .images
                .iter()
                .find(|(image, _)| image[&2].as_slice() == expected)
                .unwrap_or_else(|| panic!("missing {at}-byte prefix, refused={refused}"));
            assert_eq!(crash.resolve(choices).as_ref(), Some(image));
        }
    }
}

#[test]
fn sampled_anchors_keep_a_new_file_and_every_single_write() {
    let mut files = Files::default();
    files.create(2).unwrap();
    for i in 0..33 {
        files.write(2, i, &[1]).unwrap();
    }
    let states = files.crash().states(4, 32, 2);
    assert!(!states.exhaustive);
    assert!(states.images.keys().any(|image| image
        .get(&2)
        .is_some_and(|bytes| bytes.as_slice() == [1; 33])));
    for i in 0..33 {
        let mut expected = vec![0; i + 1];
        expected[i] = 1;
        assert!(states.images.keys().any(|image| image
            .get(&2)
            .is_some_and(|bytes| bytes.as_slice() == expected)));
    }
    assert!(states.images.keys().any(|image| image.is_empty()));
}

#[test]
fn inventory_reports_only_present_files_at_each_reopen() {
    use exact_store_files::FileInventory;

    let mut files = Files::default();
    files.create(2).unwrap();
    files.flush(2).unwrap();
    files.create(3).unwrap();
    files.remove(2).unwrap();
    files.create(7).unwrap();
    files.flush(7).unwrap();
    assert_eq!(files.present(), vec![3, 7]);
    let states = files.crash().states(0, 64, 0);
    let mut inventories = Vec::new();
    for (image, _) in states.images {
        let inventory: Vec<_> = image.keys().copied().collect();
        assert_eq!(Files::from_image(image).present(), inventory);
        inventories.push(inventory);
    }
    assert!(inventories.contains(&vec![2, 7]));
    assert!(inventories.contains(&vec![3, 7]));
    assert!(inventories.iter().all(|files| files.contains(&7)));
}

#[test]
fn sampled_histories_tear_each_unit_and_move_truncate_first() {
    let mut files = Files::default();
    files.create(2).unwrap();
    files.write(2, 0, &vec![1; UNIT * 2]).unwrap();
    files.flush(2).unwrap();
    files.write(2, (UNIT - 768) as u64, &vec![2; 1536]).unwrap();
    files.truncate(2, (UNIT - 1024) as u64).unwrap();
    let crash = files.crash();
    let states = crash.states(17, 0, 0);
    for choices in ["0:20", "0:02", "0:30", "0:13", "1:", "1:,0:11"] {
        let image = crash.resolve(choices).unwrap();
        assert!(states.images.contains_key(&image), "missing {choices}");
    }
}

#[test]
fn sampled_refused_write_can_persist_whole_or_skip_a_sector() {
    for refused in [true, false] {
        let mut files = Files::default();
        files.create(2).unwrap();
        files.write(2, 0, &[1; 1536]).unwrap();
        files.flush(2).unwrap();
        if refused {
            files.fail_at(3, Refusal::NoSpace);
        }
        assert_eq!(
            files.write(2, 0, &[2; 1536]),
            if refused {
                Err(Refusal::NoSpace)
            } else {
                Ok(())
            }
        );
        let crash = files.crash();
        let states = crash.states(17, 0, 0);
        let mut gap = [2; 1536];
        gap[512..1024].fill(1);
        for expected in [[2; 1536], gap] {
            let (image, choices) = states
                .images
                .iter()
                .find(|(image, _)| image[&2].as_slice() == expected)
                .unwrap_or_else(|| {
                    panic!(
                        "missing {}/{}/{} after refused={refused}",
                        expected[0], expected[512], expected[1024]
                    )
                });
            assert_eq!(crash.resolve(choices).as_ref(), Some(image));
        }
    }
}
