//! Generated sequences on the reference and on the Vulkan executor, with validation required.
use super::{generated_frames::*, *};
use crate::{
    hazards::{Access, Stage},
    trace::Seed,
};
use std::collections::{BTreeMap, BTreeSet};

const UPLOAD_RUN: u64 = 2 << 20;

pub(super) type Output = BTreeMap<(u64, u64), (u32, u32, Format, Vec<u8>)>;

/// Submits every frame before polling, so up to all of them are in flight together.
pub(super) fn collect(
    device: &mut impl Device,
    frames: &[(SubmissionId, Frame)],
) -> Result<Output, String> {
    let readbacks = frames
        .iter()
        .flat_map(|(_, f)| &f.commands)
        .filter(|c| matches!(c, Command::ReadTexture { .. }))
        .count();
    for (id, frame) in frames {
        device.submit(*id, frame);
    }
    let mut out = Output::new();
    let mut commits = 0;
    let mut order = Order::default();
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        for r in device.poll() {
            order.check(r.submission.0, &r.body);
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
                // A frame with a picture is answered once more: nothing here observes a display.
                ReplyBody::Presentation(exact_gpu_device::Presentation::NotReported) => {}
                other => return Err(format!("{other:?}")),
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

fn cluster(message: &str) -> String {
    match (message.find("[ "), message.find(" ]")) {
        (Some(a), Some(b)) if a < b => message[a + 2..b].to_owned(),
        _ => message.chars().take(80).collect(),
    }
}

/// Replays each seed's sequence on both executors and returns the discrepancies by cluster,
/// with the first seed that showed each and its count.
pub(super) fn compare(
    validation: bool,
    seeds: &[u32],
    timeline: bool,
    seed_with: Seed,
) -> BTreeMap<String, (u32, usize)> {
    let shaders = baked();
    let (wgsl, shader) = shaders.iter().find(|(s, _)| *s == SHADER).unwrap();
    let open = || {
        // Asked for validation, the check fails when the layer is absent.
        let mut vk = VulkanDevice::open(Capabilities::default(), validation, timeline)
            .expect("open the Vulkan executor, with the Khronos layer when asked for");
        vk.register(vec![shader.clone()]).unwrap();
        vk.cx.trace.borrow_mut().seed = seed_with;
        vk
    };
    let mut vk = open();
    let mut reference = oracle(Capabilities::default());
    same_adapter(&vk, &reference);
    reference
        .register_shaders(vec![source(wgsl, shader)])
        .unwrap();
    let mut coverage = BTreeSet::new();
    for case in fixtures::cases() {
        for frame in case.frames {
            coverage.extend(frame.commands.iter().map(command_kind));
        }
    }
    let mut failures = BTreeMap::<String, (u32, usize)>::new();
    let mut seen = BTreeSet::new();
    let mut fail = |rule: String, seed| {
        if seen.insert((rule.clone(), seed)) {
            failures.entry(rule).or_insert((seed, 0)).1 += 1;
        }
    };
    let (mut bytes, mut frames, mut accepted, mut late) = (0, 0, 0, 0);
    let mut example = BTreeMap::new();
    for (n, &seed) in seeds.iter().enumerate() {
        // The pinned layer does not follow host waits on a timeline semaphore, so memory
        // retired on that path and reused would be reported. Those sequences each get a
        // device; the fence path reuses one device and its memory across every sequence.
        if validation && vk.profile().completion != Path::Legacy && n > 0 {
            late += withheld(&vk);
            let log = vk.cx.diagnostic_log();
            vk = open();
            for message in log.lock().unwrap().drain(..) {
                fail(format!("teardown {}", cluster(&message)), seed);
            }
        }
        let commands: Vec<_> = sequence(seed)
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let id = SubmissionId(u64::from(seed) * 64 + i as u64 + 1);
                (id, rewrite(f, &shaders))
            })
            .collect();
        coverage.extend(
            commands
                .iter()
                .flat_map(|(_, f)| &f.commands)
                .map(command_kind),
        );
        frames += commands.len();
        let expected = collect(&mut reference, &commands).unwrap_or_else(|e| {
            panic!("seed {seed}: the reference refused a generated frame: {e}")
        });
        accepted += commands.len();
        vk.cx.trace.borrow_mut().take();
        match collect(&mut vk, &commands) {
            Ok(actual) if actual == expected => {}
            Ok(actual) => {
                let first = expected.iter().find(|(k, v)| actual.get(*k) != Some(*v));
                fail(
                    format!("readback differs at {:?}", first.map(|(k, _)| k.1)),
                    seed,
                );
            }
            Err(e) => fail(
                format!("vulkan reply {}", e.chars().take(120).collect::<String>()),
                seed,
            ),
        }
        let trace = vk.cx.trace.borrow_mut().take();
        if trace
            .buffer_copy_bytes
            .iter()
            .any(|&size| size > UPLOAD_RUN)
        {
            fail("upload copy region exceeds the 2 MiB run".into(), seed);
        }
        let host_read = trace
            .buffers
            .iter()
            .filter(|(_, to)| to.0.contains(Stage::HOST) && to.1.contains(Access::HOST_READ))
            .count();
        if !expected.is_empty() && host_read == 0 {
            fail("readback without a transfer-to-host barrier".into(), seed);
        }
        for message in vk.take_validation_messages() {
            if legacy_multisample_advisory(vk.profile(), &message) {
                continue;
            }
            let key = cluster(&message);
            example.entry(key.clone()).or_insert(message);
            fail(key, seed);
        }
        bytes += expected.values().map(|(.., b)| b.len()).sum::<usize>();
    }
    late += withheld(&vk);
    let log = vk.cx.diagnostic_log();
    drop(vk);
    for message in log.lock().unwrap().iter() {
        fail(format!("teardown {}", cluster(message)), u32::MAX);
    }
    for (kind, (seed, count)) in &failures {
        eprintln!("{count:6} seeds  first {seed:5}  {kind}");
    }
    for message in example.values() {
        eprintln!("{}\n", message.chars().take(900).collect::<String>());
    }
    eprintln!(
        "{} seeds, {frames} frames accepted by the reference, {bytes} compared bytes, validation {validation}, {late} completion reads withheld",
        seeds.len()
    );
    assert_eq!(accepted, frames, "every generated frame is legal");
    assert!(frames >= seeds.len() * 2, "too few generated frames");
    assert_eq!(coverage.len(), 31, "{coverage:?}");
    failures
}

