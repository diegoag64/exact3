//! The window's Metal screen across what can go wrong (LLP 1187 D4.2, D7): a
//! resize while its device is lost, a layer another device holds, a start
//! refused before the world's thread, a read asked before the layer is attached,
//! the colours the window server composites, and the work a frame.
use super::common::Drift;
use super::window::{drift_options, ensure, screen, Check, Main, Three, SURFACE};
use exact_game_native::metal::{Metal, WindowLayer};
use exact_game_native::{
    Command as Run, Display, Event, Executor, Gpu, Note, Renewal, Screen, Wgpu,
};
use exact_gpu_device::{
    Capabilities, Command, Device, Frame, Handle, PresentTarget, ReplyBody, SampleCount, Size,
    SubmissionId, SurfaceId, TextureDesc, TextureUsage,
};
use exact_gpu_metal::MetalDevice;
use exact_gpu_wgpu::Presented;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How many Metal layers the window's view holds, read on the main thread.
pub fn layers_in_view(three: &Three) -> Result<usize, String> {
    let screen = three.screen.borrow();
    let layer = screen
        .screen()
        .metal
        .layer()
        .ok_or("the screen holds no layer")?;
    layer.layers_in_view()
}

/// A lost device, and a change of the view's size before the loss is found:
/// the extent is kept, the layer attached to the device made again at it, and
/// the picture is the others'.
pub fn lost(main: &mut Main, three: &mut Three) -> Check {
    let losses = three.losses;
    three.screen.borrow_mut().device().metal.simulate_loss();
    let scale = main.window().scale_factor();
    let doubled = main.pixels().map(|v| v * 2);
    three.apply(Event::Size(doubled, scale * 2.0))?;
    three.advance(1)?;
    let (_, pixels) = three.draw(main, "the frame after a loss and a resize")?;
    ensure!(
        three.losses == losses + 1,
        "the lost device was found {} times",
        three.losses - losses
    );
    ensure!(
        pixels == doubled,
        "after a loss and a resize the frame is {pixels:?}, not {doubled:?}"
    );
    three.apply(Event::Size(main.pixels(), scale))?;
    three.advance(1)?;
    three.draw(main, "the frame after the size returned")?;
    Ok(())
}

/// Attaches `layer` to `other`, once whatever held it has let go.
fn hold(other: &mut MetalDevice, layer: &WindowLayer, pixels: [u32; 2]) -> Check {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match other.attach_window(SurfaceId(9), layer, pixels, true) {
            Ok(_) => return Ok(()),
            Err(e) if e.contains("has not let go") && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(e) => return Err(format!("another device could not hold the layer: {e}")),
        }
    }
}

/// A lost device whose layer another device holds, and will not let go: the
/// screen asks the main thread for a layer made again, within its bound, and
/// shows the others' pictures on it; the view then holds that one alone.
pub fn claimed(main: &mut Main, three: &mut Three) -> Check {
    three.screen.borrow_mut().device().metal.simulate_loss();
    let mut other = MetalDevice::new(Capabilities::default())?;
    {
        let screen = three.screen.borrow();
        let layer = screen.screen().metal.layer().ok_or("no layer")?;
        hold(&mut other, layer, three.pixels)?;
    }
    let renewals = three.side.renewals;
    three.advance(1)?;
    three.draw(main, "the frame after another device held the layer")?;
    ensure!(
        three.side.renewals == renewals + 1,
        "the layer another device held was made again {} times",
        three.side.renewals - renewals
    );
    main.pump();
    three.side.serve(main);
    drop(other);
    let layers = layers_in_view(three)?;
    ensure!(
        layers == 1,
        "{layers} Metal layers in the view after the held layer was replaced"
    );
    Ok(())
}

