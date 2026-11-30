use super::*;

#[test]
fn live_screen_capture_reports_gaps_and_destroys_cleanly() {
    schema().validate().unwrap();
    let mut cap = ScreenCaptureSession::new(2);
    cap.start_live(60).unwrap();
    for i in 1..=4 {
        cap.push_frame(CaptureFrameMeta {
            width: 1920,
            height: 1080,
            timestamp_ms: i * 16,
        })
        .unwrap();
    }
    let out = cap.drain_frames(8);
    assert!(out.iter().any(|r| matches!(
        r,
        LossTolerantRecord::Gap {
            dropped_count: 2,
            ..
        }
    )));
    cap.destroy();
}

#[test]
fn seeded_refuses_invalid_fps_and_double_stream() {
    let mut cap = ScreenCaptureSession::new(2);
    assert_eq!(
        cap.start_live(0),
        Err(ScreenCaptureError::InvalidFrameRate(0))
    );
    cap.start_live(30).unwrap();
    assert_eq!(
        cap.start_live(30),
        Err(ScreenCaptureError::AlreadyStreaming)
    );
}
