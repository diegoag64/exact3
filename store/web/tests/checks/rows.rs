//! The memtable against an ordered map: the same edits, then the same answers, from a
//! memtable that took each edit in turn and from one that ordered the first of them once.

use crate::rows::Rows;
use exact_store_api::Bound;
use std::collections::BTreeMap;

type Model = BTreeMap<Vec<u8>, Option<Vec<u8>>>;

struct Random(u64);

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }

    /// One of 5,000 keys of 1 to 9 bytes, many of them a prefix of another.
    fn key(&mut self) -> Vec<u8> {
        let number = self.next(5_000) as u32;
        let mut key = number.to_be_bytes()[2..].to_vec();
        key.resize(1 + (number % 9) as usize, 7);
        key
    }

    fn bound(&mut self, key: Vec<u8>) -> Bound<Vec<u8>> {
        match self.next(5) {
            0 => Bound::Unbounded,
            1 | 2 => Bound::Excluded(key),
            _ => Bound::Included(key),
        }
    }
}

fn slice(bound: &Bound<Vec<u8>>) -> Bound<&[u8]> {
    match bound {
        Bound::Included(key) => Bound::Included(key),
        Bound::Excluded(key) => Bound::Excluded(key),
        Bound::Unbounded => Bound::Unbounded,
    }
}

fn compare(rows: &Rows, model: &Model, random: &mut Random) -> Result<(), String> {
    let puts = model.iter().filter(|(_, value)| value.is_some());
    let bytes = puts
        .clone()
        .map(|(key, value)| 6 + key.len() + value.as_ref().unwrap().len());
    let longest = puts.map(|(key, _)| key.len()).max().unwrap_or(0);
    if (rows.put_bytes, rows.max_key()) != (bytes.sum::<usize>() as u64, longest) {
        return Err("the put bytes or the longest put key differ".into());
    }
    for _ in 0..24 {
        let key = random.key();
        if rows.get(&key) != model.get(&key).map(Option::as_deref) {
            return Err(format!("get {key:?} differs"));
        }
        let (mut lo, mut hi) = (random.key(), key);
        if lo > hi {
            std::mem::swap(&mut lo, &mut hi);
        }
        let (lo, hi) = (random.bound(lo), random.bound(hi));
        if matches!((&lo, &hi), (Bound::Excluded(lo), Bound::Excluded(hi)) if lo == hi) {
            continue;
        }
        let wanted: Vec<_> = model
            .range::<[u8], _>((slice(&lo), slice(&hi)))
            .map(|(key, value)| (key.as_slice(), value.as_deref()))
            .collect();
        let forward: Vec<_> = rows.range(slice(&lo), slice(&hi)).collect();
        let mut backward: Vec<_> = rows.range(slice(&lo), slice(&hi)).rev().collect();
        backward.reverse();
        // Both ends of one iterator meet without passing each other.
        let mut ends = rows.range(slice(&lo), slice(&hi));
        let (mut front, mut back) = (Vec::new(), Vec::new());
        while let Some(edit) = if random.next(2) == 0 {
            ends.next()
        } else {
            ends.next_back()
        } {
            let side = if back.len() + front.len() == wanted.len() || edit == wanted[front.len()] {
                &mut front
            } else {
                &mut back
            };
            side.push(edit);
        }
        back.reverse();
        front.extend(back);
        if forward != wanted || backward != wanted || front != wanted {
            return Err(format!("range {lo:?} to {hi:?} differs"));
        }
    }
    Ok(())
}

/// Copies an edit to the memtable as a replay does, to be ordered with the rest.
pub(super) fn gather(rows: &mut Rows, key: &[u8], value: Option<&[u8]>) {
    let buffer = rows.room(key.len() + value.map_or(0, <[u8]>::len));
    rows.buffers[buffer].extend(key);
    rows.buffers[buffer].extend(value.unwrap_or_default());
    rows.gather(buffer, key.len(), value.map(<[u8]>::len));
}

/// The edits applied one at a time to one memtable. A second gathers the first 5,000 as
/// a replay does, orders them once and takes the rest one at a time, as an opened store.
fn agree(seeded: u8) -> Result<(usize, usize), String> {
    const GATHERED: usize = 5_000;
    let mut rows = Rows::default();
    let mut built = Rows::default();
    (rows.seeded, built.seeded) = (seeded, seeded);
    let mut model = Model::new();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut ascending = 0u32;
    for step in 0..8_000 {
        // Random keys split leaves, and a rising run fills them from the end.
        let key = if step % 3 == 0 {
            ascending += 1;
            [&[200][..], &ascending.to_be_bytes()].concat()
        } else {
            random.key()
        };
        let value = match random.next(64) {
            0..8 => None,
            8 => Some(vec![9; 40_000]),
            size => Some(vec![step as u8; size as usize * 5 - 45]),
        };
        rows.apply(&key, value.as_deref());
        if step < GATHERED {
            gather(&mut built, &key, value.as_deref());
        } else {
            built.apply(&key, value.as_deref());
        }
        if step + 1 == GATHERED {
            built.order();
        }
        model.insert(key, value);
        if step % 97 == 0 {
            compare(&rows, &model, &mut random).map_err(|error| format!("step {step}: {error}"))?;
        }
        if step % 97 == 0 && step >= GATHERED {
            compare(&built, &model, &mut random)
                .map_err(|error| format!("built at once, step {step}: {error}"))?;
        }
    }
    compare(&rows, &model, &mut random)?;
    compare(&built, &model, &mut random).map_err(|error| format!("built at once: {error}"))?;
    if (built.entries, built.longest) != (rows.entries, rows.longest) {
        return Err("built at once: the edits or the longest key differ".into());
    }
    let all = rows.range(Bound::Unbounded, Bound::Unbounded);
    Ok((all.count(), rows.buffers.len()))
}

#[test]
fn memtable_agrees_with_an_ordered_map() {
    let (edits, buffers) = agree(0).unwrap();
    println!("memtable: {edits} keys in order in {buffers} buffers");
    assert!(edits > 4 * 256, "enough keys to split leaves");
}

#[test]
fn seeded_memtable_split_loses_a_key() {
    let refusal = agree(1).unwrap_err();
    println!("seeded memtable: {refusal}");
    assert!(refusal.contains("differs") && !refusal.contains("built at once"));
}

#[test]
fn seeded_memtable_merge_keeps_the_older_edit() {
    let refusal = agree(2).unwrap_err();
    println!("seeded memtable: {refusal}");
    assert!(refusal.starts_with("built at once") && refusal.contains("differ"));
}
