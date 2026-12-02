//! Each row printed is a row of `admission.tsv`: a frame row holds both executors, which
//! alternate inside one process; a launch row holds one executor, alone in its process. A
//! launch row holds three times (LLP 1187 §3): the submission's, the whole's from just before
//! the executor is asked for its instance, and the device creation's own. A cold launch saves
//! its pipeline cache, after the frame has committed, in a directory the reading makes for
//! its owner alone (`private.rs`), and the warm launch of the same fixture begins with it.
use exact_gpu_device::*;
use exact_gpu_ring_fixture::case;
use exact_gpu_vulkan::{VulkanAdapter, VulkanDevice, read_saved_pipeline_cache};
use exact_gpu_wgpu::WgpuDevice;
use std::{
    fs,
    time::{Duration, Instant},
};

mod ffi {
    pub fn thread_cpu_ns() -> u64 {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }

    /// Opens the device with the pipeline cache this fixture's cold launch saved, which its
    /// caller read through `private::directory`.
    pub fn warm(saved: &[u8]) -> Result<exact_gpu_vulkan::VulkanDevice, String> {
        // SAFETY: This reading's cold launch wrote these bytes from `save_pipeline_cache`, on
        // this device, into a directory it made for its owner alone. They were read back
        // through that directory, opened without following a link and held to be this
        // user's with no access for anyone else, and from a file opened without following a
        // link: no other party can have written them.
        unsafe {
            exact_gpu_vulkan::VulkanDevice::with_trusted_pipeline_cache(Default::default(), saved)
        }
    }
}
#[path = "../../../measurements/frame_blocks.rs"]
mod blocks;
#[path = "private.rs"]
mod private;

const MAX_LOAD: f64 = 40.;
/// The exit status of a reading that is discarded and taken again.
const UNQUALIFIED: i32 = 77;
/// The exit status of a warm launch that is no reading: a pipeline did not come from the cache.
const UNREAD: i32 = 78;
/// The exit status of a cold or reference launch discarded after its pipelines compiled. The
/// system's shader cache has now seen the fixture, so no launch of it would be cold again:
/// the reading goes on with a freshly baked variant, never with this one.
const SPENT: i32 = 79;

fn load() -> [f64; 3] {
    let text = fs::read_to_string("/proc/loadavg").unwrap();
    let mut fields = text.split_whitespace();
    std::array::from_fn(|_| fields.next().unwrap().parse().unwrap())
}

fn start_load(label: &str) -> [f64; 3] {
    let mut before = load();
    if before[0] > MAX_LOAD {
        std::thread::sleep(Duration::from_secs(300));
        before = load();
    }
    if before[0] > MAX_LOAD {
        eprintln!("{label} not started at load {before:?}");
        std::process::exit(UNQUALIFIED);
    }
    before
}

fn finish_load(label: &str, discarded: i32) -> [f64; 3] {
    let after = load();
    if after[0] > MAX_LOAD {
        eprintln!("discard {label} at load {after:?}");
        std::process::exit(discarded);
    }
    after
}

fn triple(values: [f64; 3], digits: usize) -> String {
    values.map(|v| format!("{v:.digits$}")).join(",")
}

fn frame(path: &str) -> Frame {
    decode(&fs::read(path).unwrap()).unwrap()
}

fn native() -> VulkanDevice {
    VulkanDevice::new(Default::default()).unwrap()
}

fn oracle() -> WgpuDevice {
    pollster::block_on(WgpuDevice::new_native_comparison(Default::default())).unwrap()
}

fn setup(native: &mut VulkanDevice, oracle: &mut WgpuDevice, serial: &mut u64, shared: bool) {
    let mut setup = case(1, 15, 0);
    if shared {
        for c in &mut setup.commands {
            if let Command::CreateTexture(h, desc) = c
                && h.index == 0
            {
                desc.usage = desc.usage | TextureUsage::TEXTURE_BINDING;
            }
        }
    }
    blocks::block(oracle, &setup, 1, serial);
    for i in 0..setup.commands.len() {
        if let Command::CreateShaderModule(h, source, caps) = setup.commands[i] {
            let text = std::str::from_utf8(arena(&setup, source).unwrap()).unwrap();
            let key = exact_gpu_manifest::shader_text_key(text);
            setup.commands[i] = Command::CreateBakedShaderModule(h, key, caps);
        }
    }
    blocks::block(native, &setup, 1, serial);
}