/// A held window start the session refuses (a view too large to draw) is
/// refused on the caller's thread before the world's thread starts, with the
/// window's layer still in the display's closure: the layer is taken out of the
/// view on the main thread, and the refusal is the session's, not a thread rule's.
pub fn refused_start(main: &mut Main, bundle: &[u8]) -> Check {
    let start = drift_options().start.shaders(bundle.to_vec());
    let options = exact_game_native::Options::<Drift> {
        start,
        ..drift_options()
    };
    let args = ["--held", "--window", "--size", "100000x100000"];
    let command = Run::parse(args.map(String::from))?;
    let layer = WindowLayer::from_window(&*main.window())?;
    ensure!(
        layer.layers_in_view()? == 1,
        "the view held another Metal layer before the start"
    );
    let display = move |_: [u32; 2]| -> Result<Box<dyn Display>, String> {
        let _held = &layer;
        Err("the display was made".into())
    };
    let (_events, events) = mpsc::channel();
    let (tell, notes) = mpsc::channel();
    let spawned = exact_game_native::spawn_with::<Metal, Drift>(
        options,
        &command,
        display,
        events,
        None,
        move |note| drop(tell.send(note)),
    );
    let reason = match spawned {
        Err(reason) => reason,
        Ok(world) => {
            world.join().map_err(|_| "the world's thread panicked")?;
            let note = notes.recv_timeout(Duration::from_secs(1));
            return Err(format!(
                "a start too large to draw reached the world's thread: {note:?}"
            ));
        }
    };
    ensure!(
        reason.starts_with("E0106:"),
        "the start was refused for another reason than its size (E0106): {reason}"
    );
    main.idle(Duration::from_millis(100));
    let fresh = WindowLayer::from_window(&*main.window())?;
    let layers = fresh.layers_in_view()?;
    ensure!(
        layers == 1,
        "{layers} Metal layers in the view after a start refused before the world's thread"
    );
    println!("start: refused before the world's thread ({reason}); its layer left the view on the main thread");
    Ok(())
}

/// A frame that presents a texture of the view's extent to the window.
fn presenting(generation: u32, [width, height]: [u32; 2]) -> Frame {
    let texture = Handle::new(1, generation);
    let desc = TextureDesc {
        size: Size { width, height },
        samples: SampleCount::One,
        usage: TextureUsage::COPY_SRC | TextureUsage::RENDER_ATTACHMENT,
        format: exact_gpu_device::Format::Rgba8Unorm,
        layers: 0,
    };
    let present = Command::Present {
        target: PresentTarget::Surface {
            surface: SURFACE,
            texture,
        },
    };
    Frame {
        commands: vec![Command::CreateTexture(texture, desc), present],
        bytes: vec![],
    }
}

/// An offscreen screen refuses a window read. A window read asked while the
/// layer waits to be attached (another device held it through a recovery) is
/// kept until the present that attaches it, which reads the drawable back.
pub fn read_through_attachment(main: &mut Main, _: &[u8]) -> Check {
    let mut offscreen = Metal::offscreen([64, 64])?;
    match offscreen.device().read_window(2) {
        Err(e) if e.contains("no window") => {}
        other => return Err(format!("an offscreen window read was {other:?}")),
    }
    let pixels = main.pixels();
    let layer = WindowLayer::from_window(&*main.window())?;
    let mut metal = Gpu::metal_window(layer, pixels).map_err(|(e, _)| e)?;
    metal.simulate_loss();
    let mut other = MetalDevice::new(Capabilities::default())?;
    hold(&mut other, metal.layer().ok_or("no layer")?, pixels)?;
    metal.restore(true)?;
    other.detach_surface(SurfaceId(9));
    drop(other);
    main.idle(Duration::from_millis(200));
    metal.read_window(2)?;
    let id = SubmissionId(1);
    metal.submit(id, &presenting(metal.generation(), pixels));
    let (deadline, mut read, mut committed) =
        (Instant::now() + Duration::from_secs(5), false, false);
    while Instant::now() < deadline && !(committed && read) {
        main.pump();
        for reply in metal.poll() {
            match reply.body {
                ReplyBody::Readback { id: 2, .. } => read = true,
                ReplyBody::Committed if reply.submission == id => committed = true,
                ReplyBody::Refused(r) => {
                    return Err(format!("the present was refused: {}", r.reason))
                }
                ReplyBody::Fault { reason, .. } => {
                    return Err(format!("the present faulted: {reason}"))
                }
                _ => {}
            }
        }
    }
    let presented = metal.presented();
    ensure!(
        committed && (read || presented != Some((id, Presented::Shown))),
        "the present that attached the layer was {presented:?} and the read asked before it {}",
        ["never came", "came"][usize::from(read)]
    );
    ensure!(
        read,
        "the layer was attached and nothing was presented: {presented:?}"
    );
    Ok(())
}

