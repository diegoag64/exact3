mod palette_work;

#[test]
#[ignore = "palette processor timing runs hourly"]
fn palette_stages() {
    let stage = std::env::var("PALETTE_STAGE")
        .unwrap_or_else(|_| "0".into())
        .parse()
        .unwrap();
    let frames = std::env::var("PALETTE_FRAMES")
        .unwrap_or_else(|_| "1000".into())
        .parse()
        .unwrap();
    let started = std::time::Instant::now();
    let check = std::hint::black_box(palette_work::run(stage, frames));
    println!("stage {stage}; frames {frames}; checksum {check}; elapsed {:?}; processor time is read by the caller", started.elapsed());
}

mod animation_scene;
mod device;

#[test]
#[ignore = "crowd GPU submission and readback timing runs hourly"]
fn crowd_device_frames() {
    let (sim, view, mut r, _) = animation_scene::setup(
        animation_scene::Args {
            count: 64,
            playing: 64,
            shadows: false,
        },
        animation_scene::unhex(include_str!("crowd.hex")),
        true,
    );
    let frames: Vec<_> = (0..120)
        .map(|n| animation_scene::frame(&sim, &view, &mut r, (n % 100) as f32 / 100.0, n == 0))
        .collect();
    let mut gpu = device::device().expect("adapter");
    let started = std::time::Instant::now();
    let pictures = device::draw(&mut gpu, &frames);
    println!(
        "64 characters x 64 entries, {} completed frames including submission and readback: {:?}",
        pictures.len(),
        started.elapsed()
    );
}
