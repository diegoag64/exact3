//! The Vulkan executor's generated sequences and device frames, replayed on the reference and
//! on this executor with every frame of a sequence in flight before the first poll.
use super::*;
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};

#[allow(dead_code)]
#[path = "../../../vulkan/tests/support/device_frames.rs"]
mod device_frames;
#[allow(dead_code)]
#[path = "../../../vulkan/tests/support/generated_frames.rs"]
mod generated_frames;

type Output = BTreeMap<(u64, u64), (u32, u32, Format, Vec<u8>)>;

/// Submits every frame, then polls until each is committed and each readback has arrived.
/// Any other reply ends the collection with its text.
fn collect(device: &mut impl Device, frames: &[(SubmissionId, Frame)]) -> Result<Output, String> {
    let readbacks = frames
        .iter()
        .flat_map(|(_, f)| &f.commands)
        .filter(|c| matches!(c, Command::ReadTexture { .. }))
        .count();
    for (id, frame) in frames {
        device.submit(*id, frame);
    }
    let (mut out, mut commits) = (Output::new(), 0);
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        for r in device.poll() {
            match r.body {
                ReplyBody::Committed => commits += 1,
                ReplyBody::Readback {
                    id,
                    width,
                    height,
                    format,
                    bytes,
                } => {
                    out.insert((r.submission.0, id), (width, height, format, bytes));
                }
                ReplyBody::PipelineReady(_) | ReplyBody::PassTime { .. } => {}
                other => return Err(format!("{:?}: {other:?}", r.submission)),
            }
        }
        if commits == frames.len() && out.len() == readbacks {
            return Ok(out);
        }
        if Instant::now() > end {
            return Err(format!(
                "incomplete: {commits} commits, {} readbacks",
                out.len()
            ));
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}

fn reference() -> WgpuDevice {
    pollster::block_on(WgpuDevice::new_native_comparison(Capabilities::default())).unwrap()
}

fn sources(records: &[(String, BakedDxilShader)]) -> Vec<WgpuShaderSource> {
    records
        .iter()
        .map(|(wgsl, r)| WgpuShaderSource {
            wgsl: wgsl.clone(),
            reflection: r.reflection.clone(),
        })
        .collect()
}

/// Seeded legal sequences on one device of each executor, so retirement, upload chunks and
/// descriptor slots are reused across sequences. `EXACT_D3D12_SEEDS` sets the count.
#[test]
fn generated_sequences_match() {
    let _serial = serial();
    let seeds: u32 = std::env::var("EXACT_D3D12_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(64);
    let (_, records) = baked_frames(&generated_frames::sequence(0));
    let mut dx = native(Capabilities::default());
    let mut reference = reference();
    dx.register_shaders(records.iter().map(|(_, r)| r.clone()).collect())
        .unwrap();
    reference.register_shaders(sources(&records)).unwrap();
    let (mut frames, mut bytes, mut failures) = (0, 0, Vec::new());
    for seed in 0..seeds {
        let (rewritten, _) = baked_frames(&generated_frames::sequence(seed));
        let commands: Vec<_> = rewritten
            .into_iter()
            .enumerate()
            .map(|(i, f)| (SubmissionId(u64::from(seed) * 64 + i as u64 + 1), f))
            .collect();
        frames += commands.len();
        let expected = collect(&mut reference, &commands)
            .unwrap_or_else(|e| panic!("seed {seed}: the reference refused: {e}"));
        match collect(&mut dx, &commands) {
            Ok(actual) if actual == expected => {}
            Ok(actual) => {
                let first = expected.iter().find(|(k, v)| actual.get(*k) != Some(*v));
                failures.push(format!(
                    "seed {seed}: readback differs at {:?}",
                    first.map(|(k, _)| k)
                ));
            }
            Err(e) => failures.push(format!(
                "seed {seed}: {}",
                e.chars().take(300).collect::<String>()
            )),
        }
        let messages = dx.take_debug_messages();
        if !messages.is_empty() {
            failures.push(format!("seed {seed}: {}", messages.join("\n")));
        }
        bytes += expected.values().map(|(.., b)| b.len()).sum::<usize>();
    }
    eprintln!(
        "{seeds} seeds, {frames} frames, {bytes} compared bytes, {} failing",
        failures.len()
    );
    assert_clean(dx, "generated");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The comparison catches a seeded defect: a generated sequence whose draw this executor
/// omits differs from the reference.
#[test]
fn seeded_dropped_draw_differs_in_a_generated_sequence() {
    let _serial = serial();
    let (_, records) = baked_frames(&generated_frames::sequence(0));
    let mut dx = native(Capabilities::default());
    let mut reference = reference();
    dx.register_shaders(records.iter().map(|(_, r)| r.clone()).collect())
        .unwrap();
    reference.register_shaders(sources(&records)).unwrap();
    let mut differed = 0;
    for seed in 0..16 {
        let (rewritten, _) = baked_frames(&generated_frames::sequence(seed));
        let commands: Vec<_> = rewritten
            .into_iter()
            .enumerate()
            .map(|(i, f)| (SubmissionId(u64::from(seed) * 64 + i as u64 + 1), f))
            .collect();
        let mut dropped = commands.clone();
        let Some((_, frame)) = dropped
            .iter_mut()
            .find(|(_, f)| f.commands.iter().any(|c| matches!(c, Command::Draw(..))))
        else {
            continue;
        };
        let at = frame
            .commands
            .iter()
            .position(|c| matches!(c, Command::Draw(..)))
            .unwrap();
        frame.commands.remove(at);
        let expected = collect(&mut reference, &commands).unwrap();
        if collect(&mut dx, &dropped).unwrap() != expected {
            differed += 1;
        }
    }
    assert!(differed > 0, "no sequence with a dropped draw differed");
    assert_clean(dx, "seeded generated");
}

/// A frame for each format, sample count, blend, vertex format, index format and filter the
/// tables admit, all on one device of each executor. A frame this executor refuses by name
/// for an ungranted choice is counted apart and must be refused before any native call.
#[test]
fn device_frames_match() {
    let _serial = serial();
    let all = device_frames::frames();
    let (rewritten, records) =
        baked_frames(&all.iter().map(|g| g.frame.clone()).collect::<Vec<_>>());
    let mut dx = native(Capabilities::default());
    let mut reference = reference();
    dx.register_shaders(records.iter().map(|(_, r)| r.clone()).collect())
        .unwrap();
    reference.register_shaders(sources(&records)).unwrap();
    let (mut matched, mut refused, mut failures) = (0, Vec::new(), Vec::new());
    for (i, (g, frame)) in all.iter().zip(rewritten).enumerate() {
        let id = SubmissionId(i as u64 + 1);
        let expected = collect(&mut reference, &[(id, frame.clone())]);
        let actual = collect(&mut dx, &[(id, frame)]);
        match (expected, actual) {
            (Ok(e), Ok(a)) if e == a => matched += 1,
            (Ok(_), Ok(_)) => failures.push(format!("{}: readback differs", g.name)),
            (Ok(_), Err(e))
                if e.contains("Refused")
                    && (e.contains("not granted") || e.contains("ungranted")) =>
            {
                refused.push(format!(
                    "{}: {}",
                    g.name,
                    e.chars().take(160).collect::<String>()
                ))
            }
            (Err(e), _) => refused.push(format!(
                "{} (reference): {}",
                g.name,
                e.chars().take(160).collect::<String>()
            )),
            (Ok(_), Err(e)) => failures.push(format!(
                "{}: {}",
                g.name,
                e.chars().take(300).collect::<String>()
            )),
        }
        let messages = dx.take_debug_messages();
        if !messages.is_empty() {
            failures.push(format!("{}: {}", g.name, messages.join("\n")));
        }
    }
    eprintln!(
        "{} device frames: {matched} matched, {} refused by name",
        all.len(),
        refused.len()
    );
    for r in &refused {
        eprintln!("  {r}");
    }
    assert_clean(dx, "device frames");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
