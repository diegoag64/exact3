#![cfg(target_os = "macos")]
#[path = "support/ffi.rs"]
mod ffi;
#[path = "support/first_frame.rs"]
mod first_frame;
#[path = "../../measurements/frame_blocks.rs"]
mod frame_blocks;
#[path = "../../measurements/pipelines.rs"]
mod launch_frame;
use exact_gpu_device::*;
use exact_gpu_manifest::*;
use exact_gpu_metal::MetalDevice;
use exact_gpu_wgpu::WgpuDevice;
use frame_blocks::{block, drain, first, spread};
use launch_frame::pipelines;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command as Process, ExitStatus},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn wgpu() -> WgpuDevice {
    let d = pollster::block_on(WgpuDevice::new(Default::default())).unwrap();
    assert_eq!(d.adapter_identity().backend, 2, "reference must use Metal");
    eprintln!("wgpu adapter {}", d.adapter().name);
    d
}
const MAX_LOAD: f64 = 40.;
const UNQUALIFIED: i32 = 77;

fn eligible_load(
    label: &str,
    read: impl Fn() -> [f64; 3],
    wait: impl FnOnce(),
) -> Option<[f64; 3]> {
    let load = read();
    if load[0] <= MAX_LOAD {
        return Some(load);
    }
    println!("{label} one-minute load {load:.2?} exceeds {MAX_LOAD}; rechecking in five minutes");
    wait();
    let next = read();
    println!("{label} five-minute recheck {next:.2?}");
    (next[0] <= MAX_LOAD).then_some(next)
}

fn recheck(label: &str) -> Option<[f64; 3]> {
    eligible_load(label, ffi::load, || {
        std::thread::sleep(Duration::from_secs(300))
    })
}

fn start_load(label: &str) -> [f64; 3] {
    recheck(label).unwrap_or_else(|| unqualified(label))
}

fn finish_load(label: &str, before: [f64; 3]) {
    let after = ffi::load();
    println!("{label} load {before:.2?} -> {after:.2?}");
    if after[0] > MAX_LOAD {
        // The recorded interval is already contaminated even if the host cools.
        let _ = recheck(label);
        unqualified(label);
    }
}

fn unqualified(label: &str) -> ! {
    println!("{label}: unqualified measurement (one-minute load exceeds {MAX_LOAD})");
    std::process::exit(UNQUALIFIED)
}

fn qualified(status: ExitStatus) -> bool {
    if status.code() == Some(UNQUALIFIED) {
        false
    } else {
        assert!(status.success(), "admission child failed with {status}");
        true
    }
}

#[test]
fn quiet_admission_rechecks_only_over_limit() {
    let read = ffi::load();
    assert!(
        read.into_iter()
            .all(|sample| sample.is_finite() && sample >= 0.)
    );
    for ((a, b), waits, expected) in [
        ((40., 41.), 0, Some([40.; 3])),
        ((41., 40.), 1, Some([40.; 3])),
        ((41., 41.), 1, None),
    ] {
        let next = std::cell::Cell::new(a);
        let sleeps = std::cell::Cell::new(0);
        assert_eq!(
            eligible_load(
                "quiet admission test",
                || [next.get(); 3],
                || {
                    sleeps.set(sleeps.get() + 1);
                    next.set(b);
                }
            ),
            expected
        );
        assert_eq!(sleeps.get(), waits);
    }
}

#[test]
#[ignore = "run in release on an idle Mac, once per process"]
fn interleaved_frame_cpu() {
    const CHILD: &str = "EXACT_BAR_FRAME_CHILD";
    let Ok(process) = std::env::var(CHILD) else {
        for process in 0..3 {
            println!("frame process {}", process + 1);
            let status = child("interleaved_frame_cpu")
                .env(CHILD, process.to_string())
                .status()
                .unwrap();
            if !qualified(status) {
                println!("frame comparison unqualified");
                break;
            }
        }
        return;
    };
    let process: usize = process.parse().unwrap();
    ffi::set_benchmark_qos();
    use exact_gpu_ring_fixture::case;
    let setup = case(1, 15, 0);
    let rec = exact_gpu_bake::rewrite_frames(
        std::slice::from_ref(&setup),
        MetalTarget::MacOs,
        MetalMathMode::DefaultFast,
    )
    .unwrap();
    let mut native = MetalDevice::new(Default::default()).unwrap();
    native.register_shaders(rec.metal_variants).unwrap();
    let mut oracle = wgpu();
    let mut serial = 0;
    block(&mut native, &rec.frames[0], 1, &mut serial);
    block(&mut oracle, &setup, 1, &mut serial);
    let mut devices: [&mut dyn Device; 2] = [&mut native, &mut oracle];
    for (name, frame) in [("steady", case(1, 17, 4)), ("heavy", case(1, 16, 2000))] {
        let before = start_load(name);
        for d in &mut devices {
            block(*d, &frame, 200, &mut serial);
            drain(*d, &mut serial);
        }
        let mut samples = [vec![], vec![]];
        for k in 0..24 {
            let first = (process + k) % 2;
            for i in [first, 1 - first] {
                samples[i].push(block(devices[i], &frame, 100, &mut serial));
                drain(devices[i], &mut serial);
            }
        }
        finish_load(name, before);
        let paired = spread(samples[0].iter().zip(&samples[1]).map(|(m, w)| m[0] / w[0]));
        println!("{name} paired CPU ratio median/min/max {paired:.5?}");
        for (executor, blocks) in ["metal", "wgpu"].into_iter().zip(&samples) {
            let ranges = [0, 1, 2].map(|col| spread(blocks.iter().map(|b| b[col])));
            let medians = ranges.map(|r| r[0]);
            println!("{name} {executor} CPU/wall/off-CPU us {medians:.5?}");
            println!("{name} {executor} CPU/wall/off-CPU ranges {ranges:.5?}");
        }
    }
}

