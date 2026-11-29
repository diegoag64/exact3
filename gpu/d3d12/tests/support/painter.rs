//! The painter's gallery (LLP 1187 D5), recorded on the reference and replayed frame by frame
//! on this executor and on a second reference, as the Vulkan executor's check does.
use super::*;
use exact_gpu_painter::{DESTINATION_WGSL, PAINTER_WGSL, Painter, vertex_layout};
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};

#[allow(dead_code)]
#[path = "../../../measurements/canvas.rs"]
mod canvas;
#[allow(dead_code)]
#[path = "../../../painter/tests/support/scenes.rs"]
mod scenes;

/// The reference, keeping every frame it is given.
struct Record {
    reference: WgpuDevice,
    frames: Vec<(SubmissionId, Frame)>,
}

impl Device for Record {
    fn compiles_source(&self) -> bool {
        self.reference.compiles_source()
    }
    fn generation(&self) -> u32 {
        self.reference.generation()
    }
    fn capabilities(&self) -> Capabilities {
        self.reference.capabilities()
    }
    fn submit(&mut self, id: SubmissionId, frame: &Frame) {
        self.frames.push((id, frame.clone()));
        self.reference.submit(id, frame);
    }
    fn poll(&mut self) -> Vec<Reply> {
        self.reference.poll()
    }
}

fn oracle() -> WgpuDevice {
    pollster::block_on(WgpuDevice::new_native_comparison(Capabilities::default())).unwrap()
}

#[test]
fn painter_gallery_recordings_match() {
    let _serial = serial();
    let records = [PAINTER_WGSL, DESTINATION_WGSL].map(|w| (w, bake(w, &[vec![vertex_layout()]])));
    let sources = || {
        records
            .iter()
            .map(|(wgsl, r)| WgpuShaderSource {
                wgsl: wgsl.to_string(),
                reflection: r.reflection.clone(),
            })
            .collect::<Vec<_>>()
    };
    let mut dx = native(Capabilities::default());
    dx.register_shaders(records.iter().map(|(_, r)| r.clone()).collect())
        .unwrap();
    let mut reference = Record {
        reference: oracle(),
        frames: vec![],
    };
    reference.reference.register_shaders(sources()).unwrap();
    let mut second = oracle();
    second.register_shaders(sources()).unwrap();
    let mut painter = Painter::new(records[0].1.reflection.key, 100, SubmissionId(100))
        .with_destination(records[1].1.reflection.key);
    let (mut frames, mut bytes, mut scenes_matched) = (0, 0, 0);
    let all = scenes::scenes();
    for (i, (name, list)) in all.iter().enumerate() {
        let i = i as u32;
        replay(&mut reference, SubmissionId(1), &canvas::canvas(i, 64, 64));
        painter
            .replay(
                &mut reference,
                Handle::new(i, 1),
                Handle::new(i, 1),
                64,
                64,
                list,
            )
            .unwrap();
        replay(&mut reference, SubmissionId(2), &canvas::read(i));
        let mut image = 0;
        for (id, frame) in reference.frames.drain(..) {
            let actual = replay(&mut dx, id, &frame);
            let expected = replay(&mut second, id, &frame);
            let compared = super::parity::pixels(name, &actual, &expected);
            bytes += compared;
            frames += 1;
            if id == SubmissionId(2) {
                image = compared;
            }
        }
        assert_eq!(image, 64 * 64 * 4, "{name}");
        scenes_matched += 1;
    }
    eprintln!(
        "painter: {scenes_matched} of {} scenes, {frames} frames, {bytes} equal readback bytes",
        all.len()
    );
    assert_clean(dx, "painter");
}
