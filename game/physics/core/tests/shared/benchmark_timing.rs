use exact_game_core::Sim;
use std::time::Instant;

/// Alternate the first sample so both piles see the same changes in host load.
pub fn measure<const N: usize>(
    names: [&str; N],
    warmup: usize,
    mut sample: impl FnMut(usize, usize) -> (u128, u64),
) -> [u128; N] {
    let mut times = [const { Vec::new() }; N];
    let mut copies = [const { Vec::new() }; N];
    for tick in 0..warmup + 600 {
        for offset in 0..N {
            let i = (tick + offset) % N;
            let (elapsed, pages) = sample(i, tick);
            if tick >= warmup {
                times[i].push(elapsed);
                copies[i].push(pages);
            }
        }
    }
    std::array::from_fn(|i| {
        times[i].sort_unstable();
        copies[i].sort_unstable();
        println!(
            "{} p50={} ns p95={} ns, page copies p50/p95={}",
            names[i],
            times[i][299],
            times[i][569],
            if cfg!(debug_assertions) {
                format!("{}/{}", copies[i][299], copies[i][569])
            } else {
                "unavailable".into()
            }
        );
        times[i][299]
    })
}

pub fn checkpoint_idle(sim: &mut Sim, pages: fn(&Sim) -> u64) {
    measure(["checkpoint 8000"], 0, |_, _| {
        let before = pages(sim);
        let now = Instant::now();
        let cp = sim.checkpoint();
        let elapsed = now.elapsed().as_nanos();
        std::hint::black_box(cp);
        let copied = pages(sim) - before;
        assert_eq!(copied, 0, "checkpoint copied pages");
        (elapsed, copied)
    });
    let _held = sim.checkpoint();
    measure(["idle 8000"], 0, |_, _| {
        let before = pages(sim);
        let now = Instant::now();
        sim.step(1);
        let elapsed = now.elapsed().as_nanos();
        let copied = pages(sim) - before;
        assert_eq!(copied, 0, "idle tick copied pages");
        (elapsed, copied)
    });
}

/// The same ceiling judges each run, including both steps charged to a seeded input.
pub fn check_work(count: &str, peak: u64, limit: u64, doubled: bool) {
    let within_limit = peak <= limit;
    if doubled {
        assert!(
            !within_limit,
            "work ceiling accepted the twice-stepped pile: {peak} {count}, limit {limit}"
        );
        println!("work ceiling refused twice-stepped pile: {peak} {count}, limit {limit}");
    } else {
        assert!(
            within_limit,
            "pile exceeded work ceiling: {peak} {count}, limit {limit}"
        );
    }
}

pub fn check_ratio([ordinary, doubled]: [u128; 2]) {
    assert!(ordinary > 0, "ordinary pile p50 must be measurable");
    println!(
        "twice-stepped/ordinary p50 ratio={:.4}",
        doubled as f64 / ordinary as f64
    );
    assert!(
        2 * doubled >= 3 * ordinary,
        "twice-stepped p50 {doubled} ns below 1.5 times {ordinary} ns"
    );
}
