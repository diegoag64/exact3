//! The acceptance check: every stated case read by the reader, and readers wrong in
//! one way that the same cases refuse.

use std::{format, string::String, vec::Vec};

use crate::cases_tests::{
    cannot, case, cases, fill, holds, reference, rows, store, unclaimed, STRIDE,
};
use crate::list_cases_tests::over;
use crate::writer_tests::{crc, header, Files};
use crate::{read, read_seeded, Outcome, Rule, Seed, Store};

/// An outcome without its rows' bytes.
fn brief(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Store(s) => format!(
            "a store of {} rows ({} bytes, checksum {:08x}), epoch {}, last commit {}, runs {:?}, logs {:?}, reserved {:?}, debris {:?}",
            s.rows.len(),
            s.rows.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>(),
            crc(&s.rows.concat_pairs()),
            s.epoch,
            s.last_commit,
            s.runs,
            s.logs,
            s.reserved,
            s.debris
        ),
        other => format!("{other:?}"),
    }
}

trait ConcatPairs {
    fn concat_pairs(&self) -> Vec<u8>;
}

impl ConcatPairs for Vec<(Vec<u8>, Vec<u8>)> {
    fn concat_pairs(&self) -> Vec<u8> {
        self.iter()
            .flat_map(|(k, v)| [k.as_slice(), v.as_slice()].concat())
            .collect()
    }
}

/// The names of the cases a reader gets wrong, each with what it answered.
fn failures(read: &dyn Fn(&Files) -> Outcome) -> Vec<(&'static str, String)> {
    cases()
        .iter()
        .filter_map(|case| {
            let got = read(&case.files());
            (got != case.want).then(|| {
                let line = format!(
                    "{}: got {}, want {}",
                    case.name,
                    brief(&got),
                    brief(&case.want)
                );
                (case.name.as_str(), line)
            })
        })
        .collect()
}

#[test]
fn the_reader_gives_every_case_the_outcome_the_text_gives_it() {
    let failed: Vec<String> = failures(&read).into_iter().map(|(_, line)| line).collect();
    assert!(
        failed.is_empty(),
        "{} of {} cases:\n{}",
        failed.len(),
        cases().len(),
        failed.join("\n")
    );
}

#[test]
fn the_cases_reach_every_outcome_and_rule() {
    let wants: Vec<String> = cases().iter().map(|c| brief(&c.want)).collect();
    for rule in [
        Rule::NoManifest,
        Rule::Manifest,
        Rule::Missing,
        Rule::Header,
        Rule::FirstUnit,
        Rule::LostFlushed,
        Rule::Sequence,
        Rule::RunFooter,
        Rule::RunIndex,
        Rule::RunBlock,
    ] {
        assert!(
            wants.contains(&brief(&cannot(rule))),
            "no case expects {rule:?}"
        );
    }
    for kind in ["New", "NotAByteStore", "Unsupported", "a store of"] {
        assert!(
            wants.iter().any(|w| w.starts_with(kind)),
            "no case expects {kind}"
        );
    }
    assert!(cases().len() >= 500, "{} cases", cases().len());
    std::println!("{} cases", cases().len());
}

#[test]
fn the_writer_checksum_is_crc_32c() {
    // RFC 3720 appendix B.4, each result as the little-endian number of its four bytes.
    assert_eq!(crc(&[0; 32]), 0x8A91_36AA);
    assert_eq!(crc(&[0xFF; 32]), 0x62A8_AB43);
    assert_eq!(crc(&(0..32).collect::<Vec<u8>>()), 0x46DD_794E);
    assert_eq!(crc(&(0..32).rev().collect::<Vec<u8>>()), 0x113F_DB5C);
    assert_eq!(crc(b"123456789"), 0xE306_9283);
    assert_eq!(header(1, 0).len(), 16);
}

