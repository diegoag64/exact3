use crate::*;

#[test]
fn device_monitor_coalesces_signals_without_idle_ticks_and_cleans_up_on_destroy() {
    schema().validate().unwrap();
    let info = read_host_device_info();
    assert!(!info.os.is_empty() && info.logical_cpus >= 1);

    let mut mon = DeviceMonitorSession::new(HostClockMode::HeadlessSessionClock, 0);
    assert_eq!(mon.network_armed_deadline(), None);

    // Burst of 3 signals inside 16 ms coalesces into one turn!
    mon.push_network(
        10,
        NetworkSnapshot {
            connection: ConnectionKind::Cellular,
            is_internet_reachable: Some(true),
            save_data: true,
            expensive: true,
        },
    );
    mon.push_network(
        15,
        NetworkSnapshot {
            connection: ConnectionKind::Wifi,
            is_internet_reachable: Some(true),
            save_data: false,
            expensive: false,
        },
    );
    assert_eq!(mon.network_armed_deadline(), Some(26));
    let delivered = mon.poll_network_clock(26).unwrap();
    assert_eq!(delivered.connection, ConnectionKind::Wifi);
    assert!(!delivered.save_data);
    assert_eq!(mon.network_armed_deadline(), None); // Zero idle ticks!

    mon.destroy();
    assert!(mon.is_destroyed());
    mon.push_network(
        30,
        NetworkSnapshot {
            connection: ConnectionKind::None,
            is_internet_reachable: Some(false),
            save_data: false,
            expensive: false,
        },
    );
    assert_eq!(mon.network_armed_deadline(), None);
}

#[test]
fn seeded_unknown_network_settles_boundedly_and_android_battery_keeps_exact_flags() {
    let mon = DeviceMonitorSession::new(HostClockMode::HeadlessSessionClock, 100);
    // Before settle bound: still waiting.
    assert_eq!(mon.settled_network(200), None);
    // At settle bound: resolves to ConnectionKind::None instead of hanging on Unknown!
    let settled = mon.settled_network(100 + NETWORK_SETTLE_BOUND_MS).unwrap();
    assert_eq!(settled.connection, ConnectionKind::None);
    assert_eq!(settled.is_internet_reachable, Some(false));

    let bat = normalize_android_battery(85.0, true, false);
    assert!((bat.level - 0.85).abs() < 1e-6);
    assert!(bat.charging);
    assert!(!bat.low_power_mode);
}
