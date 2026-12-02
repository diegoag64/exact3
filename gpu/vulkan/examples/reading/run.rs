//! Each row printed is a row of `admission.tsv`: a frame row holds both executors, which
//! alternate inside one process; a launch row holds one executor, alone in its process. A
//! launch row holds three times (LLP 1187 §3): the submission's, the whole's from just before
//! the executor is asked for its instance, and the device creation's own. A cold launch saves
//! its pipeline cache, after the frame has committed, in a directory the reading makes for
//! its owner alone (`private.rs`), and the warm launch of the same fixture begins with it.
//!
//! The frame bar counts work (LLP 1187 §3): a frame is held to the reference's by the cycles
//! its thread was counted for, both executors held to the most capable core. So after the
//! frame rows the reading takes the same blocks again with the thread held to that core, a
//! `held` row for each workload, and beside the `frame` and the `held` row of a workload it
//! prints a `counted` row, the thread's cycles over that set's blocks, and what the
//! processor was doing through each block (`tests/support/processor.rs`): where the frame
//! thread ran, how fast those cores were clocked, what a frame took through its drain, and
//! each counter's whole numbers. A held set is qualified as a frame row is, by load and by
//! temperature, and a set that could not be read or counted prints a row that says why.
//!
//! A frame process prints its rows once, when its attempt is accepted. An attempt
//! discarded for load or temperature prints what it had read as `# discarded` lines and
//! exits with the status of a reading to take again, so that the process taken again under
//! the same number leaves the record one row of each kind. The last row of a process that
//! finished is its completion row, printed once its devices are gone: a process that
//! stops before then leaves none, and the judge reads no bar from its rows.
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

    /// Opens a counter of one kind of hardware event on the calling thread, in user mode
    /// alone, on whichever processor it runs: `perf_event_open`, through the C library's
    /// `syscall`. A read gives the count and the nanoseconds the counter was enabled and
    /// running. It asks for nothing a thread may not ask of itself, and a system that
    /// refuses it gives its error number.
    pub fn counter(event: u64) -> Result<std::fs::File, i32> {
        use std::ffi::{c_long, c_ulong};
        /// The first 64 bytes of `perf_event_attr`, which every kernel that has the call
        /// reads: `PERF_TYPE_HARDWARE` is type 0.
        #[repr(C)]
        struct Attributes {
            kind: u32,
            size: u32,
            config: u64,
            sample: [u64; 2],
            read_format: u64,
            flags: u64,
            rest: [u64; 2],
        }
        unsafe extern "C" {
            fn syscall(number: c_long, ...) -> c_long;
        }
        let number: c_long = if cfg!(target_arch = "aarch64") {
            241
        } else if cfg!(target_arch = "x86_64") {
            298
        } else {
            // ENOSYS: the call's number is not known here.
            return Err(38);
        };
        let attributes = Attributes {
            kind: 0,
            size: size_of::<Attributes>() as u32,
            config: event,
            sample: [0; 2],
            // The total time enabled, then the total time running.
            read_format: 1 | 2,
            // Kernel and hypervisor excluded; enabled from the start; not inherited.
            flags: 1 << 5 | 1 << 6,
            rest: [0; 2],
        };
        let (this_thread, any_cpu, no_group): (c_long, c_long, c_long) = (0, -1, -1);
        let flags: c_ulong = 0;
        // SAFETY: The attributes are a live, initialized structure of the size they state,
        // which the kernel reads and does not keep, and the other arguments are integers.
        // The call returns a new descriptor that nothing else owns, or -1, so the file made
        // from a result that is not negative is the descriptor's one owner.
        unsafe {
            let fd = syscall(
                number,
                &raw const attributes,
                this_thread,
                any_cpu,
                no_group,
                flags,
            );
            if fd < 0 {
                let refused = std::io::Error::last_os_error();
                return Err(refused.raw_os_error().unwrap_or(0));
            }
            Ok(std::os::fd::FromRawFd::from_raw_fd(fd as i32))
        }
    }
}
#[path = "../../../measurements/frame_blocks.rs"]
mod blocks;
#[path = "private.rs"]
mod private;
#[allow(dead_code)]
#[path = "../../tests/support/processor.rs"]
mod processor;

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

