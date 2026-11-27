use super::*;
use crate::ranges::LEGACY;
use std::collections::BTreeSet;

fn stored() -> [String; 2] {
    [Set::Development, Set::HeldOut].map(|set| fs::read_to_string(path(LEGACY, set)).unwrap())
}

/// Replaces the first occurrence of `from` in the body and restamps both
/// headers, so only the replacement can be refused.
fn restamped(files: &[String; 2], set: usize, from: &str, to: &str) -> [String; 2] {
    let mut bodies = files
        .clone()
        .map(|file| split_header(&file).unwrap().1.to_owned());
    bodies[set] = bodies[set].replacen(from, to, 1);
    let identity = generation(&bodies[0], &bodies[1]);
    [
        format!(
            "{}\n{}",
            header(LEGACY, Set::Development, &identity),
            bodies[0]
        ),
        format!("{}\n{}", header(LEGACY, Set::HeldOut, &identity), bodies[1]),
    ]
}

#[test]
fn seeded_capture_rejects_a_mixed_pair_a_changed_document_and_bad_rows() {
    let files = stored();
    parse_both(LEGACY, &files[0], &files[1]).unwrap();
    // A held-out file from another generation.
    let first = files[1]
        .lines()
        .nth(1)
        .unwrap()
        .rsplit('\t')
        .next()
        .unwrap();
    let other = restamped(&files, 1, first, &"f".repeat(32));
    let mixed = parse_both(LEGACY, &files[0], &other[1]);
    assert!(mixed.unwrap_err().contains("not of generation"));
    // The writers would now produce another document for seed 0.
    let digest = document_digest(LEGACY, &generate(0));
    let changed = restamped(&files, 0, &digest, &"0".repeat(32));
    let error = parse_both(LEGACY, &changed[0], &changed[1]).unwrap_err();
    assert!(
        error.contains("seed 0: the writers now produce another document"),
        "{error}"
    );
    // A missing extent, a negative extent and a wrong first seed.
    for (from, to, message) in [
        (",", "x", "invalid frame integer"),
        ("0\t", "1\t", "expected seed 0"),
    ] {
        let bad = restamped(&files, 0, from, to);
        let error = parse_both(LEGACY, &bad[0], &bad[1]).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
    assert!(parse_frames(7, ["0,0,0,0,1"].into_iter())
        .unwrap_err()
        .contains("two extents"));
    assert!(parse_frames(7, ["0,0,0,0,-1,0"].into_iter())
        .unwrap_err()
        .contains("scroll extent"));
}

#[test]
fn held_out_store_holds_no_frame() {
    let held_out = &stored()[1];
    for line in held_out.lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "{line}");
        assert!(fields[1..]
            .iter()
            .all(|f| f.len() == 32 && !f.contains(',')));
    }
}

#[test]
fn recapture_sample_rotates_through_every_seed_and_is_reproducible() {
    for &corpus in CORPORA {
        for set in Set::BOTH {
            let mut seen = BTreeSet::new();
            for rotation in 0..ROTATIONS {
                let seeds = sample(corpus, set, rotation);
                assert_eq!(seeds, sample(corpus, set, rotation + ROTATIONS));
                for family in corpus.families() {
                    let n = seeds
                        .iter()
                        .filter(|&&s| Family::for_seed(s) == *family)
                        .count();
                    assert_eq!(n, SAMPLE_PER_FAMILY as usize, "rotation {rotation}");
                }
                assert!(seeds.iter().all(|s| corpus.seeds(set).contains(s)));
                seen.extend(seeds);
            }
            assert_eq!(seen.len() as u64, corpus.len());
        }
    }
}

