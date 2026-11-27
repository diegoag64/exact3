use super::*;
use std::collections::BTreeSet;

fn stored() -> [String; 2] {
    [Set::Development, Set::HeldOut].map(|set| fs::read_to_string(path(set)).unwrap())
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
        format!("{}\n{}", header(Set::Development, &identity), bodies[0]),
        format!("{}\n{}", header(Set::HeldOut, &identity), bodies[1]),
    ]
}

#[test]
fn seeded_capture_rejects_a_mixed_pair_a_changed_document_and_bad_rows() {
    let files = stored();
    parse_both(&files[0], &files[1]).unwrap();
    // A held-out file from another generation.
    let first = files[1]
        .lines()
        .nth(1)
        .unwrap()
        .rsplit('\t')
        .next()
        .unwrap();
    let other = restamped(&files, 1, first, &"f".repeat(32));
    let mixed = parse_both(&files[0], &other[1]);
    assert!(mixed.unwrap_err().contains("not of generation"));
    // The writers would now produce another document for seed 0.
    let digest = document_digest(&generate(0));
    let changed = restamped(&files, 0, &digest, &"0".repeat(32));
    let error = parse_both(&changed[0], &changed[1]).unwrap_err();
    assert!(
        error.contains("seed 0: the writers now produce another document"),
        "{error}"
    );
    // A missing extent, a negative extent and a wrong first seed.
    for (from, to, message) in [
        (",", ";", "invalid frame integer"),
        ("0\t", "1\t", "expected seed 0"),
    ] {
        let bad = restamped(&files, 0, from, to);
        let error = parse_both(&bad[0], &bad[1]).unwrap_err();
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
    for set in [Set::Development, Set::HeldOut] {
        let mut seen = BTreeSet::new();
        for rotation in 0..32 {
            let seeds = sample(set, rotation);
            assert_eq!(seeds, sample(set, rotation + 32));
            for family in Family::ALL {
                let n = seeds
                    .iter()
                    .filter(|&&s| Family::for_seed(s) == family)
                    .count();
                assert_eq!(n, 16, "rotation {rotation}");
            }
            assert!(seeds.iter().all(|s| set.seeds().contains(s)));
            seen.extend(seeds);
        }
        assert_eq!(seen.len(), 3000);
    }
}

#[test]
fn seeded_recapture_refuses_one_unit_of_drift_and_keeps_held_out_counts() {
    let actual = vec![Some(Frame {
        rect: [0, 0, 640, 640],
        scroll: [10, 10],
    })];
    let mut stored = actual.clone();
    stored[0].as_mut().unwrap().rect[2] += 1;
    assert_eq!(
        sample_drift(
            Set::Development,
            &[(0, Expected::Frames(stored.clone()))],
            vec![(0, actual.clone())]
        ),
        ["development seed 0: 0 width 641 640"],
    );
    let digest = Expected::Digest(frames_digest(&stored));
    assert_eq!(
        sample_drift(
            Set::HeldOut,
            &[(3000, digest)],
            vec![(3000, actual.clone())]
        ),
        ["held-out block: 1 sampled captures drifted"],
    );
    let same = Expected::Digest(frames_digest(&actual));
    assert!(sample_drift(Set::HeldOut, &[(3000, same)], vec![(3000, actual)]).is_empty());
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_recaptures_the_rotation_sample() {
    assert_eq!(validate_sample(rotation().unwrap()).unwrap(), 192);
}
