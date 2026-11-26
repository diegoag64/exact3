use super::*;

fn initial() -> usize {
    let control = Rig::new(Files::default());
    let _ = control.prepare();
    control.trace.borrow_mut().cuts = Some(Vec::new());
    control.directory().open(dir(), 7).unwrap();
    let count = control.trace.borrow().cuts.as_ref().unwrap().len();
    crash_schedules::initialization_refusals(
        count,
        |disk| {
            let rig = Rig::new(disk.clone());
            let _ = rig.prepare();
            rig.directory().open(dir(), 7).map(drop)
        },
        |image, call, choices| {
            compare(&image).unwrap_or_else(|difference| {
                panic!("first open call {call}, crash {choices}: {difference:?}");
            })
        },
    )
}

fn destroy() -> usize {
    let source = Rig::new(Files::default());
    let _ = source.prepare();
    let mut store = source.directory().open(dir(), 1).unwrap();
    write(
        &mut store,
        [Operation::Put(vec![1], vec![7])],
        Durability::Strict,
    );
    drop(store);
    let image = source.image();
    let rig = Rig::new(Files::from_image(image.clone()));
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    let requests = rig.directory().destroy_checked(dir()).unwrap();
    assert_eq!(requests.finished(), [2]);
    let cuts = rig.trace.borrow_mut().cuts.take().unwrap();
    let completed = probe(&rig.disk.crash(), 96, 16);
    completed
        + crash_schedules::destroy_cuts(
            &image,
            cuts,
            |disk| {
                Rig::new(disk.clone())
                    .directory()
                    .destroy_checked(dir())
                    .map(drop)
            },
            |image| compare(&image).expect("destroy crash"),
        )
}

fn run_source() -> Image {
    let rig = Rig::new(Files::default());
    let _ = rig.prepare();
    let directory = rig.rewriting_directory(exact_store_web::Options::default().slice_bytes);
    let store = directory.open(dir(), 1).unwrap();
    crash_schedules::run_source(&rig.disk, store, |_| {})
}

fn cycle(source: &Image, fail_at: Option<usize>, mut visit: impl FnMut(&Crash, Option<usize>)) {
    let rig = Rig::new(Files::from_image(source.clone()));
    if let Some(call) = fail_at {
        rig.disk.fail_at(call, FileRefusal::NoSpace);
    }
    let directory = rig.rewriting_directory(1200);
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    let store = directory.open(dir(), 1).unwrap();
    rig.remove_finished(&store);
    let old_run = rig
        .trace
        .borrow()
        .heads
        .iter()
        .find_map(|&(file, kind)| (kind == 3).then_some(file))
        .unwrap();
    let mut prior_calls = 0;
    crash_schedules::maintenance_cycle(
        &rig.disk,
        store,
        fail_at.is_some(),
        (),
        |store| {
            prior_calls += rig
                .trace
                .borrow_mut()
                .cuts
                .as_mut()
                .unwrap()
                .drain(..)
                .count();
            let before = prior_calls;
            let result = store.maintain();
            let cuts = std::mem::take(rig.trace.borrow_mut().cuts.as_mut().unwrap());
            prior_calls += cuts.len();
            crash_schedules::Slice {
                phase: (),
                before,
                cuts,
                result,
                reclaimed: store.finished().contains(&old_run),
                frozen: rig.trace.borrow().manifest_logs == 2,
            }
        },
        |cut, call| {
            visit(&cut.crash, call);
            Ok::<_, core::convert::Infallible>(())
        },
    )
    .unwrap();
}

/// The cycle revisits one crash image from many calls. The comparison is a function
/// of the image alone, so each distinct image is compared once and all are counted.
fn maintenance() -> (usize, usize, usize, usize) {
    let source = run_source();
    let mut calls = Vec::new();
    let mut images = 0;
    let mut seen = std::collections::BTreeSet::new();
    let mut distinct = |crash: &Crash, exhaustive, samples| {
        let images = crash.states(17, exhaustive, samples).images;
        for (image, choices) in &images {
            if seen.insert(image.clone()) {
                compare(image)
                    .unwrap_or_else(|difference| panic!("crash {choices}: {difference:?}"));
            }
        }
        images.len()
    };
    cycle(&source, None, |crash, call| {
        calls.extend(call);
        images += distinct(crash, 12, 3);
    });
    let mut refused = 0;
    for &call in &calls {
        cycle(&source, Some(call), |crash, _| {
            refused += distinct(crash, 1, 0)
        });
    }
    (images, calls.len(), refused, seen.len())
}

fn run_damage() -> usize {
    let source = run_source();
    let (&file, bytes) = source
        .iter()
        .find(|(_, bytes)| bytes.get(10) == Some(&3))
        .unwrap();
    // The index ends at the footer, whose first four bytes are its length.
    let footer = bytes.len() - 40;
    let length = u32::from_le_bytes(bytes[footer..footer + 4].try_into().unwrap());
    let index = footer as u64 - u64::from(length);
    let disk = Files::from_image(source.clone());
    let crash = disk.crash();
    for at in [0, 12, 16, 23, index, bytes.len() as u64 - 1] {
        let damaged = crash.flipped(file, at, 0).unwrap().resolve("-").unwrap();
        compare(&damaged).unwrap_or_else(|difference| panic!("run byte {at}: {difference:?}"));
    }
    6
}

struct FullBench(Rig);

impl full_schedule::Bench for FullBench {
    type Store = exact_store_web::WebStore<Handles>;