/// The cases a seeded reader gets wrong, after checking that the sound reader gets
/// `control` right and the seeded one answers `named` with exactly `wrong`.
fn refuses(seed: Seed, named: &str, wrong: Outcome, control: &str) -> Vec<&'static str> {
    let failed: Vec<_> = failures(&|files| read_seeded(files, seed))
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(read(&case(named).files()), case(named).want, "{named}");
    assert_ne!(wrong, case(named).want, "{named}");
    assert_eq!(
        brief(&read_seeded(&case(named).files(), seed)),
        brief(&wrong),
        "{named}"
    );
    assert!(failed.contains(&named), "{seed:?} passes {named}");
    assert!(!failed.contains(&control), "{seed:?} fails {control}");
    failed
}

#[test]
fn seeded_reader_that_answers_new_store_fails_every_other_case() {
    let failed = failures(&|_| Outcome::New);
    let others = cases().iter().filter(|c| c.want != Outcome::New).count();
    assert_eq!(failed.len(), others);
    assert!(others + 5 == cases().len(), "{others} of {}", cases().len());
}

#[test]
fn seeded_reader_that_skips_a_block_checksum_returns_a_damaged_value() {
    let (_, run, ..) = reference();
    // The second entry of the first block: six bytes of lengths, a key of three and
    // a value of 200, after an entry of the same size. This offset is in its value.
    let at = run.blocks[0].start + STRIDE;
    let value = at - (run.blocks[0].start + 209 + 9);
    let Outcome::Store(mut damaged) = case("the reference store").want.clone() else {
        panic!("the reference is a store")
    };
    let row = damaged.rows.iter_mut().find(|(key, _)| key == b"k01");
    row.unwrap().1[value] ^= 1 << (at % 8);
    let failed = refuses(
        Seed::SkipsBlockChecksum,
        &format!("a flipped bit in a run block at 3:{at}"),
        Outcome::Store(damaged),
        "one strict commit",
    );
    let other = failed
        .iter()
        .find(|name| !name.starts_with("a flipped bit in a run block"));
    assert_eq!(other, None);
}

#[test]
fn seeded_reader_that_skips_a_page_checksum_opens_a_run_with_a_damaged_page() {
    // The last offset flipped in the first leaf page of the run of depth 3 is the last
    // byte of the page, which is in its checksum.
    let flipped =
        |case: &&crate::cases_tests::Case| case.name.starts_with("a flipped bit in page 0 of");
    let named = cases().iter().filter(flipped).last();
    let failed = refuses(
        Seed::SkipsPageChecksum,
        &named.unwrap().name,
        case("a run of depth 3").want.clone(),
        "a run of depth 3",
    );
    let other = failed.iter().find(|name| {
        !name.starts_with("a flipped bit in page")
            && !name.starts_with("a flipped bit in the run's index")
    });
    assert_eq!(other, None);
}

#[test]
fn seeded_reader_that_reads_through_a_continuation_loses_the_record() {
    let failed = refuses(
        Seed::ReadsThroughContinuations,
        "a record crossing a unit",
        cannot(Rule::LostFlushed),
        "one strict commit",
    );
    assert!(failed.contains(&"a record crossing three units"));
}

#[test]
fn seeded_reader_that_accepts_a_nonzero_continuation_applies_the_record() {
    let mut want = store(&[], 1);
    want.rows.push((b"a".to_vec(), fill(5000, 1)));
    let failed = refuses(
        Seed::AcceptsNonzeroContinuations,
        "a checksummed record with a nonzero continuation is refused",
        Outcome::Store(want),
        "a record crossing a unit",
    );
    assert!(failed
        .iter()
        .all(|name| name.contains("continuation") || name.contains("record at")));
}

#[test]
fn seeded_reader_that_takes_the_lower_generation_opens_the_reservation() {
    let reservation = Store {
        rows: rows(&[("a", "1"), ("b", "2")]),
        last_commit: 1,
        ..unclaimed(2)
    };
    refuses(
        Seed::TakesLowerGeneration,
        "one strict commit",
        Outcome::Store(reservation),
        "the valid manifest in slot 1 beside no file",
    );
}

