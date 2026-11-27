use super::*;
use exact_gpu_painter::{PAINTER_WGSL, Painter};
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};
use std::time::{Duration, Instant};
#[path = "../../../measurements/canvas.rs"]
mod canvas;
#[path = "../../../painter/tests/support/scenes.rs"]
mod scenes;

include!(concat!(env!("OUT_DIR"), "/baked.rs"));

pub(super) fn oracle(caps: Capabilities) -> WgpuDevice {
    pollster::block_on(WgpuDevice::new_native_comparison(caps)).unwrap()
}

pub(super) fn native(caps: Capabilities) -> VulkanDevice {
    if std::env::var_os("EXACT_VULKAN_VALIDATION").is_some() {
        VulkanDevice::with_validation(caps)
    } else {
        VulkanDevice::new(caps)
    }
    .unwrap()
}

/// Both executors name the same physical device, driver and driver version; the reference
/// does not report its API version, so this executor's is printed beside them.
fn same_adapter(native: &VulkanDevice, reference: &WgpuDevice) {
    let vk = native.adapter_identity();
    let adapter = reference.adapter();
    assert_eq!(format!("{:?}", adapter.backend), "Vulkan");
    assert_eq!((vk.vendor, vk.device), (adapter.vendor, adapter.device));
    let text = |s: Result<&std::ffi::CStr, _>| s.map(|s| s.to_string_lossy().into_owned());
    let properties = native.cx.properties;
    let driver = native.cx.driver;
    let used = (
        text(properties.device_name_as_c_str()).unwrap(),
        text(driver.driver_name_as_c_str()).unwrap(),
        text(driver.driver_info_as_c_str()).unwrap(),
    );
    let api = properties.api_version;
    let version = |v| {
        (
            vk::api_version_major(v),
            vk::api_version_minor(v),
            vk::api_version_patch(v),
        )
    };
    eprintln!(
        "adapter {used:?}, Vulkan {:?}, driver version {:#x}",
        version(api),
        properties.driver_version
    );
    assert_eq!(
        used,
        (
            adapter.name.clone(),
            adapter.driver.clone(),
            adapter.driver_info.clone()
        )
    );
}

/// The order the interface gives one device's replies: a submission's completion replies
/// (readbacks and its fault) come after its `Committed`, and completion follows the order of
/// the commits; a refused submission has none.
#[derive(Default)]
pub(super) struct Order {
    committed: Vec<u64>,
    completed: usize,
}

impl Order {
    pub fn check(&mut self, id: u64, body: &ReplyBody) {
        match body {
            ReplyBody::Committed => {
                assert!(!self.committed.contains(&id), "{id} committed twice");
                self.committed.push(id);
            }
            ReplyBody::Readback { .. } | ReplyBody::Fault { .. } => {
                let at = self.committed[self.completed..]
                    .iter()
                    .position(|&c| c == id)
                    .unwrap_or_else(|| {
                        panic!("{id} completed before its commit or after a younger one")
                    });
                self.completed += at;
            }
            _ => {}
        }
    }
}

pub(super) fn replay(d: &mut impl Device, id: SubmissionId, frame: &Frame) -> Vec<Reply> {
    let expected = frame
        .commands
        .iter()
        .filter(|c| matches!(c, Command::ReadTexture { .. }))
        .count();
    d.submit(id, frame);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut out = Vec::new();
    let mut committed = false;
    let mut readbacks = 0;
    while !committed || readbacks < expected {
        let replies = d.poll();
        for reply in &replies {
            assert_eq!((reply.submission, reply.generation), (id, d.generation()));
            match &reply.body {
                ReplyBody::Committed => {
                    assert!(!committed, "duplicate commit");
                    committed = true;
                }
                ReplyBody::Readback { .. } => readbacks += 1,
                ReplyBody::PipelineReady(_) | ReplyBody::PassTime { .. } => {}
                other => panic!("submission {id:?} failed: {other:?}"),
            }
        }
        out.extend(replies);
        assert!(Instant::now() < deadline, "submission {id:?} timed out");
        if !committed || readbacks < expected {
            std::thread::sleep(Duration::from_micros(100));
        }
    }
    assert_eq!(readbacks, expected);
    out
}