    fn open(&self, epoch: u64) -> Result<Self::Store, Refusal> {
        let _ = self.0.prepare();
        let store = self.0.eager_directory().open(dir(), epoch)?;
        self.0.remove_finished(&store);
        Ok(store)
    }

    fn destroy(&self) -> Result<(), Refusal> {
        let _ = self.0.prepare();
        let requests = self.0.eager_directory().destroy_checked(dir())?;
        for &file in requests.finished() {
            if !requests.needed().contains(&file) {
                self.0.disk.remove(file).unwrap();
            }
        }
        Ok(())
    }

    fn report(&self, allowance: u64) {
        self.0.allowance.set(Some(allowance));
    }

    fn phase(&self, _: &Self::Store) -> &'static str {
        "maintain"
    }

    fn frozen(&self, _: &Self::Store) -> bool {
        self.0.trace.borrow().manifest_logs == 2
    }
}

fn full_bench(disk: Files, fill: std::rc::Rc<full_schedule::Fill>) -> FullBench {
    let mut rig = Rig::new(disk);
    rig.fill = fill;
    FullBench(rig)
}

/// Every image the full-disk schedule leaves: the reader and the store agree on the next
/// open with room, and with still no room the stopped handle reads the reader's rows.
/// Returns the refusals, the distinct images and the stopped handles compared.
#[allow(
    clippy::result_large_err,
    reason = "The full-disk seed inspects the comparison's inline recovery observations."
)]
pub(super) fn full(
    read: impl Fn(&crate::Files) -> Outcome,
) -> Result<(usize, usize, usize), Difference> {
    let mut difference = None;
    let mut stopped = 0;
    // The comparison is a function of the image alone, so each is compared once.
    let mut seen = std::collections::BTreeSet::new();
    let mut refusals = 0;
    let mut flushes = Vec::new();
    for first in [full_schedule::QUICK, full_schedule::BIG] {
        let report = full_schedule::full_disk(&full_bench, first, &mut |cut, image| {
            if !seen.insert(image.clone()) {
                return Ok(());
            }
            let mut outcome = None;
            let compared = compare_inputs(image, image, image, |files| {
                outcome.insert(read(files)).clone()
            });
            if let Err(found) = compared {
                difference = Some(found);
                return Err(full_schedule::Finding {
                    rule: "the reader and the store differ",
                    op: cut.op,
                    call: cut.call,
                });
            }
            let expected = match outcome {
                Some(Outcome::Store(store)) => store.rows,
                Some(Outcome::New) => vec![],
                outcome => panic!("{} {:?}: {outcome:?}", cut.op, cut.call),
            };
            let fill = std::rc::Rc::new(full_schedule::Fill::default());
            fill.always.set(true);
            let bench = full_bench(Files::from_image(image.clone()), fill);
            match full_schedule::Bench::open(&bench, cut.epoch) {
                Ok(store) => {
                    assert_eq!(rows(&store), Ok(expected), "{} {:?}", cut.op, cut.call);
                    stopped += 1;
                }
                Err(error) => assert_eq!((error, expected), (Refusal::Full, vec![])),
            }
            Ok(())
        });
        match (report, difference.take()) {
            (Ok(report), _) => {
                let flush = Some(full_schedule::Call::Flush);
                let points = report.points.iter();
                flushes.push(points.filter(|p| (p.0, p.1) == ("maintain", flush)).count());
                refusals += report.points.len();
            }
            (Err(_), Some(difference)) => return Err(difference),
            (Err(finding), None) => panic!("the full-disk schedule: {finding:?}"),
        }
    }
    // The large script's first run passes its 1 MiB flush once before its last flush,
    // and no later flush takes that run: that flush is refused.
    assert_eq!(flushes[1], flushes[0] + 1);
    Ok((refusals, seen.len(), stopped))
}

/// The full-disk leg compares: a reader that takes the lower manifest generation is
/// refused at the first image whose two slots differ.
#[test]
fn seeded_reader_differs_on_a_full_disk_image() {
    let seeded =
        |files: &crate::Files| crate::read_seeded(files, crate::Seed::TakesLowerGeneration);
    let Err(Difference::Recovery { reader, store }) = full(seeded) else {
        panic!("the full-disk leg accepts a reader that takes the lower generation");
    };
    let (Outcome::Store(reader), Observed::Open(Outcome::Store(store))) = (reader, store) else {
        panic!("the seeded reader and the store do not both recover a store");
    };
    assert!(reader.epoch == 0 && reader.logs.is_empty());
    assert!(store.epoch == 1 && store.logs == [2] && store.rows == reader.rows);
    println!("full disk, a reader taking the lower generation reads the reservation, not the publication");
}

pub(super) fn compare_scenarios() {
    let start = Instant::now();
    let init = initial();
    assert!(init >= 24, "{init} initialization images");
    println!("initialization: {init} images");
    let (cycle, calls, refused, distinct) = maintenance();
    assert!(cycle >= 30 && calls > 0 && refused > 0 && distinct >= 30);
    println!(
        "maintenance: {cycle} crash images, {calls} refused calls, {refused} refusal images, {distinct} distinct images compared"
    );
    let destroy = destroy();
    assert!(destroy > 1);
    println!("destroy: {destroy} images");
    let (refusals, images, stopped) = full(read).unwrap();
    println!(
        "full disk: {refusals} refusals, {images} distinct images compared, {stopped} stopped handles read the reader's rows"
    );
    assert!(refusals >= 105 && images >= 355 && stopped >= 320);
    let run = run_damage();
    println!(
        "run damage: {run} images, {:?} wall for the scenarios",
        start.elapsed()
    );
}