#[test]
fn seeded_reader_that_ignores_the_predecessor_checksum_applies_the_record() {
    let failed = refuses(
        Seed::AcceptsWrongPredecessor,
        "a record whose predecessor checksum is wrong is refused",
        holds(&[("a", "1"), ("b", "2")], 2),
        "a record whose number is not the next is refused",
    );
    assert_eq!(failed.len(), 1, "{failed:?}");
}

/// The list of two runs that the seeds of a list are shown on: the older holds `a` to
/// `d`, and the newer deletes `b` and `f`, replaces `c` and puts an empty `e`.
const TWO_RUNS: &str = "a list of two runs: a delete hides an older put beside an empty value";

/// Six runs, the most a list holds: each key's newest entry is in a different run.
const SIX_RUNS: &str = "a list of six runs: the newest entry of each key wins through all six";

#[test]
fn seeded_reader_that_ignores_a_delete_in_a_run_shows_the_entry_it_hides() {
    let shown = [("a", "1"), ("b", "2"), ("c", "5"), ("d", "4"), ("e", "")];
    let failed = refuses(
        Seed::IgnoresRunDeletes,
        TWO_RUNS,
        over(&shown, 9, &[4, 3], &[8]),
        "a delete in a log hides a run's value",
    );
    // A log's put over the deleted key hides the difference, and a list with no delete
    // has none.
    assert!(!failed.contains(&"a list of three runs in order"));
    assert!(failed.contains(&"a list of four runs with deletes at every level but the oldest"));
    assert!(failed.contains(&SIX_RUNS));
    assert_eq!(failed.len(), 10, "{failed:?}");
    assert!(failed.iter().all(|name| name.starts_with("a list of")));
}

#[test]
fn seeded_reader_that_lets_the_oldest_run_win_answers_the_older_value() {
    let older = [("a", "1"), ("b", "2"), ("c", "3"), ("d", "4"), ("e", "")];
    let failed = refuses(
        Seed::OldestRunWins,
        TWO_RUNS,
        over(&older, 9, &[4, 3], &[8]),
        "a delete in a log hides a run's value",
    );
    assert!(failed.contains(&"a list of four runs under a frozen log and a live one"));
    assert!(failed.contains(&SIX_RUNS));
    assert_eq!(failed.len(), 12, "{failed:?}");
    assert!(failed.iter().all(|name| name.starts_with("a list of")));
}

/// A reader that reads the four newest runs of a list, as a build that lists four did,
/// answers a list of six without the rows only its two oldest runs hold.
#[test]
fn seeded_reader_that_reads_four_runs_of_a_list_loses_the_rows_under_them() {
    let failed = refuses(
        Seed::ReadsFourRuns,
        SIX_RUNS,
        over(
            &[("a", "11"), ("b", "10"), ("c", "12")],
            12,
            &[8, 7, 6, 5, 4, 3],
            &[9],
        ),
        "a list of four runs with deletes at every level but the oldest",
    );
    std::println!("a reader of four runs fails {failed:?}");
    assert!(failed.contains(
        &"a list of five runs: a put under four newer runs, and a delete over four older"
    ));
    assert!(failed.contains(&"a slot that names six runs"));
    assert!(failed
        .iter()
        .all(|name| name.contains("five runs") || name.contains("six runs")));
}

#[test]
fn seeded_reader_that_does_not_check_a_filter_opens_a_run_with_a_wrong_one() {
    let failed = refuses(
        Seed::SkipsFilter,
        "a filter that omits the key of a delete in its block",
        over(&[("a", "5"), ("c", "3"), ("d", "4")], 9, &[4, 3], &[8]),
        "a run that holds keys out of order",
    );
    assert_eq!(failed.len(), 5, "{failed:?}");
    assert!(failed.iter().all(|name| name.starts_with("a filter")));
}