/// The composited pixels of the window's content, read from the screen by the
/// system's capture tool, as `[b, g, r, a]` rows; the window is above all others.
fn capture(main: &Main) -> Result<(Vec<u8>, [u32; 2]), String> {
    let window = main.window();
    let scale = window.scale_factor();
    let at = window.inner_position().map_err(|e| e.to_string())?;
    let size = window.inner_size();
    let points = |v: f64| (v / scale).round() as i64;
    let region = format!(
        "{},{},{},{}",
        points(at.x.into()),
        points(at.y.into()),
        points(size.width.into()),
        points(size.height.into())
    );
    let path = std::env::temp_dir().join(format!("metal-window-{}.bmp", std::process::id()));
    let out = std::process::Command::new("screencapture")
        .args(["-x", "-t", "bmp", "-R", &region])
        .arg(&path)
        .output()
        .map_err(|e| format!("screencapture: {e}"))?;
    ensure!(
        out.status.success(),
        "screencapture: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bmp = std::fs::read(&path).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&path);
    let word = |at: usize| u32::from_le_bytes(bmp[at..at + 4].try_into().unwrap());
    ensure!(
        bmp.len() > 54 && &bmp[..2] == b"BM" && u16::from_le_bytes([bmp[28], bmp[29]]) == 32,
        "the capture is not a 32-bit bitmap"
    );
    let (offset, width, height) = (word(10) as usize, word(18), word(22) as i32);
    let rows = height.unsigned_abs();
    let mut pixels = Vec::with_capacity((width * rows * 4) as usize);
    for row in 0..rows {
        let row = if height < 0 { row } else { rows - 1 - row };
        let start = offset + (row * width * 4) as usize;
        pixels.extend_from_slice(&bmp[start..start + (width * 4) as usize]);
    }
    Ok((pixels, [width, rows]))
}

/// Draws `frames` of Drift on `display` in the window and captures what the
/// window server composites.
fn composited(
    main: &mut Main,
    display: Box<dyn Display>,
    bundle: Option<&[u8]>,
) -> Result<(Vec<u8>, [u32; 2]), String> {
    let options = drift_options();
    let options = match bundle {
        Some(bundle) => exact_game_native::Options::<Drift> {
            start: options.start.shaders(bundle.to_vec()),
            ..drift_options()
        },
        None => options,
    };
    let scale = main.window().scale_factor();
    let points = main.pixels().map(|v| (v as f64 / scale) as f32);
    let mut world = super::window::world(&options, display, (points, scale as f32), bundle)?;
    for _ in 0..12 {
        world.session.advance(1)?;
        main.pump();
        let _ = world.draw(1.0, false, &mut |_| {})?;
    }
    main.idle(Duration::from_millis(300));
    capture(main)
}

/// What a person sees: the window server's composite of Drift's frame on the
/// Metal screen is the composite of the same frame on the wgpu screen, pixel
/// for pixel, and the two layers are declared alike (format, colour space,
/// opacity), side by side.
pub fn colour(main: &mut Main, bundle: &[u8]) -> Check {
    main.window().focus_window();
    main.idle(Duration::from_millis(200));
    let (metal_screen, _side) = screen(main, None)?;
    let metal_settings = {
        let gpu = metal_screen.borrow();
        let layer = gpu.screen().metal.layer().ok_or("no layer")?;
        layer
            .shown_as()?
            .into_iter()
            .find(|s| s.ours)
            .ok_or("the Metal layer is not in the view")?
    };
    let (metal, size) = composited(
        main,
        Box::new(super::window::Probe(metal_screen.clone())),
        Some(bundle),
    )?;
    drop(metal_screen);
    main.idle(Duration::from_millis(100));
    let windows = <Wgpu as Executor>::windows();
    let surface = Wgpu::surface(&windows, main.window())?;
    let made = Wgpu::for_window(surface, main.pixels(), None)?;
    let (tell, _notes) = mpsc::channel::<Note>();
    let tell = std::sync::Mutex::new(tell);
    let renewal = Renewal {
        ask: Box::new(move |note| drop(tell.lock().unwrap().send(note))),
        surfaces: exact_game_native::shared(),
        seed: None,
    };
    let wgpu = Gpu::window(made, renewal)?;
    let (reference, reference_size) = composited(main, Box::new(wgpu), None)?;
    let probe = WindowLayer::from_window(&*main.window())?;
    let wgpu_settings = probe
        .shown_as()?
        .into_iter()
        .find(|s| !s.ours)
        .ok_or("the wgpu screen's layer is not in the view")?;
    drop(probe);
    println!("colour: the Metal screen's layer {metal_settings:?}; the wgpu screen's layer {wgpu_settings:?}");
    ensure!(
        (metal_settings.format.as_str(), &metal_settings.colour_space, metal_settings.opaque)
            == (wgpu_settings.format.as_str(), &wgpu_settings.colour_space, wgpu_settings.opaque),
        "the Metal screen's layer is shown as {metal_settings:?}, the wgpu screen's as {wgpu_settings:?}"
    );
    ensure!(
        size == reference_size,
        "the captures are {size:?} and {reference_size:?}"
    );
    let differ = metal
        .chunks(4)
        .zip(reference.chunks(4))
        .filter(|(a, b)| a[..3] != b[..3])
        .count();
    let at = metal
        .chunks(4)
        .zip(reference.chunks(4))
        .position(|(a, b)| a[..3] != b[..3]);
    let sample = at.map(|i| (&metal[i * 4..i * 4 + 3], &reference[i * 4..i * 4 + 3]));
    ensure!(
        differ == 0,
        "the window server composites {differ} of {} pixels of the Metal screen otherwise than the wgpu screen's (first at {at:?}: {sample:?}, BGR)",
        metal.len() / 4
    );
    println!("colour: the composites of {size:?} pixels are equal");
    Ok(())
}

/// The screen's work a frame (W10), for `frames` steady frames drawn and not
/// read, at a size: each is shown at a refresh, by one present and one command
/// buffer, with no allocation and the same encoders a frame at 8 and at 64
/// frames (the picture's pass, the snapshot's copy, the conversion and the
/// game's own), at most one a measurement missed at the display's period, and the
/// doubled counted. Times beside it.
#[cfg(debug_assertions)]
pub fn law(main: &mut Main, bundle: &[u8], double: Option<super::window::Double>) -> Check {
    let mut per_frame = vec![];
    let period = main.period();
    for frames in [8u64, 64] {
        let mut three = Three::new(main, &drift_options(), bundle, double)?;
        super::window::warm(main, &mut three)?;
        {
            let mut gpu = three.screen.borrow_mut();
            let metal = gpu.device().metal.device_mut();
            metal.reset_counters();
            metal.record_presentations(SURFACE)?;
        }
        let started = Instant::now();
        let mut shown = vec![];
        for _ in 0..frames {
            three.window.session.advance(1)?;
            main.pump();
            if let exact_game_native::Shown::Done(_) = three.window.draw(1.0, false, &mut |_| {})? {
                shown.extend(three.screen.borrow().screen().presented().map(|p| p.0));
            }
        }
        let time = started.elapsed();
        main.idle(Duration::from_millis(100));
        let (counts, records) = {
            let gpu = three.screen.borrow();
            let metal = gpu.screen().metal.device();
            (metal.counters(), metal.presentations(SURFACE))
        };
        let mut times: Vec<f64> = shown
            .iter()
            .filter_map(|id| records.iter().find(|r| r.submission == *id))
            .filter_map(|r| r.shown.as_ref().ok().map(|s| s.1).filter(|t| *t > 0.0))
            .collect();
        times.sort_by(f64::total_cmp);
        let missed = frames as usize - times.len();
        // The cadence the window showed: from the first frame's refresh to the
        // last's, which the stopwatch, ending at the last submission, misses.
        let shown_span = match (times.first(), times.last()) {
            (Some(first), Some(last)) if times.len() > 1 => {
                (last - first) * 1e3 / (times.len() - 1) as f64
            }
            _ => 0.0,
        };
        let doubled = times
            .windows(2)
            .filter(|w| w[1] - w[0] >= 1.5 * period)
            .count();
        println!(
            "law: {frames} frames, {} shown at a refresh: {} presents, {} skipped, {} command buffers, {} encoders, {} allocations, {} staging; missed {missed}, doubled {doubled} at {:.2} ms; {:.3} ms a frame submitted, {shown_span:.3} ms a frame shown",
            times.len(),
            counts.presents, counts.presents_skipped, counts.command_buffers_committed,
            counts.encoders_opened, counts.allocations, counts.staging_allocations,
            period * 1e3,
            time.as_secs_f64() * 1e3 / frames as f64
        );
        ensure!(
            counts.presents == frames
                && counts.presents_skipped == 0
                && shown.len() as u64 == frames,
            "{} presents and {} skipped for {frames} frames, {} shown",
            counts.presents,
            counts.presents_skipped,
            shown.len()
        );
        ensure!(
            counts.command_buffers_committed == frames,
            "{} command buffers for {frames} frames",
            counts.command_buffers_committed
        );
        ensure!(
            counts.allocations == 0,
            "{} allocations in {frames} steady frames",
            counts.allocations
        );
        // The bar: at most one missed a measurement, at 8 frames or 64, on a
        // shared machine whose other work holds a refresh now and then.
        ensure!(
            missed <= 1,
            "{missed} of {frames} frames were not shown at a refresh"
        );
        ensure!(
            counts.encoders_opened % frames == 0,
            "{} encoders for {frames} frames",
            counts.encoders_opened
        );
        per_frame.push(counts.encoders_opened / frames);
    }
    ensure!(
        per_frame[0] == per_frame[1],
        "a frame opens {} encoders at 8 frames and {} at 64",
        per_frame[0],
        per_frame[1]
    );
    Ok(())
}