/// A phone that reaches moderate thermal status discards the reading.
#[cfg(target_os = "android")]
fn check_temperature(discarded: i32) {
    let out = std::process::Command::new("dumpsys")
        .arg("thermalservice")
        .output()
        .unwrap();
    assert!(out.status.success());
    let status: u32 = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .find_map(|line| line.trim().strip_prefix("Thermal Status: "))
        .unwrap()
        .parse()
        .unwrap();
    if status >= 2 {
        eprintln!("discard reading at thermal status {status}");
        std::process::exit(discarded);
    }
}

#[cfg(not(target_os = "android"))]
fn check_temperature(_discarded: i32) {}

fn timed(
    devices: &mut [&mut dyn Device; 2],
    serial: &mut u64,
    name: &str,
    work: Frame,
    process: usize,
) {
    check_temperature(UNQUALIFIED);
    let before = start_load(name);
    for d in devices.iter_mut() {
        blocks::block(*d, &work, 200, serial);
        blocks::drain(*d, serial);
    }
    let mut samples = [vec![], vec![]];
    for pair in 0..24 {
        check_temperature(UNQUALIFIED);
        let first = (pair + process) % 2;
        for i in [first, 1 - first] {
            samples[i].push(blocks::block(devices[i], &work, 100, serial));
            blocks::drain(devices[i], serial);
        }
    }
    check_temperature(UNQUALIFIED);
    let after = finish_load(name, UNQUALIFIED);
    let paired = blocks::spread(samples[0].iter().zip(&samples[1]).map(|(v, w)| v[0] / w[0]));
    let mut row = format!(
        "frame\t{}\t{name}\t{}\t{}\t{}",
        process + 1,
        triple(before, 2),
        triple(after, 2),
        triple(paired, 5)
    );
    // Vulkan's CPU, wall and off-CPU microseconds a submission, then the reference's.
    for rows in &samples {
        for column in 0..3 {
            let spread = blocks::spread(rows.iter().map(|r| r[column]));
            row += &format!("\t{}", triple(spread, 5));
        }
    }
    println!("{row}");
}

/// What a launch is read over (LLP 1187 §3), in milliseconds: the submission, from the
/// pipeline-creating submit to the commit after all 24 `PipelineReady` replies; the whole,
/// from just before the executor is asked for anything, which is before its instance and its
/// adapter, to that same commit; and of the whole, the time until the device was returned.
fn spans(opening: Instant, opened: Instant, submission: Duration, committed: Instant) -> [f64; 3] {
    let ms = |span: Duration| span.as_secs_f64() * 1000.;
    [submission, committed - opening, opened - opening].map(ms)
}

