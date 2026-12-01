use super::ffi;
use exact_gpu_device::*;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
fn checked(reply: &Reply) {
    assert!(
        !matches!(
            reply.body,
            ReplyBody::Refused(_) | ReplyBody::Fault { .. } | ReplyBody::DeviceLost { .. }
        ),
        "{reply:?}"
    );
}
pub(super) fn block(d: &mut dyn Device, f: &Frame, n: u64, serial: &mut u64) -> [f64; 3] {
    let (mut cpu, mut wall) = (0, 0);
    for _ in 0..n {
        *serial += 1;
        let id = SubmissionId(*serial);
        let start = Instant::now();
        let t = ffi::thread_cpu_ns();
        d.submit(id, f);
        let replies = d.poll();
        cpu += ffi::thread_cpu_ns() - t;
        wall += start.elapsed().as_nanos() as u64;
        for r in &replies {
            checked(r);
        }
        assert!(
            replies
                .iter()
                .any(|r| r.submission == id && matches!(r.body, ReplyBody::Committed))
        );
    }
    [cpu, wall, wall.saturating_sub(cpu)].map(|t| t as f64 / (1000 * n) as f64)
}

pub(super) fn drain(d: &mut dyn Device, serial: &mut u64) {
    *serial += 1;
    let id = SubmissionId(*serial);
    d.submit(
        id,
        &Frame {
            bytes: vec![],
            commands: vec![Command::ReadTexture {
                texture: Handle::new(0, 1),
                into: 0,
            }],
        },
    );
    let start = Instant::now();
    loop {
        let replies = d.poll();
        for r in &replies {
            checked(r);
        }
        if replies
            .iter()
            .any(|r| r.submission == id && matches!(r.body, ReplyBody::Readback { .. }))
        {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "queue did not drain"
        );
        std::thread::sleep(Duration::from_micros(100));
    }
}

pub(super) fn spread(values: impl Iterator<Item = f64>) -> [f64; 3] {
    let mut sorted: Vec<_> = values.collect();
    sorted.sort_by(f64::total_cmp);
    let half = sorted.len() / 2;
    let median = (sorted[half] + sorted[(sorted.len() - 1) / 2]) / 2.;
    [median, sorted[0], sorted[sorted.len() - 1]]
}

pub(super) fn first(d: &mut impl Device, f: &Frame) -> Duration {
    let mut ready = BTreeSet::new();
    let mut committed = false;
    let start = Instant::now();
    d.submit(SubmissionId(1), f);
    loop {
        for r in d.poll() {
            checked(&r);
            assert_eq!(r.submission, SubmissionId(1));
            match r.body {
                ReplyBody::PipelineReady(h) => {
                    assert_eq!(h.generation, 1);
                    assert!(h.index < 24 && ready.insert(h.index));
                }
                ReplyBody::Committed => assert!(!std::mem::replace(&mut committed, true)),
                _ => panic!("unexpected reply {r:?}"),
            }
        }
        if ready.len() == 24 && committed {
            return start.elapsed();
        }
        assert!(start.elapsed() < Duration::from_secs(60));
    }
}