#[test]
fn seeded_reader_that_reads_a_reserved_count_of_runs_as_torn_opens_the_older_store() {
    // The four runs the other slot names, with the run only the reserved slot names
    // among the debris a host may remove.
    let mut older = store(&[("r3", "1"), ("r4", "1"), ("r5", "1"), ("r6", "1")], 13);
    older.runs.extend([8, 7, 6, 5]);
    older.logs = [10].into();
    older.debris.extend([2, 3, 4, 9]);
    let older = Outcome::Store(older);
    let failed = refuses(
        Seed::ReservedRunsTorn,
        "a slot that names seven runs beside an older slot that names four",
        older.clone(),
        "a slot that names five runs under a checksum that fails beside an older slot that names four",
    );
    let named = "a slot that names seven runs";
    let alone = read_seeded(&case(named).files(), Seed::ReservedRunsTorn);
    assert_eq!(alone, cannot(Rule::NoManifest), "{named}");
    let newer = format!("{named} beside a newer slot that names four");
    let newer = read_seeded(&case(&newer).files(), Seed::ReservedRunsTorn);
    assert_eq!(newer, older, "{named}");
    let foreign = case("a slot that names seven runs beside a foreign slot").files();
    let foreign = read_seeded(&foreign, Seed::ReservedRunsTorn);
    assert_eq!(foreign, Outcome::NotAByteStore);
    // Seven alone and beside either slot, beside a foreign slot, and with the four logs
    // that fill the slot. Five and six are read, and a reserved count of logs beside
    // them is refused by the seeded reader as by the sound one.
    assert_eq!(failed.len(), 5, "{failed:?}");
    assert!(failed
        .iter()
        .all(|name| name.starts_with("a slot that names")));
}

#[test]
fn seeded_reader_that_reads_a_later_header_as_torn_opens_the_older_store() {
    let mut older = store(&[("r3", "1"), ("r4", "1"), ("r5", "1"), ("r6", "1")], 13);
    older.runs.extend([8, 7, 6, 5]);
    older.logs = [10].into();
    older.debris.extend([2, 3, 4, 9]);
    let older = Outcome::Store(older);
    let named = "a manifest slot whose header states kind 4 and byte 11 of 0";
    let failed = refuses(
        Seed::LaterHeaderTorn,
        &format!("{named} beside an older slot that names four"),
        older.clone(),
        &format!("{named} under a header checksum that fails beside an older slot that names four"),
    );
    let seeded = |name: &str| read_seeded(&case(name).files(), Seed::LaterHeaderTorn);
    assert_eq!(seeded(named), cannot(Rule::NoManifest));
    let newer = seeded(&format!("{named} beside a newer slot that names four"));
    assert_eq!(newer, older);
    let foreign = seeded(&format!("{named} beside a foreign slot"));
    assert_eq!(foreign, Outcome::NotAByteStore);
    // Seven headers, each alone and beside an older, a newer and a foreign slot.
    assert_eq!(failed.len(), 28, "{failed:?}");
    assert!(failed
        .iter()
        .all(|name| name.starts_with("a manifest slot whose header states")));
}

/// No input panics: every case's directory, cut, overwritten and spliced at random.
#[test]
fn no_damaged_directory_panics() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below.max(1) as u64) as usize
    };
    let (mut stores, mut refusals) = (0, 0);
    let plain: Vec<_> = cases()
        .iter()
        .filter(|c| !c.name.starts_with("a flipped bit"))
        .collect();
    for case in &plain {
        for round in 0..24 {
            let mut files = case.files();
            let numbers: Vec<u32> = files.keys().copied().collect();
            let Some(number) = numbers.get(next(numbers.len())).copied() else {
                continue;
            };
            let other = plain[next(plain.len())]
                .files()
                .into_values()
                .next()
                .unwrap_or_default();
            let bytes = files.get_mut(&number).unwrap();
            let at = next(bytes.len());
            match round % 4 {
                0 => bytes.truncate(at),
                1 => bytes.iter_mut().skip(at).take(4).for_each(|b| *b = 0xFF),
                2 => bytes
                    .iter_mut()
                    .skip(at)
                    .take(1 + at % 9)
                    .for_each(|b| *b = 0),
                _ => bytes.splice(at.., other).for_each(drop),
            }
            match read(&files) {
                Outcome::Store(_) => stores += 1,
                _ => refusals += 1,
            }
        }
    }
    assert!(
        stores >= 200 && refusals >= 200,
        "{stores} stores and {refusals} refusals"
    );
}