/// The first frame of 24 pipelines on one executor, which is alone in this process: unseen
/// pipelines, or for a warm launch the ones the cold launch's saved cache holds. A reading
/// that is not started has given no driver the fixture's shaders and is taken again. One
/// discarded after its pipelines compiled is taken again only when it is the warm launch.
///
/// The whole holds nothing of the reading's own. The fixture's files are read and decoded,
/// the saved cache is read and the load is taken before its clock starts, and nothing is
/// printed or saved until the frame has committed. Between the device's creation and the
/// submission this executor registers its shaders; the reference has no such step, and
/// translates its shaders inside the submission.
fn launch(mode: &str, process: usize) {
    let fixture = format!("cold{process}");
    let cache = format!("{fixture}.cache");
    let discarded = if mode == "warm" { UNQUALIFIED } else { SPENT };
    check_temperature(UNQUALIFIED);
    let read;
    let (before, after);
    if mode == "wgpu" {
        let work = frame(&format!("{fixture}.wgpu"));
        before = start_load(mode);
        let opening = Instant::now();
        let mut d = oracle();
        let opened = Instant::now();
        let submission = blocks::first(&mut d, &work);
        read = spans(opening, opened, submission, Instant::now());
        after = finish_load(mode, discarded);
        println!("# {mode} on {}", d.adapter().name);
    } else {
        // The fixture is the one this runner was built against, which is settled before
        // anything saved for it is opened or trusted.
        let manifest = fs::read(format!("{fixture}.exm")).unwrap();
        VulkanDevice::check_manifest(&manifest).unwrap();
        let kept = private::directory(".".as_ref(), mode == "cold").unwrap();
        // The file is read under the envelope's limit, and the device opens with it.
        let saved = (mode == "warm").then(|| {
            let file = private::saved(&kept, &cache, false).unwrap();
            read_saved_pipeline_cache(&file).unwrap()
        });
        let entries = exact_gpu_manifest::decode_vulkan_manifest(&manifest).unwrap();
        let modules = entries.iter().flat_map(|e| &e.modules);
        let (count, words) = modules.fold((0, 0), |(n, w), m| (n + 1, w + m.len()));
        let work = frame(&format!("{fixture}.vulkan"));
        // The load is read before the driver is given any of the fixture's shaders.
        before = start_load(mode);
        let opening = Instant::now();
        let d = match &saved {
            Some(saved) => ffi::warm(saved),
            None => VulkanDevice::new(Default::default()),
        };
        let mut d = d.unwrap();
        let opened = Instant::now();
        // Shader modules are made here, before the submission, as on Metal.
        d.register_manifest(&manifest).unwrap();
        let registered = opened.elapsed();
        let submission = blocks::first(&mut d, &work);
        read = spans(opening, opened, submission, Instant::now());
        after = finish_load(mode, discarded);
        println!("# {mode} on {} {:?}", d.name(), d.profile());
        let made = d.pipeline_cache();
        assert_eq!(
            made.loaded,
            mode == "warm",
            "a warm launch begins with the saved cache: {:?}",
            made.refusal
        );
        println!(
            "# registration\t{}\t{mode}\t{:.6} ms\t{count} modules\t{} B",
            process + 1,
            registered.as_secs_f64() * 1000.,
            words * 4
        );
        println!(
            "# cache\t{}\t{mode}\t{} pipelines\t{} reported\t{} from the cache whole\t{} in every stage",
            process + 1,
            made.created,
            made.reported,
            made.hits,
            made.stage_hits
        );
        if let Some(unread) = d.unread_warm_launch().filter(|_| mode == "warm") {
            // LLP 1187 §3: a warm launch is read only when the cache served every pipeline
            // whole, and the record says why this one was not.
            println!(
                "# warm launch\t{}\tnot read: {unread}\t{:.6} ms\t{:.6} ms from before its device\t{:.6} ms of that to the device",
                process + 1,
                read[0],
                read[1],
                read[2]
            );
            std::process::exit(UNREAD);
        }
        if mode == "cold" {
            // Saving is not part of a launch.
            let bytes = d.save_pipeline_cache().unwrap();
            let mut file = private::saved(&kept, &cache, true).unwrap();
            std::io::Write::write_all(&mut file, &bytes).unwrap();
            println!("# cache\t{}\tsaved\t{} B", process + 1, bytes.len());
        }
    }
    check_temperature(discarded);
    println!(
        "launch\t{}\t{mode}\t{}\t{}\t{:.6}\t{:.6}\t{:.6}",
        process + 1,
        triple(before, 2),
        triple(after, 2),
        read[0],
        read[1],
        read[2]
    );
}

/// What a clock started before the device alone would leave out of a launch: the instance
/// and the adapter, asked for by one executor alone in this process and dropped, with no
/// device made. Each executor asks as its launch does, this one for the adapter its device
/// opens on and the reference for the adapter a headless device gets. The reference gives
/// its adapter's name only once both are dropped, so both executors are read to the drop,
/// and this one also before it.
fn adapter(mode: &str, process: usize) {
    check_temperature(UNQUALIFIED);
    let before = start_load(mode);
    let opening = Instant::now();
    let (name, held) = if mode == "wgpu-adapter" {
        let found = pollster::block_on(exact_gpu_wgpu::find_adapter());
        (found.expect("an adapter").name, None)
    } else {
        let found = VulkanAdapter::select(Default::default(), None).unwrap();
        let selected = opening.elapsed();
        (found.name(), Some(selected))
    };
    let dropped = opening.elapsed();
    let after = finish_load(mode, UNQUALIFIED);
    let ms = |span: Duration| format!("{:.6}", span.as_secs_f64() * 1000.);
    println!(
        "# adapter\t{}\t{mode}\t{}\t{}\t{} ms to the instance and the adapter, dropped\t{} ms before the drop\t{name}",
        process + 1,
        triple(before, 2),
        triple(after, 2),
        ms(dropped),
        held.map_or("-".into(), ms)
    );
}

