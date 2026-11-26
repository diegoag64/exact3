use crate::{Directory, Disk};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Store, StoreDirectory};
use exact_store_faults::{Files, Image};
use exact_store_files::{FileInventory, FileLayer, FileNumber, Refusal};
use exact_store_reader::Outcome;
use std::{cell::RefCell, collections::BTreeMap, fs, path::Path, rc::Rc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Call {
    Len,
    Read,
    Write,
    Truncate,
    Flush,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Failed,
    Short,
    NoSpace,
    Tear,
}

impl Kind {
    fn calls(self, call: Call) -> bool {
        match self {
            Self::Failed => matches!(call, Call::Write | Call::Flush),
            Self::Short => call == Call::Read,
            Self::NoSpace => matches!(call, Call::Flush | Call::Truncate),
            Self::Tear => call == Call::Write,
        }
    }

    fn refusal(self) -> Refusal {
        match self {
            Self::Failed => Refusal::Host("injected file call failure".into()),
            Self::Short => Refusal::ShortRead,
            Self::NoSpace | Self::Tear => Refusal::NoSpace,
        }
    }
}

#[derive(Clone)]
pub(super) struct Fault(Rc<RefCell<Trace>>);

struct Trace {
    files: Files,
    calls: Vec<Call>,
    seed: Option<(usize, Kind)>,
    injected: bool,
    torn_bytes: usize,
}

impl Fault {
    pub fn create(&self, file: FileNumber) {
        self.0.borrow().files.create(file).unwrap();
    }

    pub fn remove(&self, file: FileNumber) {
        self.0.borrow().files.remove(file).unwrap();
    }

    pub fn step(
        &self,
        kind: Call,
        apply: impl FnOnce(&mut Files) -> Result<(), Refusal>,
    ) -> Option<Refusal> {
        let mut trace = self.0.borrow_mut();
        trace.calls.push(kind);
        let index = trace.calls.len();
        let refusal = trace
            .seed
            .filter(|&(call, _)| call == index)
            .map(|(_, kind)| {
                assert!(kind.calls(*trace.calls.last().unwrap()));
                trace.injected = true;
                kind.refusal()
            });
        if let Some(refusal) = &refusal {
            trace.files.fail_at(index, refusal.clone());
        }
        let answer = apply(&mut trace.files);
        refusal.map(|error| {
            assert_eq!(answer, Err(error.clone()));
            error
        })
    }

    pub fn write<'a>(
        &self,
        file: FileNumber,
        at: u64,
        bytes: &'a [u8],
    ) -> (&'a [u8], Option<Refusal>) {
        let refused = self.step(Call::Write, |files| files.write(file, at, bytes));
        let visible = match refused {
            None => bytes,
            Some(Refusal::NoSpace) if !bytes.is_empty() => {
                let cut = (at + bytes.len() as u64 - 1) / 512 * 512;
                &bytes[..cut.saturating_sub(at) as usize]
            }
            Some(_) => &[],
        };
        if refused.is_some() {
            self.0.borrow_mut().torn_bytes += visible.len();
        }
        (visible, refused)
    }
}

fn image(path: &Path) -> BTreeMap<FileNumber, Vec<u8>> {
    fs::read_dir(path)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            let number = entry.file_name().to_str()?.parse().ok()?;
            Some((number, fs::read(entry.path()).unwrap()))
        })
        .collect()
}

fn model_image(mut files: Files) -> BTreeMap<FileNumber, Vec<u8>> {
    files
        .present()
        .into_iter()
        .map(|file| {
            let mut bytes = vec![0; files.len(file).unwrap() as usize];
            files.read(file, 0, &mut bytes).unwrap();
            (file, bytes)
        })
        .collect()
}

fn batch(seq: u8) -> Batch {
    Batch::new([1, 2].map(|key| Operation::Put(vec![key, seq], vec![seq; 770]))).unwrap()
}

