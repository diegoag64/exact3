//! Interactive or scripted desktop host. Uses the same Game without opening OpenXR.
mod controls;
use super::wgl;
use crate::{
    glow::{self as gl, HasContext},
    xr, Game, Result,
};
use controls::Rig;
use exact_game_xr::{
    trace::{Frame, Replay},
    XrInput,
};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};

const WIDTH: i32 = 1200;
const HEIGHT: i32 = 800;
struct Desktop<G> {
    game: G,
    gl: gl::Context,
    owner: wgl::Context,
    target: gl::Framebuffer,
    visible: bool,
    focus: Focus,
    frames: u64,
    haptics: u64,
    capture: Option<crate::capture::Capture>,
}

impl<G: Game> Desktop<G> {
    fn update(&mut self, time: i64, mut input: XrInput, focused: bool, epoch: u64) -> Result<()> {
        self.focus
            .sync(focused, epoch, |active| self.game.focused(active))?;
        if !focused {
            input.hands = Default::default();
        }
        for (i, hand) in input.hands.iter_mut().enumerate() {
            self.focus.buttons.filter(i, hand, u32::MAX);
        }
        self.game.update(&self.gl, time, input, &mut |request| {
            if crate::pulse::Pulse::parse(request).is_some() {
                self.haptics += 1;
            }
        })?;
        self.game.compose_pages(false);
        self.frames += 1;
        if let Some(writer) = &mut self.capture {
            if !writer.frame(&self.game, time, input, focused, epoch) {
                return Err("capture stopped".into());
            }
        }
        Ok(())
    }
    fn draw(&mut self, input: XrInput, save: Option<&str>) -> Result<()> {
        let gl = &self.gl;
        if save.is_some() {
            self.game.settle_capture(gl)?;
        }
        let p = input.head.position;
        let q = input.head.rotation;
        let h = 0.70f32;
        let w = (h.tan() * WIDTH as f32 / HEIGHT as f32).atan();
        let eye = xr::View {
            pose: xr::Posef {
                position: xr::Vector3f {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                },
                orientation: xr::Quaternionf {
                    x: q.x,
                    y: q.y,
                    z: q.z,
                    w: q.w,
                },
            },
            fov: xr::Fovf {
                angle_left: -w,
                angle_right: w,
                angle_up: h,
                angle_down: -h,
            },
        };
        // SAFETY: one private context. Keep the sRGB target independent of window dimensions.
        unsafe {
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(self.target));
            gl.viewport(0, 0, WIDTH, HEIGHT);
            self.game.draw(gl, &eye)?;
            if let Some(path) = save {
                let mut pixels = vec![0; (WIDTH * HEIGHT * 3) as usize];
                gl.read_pixels(
                    0,
                    0,
                    WIDTH,
                    HEIGHT,
                    gl::RGB,
                    gl::UNSIGNED_BYTE,
                    gl::PixelPackData::Slice(Some(&mut pixels)),
                );
                let bytes: Vec<u8> = pixels
                    .as_chunks::<{ WIDTH as usize * 3 }>()
                    .0
                    .iter()
                    .rev()
                    .flatten()
                    .copied()
                    .collect();
                let mut png = png::Encoder::new(File::create(path)?, WIDTH as u32, HEIGHT as u32);
                png.set_color(png::ColorType::Rgb);
                let mut writer = png.write_header()?;
                writer.write_image_data(&bytes)?;
                writer.finish()?;
            }
            if self.visible {
                let mut r = RECT::default();
                GetClientRect(self.owner.window, &mut r);
                gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, None);
                gl.disable(gl::FRAMEBUFFER_SRGB);
                gl.clear_color(0.012, 0.018, 0.024, 1.);
                gl.clear(gl::COLOR_BUFFER_BIT);
                let scale = (r.right as f32 / WIDTH as f32).min(r.bottom as f32 / HEIGHT as f32);
                let x = (r.right - (scale * WIDTH as f32) as i32) / 2;
                let y = (r.bottom - (scale * HEIGHT as f32) as i32) / 2;
                gl.blit_framebuffer(
                    0,
                    0,
                    WIDTH,
                    HEIGHT,
                    x,
                    y,
                    r.right - x,
                    r.bottom - y,
                    gl::COLOR_BUFFER_BIT,
                    gl::LINEAR,
                );
                gl.enable(gl::FRAMEBUFFER_SRGB);
                self.owner.present()?;
            }
            gl.bind_framebuffer(gl::FRAMEBUFFER, None);
            if gl.get_error() != gl::NO_ERROR {
                return Err("desktop draw failed".into());
            }
        }
        Ok(())
    }
    fn verify(&self, f: &Frame) -> Result<()> {
        if f.digest.is_some() && f.digest != self.game.replay_digest() {
            return Err(format!(
                "simulation state diverged at frame {} ({} tick {})",
                self.frames, f.scene, f.tick
            )
            .into());
        }
        if f.tick != self.game.replay_tick() || f.scene != self.game.performance_scene() {
            return Err(format!(
                "frame {} expected {} tick {}, got {} tick {}",
                self.frames,
                f.scene,
                f.tick,
                self.game.performance_scene(),
                self.game.replay_tick()
            )
            .into());
        }
        Ok(())
    }
}

