//! The executor's own checks, each run under the debug layer with GPU-based validation; a
//! message the layer stores fails the check. Direct3D 12 gives a process one device per
//! adapter, so its messages belong to whichever check holds it: each check that opens a
//! device holds `serial()` for its whole run.
use super::*;
use exact_gpu_bake::{DxilCompiler, bake_dxil};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[path = "barriers.rs"]
mod barriers;
#[path = "bounds.rs"]
mod bounds;
#[path = "contract.rs"]
mod contract;
#[path = "failures_sweep.rs"]
mod failures_sweep;
#[path = "generated.rs"]
mod generated;
#[path = "lifetimes.rs"]
mod lifetimes;
#[path = "lifetimes_sweep.rs"]
mod lifetimes_sweep;
#[path = "painter.rs"]
mod painter;
#[path = "parity.rs"]
mod parity;
#[path = "present.rs"]
mod present;
#[path = "refusals.rs"]
mod refusals;

/// One check at a time holds the process's device.
pub(super) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static DEVICE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    DEVICE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Faults a check injects into the executor itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seed {
    None,
    /// The state tracker breaks one of its rules.
    Tracker(crate::states::Rule),
    /// Stages each buffer write as one run in a chunk at least its size.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    LongRuns,
    /// Fails a frame's second buffer allocation.
    FailSecondAllocation,
    /// Observes completion no further than this value.
    HoldCompletion(u64),
    /// Holds completion as `HoldCompletion`, and releases a destroyed bind group's
    /// descriptor slots at once.
    EarlySlots(u64),
    /// Preflight ignores the resource binding tier.
    IgnoreBindingTier,
    /// Resizing or detaching a surface does not wait for its fence value.
    DetachUnwaited,
    /// Fails a frame's upload reservation, as `FailReservation`, and keeps no account of the
    /// surfaces it acquired.
    ForgetAcquisition,
    /// Records each command's batch two commands early.
    EarlyBatches,
    /// Releases the surfaces at teardown without waiting for their presents.
    ReleaseSurfacesAtDrop,
    /// Issues the batch of a pass's resolve point after the native resolve.
    LateResolveBarriers,
    /// Issues each batch's transitions in reverse order.
    ReorderedBatches,
    /// Bind groups hold the textures and buffers they name.
    GroupsHoldWhatTheyName,
    /// Bind groups hold the views they name.
    GroupsHoldViews,
    /// A frame whose signal fails after its list executed is refused.
    RefuseExecuted,
    /// Acquisitions no queued frame follows are not returned.
    ForgetCredits,
    /// Resizing or detaching a surface waits for fence value zero.
    DetachWaitsForZero,
    /// Drops each completed upload chunk instead of keeping it for reuse.
    DropChunks,
    /// Drops each delivered readback buffer instead of keeping it for reuse.
    DropReadbackBuffers,
    /// Reads the fence as a removed device does.
    Removed,
    /// Releases the frames in flight when the device is lost.
    ReleaseOnLoss,
    /// Fails a frame's upload reservation.
    FailReservation,
    /// Fails the reopening of the adapter during recovery.
    FailReopen,
    /// Leaves the last colour target out of each native pipeline description.
    DropNativeTarget,
}

impl Seed {
    pub fn completion_limit(self) -> u64 {
        match self {
            Seed::HoldCompletion(value) | Seed::EarlySlots(value) => value,
            _ => u64::MAX,
        }
    }
}

/// The device every check uses. `EXACT_D3D12_BREAK=0` turns break-on-error off, so that
/// a failing check reports the debug layer's messages instead of stopping the process.
pub(super) fn native(caps: Capabilities) -> D3d12Device {
    if std::env::var("EXACT_D3D12_BREAK").as_deref() == Ok("0") {
        return observed(caps);
    }
    D3d12Device::with_debug_layer(caps).unwrap()
}

/// The same device with break-on-error off, for checks that must observe a message.
pub(super) fn observed(caps: Capabilities) -> D3d12Device {
    D3d12Device::open(
        caps,
        DebugLayer {
            layer: true,
            gpu_validation: true,
            break_on_error: false,
        },
    )
    .unwrap()
}