fn snapshot(store: &impl Store) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut rows = Vec::new();
    store
        .range(
            Range {
                lo: Bound::Unbounded,
                hi: Bound::Unbounded,
                limit: usize::MAX,
                reverse: false,
            },
            &mut |key, value| {
                rows.push((key.to_vec(), value.to_vec()));
                true
            },
        )
        .unwrap();
    rows
}

fn schedule(dir: &Directory, path: &Path, base: &Image, seed: Option<(usize, Kind)>) -> Vec<Call> {
    fs::create_dir(path).unwrap();
    for (&number, bytes) in base {
        fs::write(path.join(number.to_string()), bytes.as_slice()).unwrap();
    }
    let disk = Disk::open(path).unwrap();
    let trace = Fault(Rc::new(RefCell::new(Trace {
        files: Files::from_image(base.clone()),
        calls: Vec::new(),
        seed,
        injected: false,
        torn_bytes: 0,
    })));
    disk.fault(trace.clone());

    let mut last_strict = 1;
    if let Ok(mut store) = dir.open_disk(disk, path, 1) {
        let _ = (|| {
            for seq in 2..=7 {
                let strict = seq % 2 != 0;
                let mode = if strict {
                    Durability::Strict
                } else {
                    Durability::Relaxed
                };
                store.commit(&batch(seq), mode)?;
                if strict {
                    last_strict = seq;
                }
                store.maintain()?;
                store.get(&[1, seq])?;
            }
            while store.maintain()? {}
            Ok::<_, exact_store_api::Refusal>(())
        })();
        if seed.is_none() {
            assert_eq!(last_strict, 7);
        }
    }
    let trace = trace.0.borrow();
    assert_eq!(trace.injected, seed.is_some());
    let expected = model_image(trace.files.clone());
    let actual = image(path);
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>(),
        "{seed:?}: file names"
    );
    for (file, bytes) in &expected {
        assert!(
            actual[file] == *bytes,
            "{seed:?}: numbered file {file} differs from model"
        );
    }
    let Outcome::Store(expected) = exact_store_reader::read(&expected) else {
        panic!("{seed:?}: model cannot recover");
    };
    let recovered = dir
        .open(path, 1)
        .unwrap_or_else(|error| panic!("{seed:?}: {error}"));
    assert_eq!(snapshot(&recovered), expected.rows, "{seed:?}");
    for seq in 1..=last_strict {
        for key in [1, 2] {
            assert_eq!(
                recovered.get(&[key, seq]).unwrap(),
                Some(vec![seq; 770]),
                "{seed:?}"
            );
        }
    }
    if let Some((_, Kind::Tear)) = seed {
        println!(
            "tear at {:?}: {} prefix bytes reached the file",
            seed.unwrap().0,
            trace.torn_bytes
        );
    }
    trace.calls.clone()
}

#[test]
fn positioned_faults_match_the_file_model() {
    let temp = tempfile::tempdir().unwrap();
    let dir = Directory::with_options(exact_store_web::Options {
        slice_bytes: 4096,
        freeze_bytes: 5 * 1024,
        ..Default::default()
    });
    let original = temp.path().join("original");
    let mut start = dir.open(&original, 1).unwrap();
    start.commit(&batch(1), Durability::Strict).unwrap();
    dir.close(start).unwrap();
    let base = image(&original)
        .into_iter()
        .map(|(number, bytes)| (number, Rc::new(bytes)))
        .collect();
    let calls = schedule(&dir, &temp.path().join("control"), &base, None);
    let mut total = 0;
    for kind in [Kind::Failed, Kind::Short, Kind::NoSpace, Kind::Tear] {
        let mut count = 0;
        for (i, &call) in calls
            .iter()
            .enumerate()
            .filter(|(_, call)| kind.calls(**call))
        {
            let seed = (i + 1, kind);
            let path = temp.path().join(format!("{kind:?}-{}-{call:?}", seed.0));
            schedule(&dir, &path, &base, Some(seed));
            count += 1;
        }
        assert!(count > 0);
        total += count;
        println!("{kind:?}: {count} refusal points");
    }
    println!("{} raw calls, {total} seeded cases", calls.len());
}