#[test]
fn generated_short_sequences_match() {
    let failures = compare(asked(), &(0..24).collect::<Vec<_>>(), true, Seed::None);
    assert!(
        failures.is_empty(),
        "generated sequence discrepancies: {failures:?}"
    );
}

#[test]
fn generated_short_sequences_match_with_fences() {
    let failures = compare(asked(), &(0..24).collect::<Vec<_>>(), false, Seed::None);
    assert!(
        failures.is_empty(),
        "generated sequence discrepancies: {failures:?}"
    );
}

#[test]
#[ignore = "needs the Khronos validation layer"]
fn validated_generated_sequences_match() {
    let failures = compare(true, &(0..4096).collect::<Vec<_>>(), false, Seed::None);
    assert!(
        failures.is_empty(),
        "generated sequence discrepancies: {failures:?}"
    );
}

#[test]
#[ignore = "needs the Khronos validation layer"]
fn validated_generated_sequences_match_on_the_timeline() {
    let failures = compare(true, &(0..1024).collect::<Vec<_>>(), true, Seed::None);
    assert!(
        failures.is_empty(),
        "generated sequence discrepancies: {failures:?}"
    );
}

fn asked() -> bool {
    std::env::var_os("EXACT_VULKAN_VALIDATION").is_some()
}

fn seeded(seed: Seed, rule: &str, validation: bool) {
    let failures = compare(validation, &(0..24).collect::<Vec<_>>(), false, seed);
    assert!(
        failures.keys().any(|k| k.contains(rule)),
        "{seed:?} must be refused by {rule}: {failures:?}"
    );
}

#[test]
#[ignore = "needs the Khronos validation layer"]
fn validated_seeded_missing_transition_is_refused() {
    seeded(Seed::Transition, "InvalidImageLayout", true);
}

#[test]
#[ignore = "needs the Khronos validation layer"]
fn validated_seeded_missing_image_visibility_is_refused() {
    seeded(Seed::ImageVisibility, "SYNC-HAZARD-WRITE-AFTER-WRITE", true);
}

#[test]
#[ignore = "needs the Khronos validation layer"]
fn validated_seeded_missing_buffer_visibility_is_refused() {
    seeded(Seed::BufferVisibility, "SYNC-HAZARD-READ-AFTER-WRITE", true);
}

#[test]
fn seeded_missing_host_barrier_is_refused() {
    seeded(Seed::HostRead, "transfer-to-host", false);
}

#[test]
fn seeded_kept_discard_is_refused() {
    seeded(Seed::KeepDiscarded, "readback differs", false);
}

#[test]
fn seeded_long_copy_is_refused() {
    seeded(Seed::LongCopy, "2 MiB run", false);
}

fn generated_shader() -> BakedVulkanShader {
    let shaders = baked();
    shaders.into_iter().find(|(s, _)| *s == SHADER).unwrap().1
}

fn sealed(mut artifact: BakedVulkanShader) -> BakedVulkanShader {
    artifact.manifest_sha256 = artifact.digest();
    artifact
}

#[test]
fn registration_refuses_a_conflicting_record_whole() {
    let mut vk = native(Capabilities::default());
    let first = generated_shader();
    let mut second = first.clone();
    second.vertex_layouts.insert(0, [0; 32]);
    let second = sealed(second);
    second.verify().unwrap();
    let error = vk
        .register(vec![first.clone(), second.clone()])
        .unwrap_err();
    assert!(error.contains("conflicting"), "{error}");
    assert!(
        vk.shaders.is_empty(),
        "nothing of a refused call is registered"
    );
    vk.register(vec![first.clone()]).unwrap();
    vk.register(vec![first.clone()]).unwrap();
    assert!(
        vk.register(vec![second])
            .unwrap_err()
            .contains("conflicting")
    );
    assert_eq!(vk.shaders[&first.reflection.key].artifact, first);
}

#[test]
fn registration_refuses_a_malformed_module_before_the_driver() {
    let mut vk = native(Capabilities::default());
    let mut broken = generated_shader();
    broken.modules[0].push(0);
    let broken = sealed(broken);
    let made = vk.cx.trace.borrow().created;
    let error = vk.register(vec![broken]).unwrap_err();
    assert!(error.contains("word count"), "{error}");
    assert_eq!(
        vk.cx.trace.borrow().created,
        made,
        "no shader module was made"
    );
}