/// Bakes each distinct shader once per process.
pub(super) fn bake(wgsl: &str, layouts: &[Vec<VertexLayout>]) -> BakedDxilShader {
    thread_local! {
        static BAKED: std::cell::RefCell<BTreeMap<(String, String), BakedDxilShader>> = Default::default();
    }
    let id = (wgsl.to_string(), format!("{layouts:?}"));
    if let Some(found) = BAKED.with(|b| b.borrow().get(&id).cloned()) {
        return found;
    }
    let compiler = DxilCompiler::find().unwrap();
    let refs: Vec<_> = layouts.iter().map(Vec::as_slice).collect();
    let baked = bake_dxil(wgsl, &refs, &compiler)
        .unwrap_or_else(|e| panic!("cannot bake fixture shader: {e}\n{wgsl}"));
    BAKED.with(|b| b.borrow_mut().insert(id, baked.clone()));
    baked
}

/// Bakes every source module of the frames with the vertex layouts its pipelines name, and
/// returns the frames with each module created by key, and the records by source text.
pub(super) fn baked_frames(frames: &[Frame]) -> (Vec<Frame>, Vec<(String, BakedDxilShader)>) {
    let mut layouts = BTreeMap::<String, Vec<Vec<VertexLayout>>>::new();
    for frame in frames {
        let mut texts = BTreeMap::new();
        for c in &frame.commands {
            match c {
                Command::CreateShaderModule(h, source, _) => {
                    let text = std::str::from_utf8(arena(frame, *source).unwrap()).unwrap();
                    texts.insert(*h, text.to_string());
                    layouts.entry(text.to_string()).or_default();
                }
                Command::CreateRenderPipeline(_, d) => {
                    if let Some(text) = texts.get(&d.shader) {
                        let list = layouts.get_mut(text).unwrap();
                        if !list.contains(&d.vertices) {
                            list.push(d.vertices.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let records: Vec<_> = layouts
        .into_iter()
        .map(|(text, mut list)| {
            if list.is_empty() {
                list.push(vec![]);
            }
            let record = bake(&text, &list);
            (text, record)
        })
        .collect();
    let rewritten = frames
        .iter()
        .map(|frame| {
            let mut out = frame.clone();
            for c in &mut out.commands {
                if let Command::CreateShaderModule(h, source, caps) = c {
                    let text = arena(frame, *source).unwrap();
                    let key = records
                        .iter()
                        .find(|(t, _)| t.as_bytes() == text)
                        .unwrap()
                        .1
                        .reflection
                        .key;
                    *c = Command::CreateBakedShaderModule(*h, key, *caps);
                }
            }
            out
        })
        .collect();
    (rewritten, records)
}

/// Submits a frame and polls until it is committed and every readback has arrived.
pub(super) fn replay(d: &mut impl Device, id: SubmissionId, frame: &Frame) -> Vec<Reply> {
    let expected = frame
        .commands
        .iter()
        .filter(|c| matches!(c, Command::ReadTexture { .. }))
        .count();
    d.submit(id, frame);
    let deadline = Instant::now() + Duration::from_secs(30);
    let (mut out, mut committed, mut readbacks) = (Vec::new(), false, 0);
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
    out
}

/// Waits for the queue, then fails on any debug-layer message.
pub(super) fn assert_clean(mut device: D3d12Device, check: &str) {
    device.wait_idle().unwrap();
    let messages = device.take_debug_messages();
    assert!(messages.is_empty(), "{check}: {}", messages.join("\n"));
}

pub(super) fn readback(replies: &[Reply]) -> Vec<u8> {
    replies
        .iter()
        .find_map(|r| match &r.body {
            ReplyBody::Readback { bytes, .. } => Some(bytes.clone()),
            _ => None,
        })
        .expect("readback")
}

pub(super) fn h<K>(index: u32) -> Handle<K> {
    Handle::new(index, 1)
}

/// A 4 x 4 target cleared to a colour and read back.
pub(super) fn clear_frame(target_usage: TextureUsage) -> Frame {
    let red = [1., 0., 0., 1.].map(Scalar::new);
    Frame {
        commands: vec![
            Command::CreateTexture(
                h(0),
                TextureDesc {
                    size: Size {
                        width: 4,
                        height: 4,
                    },
                    format: Format::Rgba8Unorm,
                    usage: target_usage,
                    samples: SampleCount::One,
                    layers: 0,
                },
            ),
            Command::CreateTextureView(h(0), h(0)),
            Command::BeginRenderPass(PassDesc {
                colors: vec![ColorAttachment {
                    view: h(0),
                    resolve: None,
                    load: ColorLoad::Clear(red),
                    store: Store::Store,
                }],
                depth: None,
                reads: vec![],
                pass: 0,
            }),
            Command::EndRenderPass,
            Command::ReadTexture {
                texture: h(0),
                into: 7,
            },
        ],
        bytes: vec![],
    }
}

pub(super) const ATTACHMENT: TextureUsage =
    TextureUsage(TextureUsage::RENDER_ATTACHMENT.0 | TextureUsage::COPY_SRC.0);

/// Unsafe code is confined to the FFI module, each block under a safety comment, within its
/// ceiling (LLP 1187 D7). Returns the blocks counted, or the first rule a source breaks.
fn unsafe_blocks(files: &[(&str, &str)]) -> Result<usize, String> {
    let mut blocks = 0;
    for (name, text) in files {
        let lines: Vec<_> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if !(code.contains("unsafe {")
                || code.contains("unsafe fn")
                || code.contains("unsafe impl"))
            {
                continue;
            }
            if *name != "ffi.rs" && !name.starts_with("ffi/") {
                return Err(format!(
                    "{name}:{}: unsafe code outside the FFI module",
                    n + 1
                ));
            }
            if !lines[n.saturating_sub(6)..n]
                .iter()
                .any(|l| l.contains("// SAFETY"))
            {
                return Err(format!(
                    "{name}:{}: unsafe block without a safety comment",
                    n + 1
                ));
            }
            blocks += 1;
        }
    }
    Ok(blocks)
}

/// Six of them make, acquire, resize and release a swap chain and fetch its buffers; one, in
/// test builds only, reads back the transitions each native barrier call passes.
const UNSAFE_CEILING: usize = 59;

#[test]
fn unsafe_code_stays_in_the_ffi_module() {
    // Every source of the crate: `src` and the FFI module's own directory.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = vec![];
    for (dir, prefix) in [(src.clone(), ""), (src.join("ffi"), "ffi/")] {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().is_some_and(|x| x == "rs") {
                let name = format!("{prefix}{}", p.file_name().unwrap().to_string_lossy());
                sources.push((name, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    for entry in std::fs::read_dir(&src).unwrap() {
        let p = entry.unwrap().path();
        assert!(
            !p.is_dir() || p.file_name().is_some_and(|n| n == "ffi"),
            "{p:?}: a source directory the check does not read"
        );
    }
    let files: Vec<_> = sources
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let blocks = unsafe_blocks(&files).unwrap();
    assert!(
        blocks <= UNSAFE_CEILING,
        "{blocks} unsafe blocks, ceiling {UNSAFE_CEILING}"
    );
    // Seeded: a block in another module, and one without its comment, are refused.
    let error = unsafe_blocks(&[("encode.rs", "fn f() { unsafe { g() } }")]).unwrap_err();
    assert!(error.contains("outside the FFI module"), "{error}");
    let error = unsafe_blocks(&[("ffi.rs", "fn f() {\n    unsafe { g() }\n}")]).unwrap_err();
    assert!(error.contains("without a safety comment"), "{error}");
}

#[test]
fn opens_with_the_debug_layer() {
    let _serial = serial();
    let device = native(Capabilities::default());
    let (name, adapter) = device.adapter();
    eprintln!(
        "adapter {name:?} vendor {:#x} device {:#x}",
        adapter.vendor, adapter.device
    );
    assert!(!device.compiles_source());
    let startup = device.debug_startup().join("\n");
    assert!(
        startup.contains("GPU-Based Validation is enabled"),
        "{startup}"
    );
    assert_clean(device, "open");
}

#[test]
fn clears_and_reads_back() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let replies = replay(&mut device, SubmissionId(1), &clear_frame(ATTACHMENT));
    assert_eq!(readback(&replies), [255, 0, 0, 255].repeat(16));
    #[cfg(debug_assertions)]
    {
        let c = device.counters();
        assert_eq!((c.command_lists, c.submissions), (1, 1));
    }
    assert_clean(device, "clear");
}

/// A frame that records nothing makes no command list and signals nothing (LLP 1187 D4.1).
#[test]
fn empty_and_creation_frames_record_nothing() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let mut frame = clear_frame(ATTACHMENT);
    frame.commands.truncate(2);
    replay(
        &mut device,
        SubmissionId(1),
        &Frame {
            commands: vec![],
            bytes: vec![],
        },
    );
    replay(&mut device, SubmissionId(2), &frame);
    #[cfg(debug_assertions)]
    assert_eq!(device.counters().command_lists, 0);
    assert_clean(device, "empty");
}

/// Poll reads the fence without waiting: with completion held back, a submitted readback is
/// not delivered, and it is once completion advances.
#[test]
fn poll_reads_completion_without_waiting() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    device.seed = Seed::HoldCompletion(0);
    device.submit(SubmissionId(1), &clear_frame(ATTACHMENT));
    let started = Instant::now();
    let replies = device.poll();
    assert!(started.elapsed() < Duration::from_millis(50), "poll waited");
    assert!(matches!(
        replies.last().map(|r| &r.body),
        Some(ReplyBody::Committed)
    ));
    device.wait_idle().unwrap();
    assert!(device.poll().is_empty(), "delivered past held completion");
    device.seed = Seed::None;
    let replies = device.poll();
    assert_eq!(readback(&replies), [255, 0, 0, 255].repeat(16));
    assert_clean(device, "poll");
}

/// Seeded: the second of a frame's two buffer allocations fails. The frame is refused at
/// that command, nothing is published, and both handles stay available.
#[test]
fn seeded_second_allocation_failure_publishes_nothing() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    let buffer = |i| {
        Command::CreateBuffer(
            h(i),
            BufferDesc {
                size: 64,
                usage: BufferUsage::VERTEX,
            },
        )
    };
    let frame = Frame {
        commands: vec![buffer(0), buffer(1)],
        bytes: vec![],
    };
    device.seed = Seed::FailSecondAllocation;
    device.submit(SubmissionId(1), &frame);
    let replies = device.poll();
    assert!(
        matches!(&replies[..], [Reply { body: ReplyBody::Refused(r), .. }] if r.command_index == 1),
        "{replies:?}"
    );
    assert!(device.objects.is_empty());
    device.seed = Seed::None;
    replay(&mut device, SubmissionId(2), &frame);
    assert_eq!(device.objects.len(), 2);
    assert_clean(device, "allocation");
}

/// A tracker that drops every barrier into the copy-source state.
const DROPPED_COPY_SOURCE: Seed = Seed::Tracker(crate::states::Rule::DropCopySource);

/// The debug-layer check catches a seeded missing barrier: reading a render target back
/// without moving it to the copy-source state is reported, and the unseeded frame is clean.
#[test]
fn seeded_missing_transition_is_reported_by_the_debug_layer() {
    let _serial = serial();
    let mut device = observed(Capabilities::default());
    device.seed = DROPPED_COPY_SOURCE;
    device.submit(SubmissionId(1), &clear_frame(ATTACHMENT));
    device.wait_idle().unwrap();
    let messages = device.take_debug_messages();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("COPY_SOURCE") || m.contains("state")),
        "no debug-layer report: {messages:?}"
    );
    drop(device);
    let mut device = observed(Capabilities::default());
    replay(&mut device, SubmissionId(1), &clear_frame(ATTACHMENT));
    assert_clean(device, "unseeded");
}

/// With break-on-error on, the same seeded frame stops the process at the call: a child
/// process running it ends before its harness reports, with the status the layer's break
/// leaves when no debugger is attached (2170 on the tested system), while the unseeded
/// frame under break-on-error passes.
#[test]
fn break_on_error_stops_the_process() {
    let run = |test: &str| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                test,
                "--include-ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env_remove("EXACT_D3D12_BREAK")
            .output()
            .unwrap()
    };
    let child = run("tests::seeded_frame_under_break_on_error");
    let out = String::from_utf8_lossy(&child.stdout);
    eprintln!("seeded child status {:?}", child.status.code());
    assert!(
        !child.status.success() && !out.contains("test result:"),
        "{out}"
    );
    let child = run("tests::clears_and_reads_back");
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
}

#[test]
#[ignore = "run by break_on_error_stops_the_process in a child process"]
fn seeded_frame_under_break_on_error() {
    let _serial = serial();
    let mut device = native(Capabilities::default());
    device.seed = DROPPED_COPY_SOURCE;
    device.submit(SubmissionId(1), &clear_frame(ATTACHMENT));
    device.wait_idle().unwrap();
}

/// Steady frames each writing 64 KiB into a retained 1 MiB buffer: after the first frames
/// in flight, no upload chunk is made, each frame records one list and one submission, and
/// the bytes uploaded are the bytes written. Seeded: dropping completed chunks breaks it.
#[cfg(debug_assertions)]
#[test]
fn steady_uploads_make_no_chunk_after_warmup() {
    let _serial = serial();
    fn run(seed: Seed) -> (u64, Counters) {
        let mut device = native(Capabilities::default());
        device.seed = seed;
        let create = Frame {
            commands: vec![Command::CreateBuffer(
                h(0),
                BufferDesc {
                    size: 1 << 20,
                    usage: BufferUsage::COPY_DST | BufferUsage::VERTEX,
                },
            )],
            bytes: vec![],
        };
        replay(&mut device, SubmissionId(1), &create);
        let write = |n: u8| Frame {
            commands: vec![Command::WriteBuffer {
                buffer: h(0),
                offset: u64::from(n % 8) * 65_536,
                bytes: ByteRange {
                    offset: 0,
                    length: 65_536,
                },
            }],
            bytes: vec![n; 65_536],
        };
        for n in 0..4 {
            device.submit(SubmissionId(2 + u64::from(n)), &write(n));
            device.poll();
        }
        let warm = device.counters();
        for n in 4..104 {
            device.submit(SubmissionId(2 + u64::from(n)), &write(n));
            device.poll();
        }
        let steady = device.counters();
        let made = steady.upload_chunks - warm.upload_chunks;
        assert_eq!(steady.command_lists - warm.command_lists, 100);
        assert_eq!(steady.submissions - warm.submissions, 100);
        assert_eq!(steady.upload_bytes - warm.upload_bytes, 100 * 65_536);
        assert_clean(device, "uploads");
        (made, steady)
    }
    let (made, steady) = run(Seed::None);
    assert_eq!(made, 0, "upload chunks made after warmup: {steady:?}");
    let (made, _) = run(Seed::DropChunks);
    assert!(made > 0, "the seeded executor made no chunk");
}

/// The acceptance scene of `generation`, presenting to a shared texture as the offscreen
/// corpus does.
pub(super) fn scene(generation: u32) -> Frame {
    let mut frame = exact_gpu_web_fixture::scene(generation);
    let Some(Command::Present {
        target: PresentTarget::Surface { texture, .. },
    }) = frame.commands.last().cloned()
    else {
        panic!("the scene presents last");
    };
    *frame.commands.last_mut().unwrap() = Command::Present {
        target: PresentTarget::SharedTexture(texture),
    };
    for c in &mut frame.commands {
        if let Command::CreateTexture(h, d) = c
            && *h == texture
        {
            d.usage = d.usage | TextureUsage::TEXTURE_BINDING;
        }
    }
    frame
}

/// A device removed through the public debug entry point faults the oldest submission in
/// flight, replies `DeviceLost` once and refuses new work, keeping its frames in flight;
/// recovery releases the removed device, opens the adapter again and advances the
/// generation, and the rebuilt scene reproduces the same bytes. The layer's only reports are
/// of the removal. Seeded: an executor that releases its frames in flight at the loss is
/// caught.
#[test]
fn removal_faults_the_oldest_and_recovery_rebuilds() {
    let _serial = serial();
    fn run(seed: Seed) -> Result<(), String> {
        let (frames, records) = baked_frames(&[scene(1)]);
        let mut device = observed(Capabilities::default());
        device.register_shaders(records.into_iter().map(|(_, r)| r).collect())?;
        let before = readback(&replay(&mut device, SubmissionId(1), &frames[0]));
        let mut held = clear_frame(ATTACHMENT);
        for c in &mut held.commands {
            match c {
                Command::CreateTexture(h, _) => *h = Handle::new(900, 1),
                Command::CreateTextureView(v, t) => {
                    (*v, *t) = (Handle::new(900, 1), Handle::new(900, 1))
                }
                Command::BeginRenderPass(p) => p.colors[0].view = Handle::new(900, 1),
                Command::ReadTexture { texture, .. } => *texture = Handle::new(900, 1),
                _ => {}
            }
        }
        device.seed = Seed::HoldCompletion(device.completed);
        device.submit(SubmissionId(2), &held);
        device.poll();
        if seed == Seed::ReleaseOnLoss {
            device.seed = seed;
            device.lose("seeded removal".into());
        } else {
            device.cx().remove_device();
        }
        let replies = device.poll();
        let lost = replies
            .iter()
            .filter(|r| matches!(r.body, ReplyBody::DeviceLost { generation: 1 }))
            .count();
        let faulted = replies
            .iter()
            .any(|r| r.submission == SubmissionId(2) && matches!(r.body, ReplyBody::Fault { .. }));
        if lost != 1 || !faulted {
            return Err(format!("loss replies: {replies:?}"));
        }
        if device.flight.len() != 1 {
            return Err("the frame in flight was released at the loss".into());
        }
        device.submit(SubmissionId(3), &clear_frame(ATTACHMENT));
        if !matches!(
            &device.poll()[..],
            [Reply {
                body: ReplyBody::Refused(_),
                ..
            }]
        ) {
            return Err("a lost device accepted work".into());
        }
        device.seed = Seed::None;
        let reports = device.take_debug_messages();
        eprintln!("removal reports: {reports:?}");
        if let Some(other) = reports.iter().find(|m| !m.to_lowercase().contains("remov")) {
            return Err(format!("a report other than the removal: {other}"));
        }
        device.recover_device()?;
        assert_eq!(device.generation(), 2);
        let (frames, _) = baked_frames(&[scene(2)]);
        let after = readback(&replay(&mut device, SubmissionId(4), &frames[0]));
        if after != before {
            return Err("the rebuilt scene differs".into());
        }
        assert_clean(device, "removal");
        Ok(())
    }
    run(Seed::None).unwrap();
    let error = run(Seed::ReleaseOnLoss).unwrap_err();
    assert!(
        error.contains("released at the loss") || error.contains("loss replies"),
        "{error}"
    );
}

/// Steady drawn frames with retained objects make no resource, pipeline, root signature,
/// readback buffer or upload chunk after warmup, and record one list and one draw each.
/// Seeded: dropping delivered readback buffers breaks it.
#[cfg(debug_assertions)]
#[test]
fn steady_draws_make_no_object_after_warmup() {
    let _serial = serial();
    fn run(seed: Seed) -> (Counters, Counters) {
        let record = triangle_record();
        let mut device = native(Capabilities::default());
        device.register_shaders(vec![record.clone()]).unwrap();
        let setup = triangle_frame(record.reflection.key);
        replay(&mut device, SubmissionId(1), &setup);
        device.seed = seed;
        let at = setup
            .commands
            .iter()
            .position(|c| matches!(c, Command::BeginRenderPass(_)))
            .unwrap();
        let steady = Frame {
            commands: setup.commands[at..].to_vec(),
            bytes: vec![],
        };
        for n in 0..4 {
            replay(&mut device, SubmissionId(2 + n), &steady);
        }
        let warm = device.counters();
        for n in 4..54 {
            replay(&mut device, SubmissionId(2 + n), &steady);
        }
        let end = device.counters();
        assert_clean(device, "steady draws");
        (warm, end)
    }
    let (warm, end) = run(Seed::None);
    assert_eq!(
        (
            end.resources,
            end.pipelines,
            end.root_signatures,
            end.readback_buffers,
            end.upload_chunks
        ),
        (
            warm.resources,
            warm.pipelines,
            warm.root_signatures,
            warm.readback_buffers,
            warm.upload_chunks
        ),
        "objects made after warmup"
    );
    assert_eq!(
        (
            end.command_lists - warm.command_lists,
            end.draws - warm.draws
        ),
        (50, 50)
    );
    let (warm, end) = run(Seed::DropReadbackBuffers);
    assert!(
        end.readback_buffers > warm.readback_buffers,
        "the seeded executor made no buffer"
    );
}

const TRIANGLE: &str = "struct Out { @builtin(position) p: vec4f, @location(0) c: vec4f }
@group(0) @binding(0) var<uniform> tint: vec4f;
@vertex fn vs(@location(0) p: vec2f, @builtin(vertex_index) i: u32) -> Out {
    return Out(vec4f(p, 0., 1.), vec4f(f32(i % 3u) / 2., 1., 0., 1.));
}
@fragment fn fs(o: Out) -> @location(0) vec4f { return o.c * tint; }";

/// A baked pipeline draws a triangle covering the lower-left half of an 8 x 8 target, with a
/// uniform and a vertex buffer.
pub(super) fn triangle_frame(key: ShaderKey) -> Frame {
    let mut bytes = Vec::new();
    let mut put = |data: &[u8]| {
        let at = bytes.len() as u32;
        bytes.extend_from_slice(data);
        ByteRange {
            offset: at,
            length: data.len() as u32,
        }
    };
    let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>();
    let vertices = put(&floats(&[-1., -1., 1., -1., -1., 1.]));
    let tint = put(&floats(&[1., 1., 1., 1.]));
    let (vs, fs) = (put(b"vs"), put(b"fs"));
    let mut frame = clear_frame(ATTACHMENT | TextureUsage::COPY_SRC);
    frame.commands.truncate(2);
    let Command::CreateTexture(_, desc) = &mut frame.commands[0] else {
        unreachable!()
    };
    desc.size = Size {
        width: 8,
        height: 8,
    };
    let layout = VertexLayout {
        stride: 8,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x2,
            offset: 0,
            location: 0,
        }],
    };
    frame.commands.extend([
        Command::CreateBuffer(
            h(0),
            BufferDesc {
                size: 24,
                usage: BufferUsage::VERTEX | BufferUsage::COPY_DST,
            },
        ),
        Command::CreateBuffer(
            h(1),
            BufferDesc {
                size: 16,
                usage: BufferUsage::UNIFORM | BufferUsage::COPY_DST,
            },
        ),
        Command::WriteBuffer {
            buffer: h(0),
            offset: 0,
            bytes: vertices,
        },
        Command::WriteBuffer {
            buffer: h(1),
            offset: 0,
            bytes: tint,
        },
        Command::CreateBakedShaderModule(h(0), key, Capabilities::default()),
        Command::CreateBindGroupLayout(
            h(0),
            vec![BindingLayout {
                binding: 0,
                visibility: Stages::Fragment,
                kind: BindingKind::Uniform,
            }],
        ),
        Command::CreateBindGroup(
            h(0),
            h(0),
            vec![Binding {
                binding: 0,
                resource: BindingResource::Buffer(h(1), 0, 16),
            }],
        ),
        Command::CreatePipelineLayout(h(0), vec![h(0)]),
        Command::CreateRenderPipeline(
            h(0),
            PipelineDesc {
                layout: h(0),
                shader: h(0),
                vertex_entry: vs,
                fragment_entry: Some(fs),
                vertices: vec![layout],
                targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: None,
                    write_mask: 0xf,
                }],
                depth: None,
                topology: Topology::TriangleList,
                strip_index: None,
                samples: SampleCount::One,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ),
        Command::BeginRenderPass(PassDesc {
            colors: vec![ColorAttachment {
                view: h(0),
                resolve: None,
                load: ColorLoad::Clear([Scalar::new(0.); 4]),
                store: Store::Store,
            }],
            depth: None,
            reads: vec![],
            pass: 0,
        }),
        Command::SetPipeline(h(0)),
        Command::SetBindGroup(0, h(0)),
        Command::SetVertexBuffer(0, h(0), 0, 24),
        Command::Draw(Span { start: 0, end: 3 }, Span { start: 0, end: 1 }),
        Command::EndRenderPass,
        Command::ReadTexture {
            texture: h(0),
            into: 1,
        },
    ]);
    frame.bytes = bytes;
    frame
}