/// The phone's thermal status, which is moderate from 2.
#[cfg(target_os = "android")]
fn thermal_status() -> u32 {
    let out = std::process::Command::new("dumpsys")
        .arg("thermalservice")
        .output()
        .unwrap();
    assert!(out.status.success());
    std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .find_map(|line| line.trim().strip_prefix("Thermal Status: "))
        .unwrap()
        .parse()
        .unwrap()
}

#[cfg(not(target_os = "android"))]
fn thermal_status() -> u32 {
    0
}

/// A phone that reaches moderate thermal status discards the reading.
fn check_temperature(discarded: i32) {
    discard_warm(thermal_status(), discarded);
}

fn discard_warm(status: u32, discarded: i32) {
    if status >= 2 {
        eprintln!("discard reading at thermal status {status}");
        std::process::exit(discarded);
    }
}

/// The frames of a measured block.
const FRAMES: u64 = 100;

/// A frame process's reading so far: its sources, its place among the three, and the rows
/// of its attempt.
struct Cpu<'a> {
    sources: &'a processor::Sources,
    process: usize,
    attempt: processor::Attempt,
}

/// One workload's frame row, the count of its blocks and, after them, what the processor
/// was doing through each. A block is read one frame at a time, each by the frame rows' own
/// timed code, with the frame thread's core read between two frames.
///
/// With `held` the thread is held to that core and the row is `held`, which the frame bar
/// reads with its `counted` row and its blocks' rows. Either set is qualified alike: not
/// started over the load limit, and discarded where it ends over it or the phone grows
/// warm. A discarded set returns why, and its process's attempt is discarded with it.
fn timed(
    cpu: &mut Cpu,
    devices: &mut [&mut dyn Device; 2],
    serial: &mut u64,
    (name, work): (&str, Frame),
    held: Option<usize>,
) -> Result<(), String> {
    let (row, set) = match held {
        Some(_) => ("held", "held"),
        None => ("frame", "free"),
    };
    let (sources, process) = (cpu.sources, cpu.process);
    let cool = || match thermal_status() {
        status if status >= 2 => Err(format!("{set} {name} at thermal status {status}")),
        _ => Ok(()),
    };
    cool()?;
    let mut before = load();
    if before[0] > MAX_LOAD {
        std::thread::sleep(Duration::from_secs(300));
        before = load();
    }
    if before[0] > MAX_LOAD {
        return Err(format!("{set} {name} not started at load {before:?}"));
    }
    for d in devices.iter_mut() {
        blocks::block(*d, &work, 200, serial);
        blocks::drain(*d, serial);
    }
    let mut samples = [vec![], vec![]];
    let mut read = [vec![], vec![]];
    for pair in 0..24 {
        cool()?;
        let first = (pair + process) % 2;
        for i in [first, 1 - first] {
            let mut block = sources.begin();
            for _ in 0..FRAMES {
                block.frame(blocks::block(devices[i], &work, 1, serial));
            }
            let ended = block.end();
            blocks::drain(devices[i], serial);
            let block = ended.drained();
            samples[i].push(block.times);
            read[i].push(block);
        }
    }
    cool()?;
    let after = load();
    if after[0] > MAX_LOAD {
        return Err(format!("{set} {name} ended at load {after:?}"));
    }
    let paired = blocks::spread(samples[0].iter().zip(&samples[1]).map(|(v, w)| v[0] / w[0]));
    let mut row = format!(
        "{row}\t{}\t{name}\t{}\t{}\t{}",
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
    if let Some(core) = held {
        row += &format!("\tcore {core}");
    }
    cpu.attempt.say(row);
    let of = format!("{}\t{name}\t{set}", process + 1);
    let counted = processor::counted_row(&of, [&read[0], &read[1]], sources.uncounted());
    cpu.attempt.say(counted);
    for (executor, blocks) in processor::EXECUTORS.into_iter().zip(&read) {
        let of = format!("{of}\t{executor}");
        for (n, block) in blocks.iter().enumerate() {
            cpu.attempt.say(block.row(&of, n + 1));
        }
        cpu.attempt.say(processor::summary(&of, blocks));
    }
    Ok(())
}

/// The clock reads the frame rows' timed code makes around a frame, around nothing.
fn clocks() -> u64 {
    let start = Instant::now();
    let t = ffi::thread_cpu_ns();
    let cpu = ffi::thread_cpu_ns() - t;
    std::hint::black_box(cpu + start.elapsed().as_nanos() as u64)
}

/// The `# sampling` row: what the reading's sampling of the clocks and the core costs a
/// frame's count. Every counted frame holds that sampling once: the four clock reads of
/// the frame rows' timed code and the read of the thread's core. The check of a frame's
/// replies is counted with the frame too and is not repeated here, so the row does not
/// give its cost. Here eight pairs of blocks of this executor's
/// steady frame are taken with the thread still held, one of each pair as every block is
/// and one that takes the sampling `MORE` times more each frame, in turning order. The
/// difference of the two medians over those times is one sampling's cycles a frame, which
/// doubling alone would leave inside the spread of two blocks.
fn sampling(cpu: &mut Cpu, device: &mut dyn Device, serial: &mut u64, work: &Frame) {
    const MORE: u64 = 16;
    let sources = cpu.sources;
    let mut read = [vec![], vec![]];
    for pair in 0..8 {
        for more in [pair % 2, 1 - pair % 2] {
            let mut block = sources.begin();
            for _ in 0..FRAMES {
                block.frame(blocks::block(device, work, 1, serial));
                for _ in 0..MORE * more {
                    clocks();
                    block.again();
                }
            }
            let ended = block.end();
            blocks::drain(device, serial);
            read[more as usize].push(ended.drained().counted[0]);
        }
    }
    // One sampling's processor time, outside every block.
    let mut block = sources.begin();
    let (times, from) = (10_000, ffi::thread_cpu_ns());
    for _ in 0..times {
        clocks();
        block.again();
    }
    let nanos = (ffi::thread_cpu_ns() - from) as f64 / f64::from(times);
    let of = format!("{}\tsteady\t{}", cpu.process + 1, processor::EXECUTORS[0]);
    let row = processor::sampling_row(&of, [&read[0], &read[1]], (MORE, FRAMES), nanos);
    cpu.attempt.say(row);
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
    // A frame process's completion row, where the mode is one and its attempt was accepted.
    let complete = match mode.as_str() {
        "cpu" => {
            // The thread's cycles and its instructions, each a counter by itself:
            // `PERF_COUNT_HW_CPU_CYCLES` and `PERF_COUNT_HW_INSTRUCTIONS`. A thread refused
            // one keeps the other.
            let sources = processor::Sources::new(processor::counters(ffi::counter));
            let mut cpu = Cpu {
                sources: &sources,
                process,
                attempt: Default::default(),
            };
            sources
                .rows(process + 1)
                .into_iter()
                .for_each(|row| cpu.attempt.say(row));
            let mut devices: [&mut dyn Device; 2] = [&mut native, &mut oracle];
            let workloads = || [("steady", case(1, 17, 4)), ("heavy", case(1, 16, 2000))];
            let mut read = || -> Result<(), String> {
                for workload in workloads() {
                    timed(&mut cpu, &mut devices, &mut serial, workload, None)?;
                }
                // The same blocks again, the thread held to its most capable core.
                let held = match sources.hold() {
                    Ok(held) => held,
                    Err(why) => {
                        for (name, _) in workloads() {
                            let row = format!("held\t{}\t{name}\tnot read: {why}", process + 1);
                            cpu.attempt.say(row);
                        }
                        return Ok(());
                    }
                };
                for workload in workloads() {
                    let core = Some(held.core());
                    timed(&mut cpu, &mut devices, &mut serial, workload, core)?;
                }
                let [(_, steady), _] = workloads();
                sampling(&mut cpu, devices[0], &mut serial, &steady);
                Ok(())
            };
            // The rows are a record's only once every set of the process is qualified.
            let read = read();
            match read {
                Ok(()) => {
                    let rows = cpu.attempt.accepted();
                    rows.iter().for_each(|row| println!("{row}"));
                    Some(processor::complete_row(process + 1))
                }
                Err(why) => {
                    eprintln!("discard reading: {why}");
                    let said = cpu.attempt.discarded(&why);
                    said.iter().for_each(|row| println!("{row}"));
                    std::process::exit(UNQUALIFIED);
                }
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
            );
            None
        }
        _ => panic!("unknown mode {mode}"),
    };
    // The row is the process's last, printed once its devices are gone.
    drop(oracle);
    drop(native);
    if let Some(row) = complete {
        println!("{row}");
    }
}
