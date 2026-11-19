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
    let index = bytes.len() - 32;
    let index = u64::from_le_bytes(bytes[index..index + 8].try_into().unwrap());
    let disk = Files::from_image(source.clone());
    let crash = disk.crash();
    for at in [0, 12, 16, 23, index, bytes.len() as u64 - 1] {
        let damaged = crash.flipped(file, at, 0).unwrap().resolve("-").unwrap();
        compare(&damaged).unwrap_or_else(|difference| panic!("run byte {at}: {difference:?}"));
    }
    6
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
    let run = run_damage();
    println!(
        "run damage: {run} images, {:?} wall for the scenarios",
        start.elapsed()
    );
}
