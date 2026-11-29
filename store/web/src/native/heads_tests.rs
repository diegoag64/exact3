use super::*;

const STORE: u128 = 0x5107e;
fn unit(generation: u64, root: Option<u64>) -> Vec<u8> {
    let s = Slot {
        store: STORE,
        generation,
        epoch: 1,
        next: 3,
        logs: [0, 2],
        files: [0, 2],
        frames: [0, UNIT as u64],
        firsts: [0, 1],
        epochs: [0, 1],
        ids: [0, 6],
        root: root.unwrap_or(0),
        ..Slot::default()
    };
    slot_bytes(s, root.is_some())
}
/// Roots of generations 1 and 2 and three head slots, two holding `heads`.
fn slots(heads: [Option<(u64, u64)>; 2]) -> Vec<u8> {
    let mut b = [unit(1, None), unit(2, None), vec![0; UNIT]].concat();
    for h in heads {
        b.extend(h.map_or(vec![0; UNIT], |(g, r)| unit(g, Some(r))));
    }
    b.resize(SLOTS * UNIT, 0);
    b
}
fn read(b: &[u8], rule: Heads) -> Result<u64, Refusal> {
    read_slots_by(b, STORE, rule).map(|s| {
        let newer = s.heads.iter().flatten().max_by_key(|h| h.generation);
        newer.map_or(0, |h| h.generation)
    })
}

/// Two heads of one generation are refused; the seeded reading that takes either reads.
#[test]
fn two_heads_of_one_generation_are_refused() {
    let twins = slots([Some((4, 2)), Some((4, 2))]);
    assert!(read(&twins, Heads::Sound).is_err());
    assert_eq!(read(&twins, Heads::Twins), Ok(4), "the seed must read");
    println!("seed: a reading that takes either of two heads of one generation read head 4");
}

/// A head of either generation in either slot is read; the seeded reading of the first
/// slot alone misses the newer head in the second.
#[test]
fn a_head_in_each_slot_is_read() {
    for (heads, newer) in [
        ([Some((5, 2)), Some((4, 1))], 5),
        ([Some((4, 1)), Some((5, 2))], 5),
        ([None, Some((3, 2))], 3),
        ([Some((3, 2)), None], 3),
    ] {
        assert_eq!(read(&slots(heads), Heads::Sound), Ok(newer));
    }
    let mut third = slots([Some((4, 1)), None]);
    third[5 * UNIT..6 * UNIT].copy_from_slice(&unit(5, Some(2)));
    assert_eq!(read(&third, Heads::Sound), Ok(5));
    let seeded = read(&third, Heads::FirstSlot);
    assert_eq!(seeded, Ok(4), "the seed must miss the second slot");
    println!(
        "seed: a reading of the first head slot alone took head 4 under head 5 in the third slot"
    );
}

/// O7: the newest root's slot damaged under a valid head is refused, never read as the
/// older root; the seeded reading takes the older root.
#[test]
fn the_newest_roots_slot_damaged_under_a_head_is_refused() {
    let mut b = slots([Some((3, 2)), Some((2, 1))]);
    assert_eq!(read(&b, Heads::Sound), Ok(3));
    b[UNIT + 200] ^= 1;
    assert!(read(&b, Heads::Sound).is_err());
    let seeded = read_slots_by(&b, STORE, Heads::Above).map(|s| s.root.generation);
    assert_eq!(seeded, Ok(1), "the seed must read the older root");
    println!(
        "seed: a reading that ignores a head above every root read root 1 under head 3 of root 2"
    );
}