/// --script FILE or --replay FILE runs offscreen. --save FILE captures the last frame.
pub fn run<G: Game>(args: &[String]) -> Result<()> {
    let (mut script, mut replay, mut save, mut record) = (None, None, None, None);
    let mut stop = None;
    for pair in args.chunks(2) {
        let [flag, path] = pair else {
            return Err("expected an option and a file".into());
        };
        if flag == "--until" && stop.is_none() {
            stop = Some(path.parse::<u64>()?);
            continue;
        }
        let dest = match flag.as_str() {
            "--script" => &mut script,
            "--replay" => &mut replay,
            "--save" => &mut save,
            "--record" => &mut record,
            _ => return Err(format!("unexpected simulator argument {flag}").into()),
        };
        if dest.replace(path.as_str()).is_some() {
            return Err("duplicate option".into());
        }
    }
    if replay.is_some() && (script.is_some() || record.is_some()) {
        return Err("replay takes only --save and --until".into());
    }
    if stop.is_some() && (replay.is_none() || stop == Some(0)) {
        return Err("--until requires replay and a positive frame number".into());
    }
    if let Some(path) = save {
        if !path.to_ascii_lowercase().ends_with(".png")
            || [record, script, replay].contains(&Some(path))
        {
            return Err("choose a separate .png output".into());
        }
    }
    let visible = script.is_none() && replay.is_none();
    let (owner, gl) = wgl::Context::create(xr::Version::new(4, 3, 0), visible)?;
    let mut game = G::new(&gl)?;
    game.focused(false);
    let capture = record
        .map(|file| crate::capture::Capture::start(File::create_new(file)?, game.replay_id()))
        .transpose()?;
    // SAFETY: context-local framebuffer and attachments die with the private context.
    let target = unsafe {
        let fb = gl.create_framebuffer()?;
        gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
        for (slot, format) in [
            (gl::COLOR_ATTACHMENT0, gl::SRGB8_ALPHA8),
            (gl::DEPTH_ATTACHMENT, gl::DEPTH_COMPONENT24),
        ] {
            let buf = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(gl::RENDERBUFFER, Some(buf));
            gl.renderbuffer_storage(gl::RENDERBUFFER, format, WIDTH, HEIGHT);
            gl.framebuffer_renderbuffer(gl::FRAMEBUFFER, slot, gl::RENDERBUFFER, Some(buf));
        }
        if gl.check_framebuffer_status(gl::FRAMEBUFFER) != gl::FRAMEBUFFER_COMPLETE {
            return Err("incomplete desktop target".into());
        }
        gl.bind_framebuffer(gl::FRAMEBUFFER, None);
        fb
    };
    let mut app = Desktop {
        game,
        gl,
        owner,
        target,
        visible,
        focus: Focus::default(),
        frames: 0,
        haptics: 0,
        capture,
    };
    let mut rig = Rig::new();
    if let Some(path) = replay {
        let mut tape = Replay::new(BufReader::new(File::open(path)?), app.game.replay_id())?;
        println!("Recording build {}", tape.build);
        while let Some(f) = tape.next_frame()? {
            app.update(f.time, f.input, f.focused, f.epoch)?;
            app.verify(&f)?;
            rig.input = f.input;
            if stop == Some(app.frames) {
                break;
            }
        }
    } else if let Some(path) = script {
        for (i, line) in BufReader::new(File::open(path)?).lines().enumerate() {
            let line = line?;
            let words: Vec<_> = line.split('#').next().unwrap().split_whitespace().collect();
            match words.as_slice() {
                [] => {}
                ["expect", scene] if *scene == app.game.performance_scene() => {}
                ["expect", scene] => {
                    return Err(format!(
                        "line {} expected {scene}, got {}",
                        i + 1,
                        app.game.performance_scene()
                    )
                    .into())
                }
                ["step", n] => {
                    let count = n.parse::<u64>()?;
                    if count > exact_game_xr::trace::MAX_FRAMES as u64 - app.frames {
                        return Err("script too long".into());
                    }
                    app.game.simulator_guides(rig.guides);
                    for _ in 0..count {
                        app.update(
                            1 + app.frames as i64 * 1_000_000_000 / 90,
                            rig.input,
                            rig.focused,
                            rig.epoch,
                        )?;
                    }
                }
                _ => rig
                    .command(&words)
                    .map_err(|e| format!("line {}: {e}", i + 1))?,
            }
        }
    } else {
        // SAFETY: this thread owns the visible window and its message queue.
        unsafe {
            ShowWindow(app.owner.window, SW_SHOW);
        }
        let mut last = Instant::now();
        let mut title = last;
        let mut time = 1;
        while !app.owner.closed() && !app.game.should_exit() {
            let now = Instant::now();
            let delta = now.duration_since(last).min(Duration::from_millis(50));
            last = now;
            if !rig.poll(app.owner.window, delta.as_secs_f32())? {
                break;
            }
            // Don't advance held buttons or locomotion while another app has focus.
            // SAFETY: compare the handle only on its owner thread.
            rig.set_focus(unsafe { GetForegroundWindow() } == app.owner.window);
            app.focus
                .sync(rig.focused, rig.epoch, |active| app.game.focused(active))?;
            if !rig.focused {
                std::thread::sleep(Duration::from_millis(30));
                last = Instant::now();
                continue;
            }
            if !rig.paused || rig.single || app.frames == 0 {
                time += if rig.single {
                    8_333_334
                } else {
                    delta.as_nanos() as i64 / if rig.slow { 4 } else { 1 }
                };
                app.game.simulator_guides(rig.guides);
                app.update(time, rig.input, rig.focused, rig.epoch)?;
            }
            app.draw(rig.input, rig.snapshot.then_some("simulator.png"))?;
            if title.elapsed().as_millis() > 200 {
                title = now;
                rig.title(
                    app.owner.window,
                    app.game.performance_scene(),
                    app.game.replay_tick(),
                    delta,
                );
            }
            std::thread::sleep(Duration::from_millis(11).saturating_sub(now.elapsed()));
        }
    }
    if stop.is_some_and(|n| n > app.frames) {
        return Err("recording ended before requested frame".into());
    }
    if app.frames == 0 {
        return Err("no XR frames".into());
    }
    app.draw(rig.input, save)?;
    if app.focus.active {
        app.game.focused(false);
    }
    println!(
        "{} frames, scene {}, tick {}, {} haptic requests",
        app.frames,
        app.game.performance_scene(),
        app.game.replay_tick(),
        app.haptics
    );
    Ok(())
}

