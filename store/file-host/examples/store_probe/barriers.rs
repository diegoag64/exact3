use super::nanos;
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::FileExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

const UNIT: usize = 4096;
const DISCARD: usize = 20;
const SAMPLES: usize = 200;
const RATE: usize = 22;

pub(super) fn run(root: &Path, case: &str, layout: &str, loaded: bool) {
    let bytes = match case {
        "append" | "seal" | "replace" | "create" | "head" => UNIT,
        "copy" => 2 * UNIT,
        _ => panic!("unknown barrier case: {case}"),
    };
    assert!(!loaded || matches!(case, "append" | "copy"));
    let count = if loaded { 30 * RATE } else { SAMPLES };
    let temporary = tempfile::tempdir_in(root).unwrap();
    let path = temporary.path();
    let dir = File::open(path).unwrap();
    let mut log = File::create_new(path.join("log")).unwrap();
    let fixed = path.join("fixed");
    fs::write(&fixed, [1; UNIT]).unwrap();
    match layout {
        "preallocated" => {
            let blocks = (count + DISCARD) * (bytes / UNIT + usize::from(case == "seal"));
            log.write_all(&vec![1; UNIT * blocks]).unwrap();
        }
        "growing" => {}
        _ => panic!("unknown barrier layout: {layout}"),
    }
    log.sync_all().unwrap();
    dir.sync_all().unwrap();
    let mut samples = Vec::with_capacity(count);
    let mut replies = Vec::with_capacity(count);
    let mut offset = 0;
    thread::scope(|scope| {
        let data = [2; 2 * UNIT];
        let mut begin = Instant::now();
        let mut writer = None;
        for i in 0..count + DISCARD {
            if loaded && i == DISCARD {
                begin = Instant::now() + Duration::from_millis(100);
                writer = Some(scope.spawn(move || background(path, begin)));
            }
            let scheduled = if loaded && i >= DISCARD {
                let at = begin + Duration::from_secs_f64((i - DISCARD) as f64 / RATE as f64);
                thread::sleep(at.saturating_duration_since(Instant::now()));
                at
            } else {
                Instant::now()
            };
            match case {
                "replace" | "create" => {
                    let staging = path.join(i.to_string());
                    let mut file = File::create_new(&staging).unwrap();
                    file.write_all(&data[..UNIT]).unwrap();
                    file.sync_all().unwrap();
                    if case == "replace" {
                        fs::rename(staging, &fixed).unwrap();
                    }
                    dir.sync_all().unwrap();
                }
                "head" => log.write_all_at(&data[..UNIT], 0).unwrap(),
                _ => {
                    log.write_all_at(&data[..bytes], offset).unwrap();
                    offset += bytes as u64;
                    log.sync_data().unwrap();
                }
            }
            let reply = nanos(scheduled);
            if case == "seal" {
                thread::sleep(Duration::from_millis(5));
                log.write_all_at(&data[..UNIT], offset).unwrap();
                offset += UNIT as u64;
                log.sync_data().unwrap();
            }
            if i >= DISCARD {
                replies.push(reply);
                samples.push(nanos(scheduled));
            }
        }
        if let Some(writer) = writer {
            writer.join().unwrap();
        }
    });
    println!(
        r#"{{"kind":"barrier","case":"{case}","layout":"{layout}","loaded":{loaded},"discard":{DISCARD},"ns":{samples:?},"reply_ns":{replies:?}}}"#
    );
}

fn background(path: &Path, begin: Instant) {
    let mut file = File::create_new(path.join("background")).unwrap();
    let data = vec![3; 1024 * 1024];
    for second in 0..30 {
        let at = begin + Duration::from_secs(second);
        thread::sleep(at.saturating_duration_since(Instant::now()));
        file.write_all(&data).unwrap();
        if second % 4 == 3 {
            file.sync_all().unwrap();
        }
    }
}