#[test]
fn seeded_recapture_refuses_one_unit_of_drift_and_keeps_held_out_counts() {
    let actual = vec![Some(Frame::new([0, 0, 640, 640], [10, 10], None))];
    let mut stored = actual.clone();
    stored[0].as_mut().unwrap().rect[2] += 1;
    assert_eq!(
        sample_drift(
            LEGACY,
            Set::Development,
            &[(0, Expected::Frames(stored.clone()))],
            vec![(0, actual.clone())]
        ),
        ["development seed 0: 0 width 641 640"],
    );
    let digest = Expected::Digest(frames_digest(LEGACY, "", &stored));
    assert_eq!(
        sample_drift(
            LEGACY,
            Set::HeldOut,
            &[(3000, digest)],
            vec![(3000, actual.clone())]
        ),
        ["held-out block: 1 sampled captures drifted"],
    );
    let same = Expected::Digest(frames_digest(LEGACY, "", &actual));
    assert!(sample_drift(LEGACY, Set::HeldOut, &[(3000, same)], vec![(3000, actual)]).is_empty());
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_recaptures_the_rotation_sample() {
    let count = CORPORA.iter().map(|c| c.families().len()).sum::<usize>();
    assert_eq!(
        validate_sample(rotation().unwrap()).unwrap(),
        2 * SAMPLE_PER_FAMILY as usize * count
    );
}

#[test]
fn seeded_added_family_held_out_rows_are_a_seed_and_two_hex_digests() {
    for &corpus in CORPORA.iter().filter(|c| c.current()) {
        let files = [Set::Development, Set::HeldOut]
            .map(|set| fs::read_to_string(path(corpus, set)).unwrap());
        parse_both(corpus, &files[0], &files[1]).unwrap();
        for line in files[1].lines().skip(1) {
            let fields: Vec<_> = line.split('\t').collect();
            assert_eq!(fields.len(), 3, "{corpus}: {line}");
            assert!(
                fields[0].parse::<u64>().is_ok() && fields[1..].iter().all(|f| is_digest(f)),
                "{line}"
            );
        }
        // A frame of 32 bytes in place of the digest, and an uppercase
        // digest, each restamped so only the row can be refused.
        let first = files[1]
            .lines()
            .nth(1)
            .unwrap()
            .rsplit('\t')
            .next()
            .unwrap()
            .to_owned();
        for bad in [
            "0,0,6400,1024,100,16,0,0,64,64,1".to_owned(),
            first.to_uppercase(),
        ] {
            assert_eq!(bad.len(), 32);
            let mut bodies = files
                .clone()
                .map(|file| split_header(&file).unwrap().1.to_owned());
            bodies[1] = bodies[1].replacen(&first, &bad, 1);
            let identity = generation(&bodies[0], &bodies[1]);
            let error = parse_both(
                corpus,
                &format!(
                    "{}\n{}",
                    header(corpus, Set::Development, &identity),
                    bodies[0]
                ),
                &format!("{}\n{}", header(corpus, Set::HeldOut, &identity), bodies[1]),
            )
            .unwrap_err();
            assert!(
                error.contains("32 lowercase hexadecimal digits"),
                "{corpus}: {error}"
            );
        }
    }
}

#[test]
fn no_scored_held_out_row_is_recoverable_from_development_frames() {
    for &corpus in CORPORA.iter().filter(|c| c.current()) {
        let stored = load_both(corpus).unwrap();
        let recoverable = crate::ledger::recoverable(corpus, &stored);
        println!(
            "{corpus}: {} held-out rows recoverable and not scored",
            recoverable.len()
        );
        // A held-out row whose frames are a development capture's is found.
        let mut seeded = stored.clone();
        let (seed, _) = seeded[1][0].clone();
        let Expected::Frames(frames) = seeded[0][0].1.clone() else {
            panic!()
        };
        let document = generate(seed);
        if frames.len() == document.count() {
            let key = document_digest(corpus, &document);
            seeded[1][0].1 = Expected::Digest(frames_digest(corpus, &key, &frames));
            assert!(crate::ledger::recoverable(corpus, &seeded).contains(&seed));
        }
    }
}