pub(super) fn triangle_record() -> BakedDxilShader {
    let layout = VertexLayout {
        stride: 8,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32x2,
            offset: 0,
            location: 0,
        }],
    };
    bake(TRIANGLE, &[vec![layout]])
}

#[test]
fn baked_pipeline_draws_a_triangle() {
    let _serial = serial();
    let record = triangle_record();
    let mut device = native(Capabilities::default());
    device.register_shaders(vec![record.clone()]).unwrap();
    let replies = replay(
        &mut device,
        SubmissionId(1),
        &triangle_frame(record.reflection.key),
    );
    let pixels = readback(&replies);
    let lit = pixels.chunks(4).filter(|p| p[3] == 255).count();
    // Pixel centres strictly inside the lower-left half: 28 of 64, by the top-left rule.
    assert_eq!(lit, 28, "{pixels:?}");
    assert_clean(device, "triangle");
}

/// Registration refuses a record whose container no longer carries a valid signature
/// digest, before any driver call.
#[test]
fn seeded_unsigned_container_is_refused_at_registration() {
    let _serial = serial();
    let mut record = triangle_record();
    record.containers[0][4..20].fill(0);
    let mut device = native(Capabilities::default());
    let error = device.register_shaders(vec![record]).unwrap_err();
    assert!(error.contains("unsigned"), "{error}");
    assert!(device.shaders.is_empty());
    assert_clean(device, "registration");
}