fn pixels(name: &str, actual: &[Reply], expected: &[Reply]) -> usize {
    let compare_meta = |r: &[Reply]| {
        r.iter()
            .filter_map(|reply| match reply.body {
                ReplyBody::Committed => Some((0, 0, reply.submission, reply.generation)),
                ReplyBody::PipelineReady(h) => {
                    Some((1, h.index, reply.submission, reply.generation))
                }
                ReplyBody::PassTime { pass, .. } => {
                    Some((2, pass, reply.submission, reply.generation))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let mut a = compare_meta(actual);
    let mut e = compare_meta(expected);
    a.sort_by_key(|(kind, slot, sub, generation)| (sub.0, *kind, *slot, *generation));
    e.sort_by_key(|(kind, slot, sub, generation)| (sub.0, *kind, *slot, *generation));
    assert_eq!(a, e, "{name}: reply identities or kinds differ");
    fn reads(replies: &[Reply]) -> impl Iterator<Item = (&Reply, ReadbackId, Size, Format, &[u8])> {
        replies.iter().filter_map(|r| match &r.body {
            ReplyBody::Readback {
                id,
                width,
                height,
                format,
                bytes,
            } => Some((
                r,
                *id,
                Size {
                    width: *width,
                    height: *height,
                },
                *format,
                bytes.as_slice(),
            )),
            _ => None,
        })
    }
    let mut a: Vec<_> = reads(actual).collect();
    let mut e: Vec<_> = reads(expected).collect();
    a.sort_by_key(|(r, id, ..)| (r.submission.0, *id));
    e.sort_by_key(|(r, id, ..)| (r.submission.0, *id));
    assert_eq!(a.len(), e.len(), "{name}: readback count");
    let mut compared = 0;
    for ((ar, aid, asize, afmt, ab), (er, eid, esize, efmt, eb)) in a.into_iter().zip(e) {
        assert_eq!(
            (ar.submission, ar.generation, aid, asize, afmt, ab.len()),
            (er.submission, er.generation, eid, esize, efmt, eb.len()),
            "{name}: readback metadata"
        );
        let different = ab.iter().zip(eb).filter(|(a, b)| a != b).count();
        assert_eq!(
            different,
            0,
            "{name}: differing bytes for readback {aid}; first difference {:?}",
            ab.iter().zip(eb).enumerate().find(|(_, (a, b))| a != b)
        );
        compared += eb.len();
    }
    compared
}

fn rewrite(frame: &Frame, shaders: &[(&str, BakedVulkanShader)]) -> Frame {
    let mut out = frame.clone();
    for command in &mut out.commands {
        if let Command::CreateShaderModule(h, source, caps) = command {
            let text = arena(frame, *source).unwrap();
            let key = shaders
                .iter()
                .find(|(wgsl, _)| wgsl.as_bytes() == text)
                .expect("shader baked by the test build")
                .1
                .reflection
                .key;
            *command = Command::CreateBakedShaderModule(*h, key, *caps);
        }
    }
    out
}

fn parity(case: &fixtures::Case, drop_draw: bool, validation: bool) -> usize {
    let mut vk = VulkanDevice::open(case.capabilities, validation, true)
        .expect("open the Vulkan executor, with the Khronos layer when asked for");
    let mut wgpu = oracle(case.capabilities);
    same_adapter(&vk, &wgpu);
    let shaders = baked();
    let mut keys = Vec::new();
    let frames: Vec<_> = case
        .frames
        .iter()
        .map(|frame| {
            let frame = rewrite(frame, &shaders);
            keys.extend(frame.commands.iter().filter_map(|c| match c {
                Command::CreateBakedShaderModule(_, key, _) => Some(*key),
                _ => None,
            }));
            frame
        })
        .collect();
    let eligible: Vec<_> = shaders
        .into_iter()
        .filter(|(_, s)| keys.contains(&s.reflection.key))
        .collect();
    wgpu.register_shaders(eligible.iter().map(|(wgsl, s)| source(wgsl, s)).collect())
        .unwrap();
    vk.register(eligible.into_iter().map(|(_, s)| s).collect())
        .unwrap();
    let mut bytes = 0;
    for (i, f) in frames.into_iter().enumerate() {
        if std::env::var_os("EXACT_VULKAN_CASE").is_some() {
            eprintln!(
                "{}: frame {}, {} commands",
                case.name,
                i + 1,
                f.commands.len()
            );
        }
        let id = SubmissionId(i as u64 + 1);
        let expected = replay(&mut wgpu, id, &f);
        if std::env::var_os("EXACT_VULKAN_CASE").is_some() {
            eprintln!("{}: frame {} accepted by reference", case.name, i + 1);
        }
        let mut changed = f;
        if drop_draw {
            let n = changed.commands.len();
            changed.commands.retain(|c| !matches!(c, Command::Draw(..)));
            assert_eq!(n, changed.commands.len() + 1, "quad fixture draw");
        }
        let actual = replay(&mut vk, id, &changed);
        bytes += pixels(case.name, &actual, &expected);
    }
    assert_eq!(bytes, case.bytes, "{}: compared byte count", case.name);
    assert_clean(vk, case.name);
    bytes
}

/// The completion observations a device withheld; a delayed device that submitted work
/// withheld at least one, so the delay was exercised.
pub(super) fn withheld(device: &VulkanDevice) -> u64 {
    let late = &device.cx.trace.borrow().late;
    assert!(
        late.withheld > 0 || !late.delays() || device.serial == 0,
        "completion delay {:?} never withheld an observation",
        late.delay
    );
    late.withheld
}

fn assert_clean(device: VulkanDevice, fixture: &str) {
    withheld(&device);
    let log = device.cx.diagnostic_log();
    drop(device);
    let messages = log.lock().unwrap();
    assert!(messages.is_empty(), "{fixture}: {}", messages.join("\n"));
}

fn source(wgsl: &str, s: &BakedVulkanShader) -> WgpuShaderSource {
    WgpuShaderSource {
        wgsl: wgsl.into(),
        reflection: s.reflection.clone(),
    }
}

#[test]
fn exact_corpus_on_the_same_adapter() {
    let all = fixtures::cases();
    let mut bytes = 0;
    let mut frames = 0;
    for case in &all {
        if std::env::var("EXACT_VULKAN_CASE").is_ok_and(|name| name != case.name) {
            continue;
        }
        let validation = std::env::var_os("EXACT_VULKAN_VALIDATION").is_some();
        let compared = parity(case, false, validation);
        eprintln!(
            "{}: {} frames, {compared} equal bytes",
            case.name,
            case.frames.len()
        );
        bytes += compared;
        frames += case.frames.len();
    }
    assert!(frames > 0, "no fixture selected");
    eprintln!("{frames} frames, {bytes} equal readback bytes");
}

/// The published parity check: every fixture, with core, synchronization and best-practice
/// validation always on, and each device's diagnostics read after it is destroyed.
#[test]
#[ignore = "needs the Khronos validation layer"]
fn validated_corpus_matches_on_the_same_adapter() {
    let all = fixtures::cases();
    let frames: usize = all.iter().map(|case| case.frames.len()).sum();
    let bytes: usize = all.iter().map(|case| parity(case, false, true)).sum();
    assert_eq!((all.len(), frames), (35, 40), "fixture inventory");
    assert_eq!(bytes, all.iter().map(|case| case.bytes).sum::<usize>());
    eprintln!(
        "{} fixtures, {frames} frames, {bytes} equal readback bytes",
        all.len()
    );
}

#[test]
#[should_panic(expected = "differing bytes for readback")]
fn seeded_omitted_draw_is_refused_by_parity() {
    parity(&fixtures::cases()[0], true, false);
}

struct Record {
    reference: WgpuDevice,
    frames: Vec<(SubmissionId, Frame)>,
}

impl Device for Record {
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

#[test]
fn painter_gallery_recordings_match() {
    let mut vk = native(Capabilities::default());
    let mut reference = Record {
        reference: oracle(Capabilities::default()),
        frames: vec![],
    };
    same_adapter(&vk, &reference.reference);
    let (_, artifact) = baked()
        .into_iter()
        .find(|(s, _)| *s == PAINTER_WGSL)
        .unwrap();
    let key = artifact.reflection.key;
    reference
        .reference
        .register_shaders(vec![source(PAINTER_WGSL, &artifact)])
        .unwrap();
    vk.register(vec![artifact]).unwrap();
    let mut painter = Painter::new(key, 100, SubmissionId(100));
    let mut frames = 0;
    let mut bytes = 0;
    let mut expected_replay = oracle(Capabilities::default());
    let (_, artifact) = baked()
        .into_iter()
        .find(|(s, _)| *s == PAINTER_WGSL)
        .unwrap();
    expected_replay
        .register_shaders(vec![source(PAINTER_WGSL, &artifact)])
        .unwrap();
    for (i, (name, list)) in scenes::scenes().into_iter().enumerate() {
        let i = i as u32;
        replay(&mut reference, SubmissionId(1), &canvas::canvas(i, 64, 64));
        painter
            .replay(
                &mut reference,
                Handle::new(i, 1),
                Handle::new(i, 1),
                64,
                64,
                &list,
            )
            .unwrap();
        let expected = replay(&mut reference, SubmissionId(2), &canvas::read(i));
        let mut image = 0;
        for (id, frame) in reference.frames.drain(..) {
            let actual = replay(&mut vk, id, &frame);
            let oracle = replay(&mut expected_replay, id, &frame);
            let compared = pixels(name, &actual, &oracle);
            bytes += compared;
            frames += 1;
            if id == SubmissionId(2) {
                assert_eq!(pixels(name, &oracle, &expected), 64 * 64 * 4);
                image = compared;
            }
        }
        assert_eq!(image, 64 * 64 * 4, "{name}");
    }
    assert_clean(vk, "painter");
    eprintln!("painter: {frames} frames, {bytes} equal readback bytes");
}

#[cfg(debug_assertions)]
#[test]
fn draw_work_counts_spans_and_repeated_state_at_two_sizes() {
    steady_frames(crate::trace::Seed::None);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a steady frame makes no Vulkan object")]
fn seeded_object_per_pass_is_refused_by_the_frame_law() {
    steady_frames(crate::trace::Seed::ObjectPerPass);
}

/// Steady frames: one submission each, a native draw per draw with its spans, repeated state
/// bound once, and no Vulkan object made, counted where every object is made.
#[cfg(debug_assertions)]
fn steady_frames(seed: crate::trace::Seed) {
    use exact_gpu_ring_fixture::case;
    let mut d = native(Capabilities::default());
    d.cx.trace.borrow_mut().seed = seed;
    let shaders = baked();
    let setup = rewrite(&case(1, 15, 0), &shaders);
    let key = setup
        .commands
        .iter()
        .find_map(|c| match c {
            Command::CreateBakedShaderModule(_, key, _) => Some(*key),
            _ => None,
        })
        .unwrap();
    d.register(
        shaders
            .into_iter()
            .filter(|(_, s)| s.reflection.key == key)
            .map(|(_, s)| s)
            .collect(),
    )
    .unwrap();
    replay(&mut d, SubmissionId(1), &setup);
    for draws in [4, 32] {
        let mut frame = case(1, 16, draws);
        let pipeline = frame
            .commands
            .iter()
            .find_map(|c| match c {
                Command::SetPipeline(h) => Some(*h),
                _ => None,
            })
            .unwrap();
        frame.commands = frame
            .commands
            .into_iter()
            .flat_map(|cmd| {
                matches!(cmd, Command::Draw(..))
                    .then_some(Command::SetPipeline(pipeline))
                    .into_iter()
                    .chain([cmd])
            })
            .collect();
        d.reset_counters();
        let made = d.cx.trace.borrow().created;
        let start = Instant::now();
        replay(&mut d, SubmissionId(2), &frame);
        let c = d.counters();
        // Each frame's one command buffer is the only thing allocated.
        let made = d.cx.trace.borrow().created - made - c.command_buffers;
        assert_eq!(made, 0, "a steady frame makes no Vulkan object");
        eprintln!("{draws} draws: {c:?}, wall={:?}", start.elapsed());
        assert_eq!(
            (
                c.command_buffers,
                c.queue_submissions,
                c.completion_signals,
                c.passes
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            (
                c.draws,
                c.descriptor_binds,
                c.pipeline_binds,
                c.group_lookups,
                c.vertex_binds
            ),
            (draws as u64, 1, 1, 1, 2)
        );
        assert_eq!(
            (c.staging_allocations, c.resources, c.views, c.pipelines),
            (0, 0, 0, 0)
        );
        assert_eq!(
            (c.draw_vertices, c.draw_instances),
            (u64::from(draws) * 6, u64::from(draws))
        );
    }
    let diagnostics = d.take_validation_messages();
    assert!(diagnostics.is_empty(), "{}", diagnostics.join("\n"));
}

#[path = "generated.rs"]
mod generated;
#[path = "generated_frames.rs"]
mod generated_frames;