/// One command buffer, submission and completion signal a frame that encodes work, and none
/// for an empty frame, over the frames of each kind, or of the one kind named. A kind named
/// with zero frames is the control whose calls a coverage build subtracts from a counted run.
#[cfg(debug_assertions)]
fn counts(
    d: &mut VulkanDevice,
    w: &mut WgpuDevice,
    serial: &mut u64,
    only: Option<&str>,
    frames: u64,
) {
    let empty = || Frame {
        commands: vec![],
        bytes: vec![],
    };
    let mut read = empty();
    read.commands.push(Command::ReadTexture {
        texture: Handle::new(0, 1),
        into: 0,
    });
    let mut shared = empty();
    shared.commands.push(Command::Present {
        target: PresentTarget::SharedTexture(Handle::new(0, 1)),
    });
    for (name, work) in [
        ("draw", case(1, 16, 4)),
        ("empty", empty()),
        ("upload", case(1, 3, 4096)),
        ("readback", read),
        ("shared", shared),
    ] {
        if only.is_some_and(|kind| name != kind) {
            continue;
        }
        if only.is_some() {
            // The control and the counted run reach their drains from the same workload.
            blocks::block(d, &work, 1, serial);
            blocks::block(w, &work, 1, serial);
        }
        d.reset_counters();
        if frames > 0 {
            blocks::block(d, &work, frames, serial);
        }
        let c = d.counters();
        let n = if name == "empty" { 0 } else { frames };
        assert_eq!(
            (c.command_buffers, c.queue_submissions, c.completion_signals),
            (n, n, n)
        );
        blocks::drain(d, serial);
        let before = w.upload_encoders();
        if frames > 0 {
            blocks::block(w, &work, frames, serial);
        }
        let uploads = w.upload_encoders() - before;
        blocks::drain(w, serial);
        println!(
            "{name} Vulkan {} buffers, wgpu {frames} commits and {uploads} upload encoders",
            c.command_buffers
        );
    }
}

pub fn run() {
    let mut args = std::env::args().skip(1);
    let mode = args
        .next()
        .expect("cpu, cold, warm, wgpu, adapter, wgpu-adapter or counts");
    let process: usize = args.next().expect("process 0, 1 or 2").parse().unwrap();
    assert!(process < 3);
    if matches!(mode.as_str(), "cold" | "warm" | "wgpu") {
        return launch(&mode, process);
    }
    if matches!(mode.as_str(), "adapter" | "wgpu-adapter") {
        return adapter(&mode, process);
    }
    let mut native = native();
    let mut oracle = oracle();
    assert_eq!(native.adapter_identity(), oracle.adapter_identity());
    assert_eq!(native.name(), oracle.adapter().name);
    println!("# {} {:?}", native.name(), native.profile());
    native
        .register_manifest(&fs::read("quad.exm").unwrap())
        .unwrap();
    let mut serial = 0;
    setup(&mut native, &mut oracle, &mut serial, mode == "counts");
    match mode.as_str() {
        "cpu" => {
            let mut devices: [&mut dyn Device; 2] = [&mut native, &mut oracle];
            for (name, work) in [("steady", case(1, 17, 4)), ("heavy", case(1, 16, 2000))] {
                timed(&mut devices, &mut serial, name, work, process);
            }
        }
        #[cfg(debug_assertions)]
        "counts" => {
            let kind = args.next();
            let frames = args.next().map_or(600, |n| n.parse().unwrap());
            counts(
                &mut native,
                &mut oracle,
                &mut serial,
                kind.as_deref(),
                frames,
            )
        }
        _ => panic!("unknown mode {mode}"),
    }
}
