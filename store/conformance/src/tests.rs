use super::*;
use exact_store_api::{Bound, Durability, Range, Space, Value};

#[derive(Clone, Copy, Debug)]
enum Defect {
    Reverse,
    Limit,
    Inclusive,
    NoDeletes,
    FirstWrite,
    SortedMany,
    RefusedPrefix,
    Superseded,
    NestedMany,
    TruncatedValue,
}

use exact_store_memory::Memory;
use std::cell::Cell;

struct Wrong<'a> {
    defect: Defect,
    directories: &'a Directories,
    dir: std::path::PathBuf,
    memory: Memory,
    visiting: Cell<bool>,
}

impl Store for Wrong<'_> {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.memory.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        if let Defect::SortedMany = self.defect {
            let mut keys = keys.to_vec();
            keys.sort();
            return self.memory.get_many(&keys);
        }
        if matches!(self.defect, Defect::NestedMany) && self.visiting.get() {
            return Err(Refusal::Busy);
        }
        let mut values = self.memory.get_many(keys)?;
        if matches!(self.defect, Defect::TruncatedValue) {
            for value in values.iter_mut().flatten() {
                value.truncate(4096);
            }
        }
        Ok(values)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        let Range {
            mut lo,
            mut hi,
            mut limit,
            mut reverse,
        } = range;
        match self.defect {
            Defect::Reverse => reverse = false,
            Defect::Limit => limit = limit.saturating_add(1),
            Defect::Inclusive => {
                if let Bound::Excluded(key) = lo {
                    lo = Bound::Included(key);
                }
                if let Bound::Excluded(key) = hi {
                    hi = Bound::Included(key);
                }
            }
            _ => {}
        }
        self.memory.range(
            Range {
                lo,
                hi,
                limit,
                reverse,
            },
            &mut |key, value| {
                self.visiting.set(true);
                let keep_going = visit(key, value);
                self.visiting.set(false);
                keep_going
            },
        )
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let operation = |(key, value): (&[u8], Option<&[u8]>)| match value {
            Some(value) => Operation::Put(key.to_vec(), value.to_vec()),
            None => Operation::Delete(key.to_vec()),
        };
        if let Defect::NoDeletes = self.defect {
            let kept = Batch::new(
                batch
                    .entries()
                    .filter(|(_, value)| value.is_some())
                    .map(operation),
            )?;
            return self.memory.commit(&kept, durability);
        }
        let outcome = self.memory.commit(batch, durability);
        if let Err(Refusal::Superseded {
            requested,
            recorded,
        }) = outcome
        {
            match self.defect {
                Defect::RefusedPrefix => {
                    let mut current = self.directories.open(&self.dir, recorded)?;
                    current.commit(
                        &Batch::new(batch.entries().take(1).map(operation))?,
                        durability,
                    )?;
                    return Err(Refusal::Superseded {
                        requested,
                        recorded,
                    });
                }
                Defect::Superseded => {
                    let mut current = self.directories.open(&self.dir, recorded)?;
                    return current.commit(batch, durability);
                }
                _ => {}
            }
        }
        outcome
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        self.memory.maintain()
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.memory.space()
    }
}

struct WrongFactory {
    defect: Defect,
    directories: Directories,
}

// The store receives an already resolved batch. A first-write defect lives in its builder.
impl WrongFactory {
    fn batch(&self, mut operations: Vec<Operation>) -> Result<Batch, Refusal> {
        if let Defect::FirstWrite = self.defect {
            operations.reverse();
        }
        Batch::new(operations)
    }
}

impl<'a> StoreDirectory for &'a WrongFactory {
    type Handle = Wrong<'a>;

    fn open(&self, dir: &Path, epoch: Epoch) -> Result<Self::Handle, Refusal> {
        Ok(Wrong {
            defect: self.defect,
            directories: &self.directories,
            dir: dir.to_owned(),
            memory: self.directories.open(dir, epoch)?,
            visiting: Cell::new(false),
        })
    }

