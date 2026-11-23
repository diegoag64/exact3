//! A row's hash: two rows of one component that differ hash apart, whichever
//! words and bits they differ in.

use exact_game_data::{fnv1a, Data, DecodeError, Reader, Shape, Writer};
use exact_game_store::*;
use std::panic::Location;

const LIST: ListId = ListId(3);

/// A saved component of `N` words, encoded as `8 * N` bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Words<const N: usize>([u64; N]);

impl<const N: usize> Data for Words<N> {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        <[u64; N]>::decode(r).map(Words)
    }
    fn shape() -> Shape {
        <[u64; N]>::shape()
    }
}

impl<const N: usize> Component for Words<N> {
    const ID: u64 = fnv1a(b"Words") + N as u64;
    const LIST: ListId = LIST;
    const INDEX: u32 = (N == 8) as u32;
    const CLASS: Class = Class::Saved;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl<const N: usize> Stored for Words<N> {}

/// A store whose entity at `index` is the last, and the hash of a column that
/// holds the one row `value` there, for each value asked.
fn roots<const N: usize>(index: u32, fault: Option<Fault>) -> impl FnMut(Words<N>) -> u64 {
    let kinds = vec![
        Kind::saved::<Words<2>>(Words::<2>::ID, "Words<2>", 64),
        Kind::saved::<Words<8>>(Words::<8>::ID, "Words<8>", 64),
    ];
    let mut s = Store::new(64, vec![(LIST, kinds)]);
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| s.work().inject(fault));
    let _ = fault;
    let entity = (0..=index).map(|_| s.spawn(())).last().unwrap();
    move |value| {
        s.insert(entity, value);
        let column = &s.columns()[Words::<N>::INDEX as usize];
        let root = column.root(&mut Writer::new(), true, Location::caller());
        assert_eq!(
            root,
            column.root(&mut Writer::new(), false, Location::caller())
        );
        root
    }
}

/// Two rows of two words that differ in the top bit of the first word and in two
/// bits of the second hash apart, at two entity indexes.
fn rows_that_differ_in_two_words_hash_apart(fault: Option<Fault>) -> Result<(), String> {
    for index in [0, 77] {
        let mut root = roots::<2>(index, fault);
        let (one, other) = (
            root(Words([0, 0])),
            root(Words([0x8000_0000_0000_0000, 0x8000_0004_0000_0000])),
        );
        if one == other {
            return Err(format!(
                "at index {index}, two rows that differ hash alike: {one:#018x}"
            ));
        }
    }
    Ok(())
}

#[test]
fn two_rows_whose_difference_one_word_could_cancel_in_the_next_hash_apart() {
    rows_that_differ_in_two_words_hash_apart(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_row_hash_that_folds_each_word_with_one_multiply_is_refused() {
    let refused = rows_that_differ_in_two_words_hash_apart(Some(Fault::FoldRowWords)).unwrap_err();
    assert!(
        refused.contains("at index 0, two rows that differ hash alike"),
        "{refused}"
    );
}

#[cfg_attr(miri, ignore = "a property of the hash, over a thousand hashes")]
#[test]
fn every_single_bit_of_a_64_byte_row_changes_its_hash_at_two_entity_indexes() {
    let row = Words::<8>(std::array::from_fn(|word| {
        0x0123_4567_89ab_cdef_u64.rotate_left(8 * word as u32)
    }));
    let mut seen = Vec::new();
    for index in [0, 300] {
        let mut root = roots::<8>(index, None);
        seen.push(root(row));
        for bit in 0..512 {
            let mut flipped = row;
            flipped.0[bit / 64] ^= 1 << (bit % 64);
            seen.push(root(flipped));
        }
    }
    // The same row at another index, and each of the 512 rows one bit away at
    // each index, are 1,026 hashes that all differ.
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 2 * 513);
}