fn load_native(dir: &Path, device: &mut MetalDevice) -> Result<Frame, String> {
    let (frame, variants) = first_frame::load(dir)?;
    device.register_shaders(variants)?;
    Ok(frame)
}

fn launch(mode: &str, dir: &Path) {
    ffi::set_benchmark_qos();
    let elapsed = if mode == "wgpu" {
        let frame = decode(&fs::read(dir.join("source.frame")).unwrap()).unwrap();
        let mut d = wgpu();
        let before = start_load(mode);
        let elapsed = first(&mut d, &frame);
        finish_load(mode, before);
        elapsed
    } else {
        let archive = dir.join("pipelines.archive");
        let warm = mode == "warm";
        let mut d = MetalDevice::new(Default::default()).unwrap();
        let start = Instant::now();
        let frame = load_native(dir, &mut d).unwrap();
        println!(
            "{mode} registration {:.6} ms",
            start.elapsed().as_secs_f64() * 1000.
        );
        assert_eq!(
            d.install_binary_archive(warm.then_some(archive.as_path()))
                .unwrap(),
            warm,
            "warm admission requires the compatible saved archive"
        );
        let before = start_load(mode);
        let elapsed = first(&mut d, &frame);
        finish_load(mode, before);
        #[cfg(debug_assertions)]
        {
            let created = d.counters().pipelines_created;
            assert_eq!(created, 24);
            println!("{mode} counted {created} Metal state creations");
        }
        if !warm {
            let start = Instant::now();
            d.save_binary_archive(&archive).unwrap();
            println!(
                "archive save {:.6} ms, {} bytes",
                start.elapsed().as_secs_f64() * 1000.,
                fs::metadata(&archive).unwrap().len()
            );
        }
        elapsed
    };
    println!(
        "{mode} 24 PipelineReady {:.6} ms",
        elapsed.as_secs_f64() * 1000.
    );
}