#[derive(Default)]
struct Focus {
    buttons: crate::controls::Buttons,
    epoch: Option<u64>,
    active: bool,
}

impl Focus {
    fn sync(&mut self, active: bool, epoch: u64, mut notify: impl FnMut(bool)) -> Result<()> {
        let previous = self.epoch.unwrap_or(0);
        let mut changes = epoch
            .checked_sub(previous)
            .ok_or("XR focus epoch went backwards")?;
        // Early simulator recordings started focused at epoch zero.
        if self.epoch.is_none() && (epoch % 2 == 1) != active {
            changes = epoch.saturating_add(1);
        }
        // Bound callback work even for a corrupt recording.
        if changes > 1024 || (changes % 2 == 1) != (self.active != active) {
            return Err("invalid XR focus transitions".into());
        }
        for _ in 0..changes {
            self.active = !self.active;
            if !self.active {
                self.buttons.interrupt();
            }
            notify(self.active);
        }
        self.epoch = Some(epoch);
        Ok(())
    }
}

#[test]
fn replay_focus_edges_including_cycles_between_frames() {
    for first in [0, 1] {
        let mut focus = Focus::default();
        let mut seen = vec![];
        for (active, epoch) in [
            (true, first),
            (true, first),
            (true, first + 4),
            (false, first + 5),
        ] {
            focus.sync(active, epoch, |value| seen.push(value)).unwrap();
        }
        assert_eq!(seen, [true, false, true, false, true, false]);
        for bad in [first, first + 6, u64::MAX] {
            assert!(focus
                .sync(false, bad, |_| panic!("invalid transition delivered"))
                .is_err());
        }
    }
}