    fn close(&self, store: Self::Handle) -> Result<(), Refusal> {
        self.directories.close(store.memory)
    }

    fn destroy(&self, dir: &Path) -> Result<(), Refusal> {
        self.directories.destroy(dir)
    }
}

fn refuses(defect: Defect, expected_operations: &[&str]) {
    let mismatch = (0..4)
        .find_map(|seed| {
            let wrong = WrongFactory {
                defect,
                directories: Directories::default(),
            };
            drive_with_batch(&&wrong, Path::new("test"), seed, 400, false, |ops| {
                wrong.batch(ops)
            })
            .err()
        })
        .expect("driver accepted the seeded defect at all four seeds");
    assert!(mismatch.step < 400, "{mismatch}");
    assert!(
        expected_operations.contains(&mismatch.operation),
        "{mismatch}"
    );
    println!(
        "seeded {defect:?}: seed {}, generated step {} ({})",
        mismatch.seed, mismatch.step, mismatch.operation
    );
}

#[test]
fn seeded_ignores_reverse() {
    refuses(Defect::Reverse, &["range with reads"]);
}
#[test]
fn seeded_limit_off_by_one() {
    refuses(Defect::Limit, &["range with reads"]);
}
#[test]
fn seeded_bound_is_inclusive() {
    refuses(Defect::Inclusive, &["range with reads"]);
}
#[test]
fn seeded_drops_deletes() {
    refuses(Defect::NoDeletes, &["get", "get_many", "range with reads"]);
}
#[test]
fn seeded_first_write_wins() {
    refuses(Defect::FirstWrite, &["get", "get_many", "range with reads"]);
}
#[test]
fn seeded_sorts_get_many() {
    refuses(Defect::SortedMany, &["get_many", "range with reads"]);
}
#[test]
fn seeded_refusal_leaves_prefix() {
    refuses(Defect::RefusedPrefix, &["after refused commit"]);
}
#[test]
fn seeded_superseded_handle_commits() {
    refuses(Defect::Superseded, &["superseded commit"]);
}
#[test]
fn seeded_visitor_cannot_read() {
    refuses(Defect::NestedMany, &["range with reads"]);
}
#[test]
fn seeded_long_value_is_truncated() {
    refuses(Defect::TruncatedValue, &["get_many"]);
}

#[test]
fn generated_keys_and_values_cross_the_byte_and_page_boundaries() {
    for seed in 0..4 {
        let mut generator = Generator::new(seed);
        let Step::Commit(operations, _) = generator.next(0) else {
            panic!("the first generated step must populate the store");
        };
        let batch = Batch::new(operations).unwrap();
        let mut bytes = [false; 256];
        let mut lengths = Vec::new();
        for (key, value) in batch.entries() {
            if let [byte] = key {
                bytes[*byte as usize] = true;
            }
            lengths.push(value.unwrap().len());
        }
        assert!(bytes.into_iter().all(|present| present));
        assert!(lengths.contains(&5_003));
        assert!(lengths.contains(&99_987));
    }
}

#[test]
fn reference_against_itself() {
    let memory = Directories::default();
    for seed in 0..200 {
        drive(&memory, Path::new("reference"), seed, 400)
            .unwrap_or_else(|difference| panic!("{difference}"));
        memory.destroy(Path::new("reference")).unwrap();
    }
    println!("reference: 200 seeds, 80,000 generated and 800 scripted steps");
}

#[test]
fn engine_uses_the_store_interface() {
    fn partition<D: StoreDirectory>(directory: &D, path: &Path) {
        let mut store = directory.open(path, 4).unwrap();
        let Space {
            disk,
            reclaimable,
            allowance: _,
        } = store.space().unwrap();
        assert!(reclaimable <= disk);
        assert!(!store.maintain().unwrap());
        directory.close(store).unwrap();
        directory.destroy(path).unwrap();
        let store = directory.open(path, 0).unwrap();
        assert_eq!(store.get(&[1]), Ok(None));
    }

    partition(&Directories::default(), Path::new("partition"));
}
