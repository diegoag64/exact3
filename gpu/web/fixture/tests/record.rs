use exact_gpu_device::*;
use exact_gpu_web_fixture::{case, scene};
#[test]
fn native_recording_is_the_acceptance_frame() {
    let frame = scene(1);
    let mut recorder = Recorder::new(1, Capabilities::default());
    recorder.attach(SurfaceId(0));
    recorder.submit(SubmissionId(1), &frame);
    assert!(matches!(recorder.poll()[0].body, ReplyBody::Committed));
    let encoded = encode(&recorder.frames()[0]);
    assert_eq!(decode(&encoded).unwrap(), frame);
    if let Some(directory) = std::env::var_os("GPU_WEB_RECORD") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::write(directory.join("scene.bin"), encoded).unwrap();
        for (name, kind) in [("draw", 1), ("wrong-clear", 5)] {
            std::fs::write(
                directory.join(format!("{name}.bin")),
                encode(&case(1, kind, 0)),
            )
            .unwrap();
        }
    }
}
