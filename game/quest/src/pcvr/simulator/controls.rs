use crate::Result;
use exact_game_core::math::{Quat, Vec3};
use exact_game_xr::{XrButton, XrInput, XrPose};
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    UI::{Input::KeyboardAndMouse::GetKeyState, WindowsAndMessaging::*},
};
pub(super) struct Rig {
    pub input: XrInput,
    pub focused: bool,
    pub epoch: u64,
    pub paused: bool,
    pub guides: bool,
    pub single: bool,
    pub slow: bool,
    pub snapshot: bool,
    selected: usize,
    hand: usize,
    prev: [bool; 128],
    mouse: Option<POINT>,
    bookmark: Option<XrInput>,
}
impl Rig {
    pub fn new() -> Self {
        let mut input = XrInput {
            head_tracked: true,
            ..Default::default()
        };
        input.head.position.y = 1.6;
        for (i, c) in input.hands.iter_mut().enumerate() {
            c.active = true;
            c.tracked = true;
            c.grip.position = Vec3::new(if i == 0 { -0.20 } else { 0.20 }, 1.2, -0.32);
            c.aim = c.grip;
        }
        Self {
            input,
            focused: true,
            epoch: 0,
            paused: false,
            guides: false,
            single: false,
            slow: false,
            snapshot: false,
            selected: 0,
            hand: 1,
            prev: [false; 128],
            mouse: None,
            bookmark: None,
        }
    }
    fn pose(&mut self, n: usize) -> &mut XrPose {
        if n == 0 {
            &mut self.input.head
        } else {
            &mut self.input.hands[n - 1].grip
        }
    }
    fn button(&mut self, i: usize, b: XrButton, down: bool) {
        let h = &mut self.input.hands[i];
        if down {
            h.buttons |= b.bit()
        } else {
            h.buttons &= !b.bit()
        }
        let v = if down { 1. } else { 0. };
        if b == XrButton::Trigger {
            h.trigger = v
        }
        if b == XrButton::Squeeze {
            h.squeeze = v
        }
    }
    pub fn command(&mut self, args: &[&str]) -> Result<()> {
        let part = |name: &str| -> Result<usize> {
            match name {
                "head" => Ok(0),
                "left" => Ok(1),
                "right" => Ok(2),
                _ => Err("expected head, left or right".into()),
            }
        };
        let vec = |x: &str, y: &str, z: &str| -> Result<Vec3> {
            let v = Vec3::new(x.parse()?, y.parse()?, z.parse()?);
            if !v.to_array().iter().all(|x| x.is_finite()) {
                return Err("invalid coordinate".into());
            }
            Ok(v)
        };
        let state = |v: &str| -> Result<bool> {
            match v {
                "on" => Ok(true),
                "off" => Ok(false),
                _ => Err("expected on or off".into()),
            }
        };
        match args {
            ["focus", v] => {
                let active = state(v)?;
                if active != self.focused {
                    self.focused = active;
                    self.epoch += 1;
                }
            }
            ["guides", v] => self.guides = state(v)?,
            ["recenter"] => self.input.recenters += 1,
            [name, "at", x, y, z] => {
                let n = part(name)?;
                self.pose(n).position = vec(x, y, z)?;
                if n > 0 {
                    self.input.hands[n - 1].aim = self.input.hands[n - 1].grip;
                }
            }
            [name, "aim", x, y, z] => {
                let n = part(name)?;
                let pose = if n == 0 {
                    &mut self.input.head
                } else {
                    &mut self.input.hands[n - 1].aim
                };
                let direction = vec(x, y, z)? - pose.position;
                if direction.length() < 0.0001 {
                    return Err("aim target at origin".into());
                }
                pose.rotation = Quat::from_rotation_arc(Vec3::NEG_Z, direction.normalize());
            }
            [name, "rotate", yaw, pitch, roll] => {
                let n = part(name)?;
                let v = vec(yaw, pitch, roll)?;
                self.pose(n).rotation = Quat::from_rotation_y(v.x.to_radians())
                    * Quat::from_rotation_x(v.y.to_radians())
                    * Quat::from_rotation_z(v.z.to_radians());
                if n > 0 {
                    self.input.hands[n - 1].aim = self.input.hands[n - 1].grip;
                }
            }
            [name, "stick", x, y] if *name != "head" => {
                let v = vec(x, y, "0")?;
                if v.x.abs() > 1. || v.y.abs() > 1. {
                    return Err("stick out of range".into());
                }
                let h = &mut self.input.hands[part(name)? - 1];
                h.stick.x = v.x;
                h.stick.y = v.y;
            }
            [name, action, v] if *name != "head" => {
                let i = part(name)? - 1;
                let on = state(v)?;
                if *action == "tracked" {
                    self.input.hands[i].tracked = on;
                    return Ok(());
                }
                let b = match *action {
                    "trigger" => XrButton::Trigger,
                    "grip" => XrButton::Squeeze,
                    "menu" => XrButton::Menu,
                    "primary" => XrButton::Primary,
                    "secondary" => XrButton::Secondary,
                    _ => return Err("unknown button".into()),
                };
                self.button(i, b, on);
            }
            _ => return Err("invalid pose command".into()),
        }
        Ok(())
    }
    pub fn poll(&mut self, window: HWND, dt: f32) -> Result<bool> {
        self.snapshot = false;
        self.single = false;
        // SAFETY: sample only this window's message-queue state while it has focus.
        if unsafe { GetForegroundWindow() } != window {
            self.mouse = None;
            return Ok(true);
        }
        let mut keys = [false; 128];
        for (i, v) in keys.iter_mut().enumerate() {
            *v = unsafe { GetKeyState(i as i32) } < 0;
        }
        let down = |k: u8| keys[k as usize];
        let edge = |k: u8| down(k) && !self.prev[k as usize];
        let axis = |a, b| (down(a) as i32 - down(b) as i32) as f32;
        if down(27) {
            return Ok(false);
        }
        for n in 0..3 {
            if edge(b'1' + n) {
                self.selected = n as usize;
                if n > 0 {
                    self.hand = self.selected - 1;
                }
            }
        }
        if edge(b'B') {
            self.guides = !self.guides;
        }
        if edge(b'P') {
            self.paused = !self.paused
        }
        if edge(b'T') {
            self.slow = !self.slow
        }
        if edge(b'R') {
            self.input.recenters += 1;
        }
        self.single = edge(b'N');
        self.snapshot = edge(123);
        if edge(116) {
            self.bookmark = Some(self.input)
        }
        if edge(120) {
            if let Some(input) = self.bookmark {
                self.input = input;
            }
        }
        self.prev = keys;
        let mut pt = POINT::default();
        // SAFETY: pt lives until the call returns.
        unsafe {
            GetCursorPos(&mut pt);
        }
        let (mut yaw, mut pitch) = (0., 0.);
        if down(2) {
            if let Some(old) = self.mouse {
                yaw = (old.x - pt.x) as f32 * 0.005;
                pitch = (old.y - pt.y) as f32 * 0.005;
            }
            self.mouse = Some(pt);
        } else {
            self.mouse = None;
        }
        let n = self.selected;
        let pose = self.pose(n);
        pose.rotation = (Quat::from_rotation_y(yaw)
            * pose.rotation
            * Quat::from_rotation_x(pitch)
            * Quat::from_rotation_z(axis(b'Z', b'X') * dt * 2.))
        .normalize();
        let delta = (pose.right() * axis(b'D', b'A')
            + pose.forward() * axis(b'W', b'S')
            + Vec3::Y * axis(b'E', b'Q'))
            * dt
            * if down(16) { 0.15 } else { 0.9 };
        pose.position += delta;
        if n == 0 {
            for h in &mut self.input.hands {
                h.grip.position += delta;
                h.aim.position += delta;
            }
        } else {
            self.input.hands[n - 1].aim = self.input.hands[n - 1].grip;
        }
        for i in 0..2 {
            self.button(
                i,
                XrButton::Trigger,
                down(if i == 0 { b'F' } else { b'J' }) || (self.hand == i && down(1)),
            );
            self.button(i, XrButton::Squeeze, down(if i == 0 { b'G' } else { b'H' }));
            self.button(i, XrButton::Primary, self.hand == i && down(b'C'));
            self.button(i, XrButton::Secondary, self.hand == i && down(b'V'));
        }
        self.button(0, XrButton::Menu, down(b'M'));
        self.input.hands[0].stick.x = axis(39, 37);
        self.input.hands[0].stick.y = axis(38, 40);
        Ok(true)
    }
    pub fn title(&self, window: HWND, scene: &str, tick: u64, delta: Duration) {
        let target = ["1 Head", "2 Left", "3 Right"][self.selected];
        let rate = if self.paused {
            "Paused"
        } else if self.slow {
            "0.25x"
        } else {
            "Live"
        };
        let reach = (self.input.hands[self.hand].grip.position - self.input.head.position).length();
        let title=format!("Exact3 VR   |   {scene}   |   {target}   |   reach {reach:.2} m   |   {rate}   |   tick {tick}   |   {:.1} ms   |   P Pause   N Step   F12 Capture",delta.as_secs_f32()*1000.);
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        // SAFETY: null-terminated title lives through the call.
        unsafe {
            SetWindowTextW(window, wide.as_ptr());
        }
    }
}
#[test]
fn independent_controllers_and_focus() {
    let mut rig = Rig::new();
    rig.command(&["left", "grip", "on"]).unwrap();
    rig.command(&["right", "aim", "1", "1", "-1"]).unwrap();
    rig.command(&["focus", "off"]).unwrap();
    rig.command(&["focus", "on"]).unwrap();
    assert_eq!(rig.epoch, 2);
    assert!(rig.input.hands[0].down(XrButton::Squeeze));
    assert!(!rig.input.hands[1].down(XrButton::Squeeze));
    assert!(rig.input.hands[1].aim.forward().x > 0.);
    assert!(rig.command(&["head", "at", "NaN", "1", "2"]).is_err());
}
