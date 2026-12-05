use super::*;

fn recreation_case(start: impl Fn(&mut dyn FnMut() -> (u64, u64)) -> LaunchClock) -> [u64; 4] {
    let first = start(&mut || (1_000, 200));
    let second = start(&mut || (800, 400));
    [
        first.wall_at(200),
        first.wall_at(400),
        second.wall_at(400),
        second.wall_at(500),
    ]
}

#[test]
fn activities_sample_independent_offsets_across_a_wall_clock_rewind() {
    assert_eq!(
        recreation_case(|sample| LaunchClock::start(sample)),
        [1_000, 1_200, 800, 900]
    );
}

#[test]
fn seeded_shared_activity_offset_ignores_the_wall_clock_rewind() {
    let cache = std::cell::OnceCell::new();
    let stamps = recreation_case(|sample| *cache.get_or_init(|| LaunchClock::start(sample)));
    assert_eq!(stamps, [1_000, 1_200, 1_200, 1_300]);
}

#[cfg(target_os = "linux")]
#[test]
fn activity_clock_reads_the_platform_wall_and_monotonic_clocks() {
    let realtime = || time_ns(rustix::time::ClockId::Realtime);
    let before_wall = realtime();
    let before_input = monotonic_ns();
    let (wall, input) = LaunchClock::for_activity().stamps();
    assert!((before_wall..=realtime()).contains(&wall));
    assert!((before_input..=monotonic_ns()).contains(&input));
}
