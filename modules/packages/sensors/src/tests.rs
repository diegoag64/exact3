use super::*;

#[test]
fn imu_gap_reporting_barometer_thinning_and_stationary_pedometer_work() {
    schema().validate().unwrap();
    let mut sess = SensorsSession::new(2, HostClockMode::GraphicalFrame, 100);
    sess.set_hardware_fifo_latency_us(50_000).unwrap();

    for t in 1..=5 {
        sess.push_imu(ImuSample {
            timestamp_ms: t * 10,
            ax: 0.0,
            ay: 0.0,
            az: 9.81,
            gx: 0.0,
            gy: 0.0,
            gz: 0.0,
        })
        .unwrap();
    }
    let batch = sess.drain_imu(16);
    assert!(batch.iter().any(|r| matches!(
        r,
        LossTolerantRecord::Gap {
            dropped_count: 3,
            ..
        }
    )));

    assert!(sess.push_barometer(100, 101.325).unwrap());
    assert!(!sess.push_barometer(150, 101.200).unwrap()); // thinned within 100ms
    let b = sess.drain_barometer_frame().unwrap();
    assert!(b.absolute_altitude_m.abs() < 0.01);

    let steps = sess.query_steps(1000, 5000).unwrap();
    assert!(steps.stationary && steps.steps == 0);
    sess.destroy();
}

#[test]
fn seeded_refuses_inverted_step_window_huge_fifo_latency_and_post_destroy() {
    let mut sess = SensorsSession::new(4, HostClockMode::GraphicalFrame, 100);
    assert_eq!(
        sess.query_steps(5000, 1000),
        Err(SensorsError::InvalidTimeWindow {
            start_ms: 5000,
            end_ms: 1000
        })
    );
    assert_eq!(
        sess.set_hardware_fifo_latency_us(99_000_000),
        Err(SensorsError::InvalidBatchLatency)
    );
    sess.destroy();
    assert_eq!(
        sess.push_barometer(200, 101.0),
        Err(SensorsError::Destroyed)
    );
}