#[test]
#[ignore = "bakes unseen shaders and launches three release processes"]
fn first_frame_24_pipelines() {
    if let Ok(mode) = std::env::var("EXACT_BAR_LAUNCH") {
        let dir = std::env::var_os("EXACT_BAR_DIR").unwrap();
        launch(&mode, Path::new(&dir));
        return;
    }
    for process in 1..=3 {
        let (dir, nonce) = scratch("pipelines");
        println!("pipeline process {process}");
        first_frame::prepare(&pipelines(nonce), &dir);
        let order = if process % 2 == 1 {
            ["cold", "warm", "wgpu"]
        } else {
            ["wgpu", "cold", "warm"]
        };
        for mode in order {
            let status = child("first_frame_24_pipelines")
                .env("EXACT_BAR_LAUNCH", mode)
                .env("EXACT_BAR_DIR", &dir)
                .status()
                .unwrap();
            if !qualified(status) {
                fs::remove_dir_all(&dir).unwrap();
                println!("pipeline comparison unqualified");
                return;
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn seeded_first_frame_loader_refuses_corrupted_library() {
    let (dir, nonce) = scratch("corruption");
    first_frame::prepare(&pipelines(nonce), &dir);
    let path = dir.join(first_frame::MANIFEST);
    let original = fs::read(&path).unwrap();
    let mut corrupted = original.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    fs::write(&path, corrupted).unwrap();
    let mut d = MetalDevice::new(Default::default()).unwrap();
    assert_eq!(
        load_native(&dir, &mut d).unwrap_err(),
        "invalid Metal manifest entry: Metal manifest SHA-256 mismatch"
    );

    let frame = decode(&fs::read(dir.join("native.frame")).unwrap()).unwrap();
    d.submit(SubmissionId(2), &frame);
    assert!(
        matches!(&d.poll()[..], [Reply {body: ReplyBody::Refused(r), ..}]
        if r.reason.contains("shader"))
    );
    fs::write(path, original).unwrap();
    let round_trip = load_native(&dir, &mut d).unwrap();
    assert_eq!(round_trip, frame);
    let _ = first(&mut d, &round_trip);
    fs::remove_dir_all(dir).unwrap();
}

fn scratch(label: &str) -> (PathBuf, u64) {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(root).unwrap();
    let dir = root.join(format!("exact-{label}-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    (dir, nonce)
}

fn child(test: &str) -> Process {
    let mut command = Process::new(std::env::current_exe().unwrap());
    command.args(["--ignored", "--exact", test, "--nocapture"]);
    command
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "requires MTL_CAPTURE_ENABLED=1 and a fresh EXACT_GPU_TRACE path"]
fn capture_counted_submissions() {
    let path = std::env::var_os("EXACT_GPU_TRACE").unwrap();
    let mut d = MetalDevice::new(Default::default()).unwrap();
    let upload = exact_gpu_web_fixture::case(1, 3, 4096);
    block(&mut d, &exact_gpu_web_fixture::case(1, 2, 0), 1, &mut 0);
    d.reset_counters();
    let capture = ffi::start_capture(Path::new(&path));
    let empty = Frame {
        bytes: vec![],
        commands: vec![],
    };
    let mut serial = 1;
    block(&mut d, &upload, 3, &mut serial);
    block(&mut d, &empty, 3, &mut serial);
    capture.stopCapture();
    let calls = d.counters();
    assert_eq!(
        (
            calls.command_buffers_created,
            calls.command_buffers_committed
        ),
        (3, 3)
    );
    let trace = fs::read(Path::new(&path).join("capture")).unwrap();
    // Each captured SDK call has one return PC in its generated Rust binding.
    let nm = std::process::Command::new("xcrun")
        .args(["nm", "-C", "-n", "--defined-only", "-s", "__TEXT", "__text"])
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert!(nm.status.success());
    let slide = ffi::executable_slide();
    let symbols = std::str::from_utf8(&nm.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let (address, symbol) = line.split_once(' ').unwrap();
            (u64::from_str_radix(address, 16).unwrap() + slide, symbol)
        })
        .collect::<Vec<_>>();
    for (method, expected) in [
        (
            "MTLCommandQueue>::commandBuffer",
            calls.command_buffers_created,
        ),
        ("MTLCommandBuffer>::commit", calls.command_buffers_committed),
    ] {
        let spans: Vec<_> = symbols
            .windows(2)
            .filter(|w| w[0].1.ends_with(method))
            .map(|w| w[0].0..w[1].0)
            .collect();
        let count = trace
            .windows(8)
            .filter(|bytes| {
                let pc = u64::from_le_bytes((*bytes).try_into().unwrap());
                spans.iter().any(|span| span.contains(&pc))
            })
            .count();
        assert_eq!(count as u64, expected, "{method} stacks in Metal capture");
    }
}

#[allow(dead_code)]
#[path = "../../painter/src/shaders.rs"]
mod painter_shaders;

/// Libraries, their bytes and registration time for the landed fixtures: the quad, the 24
/// pipelines of the first-frame bar and the painter, five fresh devices each.
#[test]
#[ignore = "bakes the fixtures and times registration on the Mac's GPU"]
fn registration_cost() {
    let bake = |frame: &Frame| {
        exact_gpu_bake::rewrite_frames(
            std::slice::from_ref(frame),
            MetalTarget::MacOs,
            MetalMathMode::DefaultFast,
        )
        .unwrap()
        .metal_variants
    };
    let mut quad = exact_gpu_web_fixture::scene(1);
    quad.commands
        .retain(|c| !matches!(c, Command::Present { .. }));
    let painter = exact_gpu_bake::bake_metal(
        painter_shaders::PAINTER_WGSL,
        &[painter_shaders::vertex_layout()],
        MetalTarget::MacOs,
        MetalMathMode::Safe,
    )
    .unwrap();
    for (name, variants) in [
        ("quad", bake(&quad)),
        ("24 pipelines", bake(&pipelines(0x5eed))),
        ("painter", vec![painter]),
    ] {
        let libraries = variants.iter().map(|v| v.libraries.len()).sum::<usize>();
        let bytes = variants
            .iter()
            .flat_map(|v| &v.libraries)
            .map(Vec::len)
            .sum::<usize>();
        let readings = (0..5)
            .map(|_| {
                let mut d = MetalDevice::new(Default::default()).unwrap();
                let start = Instant::now();
                d.register_shaders(variants.clone()).unwrap();
                format!("{:.3}", start.elapsed().as_secs_f64() * 1000.)
            })
            .collect::<Vec<_>>();
        println!(
            "{name}: {libraries} libraries, {bytes} B, registration ms {}",
            readings.join(" ")
        );
    }
}
