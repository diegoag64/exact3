//! OpenXR action set for Touch, desktop and Khronos simple controllers.
use super::log;
use exact_game_core::math::{Quat, Vec2, Vec3};
use exact_game_xr::{XrButton, XrController, XrInput, XrPose};
use openxr as xr;
// Synthetic releases during tracking or focus loss cannot rearm a press.
// Require an observed up sample per button, independently for each hand.
pub(crate) struct Buttons([u32; 2]);

impl Default for Buttons {
    fn default() -> Self {
        // A session can enter FOCUSED before its first action sample.
        Self([u32::MAX; 2])
    }
}

impl Buttons {
    pub(crate) fn interrupt(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn filter(&mut self, i: usize, hand: &mut XrController, observed: u32) {
        let valid = if hand.active && hand.tracked {
            observed
        } else {
            0
        };
        self.0[i] = (self.0[i] & hand.buttons) | !valid;
        self.mask(i, hand);
    }

    fn gap(
        &mut self,
        i: usize,
        hand: &mut XrController,
        was: XrController,
        last: &mut Option<i64>,
        now: i64,
        observed: u32,
    ) {
        missing_pose(hand, was, last, now);
        // During grace the clamped bits are neither real ups nor evidence
        // that an idle button disappeared. Preserve the previous latches.
        if last.is_some() {
            self.0[i] |= !observed;
        } else {
            self.0[i] = u32::MAX;
        }
        self.mask(i, hand);
    }

    fn mask(&self, i: usize, hand: &mut XrController) {
        hand.buttons &= !self.0[i];
        if self.0[i] & XrButton::Trigger.bit() != 0 {
            hand.trigger = 0.;
        }
        if self.0[i] & XrButton::Squeeze.bit() != 0 {
            hand.squeeze = 0.;
        }
    }
}

pub(crate) struct Controls {
    buttons: Buttons,
    set: xr::ActionSet,
    /// `/user/hand/left`, `/user/hand/right`.
    pub(super) hands: [xr::Path; 2],
    aim: [xr::Space; 2],
    grip: [xr::Space; 2],
    /// The head: the `VIEW` reference space.
    head: xr::Space,
    pose_actions: [xr::Action<xr::Posef>; 2],
    trigger: xr::Action<f32>,
    trigger_down: xr::Action<bool>,
    squeeze: xr::Action<f32>,
    squeeze_down: xr::Action<bool>,
    stick: xr::Action<xr::Vector2f>,
    stick_down: xr::Action<bool>,
    primary: xr::Action<bool>,
    secondary: xr::Action<bool>,
    menu: xr::Action<bool>,
    /// What the tracked devices last read (poses hold while untracked).
    tracked: XrInput,
    last_valid: [Option<i64>; 2],
    /// Which hands had a controller at the last frame, for the log.
    active: [bool; 2],
}

pub(super) fn valid_pose(p: xr::Posef) -> bool {
    let q = p.orientation;
    let length = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
    (length - 1.).abs() < 0.01
        && p.position.x.is_finite()
        && p.position.y.is_finite()
        && p.position.z.is_finite()
}
fn pose(p: xr::Posef) -> XrPose {
    XrPose {
        position: Vec3::new(p.position.x, p.position.y, p.position.z),
        rotation: Quat::from_xyzw(
            p.orientation.x,
            p.orientation.y,
            p.orientation.z,
            p.orientation.w,
        )
        .normalize(),
    }
}

// Events can arrive several predictions early. Invalidate held poses at the
// same time that locating the head and hands starts returning the new space.
pub(crate) fn apply_recenters(
    pending: &mut Vec<xr::Time>,
    time: xr::Time,
    mut recenter: impl FnMut(),
) {
    pending.retain(|change| {
        if change.as_nanos() > time.as_nanos() {
            return true;
        }
        recenter();
        false
    });
}

impl Controls {
    /// Make the action set, suggest its bindings and attach it to `session`.
    pub(crate) fn new<G>(
        instance: &xr::Instance,
        session: &xr::Session<G>,
        touch_plus: Option<&'static str>,
    ) -> Result<(Self, xr::Action<xr::Haptic>), String> {
        let path = |text: &str| {
            instance
                .string_to_path(text)
                .map_err(|e| format!("{text}: {e}"))
        };
        let hands = [path("/user/hand/left")?, path("/user/hand/right")?];
        let set = instance
            .create_action_set("exact", "Exact", 0)
            .map_err(|e| format!("action set: {e}"))?;
        macro_rules! action {
            ($ty:ty, $name:literal, $shown:literal) => {
                set.create_action::<$ty>($name, $shown, &hands)
                    .map_err(|e| format!(concat!("action ", $name, ": {}"), e))?
            };
        }
        let aim = action!(xr::Posef, "aim", "Aim");
        let grip = action!(xr::Posef, "grip", "Grip");
        let trigger = action!(f32, "trigger", "Trigger");
        let trigger_down = action!(bool, "trigger_down", "Trigger pressed");
        let squeeze = action!(f32, "squeeze", "Grip button");
        let squeeze_down = action!(bool, "squeeze_down", "Grip button pressed");
        let stick = action!(xr::Vector2f, "thumbstick", "Thumbstick");
        let stick_down = action!(bool, "thumbstick_down", "Thumbstick pressed");
        let primary = action!(bool, "primary", "A or X");
        let secondary = action!(bool, "secondary", "B or Y");
        let menu = action!(bool, "menu", "Menu");
        let haptic = action!(xr::Haptic, "haptic", "Vibration");

        // Each profile's bindings; a runtime that refuses one keeps the other.
        let mut suggested = Vec::new();
        {
            let both = |suffix: &str| -> Result<[xr::Path; 2], String> {
                Ok([
                    path(&format!("/user/hand/left/input/{suffix}"))?,
                    path(&format!("/user/hand/right/input/{suffix}"))?,
                ])
            };
            let felt = [
                path("/user/hand/left/output/haptic")?,
                path("/user/hand/right/output/haptic")?,
            ];
            // A profile's bindings with the vibration; refused, without it.
            let suggest = |profile: &'static str,
                           bindings: &[xr::Binding<'_>],
                           suggested: &mut Vec<&'static str>|
             -> Result<(), String> {
                let mut with = bindings.to_vec();
                with.extend(felt.iter().map(|p| xr::Binding::new(&haptic, *p)));
                let at = path(profile)?;
                match instance.suggest_interaction_profile_bindings(at, &with) {
                    Ok(()) => suggested.push(profile),
                    Err(e) => {
                        log(
                            true,
                            &format!("controllers: {profile} refused vibration: {e}"),
                        );
                        match instance.suggest_interaction_profile_bindings(at, bindings) {
                            Ok(()) => suggested.push(profile),
                            Err(e) => log(true, &format!("controllers: {profile} refused: {e}")),
                        }
                    }
                }
                Ok(())
            };
            let mut touch = Vec::new();
            for p in both("aim/pose")? {
                touch.push(xr::Binding::new(&aim, p));
            }
            for p in both("grip/pose")? {
                touch.push(xr::Binding::new(&grip, p));
            }
            for p in both("trigger/value")? {
                touch.push(xr::Binding::new(&trigger, p));
                touch.push(xr::Binding::new(&trigger_down, p));
            }
            #[cfg(windows)]
            {
                // Vive wands and Windows motion controllers share digital grips.
                for (profile, axis, click) in [
                    (
                        "/interaction_profiles/htc/vive_controller",
                        "trackpad",
                        "trackpad/click",
                    ),
                    (
                        "/interaction_profiles/microsoft/motion_controller",
                        "thumbstick",
                        "thumbstick/click",
                    ),
                ] {
                    let mut bindings = touch.clone();
                    for p in both("squeeze/click")? {
                        bindings.push(xr::Binding::new(&squeeze, p));
                        bindings.push(xr::Binding::new(&squeeze_down, p));
                    }
                    for p in both(axis)? {
                        bindings.push(xr::Binding::new(&stick, p));
                    }
                    for p in both(click)? {
                        bindings.push(xr::Binding::new(&stick_down, p));
                    }
                    for p in both("menu/click")? {
                        bindings.push(xr::Binding::new(&menu, p));
                    }
                    suggest(profile, &bindings, &mut suggested)?;
                }
            }
            for p in both("squeeze/value")? {
                touch.push(xr::Binding::new(&squeeze, p));
                touch.push(xr::Binding::new(&squeeze_down, p));
            }
            for p in both("thumbstick")? {
                touch.push(xr::Binding::new(&stick, p));
            }
            for p in both("thumbstick/click")? {
                touch.push(xr::Binding::new(&stick_down, p));
            }
            #[cfg(windows)]
            {
                // Index reserves the system button. Use left B for the game menu.
                let mut index = touch.clone();
                for p in both("a/click")? {
                    index.push(xr::Binding::new(&primary, p));
                }
                let [left, right] = both("b/click")?;
                index.push(xr::Binding::new(&menu, left));
                index.push(xr::Binding::new(&secondary, right));
                suggest(
                    "/interaction_profiles/valve/index_controller",
                    &index,
                    &mut suggested,
                )?;
            }
            touch.push(xr::Binding::new(
                &primary,
                path("/user/hand/left/input/x/click")?,
            ));
            touch.push(xr::Binding::new(
                &primary,
                path("/user/hand/right/input/a/click")?,
            ));
            touch.push(xr::Binding::new(
                &secondary,
                path("/user/hand/left/input/y/click")?,
            ));
            touch.push(xr::Binding::new(
                &secondary,
                path("/user/hand/right/input/b/click")?,
            ));
            touch.push(xr::Binding::new(
                &menu,
                path("/user/hand/left/input/menu/click")?,
            ));
            // Touch Plus takes the same inputs, by the same paths.
            if let Some(profile) = touch_plus {
                suggest(profile, &touch, &mut suggested)?;
            }
            suggest(
                "/interaction_profiles/oculus/touch_controller",
                &touch,
                &mut suggested,
            )?;

            let mut simple = Vec::new();
            for p in both("aim/pose")? {
                simple.push(xr::Binding::new(&aim, p));
            }
            for p in both("grip/pose")? {
                simple.push(xr::Binding::new(&grip, p));
            }
            for p in both("select/click")? {
                simple.push(xr::Binding::new(&trigger, p));
                simple.push(xr::Binding::new(&trigger_down, p));
            }
            for p in both("menu/click")? {
                simple.push(xr::Binding::new(&menu, p));
            }
            suggest(
                "/interaction_profiles/khr/simple_controller",
                &simple,
                &mut suggested,
            )?;
        }
        if suggested.is_empty() {
            return Err("no interaction profile took the bindings".into());
        }
        session
            .attach_action_sets(&[&set])
            .map_err(|e| format!("attach: {e}"))?;
        let space = |action: &xr::Action<xr::Posef>, hand: xr::Path| {
            action
                .create_space(session, hand, xr::Posef::IDENTITY)
                .map_err(|e| format!("action space: {e}"))
        };
        let aim_spaces = [space(&aim, hands[0])?, space(&aim, hands[1])?];
        let grip_spaces = [space(&grip, hands[0])?, space(&grip, hands[1])?];
        let head = session
            .create_reference_space(xr::ReferenceSpaceType::VIEW, xr::Posef::IDENTITY)
            .map_err(|e| format!("view space: {e}"))?;
        log(
            false,
            &format!("controllers: actions attached ({})", suggested.join(", ")),
        );
        Ok((
            Self {
                set,
                hands,
                aim: aim_spaces,
                grip: grip_spaces,
                head,
                pose_actions: [aim, grip],
                trigger,
                trigger_down,
                squeeze,
                squeeze_down,
                stick,
                stick_down,
                primary,
                secondary,
                menu,
                buttons: Buttons::default(),
                tracked: XrInput::default(),
                last_valid: [None; 2],
                active: [false; 2],
            },
            haptic,
        ))
    }

    /// The runtime changed a hand's interaction profile: say which, once.
    pub(crate) fn profile_changed<G>(&self, instance: &xr::Instance, session: &xr::Session<G>) {
        for (hand, name) in self.hands.iter().zip(["left", "right"]) {
            let profile = session
                .current_interaction_profile(*hand)
                .ok()
                .filter(|p| *p != xr::Path::NULL)
                .and_then(|p| instance.path_to_string(p).ok())
                .unwrap_or_else(|| "none".into());
            log(false, &format!("controllers: {name} hand {profile}"));
        }
    }

    /// The runtime moved the reference space under the person (a recenter):
    /// counted, so the game hears that every pose from here is in the new
    /// space ([`XrInput::recenters`]).
    pub(crate) fn unfocused(&mut self) {
        self.last_valid = [None; 2];
        self.buttons.interrupt();
    }

    pub(crate) fn recentered(&mut self) {
        self.last_valid = [None; 2];
        self.tracked.recenters = self.tracked.recenters.wrapping_add(1);
    }

    pub(crate) fn frame<G>(
        &mut self,
        session: &xr::Session<G>,
        base: &xr::Space,
        time: xr::Time,
        focused: bool,
    ) -> XrInput {
        // Not focused, the sync succeeds and every action reads inactive.
        let sync = session.sync_actions(&[xr::ActiveActionSet::new(&self.set)]);
        if let Err(e) = &sync {
            if self.active != [false; 2] {
                log(true, &format!("controllers: sync: {e}"));
            }
        }
        let valid =
            xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID;
        let mut input = self.tracked;
        match self.head.locate(base, time) {
            Ok(at) if at.location_flags.contains(valid) && valid_pose(at.pose) => {
                input.head_tracked = true;
                input.head = pose(at.pose);
            }
            _ => input.head_tracked = false,
        }
        for (i, hand) in self.hands.iter().enumerate() {
            let slot = &mut input.hands[i];
            let poses = focused
                && sync.is_ok()
                && self
                    .pose_actions
                    .iter()
                    .any(|a| a.is_active(session, *hand).unwrap_or(false));
            let float = |action: &xr::Action<f32>| {
                action
                    .state(session, *hand)
                    .ok()
                    .filter(|s| s.is_active && s.current_state.is_finite())
                    .map_or(0.0, |s| s.current_state.clamp(0.0, 1.0))
            };
            slot.active = poses;
            slot.trigger = float(&self.trigger);
            slot.squeeze = float(&self.squeeze);
            slot.stick = {
                let [x, y] = self
                    .stick
                    .state(session, *hand)
                    .ok()
                    .filter(|s| {
                        s.is_active
                            && s.current_state.x.is_finite()
                            && s.current_state.y.is_finite()
                    })
                    .map_or([0.0; 2], |s| {
                        [
                            s.current_state.x.clamp(-1.0, 1.0),
                            s.current_state.y.clamp(-1.0, 1.0),
                        ]
                    });
                Vec2::new(x, y)
            };
            let mut observed = 0;
            slot.buttons = 0;
            for (action, bit) in [
                (&self.trigger_down, XrButton::Trigger.bit()),
                (&self.squeeze_down, XrButton::Squeeze.bit()),
                (&self.primary, XrButton::Primary.bit()),
                (&self.secondary, XrButton::Secondary.bit()),
                (&self.menu, XrButton::Menu.bit()),
                (&self.stick_down, XrButton::Stick.bit()),
            ] {
                if let Ok(state) = action.state(session, *hand) {
                    if state.is_active {
                        observed |= bit;
                        if state.current_state {
                            slot.buttons |= bit;
                        }
                    }
                }
            }
            let located = |space: &xr::Space| {
                space
                    .locate(base, time)
                    .ok()
                    .filter(|at| at.location_flags.contains(valid) && valid_pose(at.pose))
                    .map(|at| pose(at.pose))
            };
            match (
                poses.then(|| located(&self.aim[i])).flatten(),
                poses.then(|| located(&self.grip[i])).flatten(),
            ) {
                (Some(aim), Some(grip)) => {
                    self.last_valid[i] = Some(time.as_nanos());
                    slot.tracked = true;
                    slot.aim = aim;
                    slot.grip = grip;
                    self.buttons.filter(i, slot, observed);
                }
                _ => self.buttons.gap(
                    i,
                    slot,
                    self.tracked.hands[i],
                    &mut self.last_valid[i],
                    time.as_nanos(),
                    observed,
                ),
            }
            if self.active[i] != slot.active {
                self.active[i] = slot.active;
                let name = ["left", "right"][i];
                log(
                    false,
                    &format!(
                        "controllers: {name} hand {}",
                        if slot.active { "active" } else { "inactive" }
                    ),
                );
            }
        }
        self.tracked = input;
        input
    }
}

// A still-active controller can briefly lose its pose. Preserve only
// previously held actions that the runtime continues to report.
fn missing_pose(slot: &mut XrController, was: XrController, last: &mut Option<i64>, now: i64) {
    if slot.active && last.is_some_and(|t| (0..100_000_000).contains(&now.saturating_sub(t))) {
        slot.buttons &= was.buttons;
        slot.trigger = slot.trigger.min(was.trigger);
        slot.squeeze = slot.squeeze.min(was.squeeze);
        slot.stick = Vec2::ZERO;
    } else {
        *last = None;
        *slot = XrController {
            active: slot.active,
            aim: was.aim,
            grip: was.grip,
            ..Default::default()
        };
    }
}

#[cfg(test)]
#[path = "controls_tests.rs"]
mod recovery;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drop_invalid_pose_samples() {
        let mut p = xr::Posef::IDENTITY;
        assert!(valid_pose(p));
        p.orientation.w = 0.;
        assert!(!valid_pose(p));
        p.orientation.w = 1.;
        p.position.x = f32::NAN;
        assert!(!valid_pose(p));
    }
}

#[test]
fn lost_controller_releases_actions_without_losing_its_last_pose() {
    let held = XrController {
        active: true,
        tracked: true,
        grip: XrPose {
            position: Vec3::Y,
            ..Default::default()
        },
        buttons: XrButton::Trigger.bit() | XrButton::Squeeze.bit(),
        trigger: 1.,
        squeeze: 1.,
        stick: Vec2::X,
        ..Default::default()
    };
    let mut last = Some(0);
    let mut brief = XrController {
        buttons: XrButton::Primary.bit() | XrButton::Squeeze.bit(),
        trigger: 0.,
        ..held
    };
    missing_pose(&mut brief, held, &mut last, 99_999_999);
    assert!(brief.tracked);
    assert_eq!(brief.buttons, XrButton::Squeeze.bit());
    assert_eq!(
        (brief.trigger, brief.squeeze, brief.stick),
        (0., 1., Vec2::ZERO)
    );
    for (active, elapsed) in [(true, 100_000_000), (false, 1)] {
        let mut sample = XrController { active, ..held };
        let mut last = Some(0);
        missing_pose(&mut sample, held, &mut last, elapsed);
        assert_eq!(last, None);
        assert_eq!(
            sample,
            XrController {
                active,
                grip: held.grip,
                ..Default::default()
            }
        );
    }
}

pub(crate) fn floor_space<G: xr::Graphics>(
    session: &xr::Session<G>,
) -> Result<(xr::ReferenceSpaceType, xr::Space), Box<dyn std::error::Error>> {
    let spaces = session.enumerate_reference_spaces()?;
    let mut choice = None;
    for ty in reference_spaces(&spaces) {
        let mut pose = xr::Posef::IDENTITY;
        if ty == xr::ReferenceSpaceType::LOCAL {
            pose.position.y = -1.6;
        }
        if let Ok(space) = session.create_reference_space(ty, pose) {
            choice = Some((ty, space));
            break;
        }
    }
    let (reference, space) = choice.ok_or("no usable reference space")?;
    Ok((reference, space))
}

pub(crate) fn reference_spaces(
    spaces: &[xr::ReferenceSpaceType],
) -> impl Iterator<Item = xr::ReferenceSpaceType> + '_ {
    [
        xr::ReferenceSpaceType::LOCAL_FLOOR_EXT,
        xr::ReferenceSpaceType::STAGE,
        xr::ReferenceSpaceType::LOCAL,
    ]
    .into_iter()
    .filter(|ty| spaces.contains(ty))
}

impl Controls {
    /// Vibrate a controller as the game asked: `request` is the JSON of
    /// `xr`. A request that does not parse, or
    /// a hand with no controller, plays nothing.
    pub(crate) fn vibrate<G>(
        &self,
        haptic: &xr::Action<xr::Haptic>,
        session: &xr::Session<G>,
        request: &str,
    ) {
        let Some(pulse) = super::pulse::Pulse::parse(request) else {
            log(
                true,
                "controllers: expected one xr pulse with hand, amplitude and seconds",
            );
            return;
        };
        let vibration = xr::HapticVibration::new()
            .amplitude(pulse.amplitude)
            .duration(xr::Duration::from_nanos((pulse.seconds * 1e9) as i64))
            .frequency(if pulse.frequency > 0.0 {
                pulse.frequency
            } else {
                xr::FREQUENCY_UNSPECIFIED
            });
        if let Err(e) = haptic.apply_feedback(session, self.hands[pulse.hand], &vibration) {
            log(true, &format!("controllers: vibration: {e}"));
        }
    }
}
